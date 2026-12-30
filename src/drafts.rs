//! Encrypted reply snapshots shared by the desktop application and CLI.
use std::{
    cmp::Reverse,
    fs::{self, File, OpenOptions},
    os::windows::fs::OpenOptionsExt,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_DELETE_ON_CLOSE;
use zeroize::Zeroizing;

use crate::{account, api::Message};

const MAX_REPLY: usize = 64 * 1024;
// Allow the original message (from a response of up to 32 MiB), the reply,
// serialization overhead and DPAPI metadata.
const MAX_FILE: usize = 40 * 1024 * 1024;
const STORAGE: &str = "无法访问本机草稿，请检查目录权限和可用空间。";
const CORRUPT: &str = "无法验证草稿，请检查文件和当前 Windows 用户。";
const MISSING: &str = "当前邮箱中没有这份草稿，请刷新列表。";
const BUSY: &str = "另一项草稿操作尚未结束，请稍后再试。";
const LOCKED: &str = "这份草稿已经尝试发送，请核对「已发送」。为避免重复提交，不能再次发送。";

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    pub id: String,
    pub address: String,
    pub original: Message,
    pub text: String,
    pub attempted: bool,
    pub created_at: i64,
}

fn check_mailbox(inbox_id: &str, address: &str) -> Result<(), String> {
    if !account::valid_id(inbox_id) || !account::valid_address(address) {
        return Err("草稿所属邮箱无效。".into());
    }
    Ok(())
}

fn check_reply(address: &str, original: &Message, text: &str) -> Result<(), String> {
    check_mailbox(&original.inbox_id, address)?;
    if !crate::api::valid_message_id(&original.id)
        || !original
            .reply_to
            .as_deref()
            .is_some_and(account::valid_address)
    {
        return Err("原信编号或回复地址无效，无法保存回复。".into());
    }
    if text.len() > MAX_REPLY || text.trim().is_empty() || text.contains('\0') {
        return Err("回复正文不能为空、含有空字符或超过 64 KiB。".into());
    }
    Ok(())
}

fn valid_uuid(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.get_version_num() == 4 && uuid.to_string() == id)
}

