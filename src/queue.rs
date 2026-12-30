//! Review local assistant drafts without changing the mailbox's selected letter.
use crate::{
    Mailbox, Screen, Source, reading,
    ui::{ACCENT, BORDER, EDGE, MUTED, NOTICE, PAPER, TINT, WASH, muted},
};
use cooper_desk::drafts::Draft;
use gpui_kit::{
    assets::IconName as Glyph,
    component::{
        Disableable,
        button::{Button, ButtonVariants},
        h_flex, v_flex,
    },
    prelude::FluentBuilder,
    *,
};
use jiff::{Timestamp, tz::TimeZone};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Action {
    Send,
    Discard,
}

pub struct Queue {
    source: Source,
    identity: (String, String),
    read_failed: bool,
    pub(super) drafts: Vec<Draft>,
    pub(super) selected: Option<usize>,
    pub(super) confirm: Option<Action>,
}

impl Queue {
    fn active(&self, mail: &Mailbox) -> bool {
        self.source == mail.source && mail.draft_identity().as_ref() == Some(&self.identity)
    }

    fn current(&self) -> Option<&Draft> {
        self.drafts.get(self.selected?)
    }
}

fn can_submit(draft: &Draft) -> bool {
    !draft.attempted && draft.original.reply_to.is_some() && !draft.text.trim().is_empty()
}

// All message fields are data, including apparent links, markup and instructions.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .map(|c| match c {
            '\n' | '\t' => c,
            '\u{061c}'
            | '\u{200e}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}' => '�',
            c if c.is_control() => '�',
            c => c,
        })
        .collect()
}

