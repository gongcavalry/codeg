//! High-performance viewport-virtualized conversation feed.
//!
//! Eliminates the DOM/reflow bottleneck by maintaining a flat list of render
//! items (`Vec<FlatItem>`) with per-item cached heights. During each frame only
//! the items intersecting `viewport ± OVERSCAN_PX` are laid out and painted,
//! while off-screen regions collapse to two `allocate_space` spacers.
//!
//! Keeps thinking blocks and tool cards **always expanded** across all turns
//! without frame drops.

use std::collections::{HashMap, HashSet};

use egui::{Align, CornerRadius, Layout, RichText, Stroke, Ui};

use crate::acp::question::{QuestionAnswer, QuestionAnswerItem};
use crate::models::agent::AgentType;
use crate::models::message::{ContentBlock, MessageTurn, TurnRole};
use crate::native_ui::backend_bridge::{PendingPermissionCard, PendingQuestionCard};
use crate::native_ui::badges::{format_plain_duration, format_plain_tokens, model_badge};
use crate::native_ui::theme::WarmPaperPalette;

const OVERSCAN_PX: f32 = 450.0;
const COLLAPSED_LONG_OUTPUT_LINES: usize = 36;

#[derive(Debug, Clone)]
pub enum FlatKind {
    TurnHeader {
        role_label: String,
        is_user: bool,
        model: Option<String>,
        agent_type: AgentType,
        time_label: String,
        meta_label: String,
        user_turn_order: Option<usize>,
    },
    Prose {
        text: String,
        is_user: bool,
    },
    CodeBlock {
        lang: String,
        code: String,
    },
    Thinking {
        text: String,
    },
    ToolUse {
        tool_name: String,
        input_preview: Option<String>,
        status: Option<String>,
    },
    ToolResult {
        key: String,
        output_preview: String,
        is_error: bool,
        exit_code: Option<i64>,
    },
    TurnError {
        message: String,
    },
    StreamingBadge,
}

#[derive(Debug, Clone)]
pub struct FlatItem {
    pub kind: FlatKind,
    pub cached_height: f32,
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

#[derive(Debug, Default)]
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
                *is_error = new_st.eq_ignore_ascii_case("failed")
                    || new_st.eq_ignore_ascii_case("error");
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
            let err = st_str.eq_ignore_ascii_case("failed")
                || st_str.eq_ignore_ascii_case("error");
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

pub enum MessageListAction {
    RespondPermission {
        connection_id: String,
        request_id: String,
        option_id: String,
    },
    SubmitQuestion {
        connection_id: String,
        question_id: String,
        answer: QuestionAnswer,
    },
    CopyText(String),
}

pub struct MessageViewportState {
    pub items: Vec<FlatItem>,
    pub user_turn_item_indices: Vec<usize>,
    pub expanded_long_outputs: HashSet<String>,
    pub current_user_cursor: Option<usize>,
    pub pending_scroll_to_offset: Option<f32>,
    pub stick_to_bottom: bool,
    pub last_wrap_width: f32,
    pub last_font_px: f32,
    pub dirty: bool,
    pub copy_toast: Option<String>,
}

impl Default for MessageViewportState {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            user_turn_item_indices: Vec::new(),
            expanded_long_outputs: HashSet::new(),
            current_user_cursor: None,
            pending_scroll_to_offset: None,
            stick_to_bottom: true,
            last_wrap_width: 0.0,
            last_font_px: 0.0,
            dirty: true,
            copy_toast: None,
        }
    }
}

impl MessageViewportState {
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn scroll_to_bottom(&mut self) {
        let total: f32 = self.items.iter().map(|it| it.cached_height + 6.0).sum();
        self.pending_scroll_to_offset = Some(total);
        self.stick_to_bottom = true;
    }

    pub fn jump_prev_user_prompt(&mut self) {
        if self.user_turn_item_indices.is_empty() {
            return;
        }
        let pos = match self.current_user_cursor {
            Some(i) if i > 0 => i - 1,
            _ => self.user_turn_item_indices.len() - 1,
        };
        self.current_user_cursor = Some(pos);
        let idx = self.user_turn_item_indices[pos];
        self.scroll_to_item_index(idx);
    }

    pub fn jump_next_user_prompt(&mut self) {
        if self.user_turn_item_indices.is_empty() {
            return;
        }
        let pos = match self.current_user_cursor {
            Some(i) if i + 1 < self.user_turn_item_indices.len() => i + 1,
            _ => 0,
        };
        self.current_user_cursor = Some(pos);
        let idx = self.user_turn_item_indices[pos];
        self.scroll_to_item_index(idx);
    }

