//! View state for the current page. Keep original message indices through a filter.
use crate::{Mailbox, api::Message};
use gpui_kit::{point, px};

pub(super) struct Hit {
    pub index: usize,
    pub preview: String,
}

pub(super) fn summary(body: &str) -> String {
    // A salutation alone is rarely enough to identify a message.
    let mut space = false;
    body.chars()
        .skip_while(|c| c.is_whitespace())
        .filter_map(|c| {
            let previous = space;
            space = c.is_whitespace();
            if !space {
                Some(c)
            } else if previous {
                None
            } else {
                Some(' ')
            }
        })
        .take(84)
        .collect::<String>()
        .trim_end()
        .to_string()
}

// The offset in a lowercased string is not necessarily a byte offset in the
// original. Move by whole characters, keeping the original case and punctuation.
fn excerpt(line: &str, offset: usize) -> String {
    let mut bytes = 0;
    let lead = line
        .chars()
        .take_while(|c| {
            bytes += c.to_lowercase().map(char::len_utf8).sum::<usize>();
            bytes <= offset
        })
        .count();
    let skip = lead.saturating_sub(8);
    let prefix = if skip == 0 { "" } else { "…" };
    format!(
        "{prefix}{}",
        line.chars().skip(skip).take(84).collect::<String>()
    )
}

fn find(mail: &Message, query: &str) -> Option<String> {
    if mail.peer.to_lowercase().contains(query) || mail.subject.to_lowercase().contains(query) {
        return Some(summary(&mail.body));
    }
    mail.body.lines().map(str::trim).find_map(|line| {
        line.to_lowercase()
            .find(query)
            .map(|offset| excerpt(line, offset))
    })
}

impl Mailbox {
    pub(super) fn filter_page(&mut self, value: &str) {
        let query = value.trim().to_lowercase();
        let hits = (!query.is_empty()).then(|| {
            self.folder
                .messages()
                .iter()
                .enumerate()
                .filter_map(|(index, mail)| {
                    find(mail, &query).map(|preview| Hit { index, preview })
                })
                .collect::<Vec<_>>()
        });
        self.scroll.set_offset(point(px(0.), px(0.)));
        if let Some(index) = self.folder.selected {
            let position = match &hits {
                Some(rows) => rows.iter().position(|row| row.index == index),
                None => Some(index),
            };
            if let Some(position) = position {
                self.scroll.scroll_to_item(position);
            } else {
                self.folder.selected = None;
                self.reader = None;
                if !self.error && !self.busy && self.compose.is_none() {
                    self.status = "筛选仅限当前页。".into();
                }
            }
        }
        self.results = hits;
    }

    pub(super) fn row_active(&self, index: usize) -> bool {
        if let Some(draft) = self.active_draft() {
            return !self.folder.sent
                && self.folder.messages().get(index).is_some_and(|mail| {
                    mail.id == draft.original.id && mail.inbox_id == draft.original.inbox_id
                });
        }
        self.folder.selected == Some(index)
    }
}

// This comparison affects only the label. The API independently validates
// the actual destination and keeps control of whether replying is permitted.
pub(super) fn different_reply_address(mail: &Message) -> bool {
    let Some(target) = &mail.reply_to else {
        return false;
    };
    let peer = mail.peer.trim();
    let address = peer
        .strip_suffix('>')
        .and_then(|s| s.rsplit_once('<'))
        .map(|(_, address)| address.trim())
        .unwrap_or(peer);
    address != target
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mailbox::sample;

    #[test]
    fn body_hit_shows_the_matching_passage_and_preserves_case() {
        let mut mail = sample(false, None).messages.remove(1);
        assert!(find(&mail, "第 32 项").unwrap().starts_with("第 32 项"));
        assert!(find(&mail, "第 33 项").is_none());
        mail.body = format!("\n  开头\n{}İ封面 Final.pdf", "甲乙".repeat(80));
        assert!(find(&mail, "final").unwrap().ends_with("İ封面 Final.pdf"));
        assert!(find(&mail, "studio").unwrap().starts_with("开头 甲乙"));
    }

    #[test]
    fn reply_label_compares_mailboxes_not_display_names() {
        let mut mail = sample(false, None).messages.remove(0);
        assert!(different_reply_address(&mail));
        mail.reply_to = Some("editor@example.org".into());
        assert!(!different_reply_address(&mail));
        mail.reply_to = None;
        assert!(!different_reply_address(&mail));
    }
}
