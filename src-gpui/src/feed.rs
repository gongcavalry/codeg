//! Block-virtualized, minimalist conversation feed powered by GPUI
//! `MessageScroller` and `TextView::markdown`.
//!
//! Styled cleanly like Antigravity / upstream Codeg:
//! - Max 820px reading column centered on the canvas
//! - User turns in clean right-aligned soft pill bubbles
//! - Thinking blocks expanded with a subtle 2px left rail
//! - `ToolUse` + `ToolResult` merged into compact Antigravity-style steps
//!   (single-line step bar when there is no output; clean output card when present)
//! - Virtualized row layout via `MessageScroller` (`ListState` + `FollowMode::Tail`)

use std::collections::{HashMap, HashSet};

use codeg_lib::acp::question::{QuestionAnswer, QuestionAnswerItem};
use codeg_lib::models::agent::AgentType;
use codeg_lib::models::message::{ContentBlock, MessageTurn, TurnRole};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::{
    App, ClipboardItem, ElementId, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

use crate::backend_bridge::{PendingPermissionCard, PendingQuestionCard};
use crate::badges::{
    agent_display_name, agent_icon, format_plain_duration, format_plain_tokens,
    summarize_tool_call,
};
use crate::theme::{AppearanceMode, UiPalette, UiTypography};

const COLLAPSED_LONG_OUTPUT_HEAD: usize = 14;
const COLLAPSED_LONG_OUTPUT_TAIL: usize = 4;
const LONG_OUTPUT_THRESHOLD: usize = 20;

#[derive(Debug, Clone)]
pub enum FeedRow {
    UserTurn {
        text: String,
    },
    AssistantHeader {
        model: Option<String>,
        agent_type: AgentType,
        time_label: String,
        meta_label: String,
        is_live: bool,
    },
    Thinking {
        text: String,
    },
    ToolCard {
        key: String,
        tool_name: String,
        summary: String,
        raw_input: Option<String>,
        output: String,
        status: Option<String>,
        is_error: bool,
        exit_code: Option<i64>,
    },
    AssistantProse {
        markdown: String,
    },
    TurnError {
        message: String,
    },
    StreamingBanner,
}

#[derive(Debug, Clone)]
pub enum LiveBlock {
    Text(String),
    Thinking(String),
    ToolCall {
        id: String,
        title: String,
        input: String,
        output: String,
        status: String,
        is_error: bool,
    },
}

#[derive(Debug, Default, Clone)]
pub struct LiveTurnBuffer {
    pub active: bool,
    pub blocks: Vec<LiveBlock>,
    pub model_name: Option<String>,
    pub error_message: Option<String>,
}

impl LiveTurnBuffer {
    pub fn reset(&mut self) {
        self.active = false;
        self.blocks.clear();
        self.error_message = None;
    }

    pub fn push_text(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.active = true;
        if let Some(LiveBlock::Text(buf)) = self.blocks.last_mut() {
            buf.push_str(delta);
        } else {
            self.blocks.push(LiveBlock::Text(delta.to_string()));
        }
    }

    pub fn push_thinking(&mut self, delta: &str) {
        if delta.is_empty() {
            return;
        }
        self.active = true;
        if let Some(LiveBlock::Thinking(buf)) = self.blocks.last_mut() {
            buf.push_str(delta);
        } else {
            self.blocks.push(LiveBlock::Thinking(delta.to_string()));
        }
    }

    pub fn upsert_tool(
        &mut self,
        id: String,
        title: Option<String>,
        status: Option<String>,
        input: Option<String>,
        output: Option<String>,
        append_output: bool,
    ) {
        self.active = true;
        if let Some(LiveBlock::ToolCall {
            title: t,
            status: st,
            input: inp,
            output: out,
            is_error,
            ..
        }) = self
            .blocks
            .iter_mut()
            .find(|b| matches!(b, LiveBlock::ToolCall { id: bid, .. } if bid == &id))
        {
            if let Some(new_t) = title {
                if !new_t.is_empty() {
                    *t = new_t;
                }
            }
            if let Some(new_st) = status {
                *is_error =
                    new_st.eq_ignore_ascii_case("failed") || new_st.eq_ignore_ascii_case("error");
                *st = new_st;
            }
            if let Some(new_in) = input {
                if !new_in.is_empty() {
                    *inp = new_in;
                }
            }
            if let Some(new_out) = output {
                if append_output {
                    out.push_str(&new_out);
                } else if !new_out.is_empty() {
                    *out = new_out;
                }
            }
        } else {
            let st_str = status.unwrap_or_else(|| "in_progress".to_string());
            let err =
                st_str.eq_ignore_ascii_case("failed") || st_str.eq_ignore_ascii_case("error");
            self.blocks.push(LiveBlock::ToolCall {
                id,
                title: title.unwrap_or_else(|| "tool".to_string()),
                input: input.unwrap_or_default(),
                output: output.unwrap_or_default(),
                status: st_str,
                is_error: err,
            });
        }
    }
}

/// Flatten conversation turns + live streaming buffer into virtual rows,
/// pairing `ToolUse` with its matching `ToolResult`.
pub fn build_feed_rows(
    turns: &[MessageTurn],
    live: &LiveTurnBuffer,
    agent_type: AgentType,
) -> (Vec<FeedRow>, Vec<usize>) {
    let mut rows = Vec::new();
    let mut user_row_indices = Vec::new();

    for (turn_idx, turn) in turns.iter().enumerate() {
        let local_time = turn
            .timestamp
            .with_timezone(&chrono::Local)
            .format("%H:%M")
            .to_string();

        if matches!(turn.role, TurnRole::User) {
            let mut combined = Vec::new();
            for b in &turn.blocks {
                match b {
                    ContentBlock::Text { text } => {
                        if !text.trim().is_empty() {
                            combined.push(text.clone());
                        }
                    }
                    ContentBlock::Image { mime_type, uri, .. } => {
                        let label = uri.as_deref().unwrap_or(mime_type.as_str());
                        combined.push(format!("`[图片: {label}]`"));
                    }
                    _ => {}
                }
            }
            user_row_indices.push(rows.len());
            rows.push(FeedRow::UserTurn {
                text: combined.join("\n\n"),
            });
            continue;
        }

        let mut meta_parts = Vec::new();
        if let Some(d) = turn.duration_ms {
            if d > 0 {
                meta_parts.push(format_plain_duration(d));
            }
        }
        if let Some(u) = &turn.usage {
            if u.output_tokens > 0 {
                meta_parts.push(format!("{} tokens", format_plain_tokens(u.output_tokens)));
            }
        }

        rows.push(FeedRow::AssistantHeader {
            model: turn.model.clone(),
            agent_type,
            time_label: local_time,
            meta_label: meta_parts.join(" · "),
            is_live: false,
        });

        let mut tool_index_by_id: HashMap<String, usize> = HashMap::new();
        let mut last_tool_row: Option<usize> = None;

        for (blk_idx, blk) in turn.blocks.iter().enumerate() {
            match blk {
                ContentBlock::Thinking { text } => {
                    if !text.trim().is_empty() {
                        rows.push(FeedRow::Thinking { text: text.clone() });
                    }
                }
                ContentBlock::ToolUse {
                    tool_use_id,
                    tool_name,
                    input_preview,
                    status,
                    ..
                } => {
                    let (_icon, clean_name, summary) =
                        summarize_tool_call(tool_name, input_preview.as_deref());
                    let idx = rows.len();
                    rows.push(FeedRow::ToolCard {
                        key: format!("t{turn_idx}-u{blk_idx}"),
                        tool_name: clean_name,
                        summary,
                        raw_input: input_preview.clone().filter(|s| !s.trim().is_empty()),
                        output: String::new(),
                        status: status.clone(),
                        is_error: false,
                        exit_code: None,
                    });
                    if let Some(tid) = tool_use_id {
                        tool_index_by_id.insert(tid.clone(), idx);
                    }
                    last_tool_row = Some(idx);
                }
                ContentBlock::ToolResult {
                    tool_use_id,
                    output_preview,
                    is_error,
                    exit_code,
                    ..
                } => {
                    let out = output_preview.clone().unwrap_or_default();
                    let matched_idx = tool_use_id
                        .as_ref()
                        .and_then(|tid| tool_index_by_id.get(tid).copied())
                        .or(last_tool_row);

                    if let Some(idx) = matched_idx {
                        if let Some(FeedRow::ToolCard {
                            output,
                            is_error: err_flag,
                            exit_code: ec,
                            status,
                            ..
                        }) = rows.get_mut(idx)
                        {
                            *output = out;
                            *err_flag = *is_error;
                            *ec = *exit_code;
                            if status.is_none() {
                                *status = Some(if *is_error {
                                    "failed".to_string()
                                } else {
                                    "completed".to_string()
                                });
                            }
                            last_tool_row = None;
                            continue;
                        }
                    }

                    if !out.trim().is_empty() || *is_error || exit_code.is_some() {
                        rows.push(FeedRow::ToolCard {
                            key: format!("t{turn_idx}-r{blk_idx}"),
                            tool_name: "Output".to_string(),
                            summary: String::new(),
                            raw_input: None,
                            output: out,
                            status: Some(if *is_error { "failed" } else { "completed" }.to_string()),
                            is_error: *is_error,
                            exit_code: *exit_code,
                        });
                    }
                }
                ContentBlock::Text { text } => {
                    if !text.trim().is_empty() {
                        if let Some(FeedRow::AssistantProse { markdown }) = rows.last_mut() {
                            markdown.push_str("\n\n");
                            markdown.push_str(text);
                        } else {
                            rows.push(FeedRow::AssistantProse {
                                markdown: text.clone(),
                            });
                        }
                    }
                }
                ContentBlock::TurnError { message } => {
                    rows.push(FeedRow::TurnError {
                        message: message.clone(),
                    });
                }
                ContentBlock::Image { mime_type, uri, .. } => {
                    let label = uri.as_deref().unwrap_or(mime_type.as_str());
                    rows.push(FeedRow::AssistantProse {
                        markdown: format!("`[图片: {label}]`"),
                    });
                }
                ContentBlock::ImageGeneration { revised_prompt, .. } => {
                    let label = revised_prompt.as_deref().unwrap_or("生成图片");
                    rows.push(FeedRow::AssistantProse {
                        markdown: format!("`[生成图片: {label}]`"),
                    });
                }
            }
        }
    }

    if live.active {
        rows.push(FeedRow::AssistantHeader {
            model: live.model_name.clone(),
            agent_type,
            time_label: "实时".to_string(),
            meta_label: "生成中…".to_string(),
            is_live: true,
        });
        for (idx, blk) in live.blocks.iter().enumerate() {
            match blk {
                LiveBlock::Thinking(t) => {
                    rows.push(FeedRow::Thinking { text: t.clone() });
                }
                LiveBlock::Text(t) => {
                    rows.push(FeedRow::AssistantProse {
                        markdown: t.clone(),
                    });
                }
                LiveBlock::ToolCall {
                    id,
                    title,
                    input,
                    output,
                    status,
                    is_error,
                } => {
                    let (_icon, clean_name, summary) = summarize_tool_call(
                        title,
                        (!input.trim().is_empty()).then_some(input.as_str()),
                    );
                    rows.push(FeedRow::ToolCard {
                        key: format!("live-{idx}-{id}"),
                        tool_name: clean_name,
                        summary,
                        raw_input: (!input.trim().is_empty()).then(|| input.clone()),
                        output: output.clone(),
                        status: Some(status.clone()),
                        is_error: *is_error,
                        exit_code: None,
                    });
                }
            }
        }
        if let Some(err) = &live.error_message {
            rows.push(FeedRow::TurnError {
                message: err.clone(),
            });
        }
        rows.push(FeedRow::StreamingBanner);
    }

    (rows, user_row_indices)
}

/// Format long outputs cleanly with head + tail preview unless expanded.
pub fn truncate_tool_output(raw: &str, expanded: bool) -> (String, usize, bool) {
    let lines: Vec<&str> = raw.lines().collect();
    let total = lines.len();
    if expanded || total <= LONG_OUTPUT_THRESHOLD {
        return (raw.to_string(), total, false);
    }
    let omitted = total.saturating_sub(COLLAPSED_LONG_OUTPUT_HEAD + COLLAPSED_LONG_OUTPUT_TAIL);
    let mut out = lines[..COLLAPSED_LONG_OUTPUT_HEAD].join("\n");
    out.push_str(&format!("\n\n…（省略中间 {omitted} 行，共 {total} 行）…\n\n"));
    out.push_str(&lines[total - COLLAPSED_LONG_OUTPUT_TAIL..].join("\n"));
    (out, total, true)
}

#[allow(clippy::too_many_arguments)]
pub fn render_feed_row(
    idx: usize,
    row: &FeedRow,
    mode: AppearanceMode,
    palette: &UiPalette,
    typo: &UiTypography,
    expanded_outputs: &HashSet<String>,
    expanded_inputs: &HashSet<String>,
    on_toggle_output: impl Fn(String, usize, &mut Window, &mut App) + 'static,
    on_toggle_input: impl Fn(String, usize, &mut Window, &mut App) + 'static,
    on_notify: impl Fn(SharedString, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mode_slug = mode.mode_slug();
    let inner = match row {
        FeedRow::UserTurn { text } => div()
            .w_full()
            .pt_2()
            .flex()
            .justify_end()
            .child(
                div()
                    .max_w(px(640.))
                    .bg(palette.user_bubble)
                    .rounded_2xl()
                    .px_4()
                    .py_2p5()
                    .text_size(px(typo.body_px))
                    .line_height(gpui_kit::relative(1.6))
                    .text_color(palette.ink)
                    .child(
                        TextView::markdown(
                            ElementId::Name(format!("user-md-{mode_slug}-{idx}").into()),
                            text.clone(),
                        )
                        .selectable(true),
                    ),
            )
            .into_any_element(),

        FeedRow::AssistantHeader {
            model,
            agent_type,
            time_label,
            meta_label,
            is_live,
        } => {
            let label = model
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| agent_display_name(*agent_type))
                .to_string();

            div()
                .w_full()
                .pt_3()
                .pb_0p5()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(agent_icon(*agent_type))
                                .xsmall()
                                .text_color(palette.ink_muted),
                        )
                        .child(
                            div()
                                .text_size(px(typo.aux_px))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(if *is_live {
                                    palette.ink
                                } else {
                                    palette.ink_secondary
                                })
                                .child(label),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .text_size(px(typo.meta_px))
                        .text_color(palette.ink_muted)
                        .when(!meta_label.is_empty(), |this| this.child(meta_label.clone()))
                        .child(time_label.clone()),
                )
                .into_any_element()
        }

        FeedRow::Thinking { text } => div()
            .w_full()
            .pl_3()
            .border_l_2()
            .border_color(palette.thinking_rail)
            .py_0p5()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_size(px(typo.meta_px))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(palette.ink_muted)
                    .child("思考"),
            )
            .child(
                div()
                    .w_full()
                    .text_size(px(typo.sidebar_px))
                    .line_height(gpui_kit::relative(1.58))
                    .text_color(palette.ink_muted)
                    .child(
                        TextView::markdown(
                            ElementId::Name(format!("think-md-{mode_slug}-{idx}").into()),
                            text.clone(),
                        )
                        .selectable(true),
                    ),
            )
            .into_any_element(),

        FeedRow::ToolCard {
            key,
            tool_name,
            summary,
            raw_input,
            output,
            status,
            is_error,
            exit_code,
        } => {
            let (icon_name, _, _) = summarize_tool_call(tool_name, None);
            let out_expanded = expanded_outputs.contains(key);
            let inp_expanded = expanded_inputs.contains(key);
            let (shown_output, total_lines, is_truncated) =
                truncate_tool_output(output, out_expanded);

            let has_body = !shown_output.trim().is_empty() || inp_expanded || *is_error;
            let border_col = if *is_error {
                palette.error
            } else {
                palette.border_subtle
            };
            let bg_col = if *is_error {
                palette.error_bg
            } else {
                palette.card
            };

            let key_for_in = key.clone();
            let key_for_out = key.clone();
            let output_to_copy = output.clone();

            let header_row = div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .child(
                            Icon::new(icon_name)
                                .xsmall()
                                .text_color(palette.ink_muted),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(typo.aux_px))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(palette.ink_secondary)
                                .child(tool_name.clone()),
                        )
                        .when(!summary.is_empty(), |this| {
                            this.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(typo.meta_px))
                                    .font_family("Menlo")
                                    .text_color(palette.ink_muted)
                                    .child(summary.clone()),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .when_some(*exit_code, |this, ec| {
                            this.child(
                                div()
                                    .text_size(px(typo.meta_px))
                                    .text_color(if ec == 0 {
                                        palette.success
                                    } else {
                                        palette.error
                                    })
                                    .child(format!("exit {ec}")),
                            )
                        })
                        .when(exit_code.is_none(), |this| {
                            let st_icon = if *is_error {
                                Icon::new(IconName::X).text_color(palette.error)
                            } else if status.as_deref() == Some("completed") {
                                Icon::new(IconName::Check).text_color(palette.success)
                            } else {
                                Icon::new(IconName::RefreshCw).text_color(palette.in_progress)
                            };
                            this.child(st_icon.xsmall())
                        })
                        .when(raw_input.is_some(), |this| {
                            this.child(
                                Button::new(("tool-in-btn", idx))
                                    .ghost()
                                    .compact()
                                    .label(if inp_expanded { "收起" } else { "参数" })
                                    .on_click(move |_, window, cx| {
                                        on_toggle_input(key_for_in.clone(), idx, window, cx);
                                    }),
                            )
                        })
                        .when(!output_to_copy.trim().is_empty(), |this| {
                            this.child(
                                Button::new(("tool-copy-btn", idx))
                                    .ghost()
                                    .compact()
                                    .icon(IconName::Copy)
                                    .on_click(move |_, window, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            output_to_copy.clone(),
                                        ));
                                        on_notify("已复制工具输出".into(), window, cx);
                                    }),
                            )
                        }),
                );

            if !has_body {
                div()
                    .w_full()
                    .rounded_lg()
                    .bg(bg_col)
                    .border_1()
                    .border_color(border_col)
                    .px_2p5()
                    .py_1()
                    .child(header_row)
                    .into_any_element()
            } else {
                div()
                    .w_full()
                    .rounded_xl()
                    .bg(bg_col)
                    .border_1()
                    .border_color(border_col)
                    .px_3()
                    .py_2()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(header_row)
                    .when(inp_expanded, |this| {
                        if let Some(raw_in) = raw_input {
                            this.child(
                                div()
                                    .w_full()
                                    .rounded_lg()
                                    .bg(palette.muted)
                                    .px_2p5()
                                    .py_1p5()
                                    .font_family("Menlo")
                                    .text_size(px(typo.mono_px))
                                    .text_color(palette.ink_secondary)
                                    .child(raw_in.clone()),
                            )
                        } else {
                            this
                        }
                    })
                    .when(!shown_output.trim().is_empty(), |this| {
                        this.child(
                            div()
                                .w_full()
                                .rounded_lg()
                                .bg(palette.muted)
                                .px_3()
                                .py_2()
                                .font_family("Menlo")
                                .text_size(px(typo.mono_px))
                                .line_height(gpui_kit::relative(1.48))
                                .text_color(palette.ink)
                                .child(shown_output),
                        )
                    })
                    .when(
                        is_truncated || (out_expanded && total_lines > LONG_OUTPUT_THRESHOLD),
                        |this| {
                            this.child(
                                div().flex().justify_start().child(
                                    Button::new(("tool-expand-btn", idx))
                                        .ghost()
                                        .compact()
                                        .label(if out_expanded {
                                            "收起输出".to_string()
                                        } else {
                                            format!("展开全部 ({total_lines} 行)")
                                        })
                                        .on_click(move |_, window, cx| {
                                            on_toggle_output(key_for_out.clone(), idx, window, cx);
                                        }),
                                ),
                            )
                        },
                    )
                    .into_any_element()
            }
        }

        FeedRow::AssistantProse { markdown } => {
            let text_for_copy = markdown.clone();
            div()
                .w_full()
                .py_0p5()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .w_full()
                        .text_size(px(typo.body_px))
                        .line_height(gpui_kit::relative(1.65))
                        .text_color(palette.ink)
                        .child(
                            TextView::markdown(
                                ElementId::Name(format!("asst-md-{mode_slug}-{idx}").into()),
                                markdown.clone(),
                            )
                            .selectable(true),
                        ),
                )
                .child(
                    div().w_full().flex().justify_end().child(
                        Button::new(("prose-copy", idx))
                            .ghost()
                            .compact()
                            .icon(IconName::Copy)
                            .tooltip("复制回复")
                            .on_click(move |_, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    text_for_copy.clone(),
                                ));
                                on_notify("已复制回复内容".into(), window, cx);
                            }),
                    ),
                )
                .into_any_element()
        }

        FeedRow::TurnError { message } => div()
            .w_full()
            .rounded_xl()
            .bg(palette.error_bg)
            .border_1()
            .border_color(palette.error)
            .px_3p5()
            .py_2p5()
            .flex()
            .items_start()
            .gap_2()
            .child(
                Icon::new(IconName::ShieldAlert)
                    .small()
                    .text_color(palette.error),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(typo.aux_px))
                    .text_color(palette.error)
                    .child(format!("执行异常: {message}")),
            )
            .into_any_element(),

        FeedRow::StreamingBanner => div()
            .w_full()
            .py_1()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(px(typo.meta_px))
            .text_color(palette.ink_muted)
            .child(Icon::new(IconName::RefreshCw).xsmall())
            .child("正在生成…")
            .into_any_element(),
    };

    div()
        .w_full()
        .px_6()
        .flex()
        .justify_center()
        .child(div().w_full().max_w(px(820.)).child(inner))
}