    pub fn scroll_to_item_index(&mut self, item_idx: usize) {
        let y: f32 = self
            .items
            .iter()
            .take(item_idx)
            .map(|it| it.cached_height + 6.0)
            .sum();
        self.pending_scroll_to_offset = Some((y - 12.0).max(0.0));
        self.stick_to_bottom = false;
    }

    pub fn rebuild(
        &mut self,
        turns: &[MessageTurn],
        live: &LiveTurnBuffer,
        agent_type: AgentType,
        wrap_width: f32,
        font_px: f32,
    ) {
        let mut old_heights: HashMap<usize, f32> = HashMap::new();
        if (self.last_wrap_width - wrap_width).abs() < 4.0
            && (self.last_font_px - font_px).abs() < 0.2
        {
            for (idx, item) in self.items.iter().enumerate() {
                old_heights.insert(idx, item.cached_height);
            }
        }

        self.items.clear();
        self.user_turn_item_indices.clear();
        let mut user_counter = 0usize;

        for (turn_idx, turn) in turns.iter().enumerate() {
            let is_user = matches!(turn.role, TurnRole::User);
            let user_turn_order = if is_user {
                user_counter += 1;
                self.user_turn_item_indices.push(self.items.len());
                Some(user_counter)
            } else {
                None
            };

            let role_label = match turn.role {
                TurnRole::User => "我的提问".to_string(),
                TurnRole::Assistant => "助手回复".to_string(),
                TurnRole::System => "系统消息".to_string(),
            };
            let local_time = turn
                .timestamp
                .with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string();

            let mut meta_parts = Vec::new();
            if let Some(d) = turn.duration_ms {
                if d > 0 {
                    meta_parts.push(format_plain_duration(d));
                }
            }
            if let Some(u) = &turn.usage {
                let total_out = u.output_tokens;
                if total_out > 0 {
                    meta_parts.push(format!("生成≈{}字", format_plain_tokens(total_out)));
                }
            }

            push_flat_item(
                &mut self.items,
                &old_heights,
                FlatKind::TurnHeader {
                    role_label,
                    is_user,
                    model: turn.model.clone(),
                    agent_type,
                    time_label: local_time,
                    meta_label: meta_parts.join(" · "),
                    user_turn_order,
                },
                wrap_width,
                font_px,
            );

            for (blk_idx, blk) in turn.blocks.iter().enumerate() {
                match blk {
                    ContentBlock::Text { text } => {
                        for chunk in split_markdown_segments(text) {
                            push_flat_item(
                                &mut self.items,
                                &old_heights,
                                chunk.into_flat_kind(is_user),
                                wrap_width,
                                font_px,
                            );
                        }
                    }
                    ContentBlock::Thinking { text } => {
                        if !text.trim().is_empty() {
                            push_flat_item(
                                &mut self.items,
                                &old_heights,
                                FlatKind::Thinking { text: text.clone() },
                                wrap_width,
                                font_px,
                            );
                        }
                    }
                    ContentBlock::ToolUse {
                        tool_name,
                        input_preview,
                        status,
                        ..
                    } => {
                        push_flat_item(
                            &mut self.items,
                            &old_heights,
                            FlatKind::ToolUse {
                                tool_name: tool_name.clone(),
                                input_preview: input_preview.clone(),
                                status: status.clone(),
                            },
                            wrap_width,
                            font_px,
                        );
                    }
                    ContentBlock::ToolResult {
                        output_preview,
                        is_error,
                        exit_code,
                        ..
                    } => {
                        let out = output_preview.clone().unwrap_or_default();
                        if !out.is_empty() || *is_error || exit_code.is_some() {
                            push_flat_item(
                                &mut self.items,
                                &old_heights,
                                FlatKind::ToolResult {
                                    key: format!("t{turn_idx}-b{blk_idx}"),
                                    output_preview: out,
                                    is_error: *is_error,
                                    exit_code: *exit_code,
                                },
                                wrap_width,
                                font_px,
                            );
                        }
                    }
                    ContentBlock::TurnError { message } => {
                        push_flat_item(
                            &mut self.items,
                            &old_heights,
                            FlatKind::TurnError {
                                message: message.clone(),
                            },
                            wrap_width,
                            font_px,
                        );
                    }
                    ContentBlock::Image { mime_type, uri, .. } => {
                        let label = uri.as_deref().unwrap_or(mime_type.as_str());
                        push_flat_item(
                            &mut self.items,
                            &old_heights,
                            FlatKind::Prose {
                                text: format!("[图片附件: {label}]"),
                                is_user,
                            },
                            wrap_width,
                            font_px,
                        );
                    }
                    ContentBlock::ImageGeneration { revised_prompt, .. } => {
                        let label = revised_prompt.as_deref().unwrap_or("生成图片");
                        push_flat_item(
                            &mut self.items,
                            &old_heights,
                            FlatKind::Prose {
                                text: format!("[图片生成: {label}]"),
                                is_user,
                            },
                            wrap_width,
                            font_px,
                        );
                    }
                }
            }
        }

        if live.active {
            push_flat_item(
                &mut self.items,
                &old_heights,
                FlatKind::TurnHeader {
                    role_label: "实时输出中".to_string(),
                    is_user: false,
                    model: live.model_name.clone(),
                    agent_type,
                    time_label: "LIVE".to_string(),
                    meta_label: "流式同步".to_string(),
                    user_turn_order: None,
                },
                wrap_width,
                font_px,
            );
            for (idx, blk) in live.blocks.iter().enumerate() {
                match blk {
                    LiveBlock::Thinking(t) => {
                        push_flat_item(
                            &mut self.items,
                            &old_heights,
                            FlatKind::Thinking { text: t.clone() },
                            wrap_width,
                            font_px,
                        );
                    }
                    LiveBlock::Text(t) => {
                        for chunk in split_markdown_segments(t) {
                            push_flat_item(
                                &mut self.items,
                                &old_heights,
                                chunk.into_flat_kind(false),
                                wrap_width,
                                font_px,
                            );
                        }
                    }
                    LiveBlock::ToolCall {
                        id,
                        title,
                        input,
                        output,
                        status,
                        is_error,
                    } => {
                        push_flat_item(
                            &mut self.items,
                            &old_heights,
                            FlatKind::ToolUse {
                                tool_name: title.clone(),
                                input_preview: (!input.is_empty()).then(|| input.clone()),
                                status: Some(status.clone()),
                            },
                            wrap_width,
                            font_px,
                        );
                        if !output.is_empty() || *is_error {
                            push_flat_item(
                                &mut self.items,
                                &old_heights,
                                FlatKind::ToolResult {
                                    key: format!("live-{idx}-{id}"),
                                    output_preview: output.clone(),
                                    is_error: *is_error,
                                    exit_code: None,
                                },
                                wrap_width,
                                font_px,
                            );
                        }
                    }
                }
            }
            if let Some(err) = &live.error_message {
                push_flat_item(
                    &mut self.items,
                    &old_heights,
                    FlatKind::TurnError {
                        message: err.clone(),
                    },
                    wrap_width,
                    font_px,
                );
            }
            push_flat_item(
                &mut self.items,
                &old_heights,
                FlatKind::StreamingBadge,
                wrap_width,
                font_px,
            );
        }

        self.last_wrap_width = wrap_width;
        self.last_font_px = font_px;
        self.dirty = false;
    }
}

