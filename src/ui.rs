use crate::{Mailbox, Source, access::Screen, reading};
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

pub(super) const PAPER: u32 = 0xfbfaf7;
pub(super) const INK: u32 = 0x211f1c;
pub(super) const EDGE: u32 = 0xbcb9b2;
pub(super) const BORDER: u32 = 0xe1dfd9;
pub(super) const MUTED: u32 = 0x625f59;
pub(super) const ACCENT: u32 = 0x234dbb;
pub(super) const TINT: u32 = 0xeaf0ff;
pub(super) const WASH: u32 = 0xf3f1ec;
pub(super) const NOTICE: u32 = 0x904513;

// The toolkit bundle omits several mailbox symbols. Include them alongside
// the default controls, without embedding the entire icon catalog.
gpui_kit::assets::icon_assets!(
    MailIcons,
    [
        Mail,
        MailOpen,
        Send,
        Reply,
        Paperclip,
        LockKeyhole,
        KeyRound,
        FileKey,
        Monitor,
        ShieldCheck,
        CircleAlert,
        FolderOpen
    ]
);

pub(super) struct DeskAssets;

impl AssetSource for DeskAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        match MailIcons.load(path)? {
            Some(data) => Ok(Some(data)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut names = gpui_kit::assets::Assets.list(path)?;
        names.extend(MailIcons.list(path)?);
        names.sort();
        names.dedup();
        Ok(names)
    }
}

#[cfg(test)]
mod tests {
    use super::{DeskAssets, Glyph};
    use gpui_kit::AssetSource;
    #[test]
    fn mail_and_toolkit_symbols_are_bundled() {
        for symbol in [
            Glyph::Mail,
            Glyph::MailOpen,
            Glyph::Inbox,
            Glyph::Send,
            Glyph::Reply,
            Glyph::Paperclip,
            Glyph::LockKeyhole,
            Glyph::KeyRound,
            Glyph::FileKey,
            Glyph::Monitor,
            Glyph::ShieldCheck,
            Glyph::CircleAlert,
            Glyph::FolderOpen,
            Glyph::ChevronUp,
            Glyph::ChevronDown,
            Glyph::ChevronLeft,
            Glyph::ChevronRight,
            Glyph::Plus,
            Glyph::Search,
            Glyph::RefreshCw,
            Glyph::ArrowRight,
        ] {
            let path = symbol.path();
            assert!(
                DeskAssets
                    .load(&path)
                    .is_ok_and(|v| v.is_some_and(|data| !data.is_empty())),
                "{path}"
            );
        }
    }
}

pub(super) fn apply_theme(cx: &mut App) {
    let theme = gpui_kit::component::Theme::global_mut(cx);
    theme.radius = px(3.);
    theme.shadow = false;
    theme.colors.primary = rgb(INK).into();
    theme.colors.primary_hover = rgb(0x383632).into();
    theme.colors.primary_active = rgb(ACCENT).into();
    theme.colors.foreground = rgb(INK).into();
    theme.colors.border = rgb(EDGE).into();
    theme.colors.input = rgb(EDGE).into();
    theme.colors.ring = rgb(ACCENT).into();
    theme.colors.muted_foreground = rgb(MUTED).into();
}

