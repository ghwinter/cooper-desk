//! Blocking Cooper requests. Call only from the background executor.
use crate::account::{Account, Secret, valid_address, valid_id as valid_inbox_id};
use jiff::{Timestamp, tz::TimeZone};
use reqwest::{
    Url,
    blocking::{Client, RequestBuilder},
};
use serde_json::{Value, json};
use std::{collections::HashSet, io::Read, time::Duration};

#[derive(Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct Message {
    pub inbox_id: String,
    pub id: String,
    pub subject: String,
    pub peer: String,
    pub stamp: String,
    pub body: String,
    pub reply_to: Option<String>,
    pub attachment_count: usize,
    #[serde(default)]
    pub unread: Option<bool>,
}

pub struct Page {
    pub messages: Vec<Message>,
    pub next: Option<String>,
}

const UNKNOWN: &str = "回复结果不确定，请先核对「已发送」，不要重复发送。";
const MARK_UNKNOWN: &str = "无法确认未读标记是否已更新，请刷新收件箱核对。";
const INVALID: &str = "邮件数据格式异常，请刷新后再试。";
const CHANGED: &str = "原邮件或回复地址无法核对，未发送。请重新打开邮件。";
const INBOXES: &str = "https://cooperemail.com/api/v1/inboxes";
const WRONG_INBOX: &str = "邮箱标识或主地址与 Cooper 返回的身份不符，请核对后重新添加。";
const PAGE_SIZE: usize = 100;
const MAX_PAGES: usize = 20;

fn client() -> Result<Client, String> {
    Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .timeout(Duration::from_secs(30))
        .connect_timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "无法初始化 Cooper 连接。".into())
}

fn valid_id(s: &str, prefix: &str) -> bool {
    s.len() <= 256
        && s.strip_prefix(prefix).is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-".contains(&c))
        })
}

pub fn valid_message_id(s: &str) -> bool {
    valid_id(s, "msg_")
}

fn endpoint(account: &Account) -> Result<String, String> {
    if !valid_address(&account.address) || !valid_inbox_id(&account.id) {
        return Err("邮箱标识无效。".into());
    }
    Ok(format!("{INBOXES}/{}/messages", account.id))
}

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Read,
    Reply,
    Mark,
}

// Never display remote response bodies, request URLs or bearer values in errors.
fn execute(
    key: &Secret,
    request: RequestBuilder,
    operation: Operation,
) -> Result<(u16, Value), String> {
    let uncertain = match operation {
        Operation::Read => "连接 Cooper 失败，请检查网络后再试。",
        Operation::Reply => UNKNOWN,
        Operation::Mark => MARK_UNKNOWN,
    };
    let response = request
        .header("X-Client", "cooper-desk")
        .bearer_auth(key.as_str())
        .send()
        .map_err(|_| uncertain)?;
    let status = response.status().as_u16();
    if operation == Operation::Mark && matches!(status, 202 | 204) {
        return Ok((status, Value::Null)); // Caller must verify with a separate read.
    }
    if status != 200 && !(operation == Operation::Reply && matches!(status, 201 | 202)) {
        return Err(match status {
            401 => "Cooper 凭据无效或已过期，请检查本机登录。".into(),
            403 => "Cooper 拒绝请求，请核对权限或邮箱策略。".into(),
            429 => "请求过于频繁，请稍后再试。".into(),
            200..=399 | 408 | 409 | 500..=599 if operation != Operation::Read => uncertain.into(),
            _ => format!("Cooper 请求失败（HTTP {status}）。"),
        });
    }
    let mut data = Vec::new();
    let limit = 32 * 1024 * 1024;
    let error = if operation == Operation::Read {
        INVALID
    } else {
        uncertain
    };
    if response
        .take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|_| error)? as u64
        > limit
    {
        return Err(error.into());
    }
    if operation == Operation::Mark && data.is_empty() {
        return Ok((status, Value::Null));
    }
    Ok((status, serde_json::from_slice(&data).map_err(|_| error)?))
}