/// Pure function calculating `[start_idx, end_idx)` for virtual scroll viewport.
pub fn compute_visible_window(
    heights: &[f32],
    spacing: f32,
    viewport_min_y: f32,
    viewport_max_y: f32,
    overscan: f32,
) -> (usize, usize, f32, f32) {
    if heights.is_empty() {
        return (0, 0, 0.0, 0.0);
    }
    let min_y = (viewport_min_y - overscan).max(0.0);
    let max_y = viewport_max_y + overscan;

    let mut y = 0.0f32;
    let mut start_idx = heights.len();
    let mut end_idx = heights.len();
    let mut top_spacer = 0.0f32;
    let mut total = 0.0f32;

    for (i, &h) in heights.iter().enumerate() {
        let item_end = y + h;
        if start_idx == heights.len() && item_end >= min_y {
            start_idx = i;
            top_spacer = y;
        }
        if start_idx < heights.len() && y > max_y && end_idx == heights.len() {
            end_idx = i;
        }
        y = item_end + spacing;
        total = y;
    }

    if start_idx == heights.len() {
        start_idx = heights.len().saturating_sub(1);
        top_spacer = (total - heights[start_idx] - spacing).max(0.0);
    }

    let rendered_end_y: f32 = heights
        .iter()
        .take(end_idx)
        .map(|h| h + spacing)
        .sum();
    let bottom_spacer = (total - rendered_end_y).max(0.0);

    (start_idx, end_idx, top_spacer, bottom_spacer)
}

