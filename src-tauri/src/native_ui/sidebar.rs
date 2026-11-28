//! Left sidebar implementing all `bc` branch customizations:
//! - Mode toggle: `按目录` (Folders) / `最近对话` (Recent)
//! - Single-click to open conversation, double-click title to rename inline
//! - 2-letter model badge (`H4`, `Op`, `Cx`, ...) + 2-character Chinese folder badge
//! - Star focus (`★`), Pin section (`置顶`), Hide from Recent (`不显示`)
//! - Pending-review status dot (`●`) & live in-progress indicator
//! - Mandatory >=2 Hanzi alias dialog when opening a new folder

use std::collections::{HashMap, HashSet};

use egui::{Align, Color32, Layout, RichText, CornerRadius, Sense, Stroke, Ui};

use crate::models::agent::AgentType;
use crate::models::conversation::DbConversationSummary;
use crate::models::folder::FolderDetail;
use crate::native_ui::badges::{
    agent_display_name, contains_at_least_two_hanzi, folder_badge_chars, model_badge,
};
use crate::native_ui::theme::{badge_color_for_folder, WarmPaperPalette};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarMode {
    Recent,
    Folders,
}

#[derive(Debug, Clone)]
pub enum SidebarAction {
    OpenConversation(i32),
    CreateConversation {
        folder_id: i32,
        agent_type: AgentType,
    },
    OpenFolderWithAlias {
        path: String,
        alias: String,
        default_agent: Option<AgentType>,
    },
    TogglePin {
        conversation_id: i32,
        pinned: bool,
    },
    ToggleStar {
        conversation_id: i32,
        starred: bool,
    },
    ToggleHidden {
        conversation_id: i32,
        hidden: bool,
    },
    RenameConversation {
        conversation_id: i32,
        title: String,
    },
    MarkCompleted(i32),
    DeleteConversation(i32),
    ImportLocalHistory,
}

pub struct SidebarState {
    pub mode: SidebarMode,
    pub search_query: String,
    pub only_starred: bool,
    pub show_hidden_in_recent: bool,
    pub collapsed_folders: HashSet<i32>,
    pub renaming_conv_id: Option<i32>,
    pub rename_buffer: String,
    pub new_folder_modal_open: bool,
    pub new_folder_path: String,
    pub new_folder_alias: String,
    pub new_folder_error: Option<String>,
}

impl Default for SidebarState {
    fn default() -> Self {
        Self {
            mode: SidebarMode::Recent,
            search_query: String::new(),
            only_starred: false,
            show_hidden_in_recent: false,
            collapsed_folders: HashSet::new(),
            renaming_conv_id: None,
            rename_buffer: String::new(),
            new_folder_modal_open: false,
            new_folder_path: String::new(),
            new_folder_alias: String::new(),
            new_folder_error: None,
        }
    }
}

