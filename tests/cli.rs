//! Real console processes, always in demo mode with isolated local storage.
use cooper_desk::{
    drafts::Store,
    mailbox::{DEMO_ADDRESS, DEMO_ID},
};
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

struct Demo(PathBuf);

impl Demo {
    fn new() -> Self {
        let dir = std::env::current_exe()
            .unwrap()
            .with_file_name(format!("cli-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&dir).unwrap();
        Self(dir)
    }
    fn invoke(&self, args: &[&str], input: &[u8], expected: i32) -> Value {
        let mut child = Command::new(env!("CARGO_BIN_EXE_cooper-desk-cli"))
            .arg("--demo")
            .args(args)
            .env("LOCALAPPDATA", &self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        assert_eq!(output.status.code(), Some(expected));
        assert!(output.stderr.is_empty());
        let s = String::from_utf8(output.stdout).unwrap();
        assert_eq!(s.lines().count(), 1);
        let value: Value = serde_json::from_str(&s).unwrap();
        assert_eq!(value["demo"], true);
        assert_eq!(value["v"], 1);
        assert_eq!(value["ok"], expected == 0);
        value
    }
    fn run(&self, args: &[&str]) -> Value {
        self.invoke(args, &[], 0)["data"].take()
    }
    fn draft(&self) -> String {
        let result = self.invoke(
            &[
                "draft",
                "--account",
                DEMO_ID,
                "--message",
                "msg_demo_1",
                "--stdin",
            ],
            "你好，\r\n周五见。\r\n".as_bytes(),
            0,
        );
        result["data"]["draft"]["draft_id"].as_str().unwrap().into()
    }
}

impl Drop for Demo {
    fn drop(&mut self) {
        // Only empty, test-created directories should remain.
        for path in [
            self.0.join("CooperDesk/DemoDrafts"),
            self.0.join("CooperDesk"),
            self.0.clone(),
        ] {
            if path.exists() {
                let _ = fs::remove_dir(path);
            }
        }
    }
}

#[test]
fn discover_filter_paginate_and_read_without_outputting_credentials() {
    let demo = Demo::new();
    let a = demo.run(&["accounts"]);
    assert_eq!(a["accounts"][0].as_object().unwrap().len(), 3);
    assert_eq!(a["accounts"][0]["id"], DEMO_ID);
    let page = demo.run(&["list", "--account", DEMO_ID, "--query", "编辑部"]);
    assert!(!page["messages"].as_array().unwrap().is_empty());
    assert!(page["messages"][0].get("body").is_none());
    let older = demo.run(&[
        "list",
        "--account",
        DEMO_ID,
        "--cursor",
        page["next_cursor"].as_str().unwrap(),
    ]);
    let message = demo.run(&[
        "read",
        "--account",
        DEMO_ID,
        "--message",
        older["messages"][0]["id"].as_str().unwrap(),
    ]);
    assert_eq!(message["message"]["body"], "这是第二页。");
    let sent = demo.run(&["list", "--account", DEMO_ID, "--folder", "sent"]);
    assert!(sent["messages"][0]["reply_to"].is_null());
    assert!(!demo.0.join("CooperDesk").exists());
}

#[test]
fn unread_filter_and_explicit_state_change_only_touch_inbound_mail() {
    let demo = Demo::new();
    let page = demo.run(&["list", "--account", DEMO_ID, "--unread"]);
    assert_eq!(page["messages"].as_array().unwrap().len(), 1);
    assert_eq!(page["messages"][0]["unread"], true);
    let result = demo.run(&[
        "mark",
        "--account",
        DEMO_ID,
        "--message",
        "msg_demo_1",
        "--state",
        "read",
    ]);
    assert_eq!(result["result"], "simulated");
    assert_eq!(result["unread"], false);
    demo.invoke(
        &[
            "mark",
            "--account",
            DEMO_ID,
            "--message",
            "msg_demo_sent_1",
            "--state",
            "unread",
        ],
        &[],
        4,
    );
    demo.invoke(
        &[
            "mark",
            "--account",
            DEMO_ID,
            "--message",
            "msg_demo_1",
            "--state",
            "delete",
        ],
        &[],
        2,
    );
}

#[test]
fn desktop_can_review_cli_draft_and_cli_can_discard_a_desktop_snapshot() {
    let demo = Demo::new();
    let id = demo.draft();
    let store = Store::at(demo.0.join("CooperDesk/DemoDrafts")).unwrap();
    let saved = store.get(DEMO_ID, DEMO_ADDRESS, &id).unwrap();
    assert_eq!(saved.text, "你好，\n周五见。");
    assert_eq!(saved.original.reply_to.as_deref(), Some("desk@example.org"));
    let shown = demo.run(&["show", "--account", DEMO_ID, "--draft", &id]);
    assert_eq!(shown["text"], saved.text);
    assert_eq!(shown["draft"]["state"], "pending");
    demo.invoke(
        &[
            "send",
            "--account",
            DEMO_ID,
            "--draft",
            &id,
            "--confirm-to",
            "editor@example.org",
        ],
        &[],
        4,
    );
    assert!(store.get(DEMO_ID, DEMO_ADDRESS, &id).unwrap() == saved);
    let result = demo.run(&[
        "send",
        "--account",
        DEMO_ID,
        "--draft",
        &id,
        "--confirm-to",
        "desk@example.org",
    ]);
    assert_eq!(result["result"], "simulated");
    demo.invoke(
        &[
            "send",
            "--account",
            DEMO_ID,
            "--draft",
            &id,
            "--confirm-to",
            "desk@example.org",
        ],
        &[],
        4,
    );
    let other = store
        .create(DEMO_ADDRESS, &saved.original, "另一份回复")
        .unwrap();
    demo.invoke(
        &["discard", "--account", DEMO_ID, "--draft", &other.id],
        &[],
        2,
    );
    assert_eq!(
        demo.run(&["drafts", "--account", DEMO_ID])["drafts"][0]["draft_id"],
        other.id
    );
    demo.run(&[
        "discard",
        "--account",
        DEMO_ID,
        "--draft",
        &other.id,
        "--confirm-discard",
    ]);
    assert!(store.list(DEMO_ID, DEMO_ADDRESS).unwrap().is_empty());
    assert!(!demo.0.join("CooperDesk/Drafts").exists());
}

#[test]
fn rejects_ambiguous_dangerous_and_non_replyable_requests() {
    let demo = Demo::new();
    for args in [
        &["read", "--message", "msg_demo_1"][..],
        &["list", "--account", DEMO_ID, "--account", DEMO_ID],
        &["send", "--account", DEMO_ID, "--draft", "../../file"],
        &["draft", "--account", DEMO_ID, "--message", "msg_demo_1"],
        &[
            "send",
            "--account",
            DEMO_ID,
            "--draft",
            &uuid::Uuid::new_v4().to_string(),
        ],
        &["accounts", "--key", "sensitive_argument"],
    ] {
        let response = demo.invoke(args, &[], 2);
        assert!(!response.to_string().contains("sensitive_argument"));
    }
    demo.invoke(&["list", "--account", "inb_other"], &[], 3);
    demo.invoke(
        &[
            "draft",
            "--account",
            DEMO_ID,
            "--message",
            "msg_demo_sent_1",
            "--stdin",
        ],
        b"hello",
        4,
    );
    for invalid in [b" ".as_slice(), b"a\0b", &[0xff], "a\u{202e}b".as_bytes()] {
        demo.invoke(
            &[
                "draft",
                "--account",
                DEMO_ID,
                "--message",
                "msg_demo_1",
                "--stdin",
            ],
            invalid,
            2,
        );
    }
    assert!(!demo.0.join("CooperDesk").exists());
}