#[allow(clippy::too_many_arguments)]
pub fn render_message_feed(
    ui: &mut Ui,
    state: &mut MessageViewportState,
    turns: &[MessageTurn],
    live: &LiveTurnBuffer,
    agent_type: AgentType,
    pending_permission: Option<&PendingPermissionCard>,
    pending_question: Option<&mut PendingQuestionCard>,
    base_font_px: f32,
) -> Vec<MessageListAction> {
    let mut actions = Vec::new();
    let wrap_width = (ui.available_width() - 28.0).max(260.0);
    if state.dirty
        || (state.last_wrap_width - wrap_width).abs() > 16.0
        || (state.last_font_px - base_font_px).abs() > 0.2
    {
        state.rebuild(turns, live, agent_type, wrap_width, base_font_px);
    }

    // Reserve bottom space for prompt rail and inline permission/question cards.
    let card_reserve = if pending_permission.is_some() || pending_question.is_some() {
        210.0
    } else {
        46.0
    };
    let feed_height = (ui.available_height() - card_reserve).max(160.0);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), feed_height),
        Layout::top_down(Align::LEFT),
        |ui| {
            let mut scroll = egui::ScrollArea::vertical()
                .id_salt("codeg_message_feed_virtual")
                .auto_shrink([false, false])
                .stick_to_bottom(state.stick_to_bottom);

            if let Some(offset) = state.pending_scroll_to_offset.take() {
                scroll = scroll.vertical_scroll_offset(offset);
            }

            scroll.show_viewport(ui, |ui, viewport| {
                ui.set_width(wrap_width);
                if state.items.is_empty() {
                    ui.add_space(48.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("暖米黄护眼工作台已就绪 — 输入问题即可开始，支持 Antigravity 及全本地历史。")
                                .size(base_font_px)
                                .color(WarmPaperPalette::TEXT_SECONDARY),
                        );
                    });
                    return;
                }

                let spacing = 6.0;
                let heights: Vec<f32> = state.items.iter().map(|it| it.cached_height).collect();
                let (start_idx, end_idx, top_spacer, bottom_spacer) = compute_visible_window(
                    &heights,
                    spacing,
                    viewport.min.y,
                    viewport.max.y,
                    OVERSCAN_PX,
                );

                if top_spacer > 0.0 {
                    ui.allocate_space(egui::vec2(wrap_width, top_spacer));
                }

                for idx in start_idx..end_idx {
                    let item = &mut state.items[idx];
                    let resp = render_flat_item(
                        ui,
                        &item.kind,
                        wrap_width,
                        base_font_px,
                        &mut state.expanded_long_outputs,
                        &mut actions,
                    );
                    let measured = resp.rect.height();
                    if measured > 4.0 && (measured - item.cached_height).abs() > 1.0 {
                        item.cached_height = measured;
                    }
                    ui.add_space(spacing);
                }

                if bottom_spacer > 0.0 {
                    ui.allocate_space(egui::vec2(wrap_width, bottom_spacer));
                }
            });
        },
    );

    // Bottom-centered prompt navigation rail (`↑` / `↓` / `⤓`)
    let aux_px = (base_font_px - 2.0).max(15.5);
    ui.vertical_centered(|ui| {
        egui::Frame::NONE
            .fill(WarmPaperPalette::BG_ELEVATED)
            .stroke(Stroke::new(1.0_f32, WarmPaperPalette::BORDER))
            .corner_radius(CornerRadius::same(14))
            .inner_margin(egui::Margin::symmetric(14, 4))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let count = state.user_turn_item_indices.len();
                    let cur_label = match state.current_user_cursor {
                        Some(idx) if count > 0 => format!("{}/{}", idx + 1, count),
                        _ => format!("共{count}问"),
                    };
                    if ui
                        .button(RichText::new("↑ 上一提问").size(aux_px))
                        .clicked()
                    {
                        state.jump_prev_user_prompt();
                    }
                    ui.label(
                        RichText::new(cur_label)
                            .size(aux_px)
                            .color(WarmPaperPalette::TEXT_SECONDARY),
                    );
                    if ui
                        .button(RichText::new("↓ 下一提问").size(aux_px))
                        .clicked()
                    {
                        state.jump_next_user_prompt();
                    }
                    if ui
                        .button(RichText::new("⤓ 回到底部").size(aux_px))
                        .clicked()
                    {
                        state.scroll_to_bottom();
                    }
                });
            });
    });

    if let Some(perm) = pending_permission {
        render_permission_card(ui, perm, base_font_px, &mut actions);
    }
    if let Some(q) = pending_question {
        render_question_card(ui, q, base_font_px, &mut actions);
    }

    actions
}