pub fn render_sidebar(
    ui: &mut Ui,
    state: &mut SidebarState,
    folders: &[FolderDetail],
    conversations: &[DbConversationSummary],
    active_conversation_id: Option<i32>,
    default_agent: AgentType,
    base_font_px: f32,
) -> Vec<SidebarAction> {
    let mut actions = Vec::new();
    let folder_map: HashMap<i32, &FolderDetail> = folders.iter().map(|f| (f.id, f)).collect();
    let aux_px = (base_font_px - 2.0).max(15.5);

    // Top controls: mode toggle + action buttons
    ui.horizontal(|ui| {
        if ui
            .selectable_label(
                state.mode == SidebarMode::Recent,
                RichText::new("最近对话").size(aux_px).strong(),
            )
            .clicked()
        {
            state.mode = SidebarMode::Recent;
        }
        if ui
            .selectable_label(
                state.mode == SidebarMode::Folders,
                RichText::new("按目录").size(aux_px).strong(),
            )
            .clicked()
        {
            state.mode = SidebarMode::Folders;
        }
    });

    ui.add_space(4.0);

    // Search + filters
    ui.horizontal(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.search_query)
                .desired_width(ui.available_width() - 78.0)
                .hint_text("搜索对话或目录…"),
        );
        if ui
            .selectable_label(state.only_starred, RichText::new("★").size(base_font_px))
            .on_hover_text("仅看关注对话")
            .clicked()
        {
            state.only_starred = !state.only_starred;
        }
        if state.mode == SidebarMode::Recent
            && ui
                .selectable_label(
                    state.show_hidden_in_recent,
                    RichText::new("隐").size(aux_px),
                )
                .on_hover_text("在“最近”中显示已隐藏条目")
                .clicked()
        {
            state.show_hidden_in_recent = !state.show_hidden_in_recent;
        }
    });

    ui.horizontal(|ui| {
        if ui
            .button(RichText::new("+ 打开目录").size(aux_px))
            .clicked()
        {
            if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                state.new_folder_path = dir.display().to_string();
                state.new_folder_alias.clear();
                state.new_folder_error = None;
                state.new_folder_modal_open = true;
            }
        }
        if ui
            .button(RichText::new("导入本地会话").size(aux_px))
            .on_hover_text("扫描并导入 Antigravity / Claude / Codex / Cursor 等历史")
            .clicked()
        {
            actions.push(SidebarAction::ImportLocalHistory);
        }
    });

    ui.separator();

    let query = state.search_query.trim().to_ascii_lowercase();
    let only_starred = state.only_starred;
    let show_hidden_in_recent = state.show_hidden_in_recent;
    let matches_filter = |c: &DbConversationSummary, in_recent: bool| -> bool {
        if only_starred && c.starred_at.is_none() {
            return false;
        }
        if in_recent && !show_hidden_in_recent && c.hidden_at.is_some() {
            return false;
        }
        if !query.is_empty() {
            let title_hit = c
                .title
                .as_deref()
                .unwrap_or("")
                .to_ascii_lowercase()
                .contains(&query);
            let folder_hit = folder_map
                .get(&c.folder_id)
                .map(|f| {
                    f.alias
                        .as_deref()
                        .unwrap_or("")
                        .to_ascii_lowercase()
                        .contains(&query)
                        || f.name.to_ascii_lowercase().contains(&query)
                })
                .unwrap_or(false);
            return title_hit || folder_hit;
        }
        true
    };

    egui::ScrollArea::vertical()
        .id_salt("codeg_sidebar_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            match state.mode {
                SidebarMode::Recent => {
                    // Pinned section first
                    let mut pinned: Vec<&DbConversationSummary> = conversations
                        .iter()
                        .filter(|c| c.pinned_at.is_some() && matches_filter(c, true))
                        .collect();
                    pinned.sort_by(|a, b| b.pinned_at.cmp(&a.pinned_at));

                    if !pinned.is_empty() {
                        ui.label(
                            RichText::new("置顶")
                                .size(aux_px)
                                .color(WarmPaperPalette::ACCENT)
                                .strong(),
                        );
                        for conv in &pinned {
                            render_conversation_row(
                                ui,
                                state,
                                conv,
                                folder_map.get(&conv.folder_id).copied(),
                                active_conversation_id == Some(conv.id),
                                base_font_px,
                                &mut actions,
                            );
                        }
                        ui.add_space(8.0);
                        ui.label(
                            RichText::new("最近对话")
                                .size(aux_px)
                                .color(WarmPaperPalette::TEXT_SECONDARY)
                                .strong(),
                        );
                    }

                    let mut recent: Vec<&DbConversationSummary> = conversations
                        .iter()
                        .filter(|c| c.pinned_at.is_none() && matches_filter(c, true))
                        .collect();
                    recent.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

                    if recent.is_empty() && pinned.is_empty() {
                        ui.add_space(16.0);
                        ui.label(
                            RichText::new("暂无匹配对话，可点击上方“导入本地会话”或新建目录对话。")
                                .size(aux_px)
                                .color(WarmPaperPalette::TEXT_MUTED),
                        );
                    } else {
                        for conv in recent {
                            render_conversation_row(
                                ui,
                                state,
                                conv,
                                folder_map.get(&conv.folder_id).copied(),
                                active_conversation_id == Some(conv.id),
                                base_font_px,
                                &mut actions,
                            );
                        }
                    }
                }
                SidebarMode::Folders => {
                    let mut folder_convs: HashMap<i32, Vec<&DbConversationSummary>> =
                        HashMap::new();
                    for conv in conversations {
                        if matches_filter(conv, false) {
                            folder_convs.entry(conv.folder_id).or_default().push(conv);
                        }
                    }

                    let mut ordered_folders: Vec<&FolderDetail> = folders
                        .iter()
                        .filter(|f| f.kind != crate::db::entities::folder::FolderKind::Chat)
                        .collect();
                    ordered_folders.sort_by(|a, b| {
                        let a_latest = folder_convs
                            .get(&a.id)
                            .and_then(|v| v.iter().map(|c| c.updated_at).max())
                            .unwrap_or(a.last_opened_at);
                        let b_latest = folder_convs
                            .get(&b.id)
                            .and_then(|v| v.iter().map(|c| c.updated_at).max())
                            .unwrap_or(b.last_opened_at);
                        b_latest.cmp(&a_latest)
                    });

                    for folder in ordered_folders {
                        let empty_vec = Vec::new();
                        let list = folder_convs.get(&folder.id).unwrap_or(&empty_vec);
                        if !query.is_empty()
                            && list.is_empty()
                            && !folder
                                .alias
                                .as_deref()
                                .unwrap_or("")
                                .to_ascii_lowercase()
                                .contains(&query)
                            && !folder.name.to_ascii_lowercase().contains(&query)
                        {
                            continue;
                        }

                        let collapsed = state.collapsed_folders.contains(&folder.id);
                        let badge_text =
                            folder_badge_chars(folder.alias.as_deref(), &folder.name);
                        let badge_bg = badge_color_for_folder(&folder.color);
                        let display_label = match folder.alias.as_deref().map(str::trim) {
                            Some(a) if !a.is_empty() => format!("{a} [{}]", folder.name),
                            _ => folder.name.clone(),
                        };

                        ui.horizontal(|ui| {
                            let arrow = if collapsed { "▶" } else { "▼" };
                            if ui
                                .button(RichText::new(arrow).size(aux_px))
                                .clicked()
                            {
                                if collapsed {
                                    state.collapsed_folders.remove(&folder.id);
                                } else {
                                    state.collapsed_folders.insert(folder.id);
                                }
                            }
                            draw_pill_badge(ui, &badge_text, badge_bg, aux_px);
                            let folder_btn = ui.add(
                                egui::Label::new(
                                    RichText::new(display_label)
                                        .size(aux_px)
                                        .strong()
                                        .color(WarmPaperPalette::TEXT_PRIMARY),
                                )
                                .sense(Sense::click()),
                            );
                            if folder_btn.clicked() {
                                if collapsed {
                                    state.collapsed_folders.remove(&folder.id);
                                } else {
                                    state.collapsed_folders.insert(folder.id);
                                }
                            }
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui
                                    .button(RichText::new("+").size(aux_px).strong())
                                    .on_hover_text("在此目录新建对话")
                                    .clicked()
                                {
                                    actions.push(SidebarAction::CreateConversation {
                                        folder_id: folder.id,
                                        agent_type: folder
                                            .default_agent_type
                                            .unwrap_or(default_agent),
                                    });
                                }
                            });
                        });

                        if !collapsed {
                            let mut sorted_list = list.clone();
                            sorted_list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                            for conv in sorted_list {
                                render_conversation_row(
                                    ui,
                                    state,
                                    conv,
                                    None,
                                    active_conversation_id == Some(conv.id),
                                    base_font_px,
                                    &mut actions,
                                );
                            }
                        }
                        ui.add_space(6.0);
                    }
                }
            }
        });

    // Mandatory >= 2 Hanzi folder alias modal
    if state.new_folder_modal_open {
        render_new_folder_modal(ui.ctx(), state, &mut actions, base_font_px);
    }

    actions
}

