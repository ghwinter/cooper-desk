use crate::{
    account::Account,
    api::{self, Message, Page},
};

pub const DEMO_ID: &str = "inb_demo";
pub const DEMO_ADDRESS: &str = "demo@example.org";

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
    pub fn list(&self, sent: bool, cursor: Option<&str>) -> Result<Page, String> {
        match self {
            Self::Inbox(account) => api::list(account, sent, cursor),
            Self::Demo if cursor.is_some() && (sent || cursor != Some("older")) => {
                Err("演示邮箱的分页标记无效。".into())
            }
            Self::Demo => Ok(sample(sent, cursor)),
        }
    }

    pub fn read(&self, id: &str) -> Result<Message, String> {
        match self {
            Self::Inbox(account) => api::read(account, id),
            Self::Demo => [(false, None), (false, Some("older")), (true, None)]
                .into_iter()
                .flat_map(|(sent, cursor)| sample(sent, cursor).messages)
                .find(|m| m.id == id)
                .ok_or_else(|| "未找到这封演示邮件。".into()),
        }
    }

    pub fn mark_unread(&self, id: &str, unread: bool) -> Result<(), String> {
        match self {
            Self::Inbox(account) => api::mark_unread(account, id, unread),
            // Demo inbox labels reset when the fixture is read again.
            Self::Demo if self.read(id)?.unread.is_some() => Ok(()),
            Self::Demo => Err("只能修改收件箱中来信的未读标记。".into()),
        }
    }

    pub fn send(&self, letter: &Message, text: &str, key: &str) -> Result<String, String> {
        match self {
            Self::Inbox(account) => api::reply(account, letter, text, key),
            Self::Demo => {
                let mut original = self.read(&letter.id)?;
                original.unread = letter.unread;
                if letter.reply_to.is_none() || original != *letter {
                    return Err("无法对这封演示邮件进行回复。".into());
                }
                Ok("演示完毕。未连接邮箱，未发送邮件。".into())
            }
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
            "msg_demo_sent_1",
            "studio@example.org",
            "Re: 离线演示 · 样稿校对",
            "示例回复 01",
            "09:24",
        )]
    } else if cursor.is_some() {
        vec![(
            "msg_demo_4",
            "notes@example.org",
            "十二月的第一封邮件",
            "这是第二页。",
            "08:13",
        )]
    } else {
        vec![
            (
                "msg_demo_1",
                "示例编辑部 <editor@example.org>",
                "离线演示 · 样稿校对",
                "这是离线演示邮件，所有地址和内容均为示例。\n\n本邮件的发件地址和回复地址不同。打开「详情」查看完整地址，点击「回复」预览实际收件人。\n\n演示模式不会发送邮件。",
                "10:42",
            ),
            (
                "msg_demo_2",
                "studio@example.org",
                "项目周报 · 十二月",
                "这是离线演示邮件，正文可选中复制。",
                "09:16",
            ),
            (
                "msg_demo_3",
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
        .map(|(i, (id, peer, subject, body, time))| Message {
            id: id.into(),
            inbox_id: DEMO_ID.into(),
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
            unread: (!sent).then_some(id == "msg_demo_1"),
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
    fn demo_ids_are_unique_across_pages_and_folders_and_can_be_read() {
        let connection = Connection::Demo;
        let mut ids = std::collections::HashSet::new();
        for (sent, cursor) in [(false, None), (false, Some("older")), (true, None)] {
            for message in connection.list(sent, cursor).unwrap().messages {
                assert_eq!(message.inbox_id, DEMO_ID);
                assert!(message.id.starts_with("msg_"));
                assert!(ids.insert(message.id.clone()));
                assert!(connection.read(&message.id).unwrap() == message);
                assert_eq!(message.reply_to.is_none(), sent);
                assert_eq!(connection.send(&message, "演示", "demo").is_err(), sent);
            }
        }
        assert_eq!(ids.len(), 5);
        let first = connection.read("msg_demo_1").unwrap();
        assert_eq!(first.reply_to.as_deref(), Some("desk@example.org"));
        assert!(connection.read("msg_demo_missing").is_err());
        assert!(connection.list(false, Some("")).is_err());
        assert!(connection.list(false, Some("unknown")).is_err());
        assert!(connection.list(true, Some("older")).is_err());
    }

    #[test]
    fn demo_marks_only_incoming_mail_and_never_persists_changes() {
        let connection = Connection::Demo;
        let mut original = connection.read("msg_demo_1").unwrap();
        assert_eq!(original.unread, Some(true));
        connection.mark_unread(&original.id, false).unwrap();
        assert_eq!(connection.read(&original.id).unwrap().unread, Some(true));
        original.unread = Some(false);
        assert!(connection.send(&original, "演示", "demo").is_ok());
        original.reply_to = Some("other@example.org".into());
        assert!(connection.send(&original, "演示", "demo").is_err());
        assert_eq!(connection.read("msg_demo_4").unwrap().unread, Some(false));
        assert!(connection.mark_unread("msg_demo_4", true).is_ok());
        assert!(connection.mark_unread("msg_demo_sent_1", true).is_err());
        assert!(connection.mark_unread("msg_demo_missing", true).is_err());
    }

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