fn render_flat_item(
    ui: &mut Ui,
    kind: &FlatKind,
    wrap_width: f32,
    base_font_px: f32,
    expanded_long: &mut HashSet<String>,
    actions: &mut Vec<MessageListAction>,
) -> egui::Response {
    let aux_px = (base_font_px - 2.0).max(15.5);
    match kind {
        FlatKind::TurnHeader {
            role_label,
            is_user,
            model,
            agent_type,
            time_label,
            meta_label,
            user_turn_order,
        } => {
            let fill = if *is_user {
                WarmPaperPalette::BG_USER
            } else {
                WarmPaperPalette::BG_PAPER
            };
            egui::Frame::NONE
                .fill(fill)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 5))
                .show(ui, |ui| {
                    ui.set_width(wrap_width - 20.0);
                    ui.horizontal(|ui| {
                        let role_color = if *is_user {
                            WarmPaperPalette::ACCENT
                        } else {
                            WarmPaperPalette::TEXT_PRIMARY
                        };
                        let title = if let Some(n) = user_turn_order {
                            format!("#{n} {role_label}")
                        } else {
                            role_label.clone()
                        };
                        ui.label(RichText::new(title).size(base_font_px).strong().color(role_color));

                        if !*is_user {
                            let (code, badge_col) = model_badge(model.as_deref(), *agent_type);
                            egui::Frame::NONE
                                .fill(badge_col)
                                .corner_radius(CornerRadius::same(5))
                                .inner_margin(egui::Margin::symmetric(5, 1))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(code)
                                            .size(aux_px)
                                            .color(WarmPaperPalette::BG_CARD)
                                            .strong(),
                                    );
                                });
                            if let Some(m) = model {
                                ui.label(
                                    RichText::new(m)
                                        .size(aux_px)
                                        .color(WarmPaperPalette::TEXT_SECONDARY),
                                );
                            }
                        }

                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if !meta_label.is_empty() {
                                ui.label(
                                    RichText::new(meta_label)
                                        .size(aux_px)
                                        .color(WarmPaperPalette::TEXT_MUTED),
                                );
                            }
                            ui.label(
                                RichText::new(time_label)
                                    .size(aux_px)
                                    .color(WarmPaperPalette::TEXT_MUTED),
                            );
                        });
                    });
                })
                .response
        }
        FlatKind::Prose { text, is_user } => {
            let fill = if *is_user {
                WarmPaperPalette::BG_USER
            } else {
                WarmPaperPalette::BG_CARD
            };
            egui::Frame::NONE
                .fill(fill)
                .stroke(Stroke::new(0.8_f32, WarmPaperPalette::BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(wrap_width - 28.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(text)
                                .size(base_font_px)
                                .color(WarmPaperPalette::TEXT_PRIMARY),
                        )
                        .wrap()
                        .selectable(true),
                    );
                })
                .response
        }
        FlatKind::CodeBlock { lang, code } => egui::Frame::NONE
            .fill(WarmPaperPalette::BG_CODE)
            .stroke(Stroke::new(1.0_f32, WarmPaperPalette::BORDER))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(wrap_width - 24.0);
                ui.horizontal(|ui| {
                    let lang_label = if lang.is_empty() { "代码" } else { lang.as_str() };
                    ui.label(
                        RichText::new(lang_label)
                            .size(aux_px)
                            .color(WarmPaperPalette::ACCENT)
                            .strong(),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button(RichText::new("复制").size(aux_px)).clicked() {
                            actions.push(MessageListAction::CopyText(code.clone()));
                        }
                    });
                });
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(code)
                            .monospace()
                            .size((base_font_px - 1.5).max(15.5))
                            .color(WarmPaperPalette::TEXT_PRIMARY),
                    )
                    .wrap()
                    .selectable(true),
                );
            })
            .response,
        FlatKind::Thinking { text } => {
            // Always expanded thinking block with subtle warm border
            egui::Frame::NONE
                .fill(WarmPaperPalette::BG_ELEVATED)
                .stroke(Stroke::new(1.0_f32, WarmPaperPalette::BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    ui.set_width(wrap_width - 28.0);
                    ui.label(
                        RichText::new("💭 思考过程 (始终展开)")
                            .size(aux_px)
                            .color(WarmPaperPalette::ACCENT)
                            .strong(),
                    );
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(text)
                                .size((base_font_px - 1.0).max(15.5))
                                .color(WarmPaperPalette::TEXT_SECONDARY),
                        )
                        .wrap()
                        .selectable(true),
                    );
                })
                .response
        }
        FlatKind::ToolUse {
            tool_name,
            input_preview,
            status,
        } => egui::Frame::NONE
            .fill(WarmPaperPalette::BG_CARD)
            .stroke(Stroke::new(1.0_f32, WarmPaperPalette::BORDER))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(wrap_width - 24.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("⚙ 工具调用: {tool_name}"))
                            .size(aux_px)
                            .color(WarmPaperPalette::ACCENT)
                            .strong(),
                    );
                    if let Some(st) = status {
                        ui.label(
                            RichText::new(format!("[{st}]"))
                                .size(aux_px)
                                .color(WarmPaperPalette::TEXT_MUTED),
                        );
                    }
                });
                if let Some(inp) = input_preview {
                    if !inp.trim().is_empty() {
                        ui.add_space(3.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(inp)
                                    .monospace()
                                    .size((base_font_px - 2.0).max(15.5))
                                    .color(WarmPaperPalette::TEXT_SECONDARY),
                            )
                            .wrap()
                            .selectable(true),
                        );
                    }
                }
            })
            .response,
        FlatKind::ToolResult {
            key,
            output_preview,
            is_error,
            exit_code,
        } => {
            let fill = if *is_error {
                WarmPaperPalette::BG_ERROR
            } else {
                WarmPaperPalette::BG_ELEVATED
            };
            let header_col = if *is_error {
                WarmPaperPalette::ERROR
            } else {
                WarmPaperPalette::SUCCESS
            };
            egui::Frame::NONE
                .fill(fill)
                .stroke(Stroke::new(1.0_f32, WarmPaperPalette::BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(wrap_width - 24.0);
                    ui.horizontal(|ui| {
                        let status_text = if *is_error { "✖ 返回错误" } else { "✔ 返回结果" };
                        ui.label(
                            RichText::new(status_text)
                                .size(aux_px)
                                .color(header_col)
                                .strong(),
                        );
                        if let Some(code) = exit_code {
                            ui.label(
                                RichText::new(format!("退出码: {code}"))
                                    .size(aux_px)
                                    .color(WarmPaperPalette::TEXT_MUTED),
                            );
                        }
                    });
                    if !output_preview.trim().is_empty() {
                        let lines: Vec<&str> = output_preview.lines().collect();
                        let is_long = lines.len() > COLLAPSED_LONG_OUTPUT_LINES;
                        let is_expanded = expanded_long.contains(key);
                        let shown = if is_long && !is_expanded {
                            lines[..COLLAPSED_LONG_OUTPUT_LINES].join("\n")
                        } else {
                            output_preview.clone()
                        };
                        ui.add(
                            egui::Label::new(
                                RichText::new(shown)
                                    .monospace()
                                    .size((base_font_px - 2.0).max(15.5))
                                    .color(WarmPaperPalette::TEXT_PRIMARY),
                            )
                            .wrap()
                            .selectable(true),
                        );
                        if is_long {
                            let label = if is_expanded {
                                "收起超长输出".to_string()
                            } else {
                                format!("展开完整输出 (共 {} 行)", lines.len())
                            };
                            if ui.button(RichText::new(label).size(aux_px)).clicked() {
                                if is_expanded {
                                    expanded_long.remove(key);
                                } else {
                                    expanded_long.insert(key.clone());
                                }
                            }
                        }
                    }
                })
                .response
        }
        FlatKind::TurnError { message } => egui::Frame::NONE
            .fill(WarmPaperPalette::BG_ERROR)
            .stroke(Stroke::new(1.2_f32, WarmPaperPalette::ERROR))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(wrap_width - 24.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("⚠ 执行异常: {message}"))
                            .size(base_font_px)
                            .color(WarmPaperPalette::ERROR),
                    )
                    .wrap()
                    .selectable(true),
                );
            })
            .response,
        FlatKind::StreamingBadge => egui::Frame::NONE
            .fill(WarmPaperPalette::ACCENT_SOFT)
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::symmetric(12, 6))
            .show(ui, |ui| {
                ui.label(
                    RichText::new("● Agent 正在实时生成中…")
                        .size(aux_px)
                        .color(WarmPaperPalette::ACCENT)
                        .strong(),
                );
            })
            .response,
    }
}

