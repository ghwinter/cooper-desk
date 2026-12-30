use crate::{
    account::Account,
    api::{self, Message, Page},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Source {
    Local,
    Demo,
}

pub enum Connection {
    Inbox(Account),
    Demo,
}

impl Connection {
    pub fn list(self, sent: bool, cursor: Option<&str>) -> Result<Page, String> {
        match self {
            Self::Inbox(account) => api::list(&account, sent, cursor),
            Self::Demo => Ok(sample(sent, cursor)),
        }
    }

    pub fn send(self, letter: &Message, text: &str, key: &str) -> Result<String, String> {
        match self {
            Self::Inbox(account) => api::reply(&account, letter, text, key),
            Self::Demo => Ok("演示完毕。未连接邮箱，未发送邮件。".into()),
        }
    }
}

#[derive(Default)]
pub struct Folder {
    pub sent: bool,
    pub page: Option<Page>,
    pub selected: Option<usize>,
    cursors: Vec<Option<String>>,
}

impl Folder {
    pub fn number(&self) -> usize {
        self.cursors.len()
    }

    pub fn messages(&self) -> &[Message] {
        self.page.as_ref().map_or(&[], |p| p.messages.as_slice())
    }

    pub fn current(&self) -> Option<&Message> {
        self.messages().get(self.selected?)
    }

    pub fn cursor(&self, index: usize) -> Option<Option<String>> {
        if index == 0 {
            Some(None)
        } else if index == self.cursors.len() {
            self.page.as_ref()?.next.clone().map(Some)
        } else {
            self.cursors.get(index).cloned()
        }
    }

    // Only commit pagination and selection after a successful response.
    pub fn apply(&mut self, sent: bool, index: usize, cursor: Option<String>, page: Page) {
        self.cursors.truncate(index);
        self.cursors.push(cursor);
        self.selected = None;
        self.sent = sent;
        self.page = Some(page);
    }
}

#[derive(Default)]
pub struct Review {
    request: Option<(String, String)>,
    pub reviewing: bool,
}

impl Review {
    pub fn preview(&mut self, text: String) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        if self.request.as_ref().is_none_or(|(prev, _)| *prev != text) {
            self.request = Some((text, uuid::Uuid::new_v4().to_string()));
        }
        self.reviewing = true;
        true
    }

    pub fn confirmed(&self) -> Option<(String, String)> {
        self.reviewing.then(|| self.request.clone()).flatten()
    }
}

pub fn sample(sent: bool, cursor: Option<&str>) -> Page {
    let examples = if sent {
        vec![(
            "studio@example.org",
            "Re: 样稿校对",
            "谢谢，周五见。",
            "09:24",
        )]
    } else if cursor.is_some() {
        vec![(
            "notes@example.org",
            "十二月的第一封邮件",
            "这是第二页。",
            "08:13",
        )]
    } else {
        vec![
            (
                "示例编辑部 <editor@example.org>",
                "样稿校对与下一步安排",
                "你好，\n\n我们看过了新版样稿。图表的注释很清楚，周五上午方便一起确认最终版吗？\n\n请直接回复这封邮件，告诉我们你方便的时间。\n\n谢谢！\n示例编辑部",
                "10:42",
            ),
            (
                "studio@example.org",
                "项目周报 · 十二月",
                "这是离线演示邮件，正文可选中复制。",
                "09:16",
            ),
            (
                "letters@example.org",
                "来自编辑部的回信",
                "本页所有内容均为示例。",
                "08:05",
            ),
        ]
    };
    let messages = examples
        .into_iter()
        .enumerate()
        .map(|(i, (peer, subject, body, time))| Message {
            id: format!("demo_{i}"),
            inbox_id: String::new(),
            peer: peer.into(),
            subject: subject.into(),
            body: if i == 1 {
                format!(
                    "{body}\n\n{}",
                    (1..=32)
                        .map(|n| format!("第 {n} 项    周报演示内容，供试用滚动阅读。\n"))
                        .collect::<String>()
                )
            } else {
                body.into()
            },
            stamp: format!("2000-01-01 {time}"),
            attachment_count: usize::from(i == 1),
            reply_to: (!sent).then(|| {
                if i == 0 && cursor.is_none() {
                    "desk@example.org".into()
                } else {
                    peer.into()
                }
            }),
        })
        .collect();
    Page {
        messages,
        next: (!sent && cursor.is_none()).then(|| "older".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_history_and_selection_are_folder_local() {
        let mut folder = Folder::default();
        folder.apply(false, 0, None, sample(false, None));
        folder.selected = Some(1);
        assert_eq!(folder.current().unwrap().attachment_count, 1);
        let next = folder.cursor(1).unwrap();
        assert_eq!(next.as_deref(), Some("older"));
        folder.apply(false, 1, next, sample(false, Some("older")));
        assert!(folder.current().is_none());
        assert_eq!(folder.cursor(2), None);
        assert_eq!(folder.cursor(0), Some(None));
        folder.apply(true, 0, None, sample(true, None));
        assert_eq!(folder.number(), 1);
        assert!(folder.messages()[0].reply_to.is_none());
    }

    #[test]
    fn only_reviewed_content_can_be_sent_and_retries_keep_the_key() {
        let mut draft = Review::default();
        assert!(!draft.preview(" \n".into()));
        assert!(draft.confirmed().is_none());
        assert!(draft.preview("甲".into()));
        let (_, key) = draft.confirmed().unwrap();
        draft.reviewing = false;
        assert!(draft.confirmed().is_none());
        draft.preview("甲".into());
        assert_eq!(draft.confirmed().unwrap().1, key);
        draft.preview("乙".into());
        assert_ne!(draft.confirmed().unwrap().1, key);
    }
}
