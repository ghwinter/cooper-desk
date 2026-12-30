use crate::{
    Mailbox, Source,
    account::{self, Account, CliAccess, Secret},
    api,
    mailbox::Folder,
    profiles::Profiles,
};
use gpui_kit::{component::input::InputState, *};
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq)]
pub enum Method {
    Paste,
    File,
    Windows,
}

pub struct Form {
    pub method: Method,
    pub input: Entity<InputState>,
    pub hint: Entity<InputState>,
    pub path: Option<PathBuf>,
}

impl Form {
    fn new(method: Method, window: &mut Window, cx: &mut Context<Mailbox>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(method == Method::Paste)
                .placeholder(if method == Method::Windows {
                    "Windows 通用凭据的目标名称"
                } else {
                    "输入或粘贴 Cooper API 密钥"
                })
        });
        let hint =
            cx.new(|cx| InputState::new(window, cx).placeholder("留空可查找密钥能访问的所有邮箱"));
        Self {
            method,
            input,
            hint,
            path: None,
        }
    }
}

pub enum Screen {
    Mail,
    Manage(Option<usize>),
    Permissions(usize, CliAccess),
    Queue(crate::queue::Queue),
    Login(Form),
    Choose {
        choices: Vec<(Account, bool)>,
        remember: bool,
    },
}

enum Import {
    Paste(Secret),
    File(PathBuf),
    Windows(String),
}

impl Import {
    fn read(self) -> Result<Secret, String> {
        match self {
            Self::Paste(key) => Ok(key),
            Self::File(path) => account::from_file(&path),
            Self::Windows(target) => account::from_credential(&target),
        }
    }
}