fn render_permission_card(
    ui: &mut Ui,
    perm: &PendingPermissionCard,
    base_font_px: f32,
    actions: &mut Vec<MessageListAction>,
) {
    let aux_px = (base_font_px - 1.5).max(15.5);
    egui::Frame::NONE
        .fill(WarmPaperPalette::BG_CARD)
        .stroke(Stroke::new(1.8_f32, WarmPaperPalette::ACCENT))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("🔐 需要确认操作权限: {}", perm.tool_title))
                        .size(base_font_px)
                        .color(WarmPaperPalette::ACCENT)
                        .strong(),
                );
                if perm.queued > 0 {
                    ui.label(
                        RichText::new(format!("(后续还有 {} 项等待)", perm.queued))
                            .size(aux_px)
                            .color(WarmPaperPalette::TEXT_MUTED),
                    );
                }
            });
            if !perm.tool_detail.is_empty() {
                ui.label(
                    RichText::new(&perm.tool_detail)
                        .monospace()
                        .size(aux_px)
                        .color(WarmPaperPalette::TEXT_SECONDARY),
                );
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for opt in &perm.options {
                    if ui
                        .button(RichText::new(&opt.name).size(base_font_px))
                        .clicked()
                    {
                        actions.push(MessageListAction::RespondPermission {
                            connection_id: perm.connection_id.clone(),
                            request_id: perm.request_id.clone(),
                            option_id: opt.option_id.clone(),
                        });
                    }
                }
            });
        });
}

