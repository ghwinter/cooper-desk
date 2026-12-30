use crate::{Mailbox, Source, access::Screen};
use gpui_kit::{
    assets::IconName as Glyph,
    component::{
        Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, Textarea},
        v_flex,
    },
    prelude::FluentBuilder,
    *,
};

pub(super) const INK: u32 = 0x181b22;
pub(super) const BORDER: u32 = 0xe1e5eb;
pub(super) const MUTED: u32 = 0x596579;
pub(super) const ACCENT: u32 = 0x2856cf;
pub(super) const TINT: u32 = 0xeff4ff;

pub(super) fn mark(name: Glyph, size: f32) -> Icon {
    Icon::new(name).size(px(size))
}

pub(super) fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(MUTED))
        .child(text.into())
}

impl Mailbox {
    fn top(&self, cx: &mut Context<Self>) -> impl IntoElement {
        h_flex()
            .w_full()
            .h(px(66.))
            .flex_shrink_0()
            .px_5()
            .gap_3()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                h_flex()
                    .justify_center()
                    .size(px(34.))
                    .rounded(px(9.))
                    .bg(rgb(INK))
                    .text_color(white())
                    .child(mark(Glyph::Mail, 21.)),
            )
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("CooperDesk"),
            )
            .child(div().w(px(1.)).h(px(18.)).bg(rgb(BORDER)))
            .child(
                muted(if self.source == Source::Demo {
                    "离线演示   /   demo@example.org".to_string()
                } else {
                    self.profiles
                        .active()
                        .map(|a| a.address.clone())
                        .unwrap_or_default()
                })
                .flex_1()
                .truncate(),
            )
            .child(
                Button::new("open-queue")
                    .outline()
                    .label("助手草稿")
                    .tooltip(if self.compose.is_some() {
                        "请先完成或放弃当前回复"
                    } else {
                        "审核当前邮箱的本地助手草稿"
                    })
                    .disabled(self.busy || self.compose.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.open_queue(cx))),
            )
            .when(self.source == Source::Local, |d| {
                d.child(
                    Button::new("manage")
                        .outline()
                        .icon(Glyph::Inbox)
                        .label(format!("邮箱 · {}", self.profiles.items.len()))
                        .tooltip(if self.compose.is_some() {
                            "请先完成或放弃当前草稿"
                        } else {
                            "切换、添加或移除邮箱"
                        })
                        .disabled(self.busy || self.compose.is_some())
                        .on_click(cx.listener(|this, _, _, cx| this.manage(None, cx))),
                )
            })
            .when(self.source == Source::Demo && self.compose.is_none(), |d| {
                d.child(
                    Button::new("exit-demo")
                        .ghost()
                        .label("退出演示")
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.demo(false, w, cx))),
                )
            })
            .when_some(self.compose.as_ref(), |d, draft| {
                d.child(
                    Button::new("toggle-draft")
                        .outline()
                        .label(if draft.paused {
                            "返回草稿"
                        } else {
                            "收起草稿"
                        })
                        .disabled(self.busy || draft.discarding)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_draft(cx))),
                )
            })
            .child(
                Button::new("refresh")
                    .outline()
                    .icon(Glyph::RefreshCw)
                    .label("刷新")
                    .tooltip("重新读取当前文件夹的第一页")
                    .disabled(self.locked() || self.folder.page.is_none())
                    .loading(self.busy && self.compose.is_none())
                    .on_click(cx.listener(|this, _, w, cx| this.load(this.folder.sent, 0, w, cx))),
            )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value().trim().to_lowercase();
        let locked = self.locked();
        let index = self.folder.number();
        let mut list = v_flex()
            .id("messages")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let mut count = 0;
        for (i, letter) in self.folder.messages().iter().enumerate() {
            if !query.is_empty()
                && ![&letter.peer, &letter.subject, &letter.body]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&query))
            {
                continue;
            }
            count += 1;
            let active = self.folder.selected == Some(i);
            let time = letter
                .stamp
                .get(5..)
                .filter(|_| letter.stamp.is_ascii())
                .unwrap_or(&letter.stamp);
            let first_line = letter
                .body
                .lines()
                .find(|s| !s.trim().is_empty())
                .unwrap_or("");
            let preview = first_line.chars().take(84).collect::<String>();
            list = list.child(
                v_flex()
                    .id(("mail", i))
                    .flex_shrink_0()
                    .w_full()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .bg(if active { rgb(TINT) } else { white().into() })
                    .when(!locked, |el| {
                        el.cursor_pointer()
                            .hover(|el| el.bg(rgb(if active { TINT } else { 0xf7f8fa })))
                            .on_click(cx.listener(move |this, _, w, cx| this.select(i, w, cx)))
                    })
                    .child(
                        v_flex()
                            .w_full()
                            .px_4()
                            .py_3()
                            .gap_1()
                            .border_l_2()
                            .border_color(if active { rgb(ACCENT) } else { rgb(0xffffff) })
                            .child(
                                h_flex()
                                    .gap_2()
                                    .w_full()
                                    .when(letter.unread == Some(true), |row| {
                                        row.child(
                                            div()
                                                .size(px(7.))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(rgb(ACCENT)),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .truncate()
                                            .text_size(px(13.))
                                            .text_color(rgb(if active { ACCENT } else { MUTED }))
                                            .child(letter.peer.clone()),
                                    )
                                    .when(letter.attachment_count > 0, |d| {
                                        d.child(mark(Glyph::Paperclip, 13.))
                                    })
                                    .child(
                                        muted(time.to_string()).text_size(px(12.)).flex_shrink_0(),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(letter.subject.clone()),
                            )
                            .child(muted(preview).w_full().truncate()),
                    ),
            );
        }
        if count == 0 {
            let hint = if self.busy {
                "正在读取…"
            } else if index == 0 {
                "打开文件夹后，邮件会显示在这里"
            } else if query.is_empty() {
                "本页没有邮件"
            } else {
                "没有匹配的邮件"
            };
            list = list.child(muted(hint).p_6().text_center());
        }
        let mut folders = h_flex()
            .p_1()
            .gap_1()
            .w_full()
            .bg(rgb(0xf1f3f6))
            .rounded_md();
        for (sent, id, label, icon) in [
            (false, "inbox", "收件箱", Glyph::Inbox),
            (true, "sent", "已发送", Glyph::Send),
        ] {
            let active = index > 0 && self.folder.sent == sent;
            folders = folders.child(
                h_flex()
                    .id(id)
                    .flex_1()
                    .h(px(32.))
                    .justify_center()
                    .gap_2()
                    .rounded(px(5.))
                    .text_color(rgb(if active { INK } else { MUTED }))
                    .child(mark(icon, 16.))
                    .child(label)
                    .when(active, |d| {
                        d.bg(white()).shadow_sm().font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!locked, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.text_color(rgb(ACCENT)))
                            .on_click(cx.listener(move |this, _, w, cx| this.load(sent, 0, w, cx)))
                    }),
            );
        }
        v_flex()
            .h_full()
            .w(relative(0.33))
            .min_w(px(305.))
            .max_w(px(440.))
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                v_flex()
                    .p_4()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(folders)
                    .child(
                        Input::new(&self.search)
                            .prefix(mark(Glyph::Search, 15.))
                            .cleanable(true)
                            .disabled(locked || index == 0),
                    ),
            )
            .child(list)
            .child(
                h_flex()
                    .h(px(50.))
                    .flex_shrink_0()
                    .px_4()
                    .gap_1()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(muted(if index == 0 {
                        "未连接".into()
                    } else {
                        format!("第 {index} 页  ·  {count} 封")
                    }))
                    .child(div().flex_1())
                    .child(
                        Button::new("prev")
                            .small()
                            .ghost()
                            .icon(Glyph::ChevronLeft)
                            .tooltip("上一页")
                            .disabled(locked || index < 2)
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.load(this.folder.sent, index.saturating_sub(2), w, cx)
                            })),
                    )
                    .child(
                        Button::new("next")
                            .small()
                            .ghost()
                            .icon(Glyph::ChevronRight)
                            .tooltip("下一页")
                            .disabled(locked || index == 0 || self.folder.cursor(index).is_none())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.load(this.folder.sent, index, w, cx)
                            })),
                    ),
            )
    }

    fn content(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = v_flex().flex_1().min_w_0().h_full();
        let editing = self.active_draft();
        let Some(mail) = editing
            .map(|draft| &draft.original)
            .or_else(|| self.folder.current())
        else {
            let start = self.folder.page.is_none();
            return pane
                .items_center()
                .justify_center()
                .gap_3()
                .px_6()
                .child(div().text_color(rgb(ACCENT)).child(mark(
                    if self.error {
                        Glyph::CircleAlert
                    } else {
                        Glyph::MailOpen
                    },
                    40.,
                )))
                .child(
                    div()
                        .text_size(px(21.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if self.error {
                            "读取失败"
                        } else if self.busy {
                            "正在读取邮件…"
                        } else if start {
                            "选择邮件文件夹"
                        } else if self.folder.messages().is_empty() {
                            "这里还没有邮件"
                        } else {
                            "选择一封邮件"
                        }),
                )
                .child(
                    muted(if self.error {
                        self.status.clone()
                    } else if start {
                        "点击打开收件箱，或从左侧查看已发送的邮件。".into()
                    } else {
                        "从左侧列表查看邮件正文".into()
                    })
                    .text_center(),
                )
                .when(start, |d| {
                    d.child(
                        h_flex().mt_2().gap_2().child(
                            Button::new("connect")
                                .primary()
                                .label("打开收件箱")
                                .disabled(self.busy)
                                .on_click(cx.listener(|this, _, w, cx| this.load(false, 0, w, cx))),
                        ),
                    )
                });
        };
        let mut head = v_flex()
            .gap_2()
            .px_6()
            .py_5()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .w_full()
                    .line_clamp(3)
                    .child(mail.subject.clone()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(
                        muted(if self.folder.sent && editing.is_none() {
                            "收件人"
                        } else {
                            "发件人"
                        })
                        .flex_shrink_0(),
                    )
                    .child(div().flex_1().truncate().child(mail.peer.clone()))
                    .child(muted(mail.stamp.clone()).flex_shrink_0()),
            );
        if let Some(draft) = editing {
            let review = draft.review.reviewing;
            let discard = draft.discarding;
            let target = mail.reply_to.as_deref().unwrap_or_default();
            head = head.child(
                v_flex()
                    .gap_1()
                    .mt_2()
                    .child(muted(if discard {
                        "放弃这封回复？"
                    } else if review {
                        "确认回复给以下地址"
                    } else {
                        "回复给"
                    }))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(ACCENT))
                            .child(target.to_owned()),
                    ),
            );
            let mut buttons = h_flex()
                .px_6()
                .py_4()
                .gap_2()
                .border_t_1()
                .border_color(rgb(BORDER));
            if discard {
                buttons = buttons
                    .child(
                        Button::new("keep")
                            .outline()
                            .label("继续编辑")
                            .on_click(cx.listener(|this, _, w, cx| this.edit(w, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("discard")
                            .danger()
                            .label("放弃草稿")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    );
            } else if review {
                // Place final confirmation away from the previous preview button.
                buttons = buttons
                    .child(
                        Button::new("confirm")
                            .primary()
                            .icon(Glyph::Send)
                            .label(if self.source == Source::Demo {
                                "模拟发送"
                            } else {
                                "确认发送"
                            })
                            .disabled(self.busy)
                            .loading(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("edit")
                            .outline()
                            .label("返回修改")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, w, cx| this.edit(w, cx))),
                    );
            } else {
                buttons = buttons
                    .child(
                        Button::new("cancel")
                            .ghost()
                            .label("取消")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("preview")
                            .primary()
                            .label("预览回复")
                            .on_click(cx.listener(|this, _, _, cx| this.preview(cx))),
                    );
            }
            return pane
                .child(head)
                .child(
                    div().flex_1().min_h_0().p_5().child(
                        Textarea::new(&draft.input)
                            .readonly(discard || review)
                            .h(relative(1.)),
                    ),
                )
                .child(buttons);
        }
        pane.child(head)
            .child(
                div().flex_1().min_h_0().p_5().child(
                    Textarea::new(self.reader.as_ref().unwrap())
                        .readonly(true)
                        .appearance(false)
                        .bordered(false)
                        .h(relative(1.))
                        .text_size(px(16.))
                        .line_height(px(26.)),
                ),
            )
            .when(!self.folder.sent, |d| {
                d.child(
                    h_flex()
                        .gap_3()
                        .px_6()
                        .py_4()
                        .border_t_1()
                        .border_color(rgb(BORDER))
                        .child(
                            Button::new("reply")
                                .primary()
                                .icon(Glyph::Reply)
                                .label("回复")
                                .disabled(
                                    self.busy || self.compose.is_some() || mail.reply_to.is_none(),
                                )
                                .on_click(cx.listener(|this, _, w, cx| this.write_reply(w, cx))),
                        )
                        .child(
                            muted(
                                mail.reply_to
                                    .as_ref()
                                    .map(|target| format!("回复给  {target}"))
                                    .unwrap_or_else(|| "无法确认单一回复地址".into()),
                            )
                            .flex_1()
                            .truncate(),
                        ),
                )
            })
    }
}

impl Render for Mailbox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !matches!(self.screen, Screen::Mail) {
            return self.access_screen(cx).into_any_element();
        }
        v_flex()
            .size_full()
            .bg(white())
            .text_color(rgb(INK))
            .font_family("Microsoft YaHei UI")
            .text_size(px(14.))
            .child(self.top(cx))
            .child(
                h_flex()
                    .min_h_0()
                    .flex_1()
                    .w_full()
                    .child(self.sidebar(cx))
                    .child(self.content(cx)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .px_5()
                    .py_2()
                    .bg(rgb(0xf8f9fb))
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .text_size(px(12.))
                    .text_color(rgb(if self.error { 0xb63723 } else { MUTED }))
                    .child(mark(
                        if self.error {
                            Glyph::CircleAlert
                        } else {
                            Glyph::LockKeyhole
                        },
                        14.,
                    ))
                    .child(self.status.clone()),
            )
            .into_any_element()
    }
}