fn render_conversation_row(
    ui: &mut Ui,
    state: &mut SidebarState,
    conv: &DbConversationSummary,
    folder: Option<&FolderDetail>,
    is_active: bool,
    base_font_px: f32,
    actions: &mut Vec<SidebarAction>,
) {
    let aux_px = (base_font_px - 2.5).max(15.5);
    let fill = if is_active {
        WarmPaperPalette::BG_SELECTED
    } else {
        WarmPaperPalette::BG_CARD
    };
    let stroke = if is_active {
        Stroke::new(1.5_f32, WarmPaperPalette::ACCENT)
    } else {
        Stroke::new(1.0_f32, WarmPaperPalette::BORDER)
    };

    egui::Frame::NONE
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            // Inline rename input mode
            if state.renaming_conv_id == Some(conv.id) {
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut state.rename_buffer)
                            .desired_width(ui.available_width() - 60.0),
                    );
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
                        || ui.button(RichText::new("定").size(aux_px)).clicked()
                    {
                        let trimmed = state.rename_buffer.trim().to_string();
                        if !trimmed.is_empty() {
                            actions.push(SidebarAction::RenameConversation {
                                conversation_id: conv.id,
                                title: trimmed,
                            });
                        }
                        state.renaming_conv_id = None;
                    }
                });
                return;
            }

            ui.horizontal(|ui| {
                // Status dot
                let status_dot = match conv.status.as_str() {
                    "in_progress" => Some(("●", WarmPaperPalette::IN_PROGRESS, "运行中")),
                    "pending_review" => Some(("●", WarmPaperPalette::PENDING_REVIEW, "待查看")),
                    "completed" => Some(("●", WarmPaperPalette::SUCCESS, "已完成")),
                    _ => None,
                };
                if let Some((sym, color, tip)) = status_dot {
                    ui.label(RichText::new(sym).size(aux_px).color(color))
                        .on_hover_text(tip);
                }

                // 2-character folder badge (in Recent mode) + 2-letter model badge
                if let Some(f) = folder {
                    let f_badge = folder_badge_chars(f.alias.as_deref(), &f.name);
                    draw_pill_badge(ui, &f_badge, badge_color_for_folder(&f.color), aux_px);
                }
                let (m_code, m_color) = model_badge(conv.model.as_deref(), conv.agent_type);
                draw_pill_badge(ui, m_code, m_color, aux_px).on_hover_text(format!(
                    "{} · {}",
                    agent_display_name(conv.agent_type),
                    conv.model.as_deref().unwrap_or("默认模型")
                ));

                // Title (single click opens, double click renames inline)
                let raw_title = conv
                    .title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("新对话");
                let title_resp = ui.add(
                    egui::Label::new(
                        RichText::new(raw_title)
                            .size(base_font_px - 1.0)
                            .color(WarmPaperPalette::TEXT_PRIMARY),
                    )
                    .truncate()
                    .sense(Sense::click()),
                );
                if title_resp.double_clicked() {
                    state.renaming_conv_id = Some(conv.id);
                    state.rename_buffer = raw_title.to_string();
                } else if title_resp.clicked() {
                    actions.push(SidebarAction::OpenConversation(conv.id));
                }

                // Star button right-aligned
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let is_starred = conv.starred_at.is_some();
                    let star_color = if is_starred {
                        WarmPaperPalette::STAR_AMBER
                    } else {
                        WarmPaperPalette::TEXT_MUTED
                    };
                    if ui
                        .add(
                            egui::Label::new(
                                RichText::new(if is_starred { "★" } else { "☆" })
                                    .size(base_font_px - 1.0)
                                    .color(star_color),
                            )
                            .sense(Sense::click()),
                        )
                        .on_hover_text("关注 (不重排)")
                        .clicked()
                    {
                        actions.push(SidebarAction::ToggleStar {
                            conversation_id: conv.id,
                            starred: !is_starred,
                        });
                    }
                });
            })
            .response
            .context_menu(|ui| {
                if ui.button(RichText::new("打开对话").size(aux_px)).clicked() {
                    actions.push(SidebarAction::OpenConversation(conv.id));
                    ui.close_menu();
                }
                if ui.button(RichText::new("重命名").size(aux_px)).clicked() {
                    state.renaming_conv_id = Some(conv.id);
                    state.rename_buffer = conv.title.clone().unwrap_or_default();
                    ui.close_menu();
                }
                let pinned = conv.pinned_at.is_some();
                if ui
                    .button(RichText::new(if pinned { "取消置顶" } else { "置顶" }).size(aux_px))
                    .clicked()
                {
                    actions.push(SidebarAction::TogglePin {
                        conversation_id: conv.id,
                        pinned: !pinned,
                    });
                    ui.close_menu();
                }
                let hidden = conv.hidden_at.is_some();
                if ui
                    .button(
                        RichText::new(if hidden {
                            "在最近列表恢复显示"
                        } else {
                            "在最近列表不显示"
                        })
                        .size(aux_px),
                    )
                    .clicked()
                {
                    actions.push(SidebarAction::ToggleHidden {
                        conversation_id: conv.id,
                        hidden: !hidden,
                    });
                    ui.close_menu();
                }
                if conv.status == "pending_review"
                    && ui
                        .button(RichText::new("标为已完成").size(aux_px))
                        .clicked()
                {
                    actions.push(SidebarAction::MarkCompleted(conv.id));
                    ui.close_menu();
                }
                ui.separator();
                if ui
                    .button(
                        RichText::new("删除对话")
                            .size(aux_px)
                            .color(WarmPaperPalette::ERROR),
                    )
                    .clicked()
                {
                    actions.push(SidebarAction::DeleteConversation(conv.id));
                    ui.close_menu();
                }
            });
        });
}