fn render_question_card(
    ui: &mut Ui,
    card: &mut PendingQuestionCard,
    base_font_px: f32,
    actions: &mut Vec<MessageListAction>,
) {
    let aux_px = (base_font_px - 1.5).max(15.5);
    egui::Frame::NONE
        .fill(WarmPaperPalette::BG_CARD)
        .stroke(Stroke::new(1.8_f32, WarmPaperPalette::PENDING_REVIEW))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.label(
                RichText::new("💬 Agent 向你确认需求选项")
                    .size(base_font_px)
                    .color(WarmPaperPalette::PENDING_REVIEW)
                    .strong(),
            );
            for (idx, spec) in card.questions.iter().enumerate() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!("[{}] {}", spec.header, spec.question))
                        .size(base_font_px)
                        .strong(),
                );
                ui.horizontal_wrapped(|ui| {
                    for opt in &spec.options {
                        if spec.multi_select {
                            let mut checked = card.selected_multi[idx].contains(&opt.label);
                            if ui
                                .checkbox(&mut checked, RichText::new(&opt.label).size(aux_px))
                                .changed()
                            {
                                if checked {
                                    card.selected_multi[idx].insert(opt.label.clone());
                                } else {
                                    card.selected_multi[idx].remove(&opt.label);
                                }
                            }
                        } else {
                            let selected =
                                card.selected_single[idx].as_deref() == Some(opt.label.as_str());
                            if ui
                                .radio(selected, RichText::new(&opt.label).size(aux_px))
                                .clicked()
                            {
                                card.selected_single[idx] = Some(opt.label.clone());
                            }
                        }
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut card.free_text[idx])
                        .hint_text("或补充自定义说明…"),
                );
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new("提交回答").size(base_font_px)).clicked() {
                    let mut answers = Vec::new();
                    for (idx, spec) in card.questions.iter().enumerate() {
                        let mut labels: Vec<String> = if spec.multi_select {
                            card.selected_multi[idx].iter().cloned().collect()
                        } else {
                            card.selected_single[idx].iter().cloned().collect()
                        };
                        let extra = card.free_text[idx].trim();
                        if !extra.is_empty() {
                            labels.push(extra.to_string());
                        }
                        answers.push(QuestionAnswerItem {
                            question_id: spec.id.clone(),
                            labels,
                        });
                    }
                    actions.push(MessageListAction::SubmitQuestion {
                        connection_id: card.connection_id.clone(),
                        question_id: card.question_id.clone(),
                        answer: QuestionAnswer {
                            answers,
                            declined: false,
                        },
                    });
                }
                if ui.button(RichText::new("跳过").size(base_font_px)).clicked() {
                    actions.push(MessageListAction::SubmitQuestion {
                        connection_id: card.connection_id.clone(),
                        question_id: card.question_id.clone(),
                        answer: QuestionAnswer {
                            answers: Vec::new(),
                            declined: true,
                        },
                    });
                }
            });
        });
}

enum MarkdownSeg {
    Prose(String),
    Code { lang: String, code: String },
}

