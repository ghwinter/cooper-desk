use crate::{
    Mailbox,
    access::{Form, Method, Screen},
    account::{Account, CliAccess},
    ui::*,
};
use gpui_kit::{
    assets::IconName as Glyph,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        input::Input,
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};

fn title(text: &'static str) -> Div {
    div()
        .text_size(px(24.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}
fn caption(text: &'static str) -> Div {
    div().font_weight(FontWeight::MEDIUM).child(text)
}

fn permission(level: CliAccess) -> (&'static str, &'static str) {
    match level {
        CliAccess::Off => ("关闭", "不向命令行列出这个邮箱，也不允许读写。"),
        CliAccess::Read => ("只读", "列出、筛选和阅读收件箱及已发送邮件。"),
        CliAccess::Draft => (
            "可写草稿",
            "允许读信和管理本机助手草稿。你在桌面端审核并发送。",
        ),
        CliAccess::Manage => (
            "可标记",
            "允许读信、管理草稿和修改服务端的已读状态。仍由你发送。",
        ),
        CliAccess::Send => ("可发送", "允许以上操作和直接提交回复，发送时无需桌面确认。"),
    }
}

impl Mailbox {
    fn login_view(&self, form: &Form, cx: &mut Context<Self>) -> impl IntoElement {
        let mut rail = v_flex()
            .w(relative(0.31))
            .min_w(px(236.))
            .max_w(px(350.))
            .h_full()
            .px_5()
            .py_6()
            .gap_1()
            .flex_shrink_0()
            .bg(rgb(0xf7f8fa))
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(muted("登录方式").pl_3().mb_2());
        for (id, method, icon, label) in [
            ("method-paste", Method::Paste, Glyph::KeyRound, "输入密钥"),
            ("method-file", Method::File, Glyph::FileKey, "本地文件"),
            (
                "method-win",
                Method::Windows,
                Glyph::Monitor,
                "Windows 凭据",
            ),
        ] {
            let active = method == form.method;
            rail = rail.child(
                h_flex()
                    .id(id)
                    .w_full()
                    .px_3()
                    .h(px(44.))
                    .gap_3()
                    .rounded_md()
                    .text_color(rgb(if active { ACCENT } else { INK }))
                    .child(mark(icon, 18.))
                    .child(label)
                    .when(active, |d| {
                        d.bg(rgb(0xe8efff)).font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!active && !self.busy, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.bg(rgb(0xedeff4)))
                            .on_click(cx.listener(move |this, _, w, cx| this.login(method, w, cx)))
                    }),
            );
        }
        rail = rail
            .child(div().flex_1())
            .child(muted("支持多个 Cooper 账户和邮箱").px_3());
        let (field, note) = match form.method {
            Method::Paste => ("API 密钥", "使用 Cooper Email 签发的 API 密钥或访问令牌。"),
            Method::Windows => (
                "通用凭据名称",
                "仅查找指定名称。请确认该凭据的密码是 Cooper 密钥。",
            ),
            Method::File => (
                "密钥文件",
                "支持单行 UTF-8 文本、JSON 或当前 Windows 用户的 DPAPI 文件。",
            ),
        };
        let input = if form.method == Method::File {
            h_flex()
                .gap_3()
                .w_full()
                .child(
                    Button::new("pick")
                        .outline()
                        .icon(Glyph::FolderOpen)
                        .label("选择文件")
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.pick_file(cx))),
                )
                .child(muted(if form.path.is_some() {
                    "已选择本地文件，可重新选择"
                } else {
                    "尚未选择文件"
                }))
                .into_any_element()
        } else {
            Input::new(&form.input)
                .disabled(self.busy)
                .when(form.method == Method::Paste, |d| d.mask_toggle())
                .into_any_element()
        };
        let fields = v_flex()
            .w_full()
            .max_w(px(530.))
            .gap_2()
            .child(title("连接邮箱"))
            .child(muted(note).mb_3())
            .child(caption(field))
            .child(input)
            .child(caption("指定邮箱（可选）").mt_2())
            .child(Input::new(&form.hint).disabled(self.busy))
            .child(
                h_flex()
                    .mt_4()
                    .gap_3()
                    .child(
                        Button::new("verify")
                            .primary()
                            .icon(Glyph::ArrowRight)
                            .label("验证并查找邮箱")
                            .disabled(self.busy)
                            .loading(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.discover(w, cx))),
                    )
                    .child(muted("下一步选择邮箱和保存方式")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .mt_4()
                    .pt_4()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .text_color(rgb(MUTED))
                    .child(mark(Glyph::LockKeyhole, 15.))
                    .child(muted("密钥仅用于连接 Cooper Email。请勿输入个人邮箱密码。")),
            );
        h_flex().w_full().flex_1().min_h_0().child(rail).child(
            v_flex()
                .flex_1()
                .min_w_0()
                .h_full()
                .id("form-scroll")
                .overflow_y_scroll()
                .px_8()
                .py_5()
                .items_center()
                .child(div().flex_1())
                .child(fields.flex_shrink_0())
                .child(div().flex_1()),
        )
    }

    fn choose_view(
        &self,
        choices: &[(Account, bool)],
        remember: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let count = choices.iter().filter(|p| p.1).count();
        let mut list = v_flex()
            .id("available")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll();
        let mut updating = false;
        for (i, (account, on)) in choices.iter().enumerate() {
            let exists = self
                .profiles
                .items
                .iter()
                .any(|p| p.account.id == account.id);
            updating |= exists && *on;
            list = list.child(
                h_flex()
                    .gap_3()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .flex_shrink_0()
                    .child(
                        Checkbox::new(("choose", i))
                            .checked(*on)
                            .label(account.address.clone())
                            .on_change(cx.listener(move |this, value: &bool, _, cx| {
                                if let Screen::Choose { choices, .. } = &mut this.screen
                                    && let Some(choice) = choices.get_mut(i)
                                {
                                    choice.1 = *value;
                                    cx.notify();
                                }
                            })),
                    )
                    .when(exists, |d| d.child(muted("更新登录"))),
            );
        }
        v_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .max_w(px(720.))
            .p_6()
            .gap_3()
            .child(
                h_flex()
                    .w_full()
                    .child(title("选择邮箱"))
                    .child(div().flex_1())
                    .child(
                        Button::new("all")
                            .ghost()
                            .label(if count == choices.len() {
                                "取消全选"
                            } else {
                                "全选"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Screen::Choose { choices, .. } = &mut this.screen {
                                    let on = count != choices.len();
                                    for (_, checked) in choices {
                                        *checked = on
                                    }
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .child(muted(format!(
                "找到 {} 个邮箱，已选择 {count} 个",
                choices.len()
            )))
            .child(list)
            .child(
                Checkbox::new("remember")
                    .label("在此 Windows 账户中加密保存登录")
                    .checked(remember)
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        if let Screen::Choose { remember, .. } = &mut this.screen {
                            *remember = *value;
                            cx.notify();
                        }
                    })),
            )
            .child(muted(if remember {
                "下次打开时恢复所选邮箱。"
            } else if updating {
                "仅在本次运行中使用，并移除所选邮箱之前保存的登录。"
            } else {
                "仅在本次运行中使用，关闭后需要重新连接。"
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("add")
                            .primary()
                            .label("确认添加")
                            .disabled(count == 0)
                            .on_click(cx.listener(|this, _, w, cx| this.finish_add(w, cx))),
                    )
                    .child(
                        Button::new("back").ghost().label("重新验证").on_click(
                            cx.listener(|this, _, w, cx| this.login(Method::Paste, w, cx)),
                        ),
                    ),
            )
    }

    fn manager_view(&self, removing: Option<usize>, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = v_flex()
            .id("accounts")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll();
        for (i, profile) in self.profiles.items.iter().enumerate() {
            let confirm = removing == Some(i);
            let row = h_flex()
                .w_full()
                .flex_shrink_0()
                .py_4()
                .px_1()
                .gap_3()
                .border_b_1()
                .border_color(rgb(BORDER))
                .child(
                    div()
                        .text_color(rgb(if i == 0 { ACCENT } else { MUTED }))
                        .child(mark(Glyph::Mail, 19.)),
                )
                .child(
                    v_flex()
                        .min_w_0()
                        .flex_1()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .child(profile.account.address.clone()),
                        )
                        .child(muted(if confirm {
                            "确认从本机移除？"
                        } else if profile.remember {
                            "已加密保存"
                        } else {
                            "仅本次会话"
                        })),
                );
            list = list.child(if confirm {
                row.child(
                    Button::new(("forget", i))
                        .danger()
                        .label("确认移除")
                        .on_click(cx.listener(move |this, _, w, cx| this.remove_profile(i, w, cx))),
                )
                .child(
                    Button::new(("cancel", i))
                        .ghost()
                        .label("取消")
                        .on_click(cx.listener(|this, _, _, cx| this.manage(None, cx))),
                )
            } else {
                let level = profile.account.cli;
                let (label, _) = permission(level);
                row.when(profile.remember, |row| {
                    row.child(
                        Button::new(("access", i))
                            .ghost()
                            .label(format!("助手 · {label}"))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.choose_access(i, level, cx)),
                            ),
                    )
                })
                .child(
                    Button::new(("switch", i))
                        .outline()
                        .label(if i == 0 { "当前邮箱" } else { "切换" })
                        .on_click(cx.listener(move |this, _, w, cx| this.open_profile(i, w, cx))),
                )
                .child(
                    Button::new(("remove", i))
                        .ghost()
                        .label("移除")
                        .on_click(cx.listener(move |this, _, _, cx| this.manage(Some(i), cx))),
                )
            });
        }
        v_flex()
            .w_full()
            .max_w(px(760.))
            .p_6()
            .gap_4()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .w_full()
                    .child(title("管理邮箱"))
                    .child(div().flex_1())
                    .child(
                        Button::new("new-account")
                            .primary()
                            .icon(Glyph::Plus)
                            .label("添加邮箱")
                            .on_click(
                                cx.listener(|this, _, w, cx| this.login(Method::Paste, w, cx)),
                            ),
                    ),
            )
            .child(list)
    }

    fn permissions_view(
        &self,
        index: usize,
        selected: CliAccess,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let address = self
            .profiles
            .items
            .get(index)
            .map(|p| p.account.address.clone())
            .unwrap_or_default();
        let mut options = v_flex()
            .id("assistant-permissions")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll();
        for (i, level) in [
            CliAccess::Off,
            CliAccess::Read,
            CliAccess::Draft,
            CliAccess::Manage,
            CliAccess::Send,
        ]
        .into_iter()
        .enumerate()
        {
            let (label, detail) = permission(level);
            let active = level == selected;
            options = options.child(
                h_flex()
                    .id(("level", i))
                    .w_full()
                    .flex_shrink_0()
                    .gap_3()
                    .px_4()
                    .py_3()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .cursor_pointer()
                    .when(active, |d| d.bg(rgb(TINT)))
                    .when(!active, |d| d.hover(|d| d.bg(rgb(0xf7f8fa))))
                    .child(
                        div()
                            .w(px(94.))
                            .flex_shrink_0()
                            .text_color(rgb(if active { ACCENT } else { INK }))
                            .child(caption(label)),
                    )
                    .child(muted(detail).flex_1())
                    .child(div().w(px(52.)).text_color(rgb(ACCENT)).child(if active {
                        "已选择"
                    } else {
                        ""
                    }))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.choose_access(index, level, cx)),
                    ),
            );
        }
        v_flex()
            .w_full()
            .max_w(px(740.))
            .p_6()
            .gap_3()
            .flex_1()
            .min_h_0()
            .child(title("助手权限"))
            .child(div().w_full().truncate().child(address))
            .child(options)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        Button::new("cancel-permission")
                            .outline()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| this.manage(None, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("save-permission")
                            .when(selected == CliAccess::Send, |b| b.danger())
                            .when(selected != CliAccess::Send, |b| b.primary())
                            .label(if selected == CliAccess::Send {
                                "允许直接发送回复"
                            } else {
                                "保存权限"
                            })
                            .on_click(cx.listener(|this, _, _, cx| this.save_access(cx))),
                    ),
            )
    }

    pub(super) fn access_screen(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let has_accounts = !self.profiles.items.is_empty();
        let top = h_flex()
            .w_full()
            .h(px(65.))
            .px_6()
            .gap_3()
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                h_flex()
                    .justify_center()
                    .size(px(33.))
                    .rounded(px(8.))
                    .bg(rgb(INK))
                    .text_color(white())
                    .child(mark(Glyph::Mail, 20.)),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(19.))
                    .child("CooperDesk"),
            )
            .child(muted("Cooper Email  桌面客户端"))
            .child(div().flex_1())
            .when(
                has_accounts || matches!(self.screen, Screen::Queue(_)),
                |d| {
                    d.child(
                        Button::new("return")
                            .outline()
                            .label("返回邮箱")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| {
                                if matches!(this.screen, Screen::Queue(_)) {
                                    this.leave_queue(cx)
                                } else {
                                    this.open_profile(0, w, cx)
                                }
                            })),
                    )
                },
            )
            .when(
                !has_accounts && matches!(self.screen, Screen::Login(_)),
                |d| {
                    d.child(
                        Button::new("demo")
                            .outline()
                            .label("离线体验")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.demo(true, w, cx))),
                    )
                },
            );
        let pane = match &self.screen {
            Screen::Login(form) => self.login_view(form, cx).into_any_element(),
            Screen::Choose { choices, remember } => {
                self.choose_view(choices, *remember, cx).into_any_element()
            }
            Screen::Manage(index) => self.manager_view(*index, cx).into_any_element(),
            Screen::Permissions(index, level) => {
                self.permissions_view(*index, *level, cx).into_any_element()
            }
            Screen::Queue(state) => self.queue_view(state, cx).into_any_element(),
            Screen::Mail => unreachable!(),
        };
        v_flex()
            .size_full()
            .items_center()
            .bg(white())
            .font_family("Microsoft YaHei UI")
            .text_size(px(14.))
            .text_color(rgb(INK))
            .child(top)
            .child(pane)
            .child(
                h_flex()
                    .w_full()
                    .px_6()
                    .py_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .text_color(rgb(if self.error { 0xad3525 } else { MUTED }))
                    .text_size(px(13.))
                    .child(mark(
                        if self.error {
                            Glyph::CircleAlert
                        } else {
                            Glyph::ShieldCheck
                        },
                        15.,
                    ))
                    .child(self.status.clone()),
            )
    }
}