impl Mailbox {
    pub(super) fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = Profiles::restore();
        self.profiles = Profiles::default();
        match saved {
            Ok(book) if !book.items.is_empty() => {
                self.profiles = book;
                self.screen = Screen::Mail;
                self.status = "已恢复本机登录。打开文件夹时读取邮件。".into();
            }
            Ok(_) => self.login(Method::Paste, window, cx),
            Err(e) => {
                self.login(Method::Paste, window, cx);
                self.alert(e, cx);
            }
        }
    }

    fn alert(&mut self, error: String, cx: &mut Context<Self>) {
        self.error = true;
        self.status = error;
        cx.notify();
    }

    fn clear_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.folder = Folder::default();
        self.results = None;
        self.reader = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        self.search
            .update(cx, |state, cx| state.set_value("", window, cx));
    }

    pub(super) fn login(&mut self, method: Method, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.compose.is_some() || self.source == Source::Demo {
            return;
        }
        self.screen = Screen::Login(Form::new(method, window, cx));
        self.status = "仅在点击验证时连接 cooperemail.com，不会读取邮件正文。".into();
        self.error = false;
        cx.notify();
    }

    pub(super) fn pick_file(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Screen::Login(form) = &mut self.screen {
            form.path = None;
        }
        self.busy = true;
        self.error = false;
        self.status = "请选择一个本机密钥文件。".into();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("选择密钥文件".into()),
        });
        cx.spawn(async move |weak, cx| {
            let result = selection.await;
            _ = weak.update(cx, |this, cx| {
                this.busy = false;
                if let Screen::Login(form) = &mut this.screen {
                    match result {
                        Ok(Ok(Some(paths))) => {
                            form.path = paths.into_iter().next();
                            this.status = "验证时将读取所选文件中的密钥。".into();
                        }
                        Ok(Ok(None)) => {
                            form.path = None;
                            this.status = "已取消选择。".into();
                        }
                        _ => {
                            this.alert("无法打开文件选择器。".into(), cx);
                            return;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn discover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Screen::Login(form) = &mut self.screen else {
            return;
        };
        let hint = form.hint.read(cx).value().trim().to_owned();
        if !hint.is_empty() && !account::valid_address(&hint) {
            self.alert("请填写完整的邮箱地址，或将此项留空。".into(), cx);
            return;
        }
        let import = match form.method {
            Method::Paste => {
                let result = account::parse_key(&form.input.read(cx).value());
                // Drop the field, including its undo history, after submission.
                form.input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .masked(true)
                        .placeholder("重新输入 Cooper API 密钥")
                });
                match result {
                    Ok(key) => Import::Paste(key),
                    Err(e) => {
                        self.alert(e, cx);
                        return;
                    }
                }
            }
            Method::File => match form.path.clone() {
                Some(path) => Import::File(path),
                None => {
                    self.alert("请先选择文件。".into(), cx);
                    return;
                }
            },
            Method::Windows => Import::Windows(form.input.read(cx).value().trim().into()),
        };
        self.busy = true;
        self.error = false;
        self.status = "正在验证密钥并查找可用邮箱…".into();
        cx.notify();
        let job =
            cx.background_spawn(
                async move { import.read().and_then(|key| api::discover(key, &hint)) },
            );
        cx.spawn(async move |weak, cx| {
            let result = job.await;
            _ = weak.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(accounts) if !accounts.is_empty() => {
                        let single = accounts.len() == 1;
                        this.screen = Screen::Choose {
                            choices: accounts.into_iter().map(|a| (a, single)).collect(),
                            remember: true,
                        };
                        this.status = "核对并选择需要添加的邮箱，确认前不会保存。".into();
                    }
                    Ok(_) => this.alert("此密钥没有可用的邮箱。".into(), cx),
                    Err(e) => this.alert(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn finish_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Screen::Choose { choices, remember } = &self.screen else {
            return;
        };
        if let Err(e) = self.profiles.add(choices, *remember) {
            self.alert(e, cx);
            return;
        }
        self.open_profile(0, window, cx);
    }

    // Going back to the current mailbox must not tear down the active reader.
    // Adding or replacing a login still goes through open_profile, even at index 0.
    pub(super) fn resume_mail(&mut self, cx: &mut Context<Self>) {
        if self.busy || self.compose.is_some() || self.profiles.active().is_none() {
            return;
        }
        self.screen = Screen::Mail;
        self.error = false;
        self.status = match self.folder.current() {
            Some(mail) if mail.attachment_count > 0 => {
                format!("有 {} 个附件，未下载。", mail.attachment_count)
            }
            Some(_) => "纯文本视图  ·  可选中复制".into(),
            None if self.folder.page.is_some() => "选择一封邮件查看正文。".into(),
            None => "请选择收件箱或已发送。".into(),
        };
        cx.notify();
    }

    pub(super) fn open_profile(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy || self.compose.is_some() || index >= self.profiles.items.len() {
            return;
        }
        self.profiles.select(index);
        self.clear_page(window, cx);
        self.screen = Screen::Mail;
        self.error = false;
        self.status = "请选择收件箱或已发送。".into();
        cx.notify();
    }

    pub(super) fn manage(&mut self, remove: Option<usize>, cx: &mut Context<Self>) {
        if self.busy || self.compose.is_some() || self.source == Source::Demo {
            return;
        }
        self.screen = Screen::Manage(remove);
        self.status = if remove.is_some() {
            "只移除登录。加密草稿会保留，若要清除请先在「助手草稿」中丢弃。"
        } else {
            "切换邮箱时清空当前窗口的邮件和筛选内容。"
        }
        .into();
        self.error = false;
        cx.notify();
    }

    pub(super) fn choose_access(&mut self, index: usize, level: CliAccess, cx: &mut Context<Self>) {
        if self.busy
            || self.compose.is_some()
            || self.source == Source::Demo
            || !self.profiles.items.get(index).is_some_and(|p| p.remember)
            || !matches!(self.screen, Screen::Manage(None) | Screen::Permissions(..))
        {
            return;
        }
        self.screen = Screen::Permissions(index, level);
        self.error = false;
        self.status = "权限适用于以当前 Windows 用户身份运行的所有 CooperDesk 命令行调用。".into();
        cx.notify();
    }

    pub(super) fn save_access(&mut self, cx: &mut Context<Self>) {
        let Screen::Permissions(index, level) = self.screen else {
            return;
        };
        if let Err(error) = self.profiles.set_access(index, level) {
            self.alert(error, cx);
            return;
        }
        self.manage(None, cx);
        self.status = "助手权限已保存，下次命令行调用生效。".into();
        cx.notify();
    }

    pub(super) fn leave_queue(&mut self, cx: &mut Context<Self>) {
        if self.busy || !matches!(self.screen, Screen::Queue(_)) {
            return;
        }
        self.screen = Screen::Mail;
        self.error = false;
        self.status = "已返回邮箱。".into();
        cx.notify();
    }

    pub(super) fn remove_profile(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !matches!(self.screen,Screen::Manage(Some(i)) if i==index)
            || self.busy
            || self.compose.is_some()
        {
            return;
        }
        if let Err(e) = self.profiles.remove(index) {
            self.alert(e, cx);
            return;
        }
        self.clear_page(window, cx);
        if self.profiles.items.is_empty() {
            self.login(Method::Paste, window, cx)
        } else {
            self.manage(None, cx)
        }
        self.status = "已从本机移除该邮箱。".into();
        cx.notify();
    }
}