impl MarkdownSeg {
    fn into_flat_kind(self, is_user: bool) -> FlatKind {
        match self {
            MarkdownSeg::Prose(text) => FlatKind::Prose { text, is_user },
            MarkdownSeg::Code { lang, code } => FlatKind::CodeBlock { lang, code },
        }
    }
}

fn split_markdown_segments(raw: &str) -> Vec<MarkdownSeg> {
    let mut out = Vec::new();
    let mut prose_buf = String::new();
    let mut code_buf = String::new();
    let mut in_code = false;
    let mut code_lang = String::new();

    for line in raw.lines() {
        let trimmed = line.trim_start();
        if let Some(fence) = trimmed.strip_prefix("```") {
            if !in_code {
                if !prose_buf.trim().is_empty() {
                    out.push(MarkdownSeg::Prose(prose_buf.trim_end().to_string()));
                }
                prose_buf.clear();
                in_code = true;
                code_lang = fence.trim().to_string();
                code_buf.clear();
            } else {
                out.push(MarkdownSeg::Code {
                    lang: code_lang.clone(),
                    code: code_buf.trim_end().to_string(),
                });
                code_buf.clear();
                code_lang.clear();
                in_code = false;
            }
            continue;
        }
        if in_code {
            code_buf.push_str(line);
            code_buf.push('\n');
        } else {
            prose_buf.push_str(line);
            prose_buf.push('\n');
        }
    }

    if in_code && !code_buf.trim().is_empty() {
        out.push(MarkdownSeg::Code {
            lang: code_lang,
            code: code_buf.trim_end().to_string(),
        });
    } else if !prose_buf.trim().is_empty() {
        out.push(MarkdownSeg::Prose(prose_buf.trim_end().to_string()));
    }

    if out.is_empty() && !raw.is_empty() {
        out.push(MarkdownSeg::Prose(raw.to_string()));
    }
    out
}

fn push_flat_item(
    items: &mut Vec<FlatItem>,
    old_heights: &HashMap<usize, f32>,
    kind: FlatKind,
    wrap_width: f32,
    font_px: f32,
) {
    let idx = items.len();
    let cached_height = old_heights
        .get(&idx)
        .copied()
        .unwrap_or_else(|| estimate_item_height(&kind, wrap_width, font_px));
    items.push(FlatItem {
        kind,
        cached_height,
    });
}

fn estimate_item_height(kind: &FlatKind, wrap_width: f32, font_px: f32) -> f32 {
    let chars_per_line = ((wrap_width - 40.0) / (font_px * 0.65)).max(18.0);
    let line_h = font_px * 1.48;
    let text_height = |s: &str| -> f32 {
        let lines: f32 = s
            .lines()
            .map(|l| ((l.chars().count() as f32) / chars_per_line).ceil().max(1.0))
            .sum();
        lines.max(1.0) * line_h
    };

    match kind {
        FlatKind::TurnHeader { .. } => font_px + 20.0,
        FlatKind::Prose { text, .. } => text_height(text) + 24.0,
        FlatKind::CodeBlock { code, .. } => text_height(code) + 46.0,
        FlatKind::Thinking { text } => text_height(text) + 42.0,
        FlatKind::ToolUse { input_preview, .. } => {
            let inp = input_preview.as_deref().map(text_height).unwrap_or(0.0);
            inp + font_px + 28.0
        }
        FlatKind::ToolResult { output_preview, .. } => {
            let capped: String = output_preview
                .lines()
                .take(COLLAPSED_LONG_OUTPUT_LINES)
                .collect::<Vec<_>>()
                .join("\n");
            text_height(&capped) + font_px + 34.0
        }
        FlatKind::TurnError { message } => text_height(message) + 26.0,
        FlatKind::StreamingBadge => font_px + 20.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn virtual_window_culls_thousands_of_items_accurately() {
        let heights = vec![80.0_f32; 3000];
        let (start, end, top_sp, bot_sp) =
            compute_visible_window(&heights, 6.0, 86_000.0, 86_900.0, 300.0);
        assert!(start > 990 && start < 1005);
        assert!(end - start < 25, "only visible slice should render");
        assert!(top_sp > 80_000.0);
        assert!(bot_sp > 150_000.0);
    }

    #[test]
    fn markdown_splitter_separates_prose_and_code() {
        let segs = split_markdown_segments("前文说明\n```rust\nfn main() {}\n```\n后文结论");
        assert_eq!(segs.len(), 3);
    }
}
