//! Bottom composer bar with:
//! - Agent selector (Antigravity first-class + local agy readiness indicator)
//! - Live ACP model selector (e.g. Antigravity 27 models: Gemini 4 / Claude Opus 5.5)
//! - Session mode selector + Stop generation button
//! - Chinese IME-safe Enter handling (never submits while Pinyin preedit is active)

use egui::{Align, Key, Layout, RichText, CornerRadius, Stroke, Ui};

use crate::acp::types::{AcpAgentInfo, SessionConfigOptionInfo, SessionModeStateInfo};
use crate::models::agent::AgentType;
use crate::native_ui::backend_bridge::{extract_mode_options, extract_model_option};
use crate::native_ui::badges::agent_display_name;
use crate::native_ui::theme::WarmPaperPalette;

pub enum ComposerAction {
    SendPrompt(String),
    ChangeAgent(AgentType),
    ChangeModel {
        connection_id: String,
        config_id: String,
        value_id: String,
    },
    ChangeMode {
        connection_id: String,
        mode_id: String,
    },
    CancelTurn(String),
}

pub struct ComposerState {
    pub draft: String,
    pub selected_agent: AgentType,
    pub preferred_model: Option<String>,
    pub ime_composing: bool,
}

impl Default for ComposerState {
    fn default() -> Self {
        Self {
            draft: String::new(),
            selected_agent: AgentType::Antigravity,
            preferred_model: Some("gemini-4-carbon-high".to_string()),
            ime_composing: false,
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_composer(
    ui: &mut Ui,
    state: &mut ComposerState,
    agents: &[AcpAgentInfo],
    active_connection_id: Option<&str>,
    config_options: &[SessionConfigOptionInfo],
    modes: Option<&SessionModeStateInfo>,
    is_streaming: bool,
    has_target_folder: bool,
    base_font_px: f32,
) -> Vec<ComposerAction> {
    let mut actions = Vec::new();
    let aux_px = (base_font_px - 2.0).max(15.5);

    // Track Chinese IME composition events in this frame
    let mut saw_ime_activity_this_frame = false;
    ui.input(|i| {
        for ev in &i.events {
            if let egui::Event::Ime(ime_ev) = ev {
                saw_ime_activity_this_frame = true;
                match ime_ev {
                    egui::ImeEvent::Preedit(s) => {
                        state.ime_composing = !s.is_empty();
                    }
                    egui::ImeEvent::Enabled => {}
                    egui::ImeEvent::Commit(_) | egui::ImeEvent::Disabled => {
                        state.ime_composing = false;
                    }
                }
            }
        }
    });

    egui::Frame::NONE
        .fill(WarmPaperPalette::BG_CARD)
        .stroke(Stroke::new(1.2_f32, WarmPaperPalette::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            // Top bar: Agent + Model + Mode
            ui.horizontal_wrapped(|ui| {
                egui::ComboBox::from_id_salt("composer_agent_select")
                    .selected_text(
                        RichText::new(agent_display_name(state.selected_agent)).size(aux_px),
                    )
                    .show_ui(ui, |ui| {
                        let preferred_order = [
                            AgentType::Antigravity,
                            AgentType::ClaudeCode,
                            AgentType::Codex,
                            AgentType::Cursor,
                            AgentType::Gemini,
                            AgentType::Grok,
                            AgentType::DeepSeek,
                        ];
                        for at in preferred_order {
                            let info = agents.iter().find(|a| a.agent_type == at);
                            let suffix = match info {
                                Some(a) if a.available => " · 已就绪",
                                Some(_) => " · 未安装",
                                None => "",
                            };
                            let label = format!("{}{}", agent_display_name(at), suffix);
                            if ui
                                .selectable_label(
                                    state.selected_agent == at,
                                    RichText::new(label).size(aux_px),
                                )
                                .clicked()
                            {
                                state.selected_agent = at;
                                actions.push(ComposerAction::ChangeAgent(at));
                            }
                        }
                        for info in agents {
                            if preferred_order.contains(&info.agent_type) || !info.enabled {
                                continue;
                            }
                            let label = format!(
                                "{}{}",
                                agent_display_name(info.agent_type),
                                if info.available { " · 已就绪" } else { "" }
                            );
                            if ui
                                .selectable_label(
                                    state.selected_agent == info.agent_type,
                                    RichText::new(label).size(aux_px),
                                )
                                .clicked()
                            {
                                state.selected_agent = info.agent_type;
                                actions.push(ComposerAction::ChangeAgent(info.agent_type));
                            }
                        }
                    });

                // Live model picker when connected
                if let (Some(conn_id), Some((config_id, current_val, model_opts))) =
                    (active_connection_id, extract_model_option(config_options))
                {
                    let current_name = model_opts
                        .iter()
                        .find(|(v, _)| v == &current_val)
                        .map(|(_, n)| n.as_str())
                        .unwrap_or(current_val.as_str());
                    egui::ComboBox::from_id_salt("composer_model_select")
                        .width(260.0)
                        .selected_text(RichText::new(format!("模型: {current_name}")).size(aux_px))
                        .show_ui(ui, |ui| {
                            for (val, name) in &model_opts {
                                if ui
                                    .selectable_label(
                                        val == &current_val,
                                        RichText::new(name).size(aux_px),
                                    )
                                    .clicked()
                                {
                                    state.preferred_model = Some(val.clone());
                                    actions.push(ComposerAction::ChangeModel {
                                        connection_id: conn_id.to_string(),
                                        config_id: config_id.clone(),
                                        value_id: val.clone(),
                                    });
                                }
                            }
                        });
                } else if state.selected_agent == AgentType::Antigravity {
                    let preset = state
                        .preferred_model
                        .as_deref()
                        .unwrap_or("gemini-4-carbon-high");
                    ui.label(
                        RichText::new(format!("预设模型: {preset} (发送后拉取完整 27 模型)"))
                            .size(aux_px)
                            .color(WarmPaperPalette::TEXT_MUTED),
                    );
                }

                // Session mode picker
                if let (Some(conn_id), Some(m_state)) = (active_connection_id, modes) {
                    let (cur_id, list) = extract_mode_options(m_state);
                    let cur_name = list
                        .iter()
                        .find(|(id, _)| id == cur_id)
                        .map(|(_, n)| n.as_str())
                        .unwrap_or(cur_id);
                    egui::ComboBox::from_id_salt("composer_mode_select")
                        .selected_text(RichText::new(format!("模式: {cur_name}")).size(aux_px))
                        .show_ui(ui, |ui| {
                            for (id, name) in &list {
                                if ui
                                    .selectable_label(id == cur_id, RichText::new(name).size(aux_px))
                                    .clicked()
                                {
                                    actions.push(ComposerAction::ChangeMode {
                                        connection_id: conn_id.to_string(),
                                        mode_id: id.clone(),
                                    });
                                }
                            }
                        });
                }
            });

            ui.add_space(6.0);

            // Textarea
            let hint = if has_target_folder {
                "输入指令… (Enter 发送 · Shift+Enter 换行 · 支持中文输入法组合)"
            } else {
                "请先在左侧选择或“+ 打开目录”，即可开始对话"
            };
            let edit_resp = ui.add(
                egui::TextEdit::multiline(&mut state.draft)
                    .desired_width(ui.available_width())
                    .desired_rows(3)
                    .hint_text(hint)
                    .font(egui::FontId::proportional(base_font_px)),
            );

            let plain_enter = edit_resp.has_focus()
                && !state.ime_composing
                && !saw_ime_activity_this_frame
                && ui.input(|i| i.key_pressed(Key::Enter) && !i.modifiers.shift);
            let cmd_enter = edit_resp.has_focus()
                && !state.ime_composing
                && ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.command);

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(if active_connection_id.is_some() {
                        "● ACP 已连接"
                    } else {
                        "○ 待连接 (首次发送自动拉起)"
                    })
                    .size(aux_px)
                    .color(if active_connection_id.is_some() {
                        WarmPaperPalette::SUCCESS
                    } else {
                        WarmPaperPalette::TEXT_MUTED
                    }),
                );

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let can_send = has_target_folder && !state.draft.trim().is_empty();
                    let send_clicked = ui
                        .add_enabled(
                            can_send,
                            egui::Button::new(RichText::new("发送").size(base_font_px).strong())
                                .fill(WarmPaperPalette::ACCENT_SOFT),
                        )
                        .clicked();

                    if (send_clicked || plain_enter || cmd_enter) && can_send {
                        let text = state.draft.trim().to_string();
                        state.draft.clear();
                        actions.push(ComposerAction::SendPrompt(text));
                    }

                    if is_streaming {
                        if let Some(conn_id) = active_connection_id {
                            if ui
                                .button(
                                    RichText::new("停止生成")
                                        .size(base_font_px)
                                        .color(WarmPaperPalette::ERROR),
                                )
                                .clicked()
                            {
                                actions.push(ComposerAction::CancelTurn(conn_id.to_string()));
                            }
                        }
                    }
                });
            });
        });

    actions
}