// Use only the authenticated response's primary address, never display_name, username or aliases.
fn identity(v: &Value) -> Result<(&str, &str), String> {
    let item = if v["inbox"].is_object() {
        &v["inbox"]
    } else if v["data"].is_object() {
        &v["data"]
    } else {
        v
    };
    let id = item["id"]
        .as_str()
        .filter(|s| valid_inbox_id(s))
        .ok_or(WRONG_INBOX)?;
    let address = item["email"]
        .as_str()
        .or_else(|| item["address"].as_str())
        .filter(|s| valid_address(s))
        .ok_or(WRONG_INBOX)?;
    Ok((id, address))
}

pub fn discover(key: Secret, hint: &str) -> Result<Vec<Account>, String> {
    if key.is_empty() || key.len() > 4096 || !key.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("请检查 API 密钥，不能包含空格或换行。".into());
    }
    let client = client()?;
    discover_with(&key, hint.trim(), |url| {
        execute(&key, client.get(url), Operation::Read).map(|(_, data)| data)
    })
}

fn discover_with(
    key: &Secret,
    hint: &str,
    mut fetch: impl FnMut(Url) -> Result<Value, String>,
) -> Result<Vec<Account>, String> {
    let base = Url::parse(INBOXES).map_err(|_| INVALID)?;
    if !hint.is_empty() {
        // A scoped key may not allow account-wide enumeration. Never fall back to a wider query.
        if !valid_address(hint) {
            return Err("请填写完整的邮箱主地址。".into());
        }
        let mut url = base;
        url.path_segments_mut().map_err(|_| INVALID)?.push(hint);
        let response = fetch(url)?;
        let (id, address) = identity(&response)?;
        if !address.eq_ignore_ascii_case(hint) {
            return Err(WRONG_INBOX.into());
        }
        return Ok(vec![Account {
            id: id.into(),
            address: address.into(),
            key: key.clone(),
            cli: Default::default(),
        }]);
    }

    let mut accounts: Vec<Account> = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = String::new();
    for _ in 0..MAX_PAGES {
        let mut url = base.clone();
        url.query_pairs_mut()
            .append_pair("limit", &PAGE_SIZE.to_string());
        if !cursor.is_empty() {
            url.query_pairs_mut().append_pair("page_token", &cursor);
        }
        let page = fetch(url)?;
        let rows = page["data"]
            .as_array()
            .or_else(|| page["inboxes"].as_array())
            .filter(|a| a.len() <= PAGE_SIZE)
            .ok_or(INVALID)?;
        for row in rows {
            let (id, address) = identity(row)?;
            if let Some(old) = accounts
                .iter()
                .find(|a| a.id == id || a.address.eq_ignore_ascii_case(address))
            {
                if old.id != id || !old.address.eq_ignore_ascii_case(address) {
                    return Err(WRONG_INBOX.into());
                }
                continue;
            }
            accounts.push(Account {
                id: id.into(),
                address: address.into(),
                key: key.clone(),
                cli: Default::default(),
            });
        }
        let next = &page["next_page_token"];
        if next.is_null() || next == "" {
            if accounts.is_empty() {
                return Err("没有找到可用邮箱，请检查密钥权限或指定邮箱主地址。".into());
            }
            return Ok(accounts);
        }
        let token = next.as_str().filter(|s| s.len() <= 4096).ok_or(INVALID)?;
        if !seen.insert(token.to_owned()) {
            return Err("Cooper 返回重复的分页标记，请指定邮箱主地址重试。".into());
        }
        cursor = token.to_owned();
    }
    Err("可用邮箱数量超过单次添加上限，请指定邮箱主地址。".into())
}

fn clean(s: &str, multiline: bool) -> String {
    s.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .map(|c| match c {
            '\n' | '\t' if multiline => c,
            '\u{061c}'
            | '\u{200e}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => ' ',
            c if c.is_control() => ' ',
            _ => c,
        })
        .collect()
}