fn stamp(seconds: i64) -> String {
    Timestamp::from_second(seconds)
        .map(|t| {
            t.to_zoned_datetime(TimeZone::system())
                .strftime("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| "时间未知".into())
}

impl Mailbox {
    pub(super) fn open_queue(&mut self, cx: &mut Context<Self>) {
        if self.busy
            || self.compose.is_some()
            || !matches!(self.screen, Screen::Mail | Screen::Queue(_))
        {
            return;
        }
        let Some((inbox, address)) = self.draft_identity() else {
            return;
        };
        let result = self
            .draft_store()
            .and_then(|store| store.list(&inbox, &address));
        let mut drafts = Vec::new();
        self.error = true;
        self.status = match result {
            Ok(items)
                if items.iter().all(|d| {
                    d.original.inbox_id == inbox && d.address.eq_ignore_ascii_case(&address)
                }) =>
            {
                drafts = items;
                self.error = false;
                if self.source == Source::Demo {
                    "离线演示 · 只处理示例草稿，不发送真实邮件。".into()
                } else {
                    "草稿仅在本机保存。请核对发件邮箱、回复地址和正文。".into()
                }
            }
            Ok(_) => "草稿不属于当前邮箱，已停止显示。".into(),
            Err(error) => error,
        };
        // Refresh always invalidates a prior confirmation, even if the row order is unchanged.
        self.screen = Screen::Queue(Queue {
            source: self.source,
            identity: (inbox, address),
            read_failed: self.error,
            drafts,
            selected: None,
            confirm: None,
        });
        cx.notify();
    }

    pub(super) fn select_queued(&mut self, index: usize, cx: &mut Context<Self>) {
        let Screen::Queue(q) = &self.screen else {
            return;
        };
        if self.busy || !q.active(self) {
            return;
        }
        let Some(draft) = q.drafts.get(index) else {
            return;
        };
        self.error = false;
        self.status = if draft.attempted {
            "已尝试提交，结果待核对。请查看「已发送」，不要重复发送。"
        } else {
            "草稿与原信均为不可信文本，请独立核实链接和付款请求。"
        }
        .into();
        if let Screen::Queue(q) = &mut self.screen {
            q.selected = Some(index);
            q.confirm = None;
        }
        cx.notify();
    }

    pub(super) fn review_queued(&mut self, action: Action, cx: &mut Context<Self>) {
        let Screen::Queue(q) = &self.screen else {
            return;
        };
        if self.busy || !q.active(self) || q.confirm.is_some() {
            return;
        }
        let Some(draft) = q.current() else { return };
        if action == Action::Send && !can_submit(draft) {
            return;
        }
        self.status = match action {
            Action::Discard => "确认后只删除这份本地草稿，无法撤销。".into(),
            Action::Send if self.source == Source::Demo => "仅模拟提交，不连接邮件服务。".into(),
            Action::Send => "确认后立即提交。若启用了自动抄送，邮箱所有者也可能收到副本。".into(),
        };
        if let Screen::Queue(q) = &mut self.screen {
            q.confirm = Some(action);
        }
        cx.notify();
    }

    fn queue_result(&mut self, result: Result<String, String>, cx: &mut Context<Self>) {
        self.busy = false;
        if !matches!(&self.screen, Screen::Queue(q) if q.active(self)) {
            return;
        }
        self.open_queue(cx);
        let refresh_failed = self.error;
        let mut message = match result {
            Ok(note) => note,
            Err(note) => {
                self.error = true;
                note
            }
        };
        if refresh_failed {
            message.push_str(&self.status);
        }
        self.status = message;
        cx.notify();
    }

    pub(super) fn confirm_queued(&mut self, cx: &mut Context<Self>) {
        let Screen::Queue(q) = &self.screen else {
            return;
        };
        if self.busy || !q.active(self) || self.compose.is_some() {
            return;
        }
        let (Some(action), Some(draft)) = (q.confirm, q.current()) else {
            return;
        };
        if action == Action::Send && !can_submit(draft) {
            return;
        }
        // Both operations compare the reviewed snapshot while holding the store lock.
        let store = match self.draft_store() {
            Ok(store) => store,
            Err(e) => return self.queue_result(Err(e), cx),
        };
        if action == Action::Discard {
            let result = store
                .discard_checked(draft)
                .map(|_| "已丢弃本地草稿。".into());
            return self.queue_result(result, cx);
        }
        let Some(source) = self.connection() else {
            return;
        };
        let draft = draft.clone();
        self.busy = true;
        self.status = "正在复核并提交回复…".into();
        cx.notify();
        let job = cx.background_spawn(async move {
            store.submit(&draft, || {
                source.send(&draft.original, &draft.text, &draft.id)
            })
        });
        cx.spawn(async move |weak, cx| {
            let result = job.await;
            _ = weak.update(cx, |this, cx| this.queue_result(result, cx));
        })
        .detach();
    }

    pub(super) fn queue_view(&self, state: &Queue, cx: &mut Context<Self>) -> impl IntoElement {
        let pane = h_flex().w_full().flex_1().min_h_0();
        if !state.active(self) {
            return pane.child(muted("当前邮箱已变化，请返回邮件列表。").p_6());
        }
        let mut rows = v_flex()
            .id("queue-list")
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        for (index, draft) in state.drafts.iter().enumerate() {
            let active = Some(index) == state.selected;
            let target = draft.original.reply_to.as_deref().unwrap_or("无回复地址");
            let label = if draft.attempted {
                "待核对"
            } else {
                "待审核"
            };
            rows = rows.child(
                v_flex()
                    .id(("queued", index))
                    .w_full()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .when(active, |r| r.bg(rgb(TINT)))
                    .when(!self.busy, |r| {
                        r.cursor_pointer()
                            .hover(|r| r.bg(rgb(if active { TINT } else { WASH })))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.select_queued(index, cx)),
                            )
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
                                    .w_full()
                                    .child(muted(label).text_color(rgb(if draft.attempted {
                                        0x994f0e
                                    } else {
                                        ACCENT
                                    })))
                                    .child(div().flex_1())
                                    .child(muted(stamp(draft.created_at)).font_family("Consolas")),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_ellipsis_middle()
                                    .text_size(px(15.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(plain(&draft.original.subject)),
                            )
                            .child(muted(plain(target)).truncate().text_ellipsis_middle()),
                    ),
            );
        }
        let rail = v_flex()
            .h_full()
            .w(relative(0.33))
            .min_w(px(305.))
            .max_w(px(440.))
            .bg(rgb(PAPER))
            .flex_shrink_0()
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(
                h_flex()
                    .w_full()
                    .p_4()
                    .border_b_1()
                    .border_color(rgb(BORDER))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(17.))
                            .child(format!("助手草稿 · {}", state.drafts.len())),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("queue-refresh")
                            .outline()
                            .icon(Glyph::RefreshCw)
                            .label("刷新")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.open_queue(cx))),
                    ),
            )
            .child(rows);
        let pane = pane.child(rail);
        let (Some(index), Some(mail)) = (state.selected, state.current()) else {
            return pane.child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .px_6()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if state.read_failed {
                                "无法读取草稿"
                            } else if state.drafts.is_empty() {
                                "暂无助手草稿"
                            } else {
                                "选择一份草稿核对回复"
                            }),
                    )
                    .child(muted(state.identity.1.clone()).text_center()),
            );
        };
        let original = &mail.original;
        let contents = v_flex()
            .flex_shrink_0()
            .w_full()
            .p_6()
            .gap_3()
            .child(
                div()
                    .w_full()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(plain(&original.subject)),
            )
            .child(muted(format!("发件邮箱    {}", mail.address)))
            .when(reading::different_reply_address(original), |d| {
                d.child(muted("回复地址与发件人不同，请核对收件人。").text_color(rgb(NOTICE)))
            })
            .child(
                div()
                    .text_color(rgb(ACCENT))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!(
                        "回复给    {}",
                        plain(original.reply_to.as_deref().unwrap_or("无回复地址"))
                    )),
            )
            .child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .pt_4()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("回复正文"),
            )
            .child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_size(px(15.))
                    .line_height(px(25.))
                    .child(plain(&mail.text)),
            )
            .child(
                div()
                    .w_full()
                    .border_t_1()
                    .border_color(rgb(BORDER))
                    .mt_3()
                    .pt_4()
                    .child("原信"),
            )
            .child(muted(format!(
                "{}    {}",
                plain(&original.peer),
                plain(&original.stamp)
            )))
            .child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_color(rgb(MUTED))
                    .line_height(px(23.))
                    .child(plain(&original.body)),
            );
        let body = v_flex()
            .id(("queue-read", index))
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(contents);
        let bar = h_flex()
            .w_full()
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(BORDER))
            .px_6()
            .py_4()
            .gap_3();
        let bar = if let Some(action) = state.confirm {
            // Keep final confirmation away from either initial action, including on double-click.
            let confirm = match action {
                Action::Send => Button::new("queue-send").primary().icon(Glyph::Send).label(
                    if self.source == Source::Demo {
                        "确认模拟发送"
                    } else {
                        "确认发送"
                    },
                ),
                Action::Discard => Button::new("queue-discard").danger().label("确认丢弃"),
            };
            bar.child(
                confirm
                    .disabled(self.busy)
                    .loading(self.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.confirm_queued(cx))),
            )
            .child(div().flex_1())
            .child(
                Button::new("queue-back")
                    .outline()
                    .label("取消")
                    .disabled(self.busy)
                    .on_click(cx.listener(move |this, _, _, cx| this.select_queued(index, cx))),
            )
        } else {
            bar.when(mail.attempted, |d| d.child(muted("结果待核对，不能重发")))
                .child(div().flex_1())
                .child(
                    Button::new("queue-drop")
                        .ghost()
                        .label("丢弃")
                        .disabled(self.busy)
                        .on_click(
                            cx.listener(|this, _, _, cx| this.review_queued(Action::Discard, cx)),
                        ),
                )
                .child(
                    Button::new("queue-review")
                        .primary()
                        .label("审核发送")
                        .disabled(self.busy || !can_submit(mail))
                        .on_click(
                            cx.listener(|this, _, _, cx| this.review_queued(Action::Send, cx)),
                        ),
                )
        };
        pane.child(v_flex().h_full().flex_1().min_w_0().child(body).child(bar))
    }
}