fn draw_pill_badge(ui: &mut Ui, text: &str, color: Color32, font_px: f32) -> egui::Response {
    egui::Frame::NONE
        .fill(color)
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(5, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(text)
                    .size((font_px - 1.0).max(15.5))
                    .color(WarmPaperPalette::BG_CARD)
                    .strong(),
            );
        })
        .response
}

fn render_new_folder_modal(
    ctx: &egui::Context,
    state: &mut SidebarState,
    actions: &mut Vec<SidebarAction>,
    base_font_px: f32,
) {
    let mut open = state.new_folder_modal_open;
    egui::Window::new("打开项目目录（必填 2 汉字别名）")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            ui.label(
                RichText::new(format!("路径: {}", state.new_folder_path))
                    .size((base_font_px - 2.0).max(15.5))
                    .color(WarmPaperPalette::TEXT_SECONDARY),
            );
            ui.add_space(6.0);
            ui.label(
                RichText::new("中文别名 (至少 2 个汉字，将用于 2 字文件夹徽章):")
                    .size(base_font_px),
            );
            ui.text_edit_singleline(&mut state.new_folder_alias);
            if let Some(err) = &state.new_folder_error {
                ui.label(
                    RichText::new(err)
                        .size((base_font_px - 2.0).max(15.5))
                        .color(WarmPaperPalette::ERROR),
                );
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.button(RichText::new("确定打开").size(base_font_px)).clicked() {
                    let alias = state.new_folder_alias.trim().to_string();
                    if !contains_at_least_two_hanzi(&alias) {
                        state.new_folder_error =
                            Some("规范要求：目录别名至少包含 2 个中文汉字".to_string());
                    } else {
                        actions.push(SidebarAction::OpenFolderWithAlias {
                            path: state.new_folder_path.clone(),
                            alias,
                            default_agent: Some(AgentType::Antigravity),
                        });
                        state.new_folder_modal_open = false;
                    }
                }
                if ui.button(RichText::new("取消").size(base_font_px)).clicked() {
                    state.new_folder_modal_open = false;
                }
            });
        });
    if !open {
        state.new_folder_modal_open = false;
    }
}