// Support a single conventional mailbox or "Display Name <mailbox>".
// Never salvage one recipient from a list or sanitize a malformed target into a valid one.
fn single_address(raw: &str) -> Option<String> {
    if raw.chars().any(char::is_control) || raw.contains([',', ';']) {
        return None;
    }
    let address = match raw.trim().split_once('<') {
        Some((name, tail)) if !name.contains(['@', '>']) => tail.strip_suffix('>')?,
        None => raw.trim(),
        _ => return None,
    };
    valid_address(address).then(|| address.to_owned())
}

fn unread_label(item: &Value) -> Option<bool> {
    let labels = item["labels"].as_array()?;
    labels
        .iter()
        .all(Value::is_string)
        .then(|| labels.iter().any(|label| label == "unread"))
}

fn message(item: &Value, sent: bool) -> Message {
    let field = |name: &str| item[name].as_str().filter(|s| !s.trim().is_empty());
    let id = field("id").unwrap_or_default();
    let from = field("from").or_else(|| field("from_address"));
    let peer = if sent {
        item["to"]
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .unwrap_or_else(|| field("to").unwrap_or("收件人未知").to_owned())
    } else {
        from.unwrap_or("发件人未知").to_owned()
    };
    let held = item["labels"]
        .as_array()
        .is_some_and(|items| items.iter().any(|s| s == "held"));
    let target = if item["reply_to"].is_null() {
        from
    } else {
        item["reply_to"].as_str()
    };
    let reply_to = if !sent && !held && item["direction"] == "inbound" && valid_message_id(id) {
        target.and_then(single_address)
    } else {
        None
    };
    let body = if held {
        "Cooper 已暂扣这封邮件，目前无法查看正文。"
    } else {
        field("text")
            .or_else(|| field("text_body"))
            .or_else(|| field("extracted_text"))
            .unwrap_or("该邮件没有可显示的纯文本。")
    };
    let stamp = field("created_at")
        .and_then(|s| s.parse::<Timestamp>().ok())
        .map(|ts| {
            ts.to_zoned_datetime(TimeZone::system())
                .strftime("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "时间未知".into());
    Message {
        inbox_id: field("inbox_id").unwrap_or_default().into(),
        id: id.to_owned(),
        subject: clean(field("subject").unwrap_or("（无主题）"), false),
        peer: clean(&peer, false),
        stamp,
        body: clean(body, true),
        reply_to,
        attachment_count: item["attachments"].as_array().map_or(0, Vec::len),
        unread: unread_label(item),
    }
}

fn parse_page(v: &Value, sent: bool, inbox_id: &str) -> Result<Page, String> {
    let items = v["data"]
        .as_array()
        .or_else(|| v["messages"].as_array())
        .ok_or(INVALID)?;
    let direction = if sent { "outbound" } else { "inbound" };
    if items
        .iter()
        .any(|m| !m["inbox_id"].is_null() && m["inbox_id"] != inbox_id)
    {
        return Err(WRONG_INBOX.into());
    }
    let messages = items
        .iter()
        .filter(|m| m.is_object() && (m["direction"].is_null() || m["direction"] == direction))
        .filter(|m| m["channel"].is_null() || m["channel"] == "email")
        .map(|m| {
            let mut letter = message(m, sent);
            // Older list responses omit the inbox ID. Bind to the requested mailbox.
            if letter.inbox_id.is_empty() {
                letter.inbox_id = inbox_id.into();
            }
            letter
        })
        .collect();
    let next = v["next_page_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    Ok(Page { messages, next })
}

pub fn list(account: &Account, sent: bool, cursor: Option<&str>) -> Result<Page, String> {
    let direction = if sent { "outbound" } else { "inbound" };
    let mut request = client()?.get(endpoint(account)?).query(&[
        ("direction", direction),
        ("limit", "30"),
        ("strip_hidden", "true"),
    ]);
    if let Some(token) = cursor.filter(|s| !s.is_empty()) {
        request = request.query(&[("page_token", token)]);
    }
    let (_, page) = execute(&account.key, request, Operation::Read)?;
    parse_page(&page, sent, &account.id)
}

fn record(v: &Value) -> &Value {
    for key in ["message", "data", "draft"] {
        if v[key].is_object() {
            return &v[key];
        }
    }
    v
}

fn message_url(account: &Account, id: &str) -> Result<String, String> {
    if !valid_message_id(id) {
        return Err("邮件编号无效。".into());
    }
    Ok(format!("{}/{id}", endpoint(account)?))
}

fn fetch_record(client: &Client, account: &Account, url: &str) -> Result<Value, String> {
    let request = client.get(url).query(&[("strip_hidden", "true")]);
    execute(&account.key, request, Operation::Read).map(|(_, v)| v)
}

fn checked_record<'a>(v: &'a Value, inbox_id: &str, id: &str) -> Result<(&'a Value, bool), String> {
    let item = record(v);
    // Cooper omits channel for ordinary email. Other channels share this endpoint.
    if !valid_inbox_id(inbox_id)
        || !valid_message_id(id)
        || item["inbox_id"] != inbox_id
        || item["id"] != id
        || item.get("channel").is_some_and(|ch| ch != "email")
        || item.get("object").is_some_and(|kind| kind != "message")
        || v["draft"].is_object()
    {
        return Err(INVALID.into());
    }
    match item["direction"].as_str() {
        Some("inbound") => Ok((item, false)),
        Some("outbound") => Ok((item, true)),
        _ => Err(INVALID.into()),
    }
}

fn checked_message(v: &Value, inbox_id: &str, id: &str) -> Result<Message, String> {
    let (item, sent) = checked_record(v, inbox_id, id)?;
    Ok(message(item, sent))
}

pub fn read(account: &Account, id: &str) -> Result<Message, String> {
    let url = message_url(account, id)?;
    let fetched = fetch_record(&client()?, account, &url)?;
    checked_message(&fetched, &account.id, id)
}

// Both mutations recheck the primary address, which can change without changing the ID.
fn verify_inbox(client: &Client, account: &Account) -> Result<(), String> {
    let (_, inbox) = execute(
        &account.key,
        client.get(format!("{INBOXES}/{}", account.id)),
        Operation::Read,
    )?;
    let (id, address) = identity(&inbox)?;
    if id != account.id || !address.eq_ignore_ascii_case(&account.address) {
        return Err(WRONG_INBOX.into());
    }
    Ok(())
}

fn checked_unread(v: &Value, inbox_id: &str, id: &str) -> Result<Option<bool>, String> {
    let (item, sent) = checked_record(v, inbox_id, id)?;
    if sent || item.get("folder").is_some_and(|folder| folder != "inbox") {
        return Err("只能修改收件箱中来信的未读标记。".into());
    }
    Ok(unread_label(item))
}

// Send at most one PATCH. A successful HTTP status alone does not prove the new state.
fn set_unread(
    inbox_id: &str,
    id: &str,
    unread: bool,
    mut fetch: impl FnMut() -> Result<Value, String>,
    patch: impl FnOnce(Value) -> Result<Value, String>,
) -> Result<(), String> {
    if checked_unread(&fetch()?, inbox_id, id)? == Some(unread) {
        return Ok(());
    }
    let payload = if unread {
        json!({"add_labels":["unread"]})
    } else {
        json!({"remove_labels":["unread"]})
    };
    let response = patch(payload)?;
    if checked_unread(&response, inbox_id, id) == Ok(Some(unread)) {
        return Ok(());
    }
    let refreshed = fetch().map_err(|_| MARK_UNKNOWN)?;
    if checked_unread(&refreshed, inbox_id, id) != Ok(Some(unread)) {
        return Err(MARK_UNKNOWN.into());
    }
    Ok(())
}

pub fn mark_unread(account: &Account, id: &str, unread: bool) -> Result<(), String> {
    let url = message_url(account, id)?;
    let client = client()?;
    verify_inbox(&client, account)?;
    set_unread(
        &account.id,
        id,
        unread,
        || fetch_record(&client, account, &url),
        |payload| {
            let request = client.patch(&url).json(&payload);
            execute(&account.key, request, Operation::Mark).map(|(_, v)| v)
        },
    )
}

fn checked_reply(
    original: &Message,
    fetched: &Value,
    text: &str,
    client_id: &str,
) -> Result<Value, String> {
    let current =
        checked_message(fetched, &original.inbox_id, &original.id).map_err(|_| CHANGED)?;
    if current.reply_to.is_none()
        || current.reply_to != original.reply_to
        || current.peer != original.peer
        || current.subject != original.subject
    {
        return Err(CHANGED.into());
    }
    if text.trim().is_empty() || !valid_id(client_id, "") {
        return Err("回复正文或请求标识无效，未发送。".into());
    }
    Ok(json!({"text":text, "client_id":client_id, "reply_all":false, "include_signature":false}))
}

fn receipt(status: u16, v: &Value) -> Result<String, String> {
    let item = record(v);
    let state = item["status"]
        .as_str()
        .or_else(|| item["send_status"].as_str());
    if matches!(
        state,
        Some("failed" | "bounced" | "undelivered" | "blocked" | "complained")
    ) {
        return Err("Cooper 报告发送失败或退信，请核对「已发送」。".into());
    }
    if item["approval_status"] == "pending" || state == Some("pending_approval") {
        return Ok("回复等待审批，尚未发出。".into());
    }
    if matches!(state, Some("held" | "queued" | "sending")) || status == 202 {
        return Ok("Cooper 已接收回复，正在等待处理，尚未确认发出。".into());
    }
    if !valid_message_id(item["id"].as_str().unwrap_or_default()) {
        return Err(UNKNOWN.into());
    }
    Ok(if state == Some("sent") {
        "Cooper 已发出回复，送达尚未确认。"
    } else {
        "Cooper 已接收回复，请在「已发送」核对状态。"
    }
    .into())
}

pub fn reply(
    account: &Account,
    original: &Message,
    text: &str,
    client_id: &str,
) -> Result<String, String> {
    if original.reply_to.is_none() || original.inbox_id != account.id {
        return Err(CHANGED.into());
    }
    let url = message_url(account, &original.id)?;
    let client = client()?;
    verify_inbox(&client, account)?;
    let fetched = fetch_record(&client, account, &url)?;
    let payload = checked_reply(original, &fetched, text, client_id)?;
    let request = client
        .post(format!("{url}/reply"))
        .header("Idempotency-Key", client_id)
        .json(&payload);
    let (status, result) = execute(&account.key, request, Operation::Reply)?;
    receipt(status, &result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovery_follows_opaque_cursors_and_deduplicates() {
        let first = json!({"id":"inb_alpha", "email":"a@example.org"});
        let second = json!({"id":"inb_beta", "email":"b@example.net"});
        let mut pages = 0;
        let found = discover_with(&Secret::default(), "", |url| {
            pages += 1;
            assert_eq!(url.path(), "/api/v1/inboxes");
            let query: std::collections::HashMap<_, _> = url.query_pairs().collect();
            assert_eq!(query["limit"], "100");
            if pages == 1 {
                assert!(!query.contains_key("page_token"));
                Ok(json!({"data":[first], "next_page_token":"x/+&="}))
            } else {
                assert_eq!(query["page_token"], "x/+&=");
                Ok(json!({"data":[first, second], "next_page_token":null}))
            }
        })
        .unwrap();
        assert_eq!(pages, 2);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].address, "a@example.org");
        assert_eq!(found[1].id, "inb_beta");
    }

    #[test]
    fn scoped_discovery_requests_only_the_given_primary_address() {
        let item = json!({"id":"inb_one", "email":"one@example.org"});
        let mut calls = 0;
        let key = Secret::default();
        let accounts = discover_with(&key, "one@example.org", |url| {
            calls += 1;
            assert_eq!(
                url.as_str(),
                "https://cooperemail.com/api/v1/inboxes/one@example.org"
            );
            Ok(json!({"inbox":item}))
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].id, "inb_one");
        assert!(discover_with(&key, "other@example.org", |_| Ok(item.clone())).is_err());
        assert!(discover_with(&key, "../", |_| panic!("must validate before request")).is_err());
    }

    #[test]
    fn discovery_rejects_conflicting_identities_and_runaway_pages() {
        let key = Secret::default();
        for page in [
            json!({"data":[]}),
            json!({"data":[{"id":"inb_../x","email":"a@example.org"}]}),
            json!({"data":[{"id":"inb_a","email":"a@example.org"},{"id":"inb_a","email":"b@example.org"}]}),
            json!({"data":[{"id":"inb_a","email":"a@example.org"},{"id":"inb_b","email":"a@example.org"}]}),
            json!({"data": vec![json!({"id":"inb_a","email":"a@example.org"}); PAGE_SIZE+1]}),
        ] {
            assert!(discover_with(&key, "", |_| Ok(page.clone())).is_err());
        }
        let mut calls = 0;
        assert!(
            discover_with(&key, "", |_| {
                calls += 1;
                Ok(json!({"data":[], "next_page_token":"same"}))
            })
            .is_err()
        );
        assert_eq!(calls, 2);
        let mut calls = 0;
        assert!(
            discover_with(&key, "", |_| {
                calls += 1;
                Ok(json!({"data":[], "next_page_token":calls.to_string()}))
            })
            .is_err()
        );
        assert_eq!(calls, MAX_PAGES);
    }

    fn incoming() -> Value {
        json!({
            "inbox_id":"inb_alpha",
            "id":"msg_A-1", "from":"示例 <sender@example.org>", "direction":"inbound",
            "reply_to":"editor+desk@example.org", "subject":"测试\r\n\u{202e}主题",
            "text":"正文\r\n第二行", "attachments":[{}], "created_at":"2000-01-01T01:23:45.000Z"
        })
    }

    #[test]
    fn unread_is_optional_and_older_drafts_remain_readable() {
        let mut item = incoming();
        assert_eq!(message(&item, false).unread, None);
        item["labels"] = json!(["unread", "custom"]);
        let letter = message(&item, false);
        assert_eq!(letter.unread, Some(true));
        let mut legacy = serde_json::to_value(&letter).unwrap();
        legacy.as_object_mut().unwrap().remove("unread");
        assert_eq!(
            serde_json::from_value::<Message>(legacy).unwrap().unread,
            None
        );
        item["labels"] = json!([]);
        assert_eq!(message(&item, false).unread, Some(false));
        item["labels"] = json!([42]);
        assert_eq!(message(&item, false).unread, None);
    }

    #[test]
    fn marking_updates_only_unread_and_checks_incomplete_receipts() {
        let mut seen = incoming();
        seen["folder"] = json!("inbox");
        seen["labels"] = json!(["custom"]);
        let mut unseen = seen.clone();
        unseen["labels"] = json!(["custom", "unread"]);
        set_unread(
            "inb_alpha",
            "msg_A-1",
            true,
            || Ok(seen.clone()),
            |payload| {
                assert_eq!(payload, json!({"add_labels":["unread"]}));
                Ok(json!({"message":unseen}))
            },
        )
        .unwrap();
        let mut reads = [unseen, seen.clone()].into_iter();
        set_unread(
            "inb_alpha",
            "msg_A-1",
            false,
            || Ok(reads.next().unwrap()),
            |payload| {
                assert_eq!(payload, json!({"remove_labels":["unread"]}));
                Ok(Value::Null)
            },
        )
        .unwrap();
        assert!(reads.next().is_none());
        set_unread(
            "inb_alpha",
            "msg_A-1",
            false,
            || Ok(seen.clone()),
            |_| panic!("already read"),
        )
        .unwrap();
        let error = set_unread(
            "inb_alpha",
            "msg_A-1",
            true,
            || Ok(seen.clone()),
            |_| Ok(Value::Null),
        );
        assert_eq!(error.unwrap_err(), MARK_UNKNOWN);
    }

    #[test]
    fn marking_refuses_wrong_mailbox_folder_or_channel_before_writing() {
        for (field, value) in [
            ("direction", "outbound"),
            ("folder", "trash"),
            ("channel", "sms"),
            ("id", "msg_other"),
            ("inbox_id", "inb_other"),
        ] {
            let mut item = incoming();
            item[field] = json!(value);
            assert!(
                set_unread(
                    "inb_alpha",
                    "msg_A-1",
                    true,
                    || Ok(item.clone()),
                    |_| panic!("unexpected write")
                )
                .is_err()
            );
        }
        assert!(!valid_message_id("msg_"));
        assert!(!valid_message_id("msg_../../"));
        assert!(!valid_message_id(&format!("msg_{}", "x".repeat(253))));
        assert!(valid_message_id("msg_A-1"));
    }

    #[test]
    fn single_read_validates_identity_and_preserves_direction() {
        let mut item = incoming();
        let original = checked_message(&item, "inb_alpha", "msg_A-1").unwrap();
        assert_eq!(
            original.reply_to.as_deref(),
            Some("editor+desk@example.org")
        );
        let encoded = serde_json::to_vec(&original).unwrap();
        assert!(serde_json::from_slice::<Message>(&encoded).unwrap() == original);

        item["channel"] = json!("email");
        item["object"] = json!("message");
        assert!(
            checked_message(&json!({"message":item}), "inb_alpha", "msg_A-1").unwrap() == original
        );
        item["direction"] = json!("outbound");
        item["to"] = json!(["example@example.org"]);
        let sent = checked_message(&json!({"data":item}), "inb_alpha", "msg_A-1").unwrap();
        assert_eq!(sent.peer, "example@example.org");
        assert!(sent.reply_to.is_none());
    }

    #[test]
    fn single_read_rejects_mismatched_or_incomplete_records_without_echoing_content() {
        let original = incoming();
        assert!(checked_message(&original, "inb_other", "msg_A-1").is_err());
        assert!(checked_message(&original, "inb_alpha", "msg_other").is_err());
        for field in ["inbox_id", "id", "direction"] {
            let mut item = original.clone();
            item.as_object_mut().unwrap().remove(field);
            assert!(checked_message(&item, "inb_alpha", "msg_A-1").is_err());
        }
        for (field, value) in [
            ("channel", "sms"),
            ("channel", "voice"),
            ("direction", "other"),
            ("object", "draft"),
        ] {
            let mut item = original.clone();
            item[field] = json!(value);
            assert!(checked_message(&item, "inb_alpha", "msg_A-1").is_err());
            assert!(checked_reply(&message(&original, false), &item, "回复", "id-123").is_err());
        }
        let result = checked_message(&json!({"error":"private data"}), "inb_alpha", "msg_A-1");
        assert_eq!(result.err().as_deref(), Some(INVALID));
    }

    #[test]
    fn lists_both_formats_and_only_selected_direction() {
        let v = json!({
            "data":[incoming(), {"direction":"outbound", "to":["a@example.org","b@example.org"]},
                {"direction":"inbound", "channel":"sms"}],
            "next_page_token":"opaque+cursor"
        });
        let page = parse_page(&v, false, "inb_alpha").unwrap();
        assert!(parse_page(&v, false, "inb_beta").is_err());
        assert_eq!(page.next.as_deref(), Some("opaque+cursor"));
        assert_eq!(page.messages.len(), 1);
        let m = &page.messages[0];
        assert_eq!(m.reply_to.as_deref(), Some("editor+desk@example.org"));
        assert_eq!(m.attachment_count, 1);
        assert_eq!(m.subject, "测试  主题");
        assert_eq!(m.body, "正文\n第二行");
        assert_ne!(m.stamp, "时间未知");
        let sent = parse_page(&v, true, "inb_alpha").unwrap();
        assert_eq!(sent.messages[0].peer, "a@example.org, b@example.org");
        assert!(sent.messages[0].reply_to.is_none());
        let alt = json!({"messages":[{"from_address":"a@example.org","text_body":"text"}]});
        let alt = parse_page(&alt, false, "inb_alpha").unwrap();
        assert_eq!(alt.messages[0].inbox_id, "inb_alpha");
        assert_eq!(alt.messages[0].body, "text");
        assert_eq!(alt.messages[0].peer, "a@example.org");
        assert!(alt.messages[0].reply_to.is_none());
        assert!(
            parse_page(&json!({"messages":[]}), false, "inb_alpha")
                .unwrap()
                .messages
                .is_empty()
        );
        assert!(parse_page(&json!({"status":"ok"}), false, "inb_alpha").is_err());
    }

    #[test]
    fn invalid_recipient_or_id_cannot_enable_reply() {
        let mut v = incoming();
        v["reply_to"] = Value::Null;
        assert_eq!(
            message(&v, false).reply_to.as_deref(),
            Some("sender@example.org")
        );
        for raw in [
            "a@example.org,b@example.net",
            "a@example.net\nbcc:x@example.net",
            "a@example.org; b@site.test",
            "a@\u{202e}example.org",
            "a@example.net <b@example.org>",
        ] {
            v["reply_to"] = json!(raw);
            assert!(message(&v, false).reply_to.is_none());
        }
        v = incoming();
        v["id"] = json!("msg_a/../../settings");
        assert!(message(&v, false).reply_to.is_none());
        v = incoming();
        v["labels"] = json!(["held"]);
        let held = message(&v, false);
        assert!(held.reply_to.is_none() && !held.body.contains("第二行"));
    }

    #[test]
    fn reply_is_single_target_and_matches_current_message() {
        let mut v = incoming();
        let original = message(&v, false);
        let payload = checked_reply(&original, &json!({"message":v}), "回复", "id-123").unwrap();
        assert_eq!(
            payload,
            json!({
                "text":"回复", "client_id":"id-123", "reply_all":false, "include_signature":false
            })
        );
        assert!(checked_reply(&original, &v, "  ", "id-123").is_err());
        assert!(checked_reply(&original, &v, "内容", "bad\nid").is_err());
        v["reply_to"] = json!("other@example.org");
        assert!(checked_reply(&original, &v, "回复", "id-123").is_err());
        v = incoming();
        v["direction"] = json!("outbound");
        assert!(checked_reply(&original, &v, "回复", "id-123").is_err());
        v = incoming();
        v["id"] = json!("msg_X");
        assert!(checked_reply(&original, &v, "回复", "id-123").is_err());
        v = incoming();
        v["inbox_id"] = json!("inb_beta");
        assert!(checked_reply(&original, &v, "回复", "id-123").is_err());
    }

    #[test]
    fn receipt_distinguishes_sent_queued_held_and_unknown() {
        let result = json!({"data":{"id":"msg_1","status":"sent"}});
        assert!(receipt(201, &result).unwrap().contains("送达尚未确认"));
        assert!(
            receipt(202, &json!({"draft":{"approval_status":"pending"}}))
                .unwrap()
                .contains("审批")
        );
        assert!(
            receipt(201, &json!({"status":"queued"}))
                .unwrap()
                .contains("等待处理")
        );
        assert!(receipt(200, &json!({"status":"failed"})).is_err());
        assert_eq!(
            receipt(201, &json!({"debug":"sensitive"})).unwrap_err(),
            UNKNOWN
        );
    }
}