#[allow(clippy::too_many_arguments)]
pub fn render_message_region(
    scroller_state: Entity<MessageScrollerState>,
    rows_empty: bool,
    row_renderer: impl FnMut(usize, &mut Window, &mut App) -> gpui_kit::AnyElement + 'static,
    user_count: usize,
    user_cursor: Option<usize>,
    palette: &UiPalette,
    typo: &UiTypography,
    on_prev_prompt: impl Fn(&mut Window, &mut App) + 'static,
    on_next_prompt: impl Fn(&mut Window, &mut App) + 'static,
    on_scroll_bottom: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .w_full()
        .bg(palette.canvas)
        .when(rows_empty, |this| {
            this.child(
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2p5()
                    .child(
                        Icon::new(IconName::Sparkles)
                            .large()
                            .text_color(palette.ink_muted),
                    )
                    .child(
                        div()
                            .text_size(px(typo.body_px + 4.0))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(palette.ink)
                            .child("开始新对话"),
                    )
                    .child(
                        div()
                            .text_size(px(typo.aux_px))
                            .text_color(palette.ink_muted)
                            .child("在下方输入问题，或从左侧选择历史会话"),
                    ),
            )
        })
        .when(!rows_empty, |this| {
            this.child(
                MessageScroller::new("codeg-feed-scroller", scroller_state, row_renderer)
                    .size_full()
                    .with_bottom_fade(palette.canvas)
                    .with_jump_button_label("回到底部"),
            )
        })
        // Compact bottom-right prompt navigation pill when there are 2+ user prompts
        .when(user_count >= 2, |this| {
            let cursor_label = match user_cursor {
                Some(idx) => format!("{}/{}", idx + 1, user_count),
                None => format!("{user_count}"),
            };
            this.child(
                div()
                    .absolute()
                    .bottom_3()
                    .right_5()
                    .rounded_full()
                    .bg(palette.card)
                    .border_1()
                    .border_color(palette.border)
                    .px_2()
                    .py_0p5()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("rail-prev")
                            .ghost()
                            .compact()
                            .icon(IconName::ArrowUp)
                            .tooltip("上一条提问")
                            .on_click(move |_, w, cx| on_prev_prompt(w, cx)),
                    )
                    .child(
                        div()
                            .px_1()
                            .text_size(px(typo.meta_px))
                            .text_color(palette.ink_muted)
                            .child(cursor_label),
                    )
                    .child(
                        Button::new("rail-next")
                            .ghost()
                            .compact()
                            .icon(IconName::ArrowDown)
                            .tooltip("下一条提问")
                            .on_click(move |_, w, cx| on_next_prompt(w, cx)),
                    )
                    .child(
                        Button::new("rail-bottom")
                            .ghost()
                            .compact()
                            .icon(IconName::ChevronsDown)
                            .tooltip("跳到底部")
                            .on_click(move |_, w, cx| on_scroll_bottom(w, cx)),
                    ),
            )
        })
}