#[derive(Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn local() -> Result<Self, String> {
        Self::at(account::vault_path()?.with_file_name("Drafts"))
    }

    pub fn demo() -> Result<Self, String> {
        Self::at(account::vault_path()?.with_file_name("DemoDrafts"))
    }

    pub fn at(dir: PathBuf) -> Result<Self, String> {
        account::check_local(&dir.join("drafts.lock")).map_err(|_| STORAGE)?;
        Ok(Self { dir })
    }

    // A handle shared by no other process serializes each complete operation.
    // Windows deletes the lock on close, including after a process crash.
    fn lock(&self) -> Result<File, String> {
        let lock = self.dir.join("drafts.lock");
        account::check_local(&lock).map_err(|_| STORAGE)?;
        fs::create_dir_all(&self.dir).map_err(|_| STORAGE)?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(lock)
            .map_err(|_| BUSY.into())
    }

    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if !valid_uuid(id) {
            return Err("草稿编号无效。".into());
        }
        Ok(self.dir.join(format!("{id}.dpapi")))
    }

    // Private read/write methods are only called under the store lock.
    fn read(&self, id: &str) -> Result<Draft, String> {
        let mut data = account::read_file(&self.path(id)?, MAX_FILE)
            .map_err(|_| CORRUPT)?
            .ok_or(MISSING)?;
        let mut clear = account::dpapi(&mut data, false).map_err(|_| CORRUPT)?;
        let draft: Draft = serde_json::from_slice(clear.bytes()).map_err(|_| CORRUPT)?;
        if draft.id != id || draft.created_at < 0 {
            return Err(CORRUPT.into());
        }
        check_reply(&draft.address, &draft.original, &draft.text).map_err(|_| CORRUPT)?;
        Ok(draft)
    }

    fn read_for(&self, inbox_id: &str, address: &str, id: &str) -> Result<Draft, String> {
        check_mailbox(inbox_id, address)?;
        let draft = self.read(id)?;
        if draft.original.inbox_id != inbox_id || draft.address != address {
            return Err(MISSING.into());
        }
        Ok(draft)
    }

    fn write(&self, draft: &Draft) -> Result<(), String> {
        let mut bytes = Zeroizing::new(serde_json::to_vec(draft).map_err(|_| STORAGE)?);
        if bytes.len() > MAX_FILE {
            return Err("原信过大，无法保存草稿。".into());
        }
        let mut encrypted = account::dpapi(&mut bytes, true).map_err(|_| STORAGE)?;
        drop(bytes);
        let data = encrypted.bytes();
        if data.is_empty() || data.len() > MAX_FILE {
            return Err(STORAGE.into());
        }
        account::replace_file(&self.path(&draft.id)?, data).map_err(|_| STORAGE.into())
    }

    pub fn create(&self, address: &str, original: &Message, text: &str) -> Result<Draft, String> {
        check_reply(address, original, text)?;
        let draft = Draft {
            id: Uuid::new_v4().to_string(),
            address: address.to_owned(),
            original: original.clone(),
            text: text.to_owned(),
            attempted: false,
            created_at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_err(|_| "请检查系统时间。")?
                .as_secs() as i64,
        };
        let _lock = self.lock()?;
        if self.path(&draft.id)?.try_exists().map_err(|_| STORAGE)? {
            return Err("草稿编号冲突，请重新保存。".into());
        }
        self.write(&draft)?;
        Ok(draft)
    }

    pub fn list(&self, inbox_id: &str, address: &str) -> Result<Vec<Draft>, String> {
        check_mailbox(inbox_id, address)?;
        let _lock = self.lock()?;
        let mut drafts = Vec::new();
        for entry in fs::read_dir(&self.dir).map_err(|_| STORAGE)? {
            let name = entry.map_err(|_| STORAGE)?.file_name();
            let Some(id) = name
                .to_str()
                .and_then(|n| n.strip_suffix(".dpapi"))
                .filter(|s| valid_uuid(s))
            else {
                continue;
            };
            let draft = self.read(id)?;
            if draft.original.inbox_id == inbox_id && draft.address == address {
                drafts.push(draft);
            }
        }
        drafts.sort_by(|a, b| (Reverse(a.created_at), &a.id).cmp(&(Reverse(b.created_at), &b.id)));
        Ok(drafts)
    }

    pub fn get(&self, inbox_id: &str, address: &str, id: &str) -> Result<Draft, String> {
        let _lock = self.lock()?;
        self.read_for(inbox_id, address, id)
    }

    pub fn discard(&self, inbox_id: &str, address: &str, id: &str) -> Result<(), String> {
        let _lock = self.lock()?;
        self.read_for(inbox_id, address, id)?;
        fs::remove_file(self.path(id)?).map_err(|_| "无法删除这份草稿。".into())
    }

    pub fn discard_checked(&self, expected: &Draft) -> Result<(), String> {
        let _lock = self.lock()?;
        if &self.read_for(&expected.original.inbox_id, &expected.address, &expected.id)? != expected
        {
            return Err("草稿状态已更改。请刷新并重新核对。".into());
        }
        fs::remove_file(self.path(&expected.id)?).map_err(|_| "无法删除这份草稿。".into())
    }

    pub fn submit(
        &self,
        draft: &Draft,
        send: impl FnOnce() -> Result<String, String>,
    ) -> Result<String, String> {
        let _lock = self.lock()?;
        let mut current = self.read_for(&draft.original.inbox_id, &draft.address, &draft.id)?;
        if current.attempted || draft.attempted {
            return Err(LOCKED.into());
        }
        if &current != draft {
            return Err("草稿已变更，未发送。请重新打开并确认。".into());
        }
        // Cross the durable boundary before invoking any network code. A failed
        // request, lost response or crash must never make this draft retryable.
        current.attempted = true;
        self.write(&current)?;
        let path = self.path(&current.id)?;
        let receipt = send()?;
        if fs::remove_file(path).is_err() {
            return Ok(format!(
                "{receipt} 本地草稿未能清除，已锁定，请勿重复发送。"
            ));
        }
        Ok(receipt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWNER: &str = "owner@example.invalid";
    const OTHER: &str = "other@example.invalid";
    const BODY: &str = "回复草稿\nSynthetic test body only.";

    fn isolated() -> Store {
        let dir = std::env::current_exe()
            .unwrap()
            .with_file_name(format!("draft-test-{}", Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Store::at(dir).unwrap()
    }

    fn letter() -> Message {
        Message {
            inbox_id: format!("inb_{}", Uuid::new_v4().simple()),
            id: format!("msg_{}", Uuid::new_v4().simple()),
            peer: OTHER.into(),
            subject: "离线测试".into(),
            body: "Original".into(),
            stamp: "12:00".into(),
            reply_to: Some(OTHER.into()),
            attachment_count: 0,
            unread: Some(true),
        }
    }

    #[test]
    fn scopes_and_encrypts_independent_copies() {
        let store = isolated();
        let msg = letter();
        let inbox = &msg.inbox_id;
        let a = store.create(OWNER, &msg, BODY).unwrap();
        let b = store.create(OWNER, &msg, "另一份草稿").unwrap();
        assert_ne!(a.id, b.id);
        let bytes = fs::read(store.path(&a.id).unwrap()).unwrap();
        assert!(!bytes.windows(BODY.len()).any(|s| s == BODY.as_bytes()));
        assert!(store.get(inbox, OWNER, &a.id).unwrap() == a);
        assert_eq!(store.list(inbox, OWNER).unwrap().len(), 2);
        assert!(store.list(inbox, OTHER).unwrap().is_empty());
        assert!(store.get(&letter().inbox_id, OWNER, &a.id).is_err());
        assert!(store.discard(inbox, OTHER, &a.id).is_err());
        store.discard(inbox, OWNER, &a.id).unwrap();
        assert!(store.get(inbox, OWNER, &b.id).unwrap() == b);
        store.discard(inbox, OWNER, &b.id).unwrap();
        fs::remove_dir(&store.dir).unwrap();
    }

    #[test]
    fn checks_original_and_text_before_one_exclusive_send() {
        let store = isolated();
        let a = store.create(OWNER, &letter(), BODY).unwrap();
        let mut changed = a.clone();
        changed.text.push('!');
        assert!(store.submit(&changed, || unreachable!()).is_err());
        let mut redirected = a.clone();
        redirected.original.reply_to = Some(OWNER.into());
        assert!(store.submit(&redirected, || unreachable!()).is_err());
        let second = Store::at(store.dir.clone()).unwrap();
        let receipt = store.submit(&a, || {
            assert_eq!(
                second.submit(&a, || unreachable!()).err().as_deref(),
                Some(BUSY)
            );
            assert!(second.discard(&a.original.inbox_id, OWNER, &a.id).is_err());
            Ok("模拟回执".into())
        });
        assert_eq!(receipt.unwrap(), "模拟回执");
        assert!(second.submit(&a, || unreachable!()).is_err());
        assert!(store.list(&a.original.inbox_id, OWNER).unwrap().is_empty());
        fs::remove_dir(&store.dir).unwrap();
    }

    #[test]
    fn preserves_errors_and_blocks_retry_after_failure_or_interruption() {
        let store = isolated();
        let a = store.create(OWNER, &letter(), BODY).unwrap();
        let error = store.submit(&a, || Err("模拟超时".into()));
        assert_eq!(error.err().as_deref(), Some("模拟超时"));
        let b = store.create(OWNER, &letter(), BODY).unwrap();
        let interrupted = std::panic::catch_unwind(|| {
            let _ = store.submit(&b, || panic!("模拟中断"));
        });
        assert!(interrupted.is_err());
        let reopened = Store::at(store.dir.clone()).unwrap();
        for draft in [a, b] {
            let inbox = &draft.original.inbox_id;
            let saved = reopened.get(inbox, OWNER, &draft.id).unwrap();
            assert!(saved.attempted);
            assert!(reopened.discard_checked(&draft).is_err());
            for stale_or_saved in [&draft, &saved] {
                assert_eq!(
                    reopened
                        .submit(stale_or_saved, || unreachable!())
                        .err()
                        .as_deref(),
                    Some(LOCKED)
                );
            }
            reopened.discard(inbox, OWNER, &draft.id).unwrap();
        }
        fs::remove_dir(&store.dir).unwrap();
    }

    #[test]
    fn rejects_bad_targets_ids_and_text() {
        let store = isolated();
        let mut msg = letter();
        for text in ["", "  \n", "a\0b", &"x".repeat(MAX_REPLY + 1)] {
            assert!(store.create(OWNER, &msg, text).is_err());
        }
        assert!(check_reply(OWNER, &msg, &"x".repeat(MAX_REPLY)).is_ok());
        assert!(store.get(&msg.inbox_id, OWNER, "../bad").is_err());
        assert!(store.create("invalid", &msg, BODY).is_err());
        msg.reply_to = None;
        assert!(store.create(OWNER, &msg, BODY).is_err());
        msg.reply_to = Some(OTHER.into());
        msg.id = "msg_path/other".into();
        assert!(store.create(OWNER, &msg, BODY).is_err());
        msg = letter();
        msg.inbox_id.clear();
        assert!(store.create(OWNER, &msg, BODY).is_err());
        fs::remove_dir(&store.dir).unwrap();
    }
}