pub(super) fn masthead() -> Div {
    h_flex()
        .w_full()
        .h(px(58.))
        .flex_shrink_0()
        .px_5()
        .gap_3()
        .bg(rgb(PAPER))
        .border_b_1()
        .border_color(rgb(INK))
        .child(
            h_flex()
                .gap_2()
                .flex_shrink_0()
                .child(div().text_color(rgb(ACCENT)).child(mark(Glyph::Mail, 24.)))
                .child(
                    div()
                        .font_family("Georgia")
                        .text_size(px(23.))
                        .child("CooperDesk"),
                ),
        )
        .child(div().w(px(1.)).h(px(18.)).bg(rgb(EDGE)))
}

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
        masthead()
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
                .min_w_0()
                .truncate()
                .text_ellipsis_middle(),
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
        let locked = self.locked();
        let index = self.folder.number();
        let mut list = v_flex()
            .id("messages")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let messages = self.folder.messages();
        let count = self.results.as_ref().map_or(messages.len(), Vec::len);
        for position in 0..count {
            let hit = self.results.as_ref().map(|hits| &hits[position]);
            let i = hit.map_or(position, |hit| hit.index);
            let letter = &messages[i];
            let active = self.row_active(i);
            let time = letter
                .stamp
                .get(5..)
                .filter(|_| letter.stamp.is_ascii())
                .unwrap_or(&letter.stamp);
            let preview =
                hit.map_or_else(|| reading::summary(&letter.body), |hit| hit.preview.clone());
            list = list.child(
                v_flex()
                    .id(("mail", i))
                    .flex_shrink_0()
                    .w_full()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .bg(rgb(if active { TINT } else { PAPER }))
                    .when(!locked, |el| {
                        el.cursor_pointer()
                            .hover(|el| el.bg(rgb(if active { TINT } else { WASH })))
                            .on_click(cx.listener(move |this, _, w, cx| this.select(i, w, cx)))
                    })
                    .child(
                        v_flex()
                            .w_full()
                            .px_4()
                            .py_3()
                            .gap_1()
                            .border_l_2()
                            .border_color(if active {
                                rgb(ACCENT).into()
                            } else {
                                transparent_black()
                            })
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
                                            .min_w_0()
                                            .truncate()
                                            .text_ellipsis_middle()
                                            .text_size(px(13.))
                                            .text_color(rgb(if active { ACCENT } else { MUTED }))
                                            .child(letter.peer.clone()),
                                    )
                                    .when(letter.attachment_count > 0, |d| {
                                        d.child(mark(Glyph::Paperclip, 13.))
                                    })
                                    .child(
                                        muted(time.to_string())
                                            .font_family("Consolas")
                                            .text_size(px(13.))
                                            .flex_shrink_0(),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .text_size(px(15.))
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
            } else if self.results.is_none() {
                "本页没有邮件"
            } else {
                "没有匹配的邮件"
            };
            list = list.child(muted(hint).p_6().text_center());
        }
        let mut folders = h_flex().w_full();
        for (sent, id, label, icon) in [
            (false, "inbox", "收件箱", Glyph::Inbox),
            (true, "sent", "已发送", Glyph::Send),
        ] {
            let active = index > 0 && self.folder.sent == sent;
            folders = folders.child(
                h_flex()
                    .id(id)
                    .flex_1()
                    .h(px(42.))
                    .justify_center()
                    .gap_2()
                    .border_b_2()
                    .border_color(rgb(if active { ACCENT } else { BORDER }))
                    .text_color(rgb(if active { ACCENT } else { MUTED }))
                    .child(mark(icon, 16.))
                    .child(label)
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
                    .when(!locked, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.text_color(rgb(ACCENT)).bg(rgb(WASH)))
                            .on_click(cx.listener(move |this, _, w, cx| this.load(sent, 0, w, cx)))
                    }),
            );
        }
        v_flex()
            .h_full()
            .w(relative(0.33))
            .min_w(px(305.))
            .max_w(px(440.))
            .bg(rgb(PAPER))
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(
                v_flex()
                    .flex_shrink_0()
                    .px_4()
                    .pb_3()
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
                    .h(px(56.))
                    .flex_shrink_0()
                    .px_4()
                    .gap_1()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .child(muted(if index == 0 {
                        "尚未打开文件夹".into()
                    } else if self.results.is_some() {
                        format!("第 {index} 页  ·  匹配 {count}/{} 封", messages.len())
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
            let no_hits = self.results.as_ref().is_some_and(Vec::is_empty);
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
                        } else if no_hits {
                            "本页没有匹配的邮件"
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
                    } else if no_hits {
                        "修改关键词，或清空搜索查看本页全部邮件。".into()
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
        let different = reading::different_reply_address(mail);
        let expanded = self.expanded && editing.is_none();
        let mut head = v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_2()
            .px_6()
            .py_4()
            .border_b_1()
            .border_color(rgb(BORDER))
            .child(
                h_flex()
                    .w_full()
                    .gap_3()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(21.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(2)
                            .child(mail.subject.clone()),
                    )
                    .when(editing.is_none(), |d| {
                        d.child(
                            Button::new("details")
                                .small()
                                .ghost()
                                .icon(if expanded {
                                    Glyph::ChevronUp
                                } else {
                                    Glyph::ChevronDown
                                })
                                .label(if expanded { "收起" } else { "详情" })
                                .tooltip("查看完整主题和地址")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.expanded = !this.expanded;
                                    cx.notify();
                                })),
                        )
                    }),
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
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_ellipsis_middle()
                            .child(mail.peer.clone()),
                    )
                    .child(
                        muted(mail.stamp.clone())
                            .font_family("Consolas")
                            .flex_shrink_0(),
                    ),
            );
        if expanded {
            let peer = if self.folder.sent {
                "收件人"
            } else {
                "发件人"
            };
            head = head.child(
                v_flex()
                    .id("header-fields")
                    .w_full()
                    .max_h(px(110.))
                    .overflow_y_scroll()
                    .gap_1()
                    .p_3()
                    .bg(rgb(PAPER))
                    .text_size(px(13.))
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .child(format!("主题　{}", mail.subject)),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .child(format!("{peer}　{}", mail.peer)),
                    )
                    .when_some(mail.reply_to.as_ref(), |d, address| {
                        d.child(
                            div()
                                .w_full()
                                .flex_shrink_0()
                                .child(format!("回复地址　{address}")),
                        )
                    }),
            );
        }
        if let Some(draft) = editing {
            let review = draft.review.reviewing;
            let discard = draft.discarding;
            let target = mail.reply_to.as_deref().unwrap_or_default();
            head = head.child(
                v_flex()
                    .gap_1()
                    .mt_2()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(muted(if discard {
                                "放弃这封回复？"
                            } else if review {
                                "确认回复给以下地址"
                            } else {
                                "回复给"
                            }))
                            .when(different, |d| {
                                d.child(muted("回复地址与发件人不同").text_color(rgb(NOTICE)))
                            }),
                    )
                    .child(
                        div()
                            .w_full()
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
                div().flex_1().min_h_0().px_4().py_5().child(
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
                        .h(px(56.))
                        .flex_shrink_0()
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
                                    .map(|target| {
                                        if different {
                                            format!("回复地址与发件人不同  ·  {target}")
                                        } else {
                                            format!("回复给  {target}")
                                        }
                                    })
                                    .unwrap_or_else(|| "无法确认单一回复地址".into()),
                            )
                            .flex_1()
                            .min_w_0()
                            .when(different, |d| d.text_color(rgb(NOTICE)))
                            .truncate()
                            .text_ellipsis_middle(),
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
                    .bg(rgb(WASH))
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