pub fn render_permission_banner(
    perm: &PendingPermissionCard,
    palette: &UiPalette,
    typo: &UiTypography,
    on_pick: impl Fn(String, String, String, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .justify_center()
        .px_6()
        .child(
            div()
                .w_full()
                .max_w(px(820.))
                .rounded_xl()
                .bg(palette.card)
                .border_1()
                .border_color(palette.border)
                .p_3p5()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .text_size(px(typo.aux_px))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .text_color(palette.ink)
                                .child(Icon::new(IconName::ShieldAlert).small())
                                .child(format!("请求确认: {}", perm.tool_title)),
                        )
                        .when(perm.queued > 0, |this| {
                            this.child(
                                div()
                                    .text_size(px(typo.meta_px))
                                    .text_color(palette.ink_muted)
                                    .child(format!("队列后续 {} 项", perm.queued)),
                            )
                        }),
                )
                .when(!perm.tool_detail.trim().is_empty(), |this| {
                    this.child(
                        div()
                            .w_full()
                            .rounded_lg()
                            .bg(palette.muted)
                            .p_2p5()
                            .font_family("Menlo")
                            .text_size(px(typo.mono_px))
                            .text_color(palette.ink_secondary)
                            .child(perm.tool_detail.clone()),
                    )
                })
                .child(
                    div().flex().flex_wrap().gap_1p5().children(
                        perm.options.iter().enumerate().map(|(i, opt)| {
                            let cid = perm.connection_id.clone();
                            let rid = perm.request_id.clone();
                            let oid = opt.option_id.clone();
                            let cb = on_pick.clone();
                            let mut btn = Button::new(("perm-opt", i)).small().label(opt.name.clone());
                            if opt.kind.contains("allow_once") {
                                btn = btn.outline();
                            } else {
                                btn = btn.ghost();
                            }
                            btn.on_click(move |_, w, cx| {
                                cb(cid.clone(), rid.clone(), oid.clone(), w, cx);
                            })
                        }),
                    ),
                ),
        )
}

