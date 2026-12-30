//! Native, hidden GPUI smoke test. No stored accounts, network, or external credentials.
use crate::{
    Mailbox, Screen, Source,
    access::Method,
    account::{Account, CliAccess},
    mailbox,
    queue::Action,
};
use gpui_kit::{
    AppContext, Bounds, QuitMode, WindowBounds, WindowOptions,
    component::{Theme, ThemeMode},
    px, size,
};
use std::{cell::Cell, rc::Rc};

fn example(label: &str) -> Account {
    Account {
        cli: Default::default(),
        address: format!("{label}@example.org"),
        id: format!("inb_{label}"),
        key: Default::default(),
    }
}

#[test]
#[ignore = "needs a Windows desktop session"]
fn native_login_switch_and_draft_isolation() {
    let done = Rc::new(Cell::new(false));
    let finished = done.clone();
    gpui_kit::application()
        .with_assets(crate::ui::DeskAssets)
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Light, None, cx);
            crate::ui::apply_theme(cx);
            let opening = gpui_kit::open_window(
                WindowOptions {
                    show: false,
                    focus: false,
                    window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                        None,
                        size(px(850.), px(550.)),
                        cx,
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| cx.new(|cx| Mailbox::new(Source::Demo, window, cx)),
            );
            cx.spawn(async move |cx| {
                let (handle, view) = opening.await.expect("native test window");
                handle
                    .update(cx, |_, window, cx| {
                        window.draw(cx).clear(cx);
                        let dir = std::env::current_exe()
                            .unwrap()
                            .with_file_name(format!("window-drafts-{}", uuid::Uuid::new_v4()));
                        view.update(cx, |mail, cx| {
                            mail.test_queue_dir = Some(dir.clone());
                            let original = mail.folder.current().unwrap().clone();
                            let draft = mail
                                .draft_store()
                                .unwrap()
                                .create(mailbox::DEMO_ADDRESS, &original, "给编辑部的回复")
                                .unwrap();
                            mail.open_queue(cx);
                            let Screen::Queue(q) = &mail.screen else {
                                panic!("no queue")
                            };
                            assert_eq!(q.drafts.len(), 1);
                            assert!(q.drafts[0] == draft);
                            mail.select_queued(0, cx);
                            mail.review_queued(Action::Send, cx);
                            assert!(matches!(&mail.screen, Screen::Queue(q)
                                if q.confirm == Some(Action::Send)));
                        });
                        window.draw(cx).clear(cx);
                        view.update(cx, |mail, cx| {
                            mail.open_queue(cx);
                            assert!(matches!(&mail.screen, Screen::Queue(q)
                                if q.selected.is_none() && q.confirm.is_none()));
                            mail.select_queued(0, cx);
                            mail.review_queued(Action::Discard, cx);
                            mail.confirm_queued(cx);
                            assert!(
                                matches!(&mail.screen, Screen::Queue(q) if q.drafts.is_empty())
                            );
                            mail.leave_queue(cx);
                            assert_eq!(mail.folder.current().unwrap().id, "msg_demo_1");
                        });
                        std::fs::remove_dir(dir).unwrap();
                        window.draw(cx).clear(cx);
                        // Start in Demo to bypass the normal credential loader completely.
                        for method in [Method::File, Method::Windows, Method::Paste] {
                            view.update(cx, |mail, cx| {
                                mail.source = Source::Local;
                                mail.login(method, window, cx);
                                let Screen::Login(form) = &mail.screen else {
                                    panic!("login")
                                };
                                assert_eq!(
                                    form.input.read(cx).presentation().is_masked(),
                                    method == Method::Paste
                                );
                            });
                            window.draw(cx).clear(cx);
                        }
                        view.update(cx, |mail, _| {
                            mail.screen = Screen::Choose {
                                choices: vec![(example("one"), true), (example("two"), true)],
                                remember: false,
                            };
                        });
                        window.draw(cx).clear(cx);
                        view.update(cx, |mail, cx| {
                            mail.finish_add(window, cx);
                            assert!(mail.reader.is_none());
                            mail.manage(None, cx);
                            mail.choose_access(0, CliAccess::Send, cx);
                            assert!(matches!(mail.screen, Screen::Manage(None)));
                            // Render permission controls without saving the synthetic profile.
                            mail.profiles.items[0].remember = true;
                            mail.choose_access(0, CliAccess::Draft, cx);
                            assert!(matches!(
                                mail.screen,
                                Screen::Permissions(0, CliAccess::Draft)
                            ));
                        });
                        window.draw(cx).clear(cx);
                        view.update(cx, |mail, cx| {
                            mail.profiles.items[0].remember = false;
                            mail.manage(None, cx);
                            mail.open_profile(1, window, cx);
                            let account = mail.profiles.active().unwrap();
                            assert_eq!(account.id, "inb_two");
                            let mut page = mailbox::sample(false, None);
                            page.messages[0].inbox_id = account.id.clone();
                            mail.folder.apply(false, 0, None, page);
                            mail.select(1, window, cx);
                            let original = mail.reader.clone().unwrap();
                            mail.filter_page("第 32 项");
                            let hits = mail.results.as_ref().unwrap();
                            assert_eq!(hits.len(), 1);
                            assert_eq!(hits[0].index, 1);
                            mail.select(1, window, cx);
                            mail.manage(None, cx);
                            mail.resume_mail(cx);
                            assert!(mail.row_active(1) && mail.results.is_some());
                            assert_eq!(
                                mail.reader.as_ref().unwrap().entity_id(),
                                original.entity_id()
                            );
                            mail.filter_page("没有这个关键词");
                            assert!(mail.folder.current().is_none() && mail.reader.is_none());
                            mail.filter_page("");
                            assert!(mail.results.is_none());
                            mail.select(0, window, cx);
                        });
                        window.draw(cx).clear(cx);
                        view.update(cx, |mail, cx| {
                            mail.write_reply(window, cx);
                            mail.compose
                                .as_ref()
                                .unwrap()
                                .input
                                .update(cx, |input, cx| {
                                    input.set_value("仅用于离线检查", window, cx)
                                });
                            mail.preview(cx);
                            assert!(mail.compose.as_ref().unwrap().review.reviewing);
                        });
                        window.draw(cx).clear(cx);
                        view.update(cx, |mail, cx| {
                            mail.toggle_draft(cx);
                            mail.open_profile(1, window, cx);
                            assert_eq!(mail.profiles.active().unwrap().id, "inb_two");
                            mail.select(2, window, cx);
                            assert!(mail.row_active(2));
                            mail.toggle_draft(cx);
                            assert!(mail.row_active(0) && !mail.row_active(2));
                            mail.cancel(cx);
                            assert!(mail.compose.as_ref().unwrap().discarding);
                            mail.cancel(cx);
                            assert!(mail.row_active(2));
                            mail.filter_page("letters");
                            mail.open_profile(1, window, cx);
                            assert!(mail.results.is_none());
                            assert!(mail.folder.current().is_none() && mail.reader.is_none());
                            assert_eq!(mail.profiles.active().unwrap().id, "inb_one");
                            mail.manage(Some(0), cx);
                        });
                        window.draw(cx).clear(cx);
                        view.update(cx, |mail, cx| {
                            mail.remove_profile(0, window, cx);
                            assert_eq!(mail.profiles.items.len(), 1);
                        });
                        window.remove_window();
                    })
                    .expect("exercise hidden window");
                finished.set(true);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
    assert!(done.get());
}
