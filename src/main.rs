#![windows_subsystem = "windows"]

mod access;
mod access_ui;
mod profiles;
mod queue;
mod reading;
mod ui;
#[cfg(test)]
mod window_tests;

use access::Screen;
use cooper_desk::{account, api, drafts::Store, mailbox};
use gpui_kit::{
    component::{
        Theme, ThemeMode,
        input::{InputEvent, InputState, TextareaState},
    },
    *,
};
use mailbox::{Connection, Folder, Review, Source};
use profiles::Profiles;

struct Composer {
    original: api::Message,
    paused: bool,
    input: Entity<TextareaState>,
    review: Review,
    discarding: bool,
}

struct Mailbox {
    source: Source,
    profiles: Profiles,
    screen: Screen,
    folder: Folder,
    search: Entity<InputState>,
    results: Option<Vec<reading::Hit>>,
    reader: Option<Entity<TextareaState>>,
    expanded: bool,
    compose: Option<Composer>,
    busy: bool,
    status: String,
    error: bool,
    scroll: ScrollHandle,
    #[cfg(test)]
    test_queue_dir: Option<std::path::PathBuf>,
}

impl Mailbox {
    fn new(source: Source, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("筛选本页的联系人、主题或正文"));
        cx.subscribe(&search, |this, input, event, cx| {
            if matches!(event, InputEvent::Change) {
                this.filter_page(&input.read(cx).value());
                cx.notify();
            }
        })
        .detach();

        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |this, cx| {
                if let Some(draft) = this.compose.as_mut() {
                    if this.busy {
                        this.status = "正在连接，请稍候。".into();
                    } else if draft.input.read(cx).value().trim().is_empty() {
                        return true;
                    } else {
                        draft.paused = false;
                        draft.discarding = true;
                        this.status = "关闭前请先处理这封未发送的回复。".into();
                    }
                    cx.notify();
                    return false;
                }
                true
            })
            .unwrap_or(true)
        });
        let mut this = Self {
            source,
            profiles: Profiles::default(),
            screen: Screen::Mail,
            folder: Folder::default(),
            search,
            results: None,
            reader: None,
            expanded: false,
            compose: None,
            busy: false,
            status: String::new(),
            error: false,
            scroll: ScrollHandle::new(),
            #[cfg(test)]
            test_queue_dir: None,
        };
        if source == Source::Demo {
            this.demo(true, window, cx);
        } else {
            this.restore(window, cx);
        }
        this
    }

    fn demo(&mut self, enable: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.compose.is_some() || (enable && self.folder.page.is_some()) {
            return;
        }
        self.error = false;
        self.reader = None;
        self.folder = Folder::default();
        self.results = None;
        self.screen = Screen::Mail;
        if enable {
            self.source = Source::Demo;
            self.folder
                .apply(false, 0, None, mailbox::sample(false, None));
            self.select(0, window, cx);
            self.status = "离线演示 · 示例邮件不会发送到任何地址。".into();
        } else {
            self.search
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.source = Source::Local;
            self.restore(window, cx);
        }
        cx.notify();
    }

    fn locked(&self) -> bool {
        self.busy || self.active_draft().is_some() || !matches!(self.screen, Screen::Mail)
    }

    fn connection(&self) -> Option<Connection> {
        match self.source {
            Source::Demo => Some(Connection::Demo),
            Source::Local => self.profiles.active().cloned().map(Connection::Inbox),
        }
    }

    fn draft_store(&self) -> Result<Store, String> {
        #[cfg(test)]
        return Store::at(self.test_queue_dir.clone().ok_or("缺少测试目录")?);
        #[cfg(not(test))]
        match self.source {
            Source::Demo => Store::demo(),
            Source::Local => Store::local(),
        }
    }

    fn draft_identity(&self) -> Option<(String, String)> {
        match self.source {
            Source::Demo => Some((mailbox::DEMO_ID.into(), mailbox::DEMO_ADDRESS.into())),
            Source::Local => self
                .profiles
                .active()
                .map(|a| (a.id.clone(), a.address.clone())),
        }
    }

    fn active_draft(&self) -> Option<&Composer> {
        self.compose.as_ref().filter(|d| !d.paused)
    }

    fn toggle_draft(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.compose.as_mut() else {
            return;
        };
        if self.busy || draft.discarding {
            return;
        }
        draft.paused = !draft.paused;
        draft.review.reviewing = false;
        self.error = false;
        self.status = if draft.paused {
            "草稿留在窗口中，可以查看其他邮件。"
        } else {
            "已返回原信的草稿，请核对收件人和内容。"
        }
        .into();
        cx.notify();
    }

    fn load(&mut self, sent: bool, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() {
            return;
        }
        let Some(cursor) = self.folder.cursor(index) else {
            return;
        };
        let Some(source) = self.connection() else {
            return;
        };
        self.busy = true;
        self.error = false;
        self.status = "正在读取邮件…".into();
        cx.notify();
        let job =
            cx.background_spawn(async move { (source.list(sent, cursor.as_deref()), cursor) });
        cx.spawn_in(window, async move |weak, cx| {
            let (result, cursor) = job.await;
            _ = weak.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(page) => {
                        this.folder.apply(sent, index, cursor, page);
                        this.reader = None;
                        this.results = None;
                        this.search
                            .update(cx, |state, cx| state.set_value("", window, cx));
                        this.scroll.set_offset(point(px(0.), px(0.)));
                        this.status = format!(
                            "本页 {} 封邮件  ·  仅显示纯文本",
                            this.folder.messages().len()
                        );
                    }
                    Err(e) => {
                        this.error = true;
                        this.status = e;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked() || (self.folder.selected == Some(index) && self.reader.is_some()) {
            return;
        }
        let Some(letter) = self.folder.messages().get(index) else {
            return;
        };
        let text = letter.body.clone();
        self.expanded = false;
        self.reader = Some(cx.new(|cx| TextareaState::new(window, cx).default_value(text)));
        self.status = if letter.attachment_count > 0 {
            format!("有 {} 个附件，未下载。", letter.attachment_count)
        } else {
            "纯文本视图  ·  可选中复制".into()
        };
        self.folder.selected = Some(index);
        self.error = false;
        cx.notify();
    }

    fn write_reply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(original) = self.folder.current() else {
            return;
        };
        if self.busy || self.compose.is_some() || original.reply_to.is_none() {
            return;
        }
        let input = cx.new(|cx| TextareaState::new(window, cx).placeholder("写下你的回复…"));
        input.update(cx, |state, cx| state.focus(window, cx));
        self.compose = Some(Composer {
            original: original.clone(),
            paused: false,
            input,
            review: Review::default(),
            discarding: false,
        });
        self.error = false;
        self.status = "草稿仅保留在当前窗口，按回车换行。".into();
        cx.notify();
    }

    fn preview(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.compose.as_mut() else {
            return;
        };
        if self.busy || draft.paused || draft.discarding || draft.review.reviewing {
            return;
        }
        let text = draft.input.read(cx).value().to_string();
        self.error = !draft.review.preview(text);
        self.status = if self.error {
            "请先输入回复内容。"
        } else {
            "请核对地址和正文。若服务端启用了自动抄送，邮箱所有者也会收到副本。"
        }
        .into();
        cx.notify();
    }

    fn edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = self.compose.as_mut() else {
            return;
        };
        if self.busy {
            return;
        }
        draft.discarding = false;
        draft.review.reviewing = false;
        draft.input.update(cx, |state, cx| state.focus(window, cx));
        self.error = false;
        self.status = "正在编辑回复，提交前请核对已发送记录。".into();
        cx.notify();
    }

    fn cancel(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.compose.as_mut() else {
            return;
        };
        if self.busy {
            return;
        }
        self.error = false;
        if !draft.discarding && !draft.input.read(cx).value().trim().is_empty() {
            draft.discarding = true;
            self.status = "放弃后无法恢复草稿。".into();
        } else {
            self.compose = None;
            self.status = "已退出编辑。".into();
        }
        cx.notify();
    }

    fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.active_draft() else {
            return;
        };
        if self.busy || draft.discarding {
            return;
        }
        let Some((text, key)) = draft.review.confirmed() else {
            return;
        };
        let original = draft.original.clone();
        let Some(source) = self.connection() else {
            return;
        };
        if let Connection::Inbox(account) = &source
            && account.id != original.inbox_id
        {
            self.error = true;
            self.status = "当前邮箱与原信不符，已取消发送。".into();
            cx.notify();
            return;
        }
        if original.reply_to.is_none() || draft.input.read(cx).value().as_str() != text {
            return;
        }
        self.busy = true;
        self.error = false;
        self.status = "正在复核原信并提交回复…".into();
        cx.notify();
        let job = cx.background_spawn(async move { source.send(&original, &text, &key) });
        cx.spawn(async move |weak, cx| {
            let result = job.await;
            _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(note) => {
                        this.compose = None;
                        this.status = note;
                    }
                    Err(note) => {
                        this.error = true;
                        this.status = note;
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn main() {
    let source = if std::env::args_os().any(|s| s == "--demo") {
        Source::Demo
    } else {
        Source::Local
    };
    gpui_kit::application()
        .with_assets(ui::DeskAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            Theme::change(ThemeMode::Light, None, cx);
            ui::apply_theme(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit()
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1110.), px(710.)), cx);
            let title = if source == Source::Demo {
                "CooperDesk · 离线演示"
            } else {
                "CooperDesk"
            };
            gpui_kit::open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some(title.into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(850.), px(550.))),
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| Mailbox::new(source, window, cx)),
            )
            .detach_and_log_err(cx);
        });
}