pub fn render_question_banner(
    card: &PendingQuestionCard,
    palette: &UiPalette,
    typo: &UiTypography,
    on_toggle_single: impl Fn(usize, String, &mut Window, &mut App) + Clone + 'static,
    on_toggle_multi: impl Fn(usize, String, &mut Window, &mut App) + Clone + 'static,
    on_submit: impl Fn(String, String, QuestionAnswer, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let cid = card.connection_id.clone();
    let qid = card.question_id.clone();
    let card_snapshot = card.clone();
    let on_sub_ok = on_submit.clone();
    let cid_skip = cid.clone();
    let qid_skip = qid.clone();

    div().w_full().flex().justify_center().px_6().child(
        div()
            .w_full()
            .max_w(px(820.))
            .rounded_xl()
            .bg(palette.card)
            .border_1()
            .border_color(palette.border)
            .p_3p5()
            .flex()
            .flex_col()
            .gap_2p5()
            .child(
                div()
                    .text_size(px(typo.aux_px))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_color(palette.ink)
                    .child("Agent 向你确认选项"),
            )
            .children(card.questions.iter().enumerate().map(|(q_idx, spec)| {
                let single_sel = card.selected_single.get(q_idx).cloned().flatten();
                let multi_sel = card.selected_multi.get(q_idx).cloned().unwrap_or_default();
                let cb_s = on_toggle_single.clone();
                let cb_m = on_toggle_multi.clone();

                div()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(px(typo.body_px))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(palette.ink)
                            .child(format!("[{}] {}", spec.header, spec.question)),
                    )
                    .child(div().flex().flex_wrap().gap_1p5().children(
                        spec.options.iter().enumerate().map(|(o_idx, opt)| {
                            let is_sel = if spec.multi_select {
                                multi_sel.contains(&opt.label)
                            } else {
                                single_sel.as_deref() == Some(opt.label.as_str())
                            };
                            let lbl = opt.label.clone();
                            let cb_s = cb_s.clone();
                            let cb_m = cb_m.clone();
                            let is_multi = spec.multi_select;
                            let mut btn = Button::new(ElementId::Name(
                                format!("q-opt-{q_idx}-{o_idx}").into(),
                            ))
                            .small()
                            .label(opt.label.clone());
                            if is_sel {
                                btn = btn.primary();
                            } else {
                                btn = btn.outline();
                            }
                            btn.on_click(move |_, w, cx| {
                                if is_multi {
                                    cb_m(q_idx, lbl.clone(), w, cx);
                                } else {
                                    cb_s(q_idx, lbl.clone(), w, cx);
                                }
                            })
                        }),
                    ))
                    .when(spec.options.is_empty(), |this| {
                        this.child(
                            div()
                                .text_size(px(typo.meta_px))
                                .text_color(palette.ink_muted)
                                .child("（开放式问题，可直接在下方输入框回复或点“跳过”）"),
                        )
                    })
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new("q-submit-ok")
                            .outline()
                            .small()
                            .label("提交")
                            .on_click(move |_, w, cx| {
                                let mut answers = Vec::new();
                                for (idx, spec) in card_snapshot.questions.iter().enumerate() {
                                    let labels: Vec<String> = if spec.multi_select {
                                        card_snapshot
                                            .selected_multi
                                            .get(idx)
                                            .map(|s| s.iter().cloned().collect())
                                            .unwrap_or_default()
                                    } else {
                                        card_snapshot
                                            .selected_single
                                            .get(idx)
                                            .cloned()
                                            .flatten()
                                            .into_iter()
                                            .collect()
                                    };
                                    answers.push(QuestionAnswerItem {
                                        question_id: spec.id.clone(),
                                        labels,
                                    });
                                }
                                on_sub_ok(
                                    cid.clone(),
                                    qid.clone(),
                                    QuestionAnswer {
                                        answers,
                                        declined: false,
                                    },
                                    w,
                                    cx,
                                );
                            }),
                    )
                    .child(
                        Button::new("q-submit-skip")
                            .outline()
                            .small()
                            .label("跳过")
                            .on_click(move |_, w, cx| {
                                on_submit(
                                    cid_skip.clone(),
                                    qid_skip.clone(),
                                    QuestionAnswer {
                                        answers: Vec::new(),
                                        declined: true,
                                    },
                                    w,
                                    cx,
                                );
                            }),
                    ),
            ),
    )
}
