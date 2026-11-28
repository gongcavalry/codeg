//! Pure Rust native GUI (`eframe` / `egui`) for CodeG1.
//!
//! No WebView, no React, no DOM reflows. Built around viewport-virtualized
//! rendering and an eye-care warm paper palette.

pub mod backend_bridge;
pub mod badges;
pub mod composer;
pub mod message_list;
pub mod sidebar;
pub mod theme;

use std::path::PathBuf;
use std::time::Instant;

use egui::{Align, CornerRadius, Key, Layout, RichText, Stroke};

use crate::acp::session_state::{LiveContentBlock, LiveSessionSnapshot, ToolCallOutput};
use crate::acp::types::{AcpAgentInfo, AcpEvent, SessionConfigOptionInfo, SessionModeStateInfo};
use crate::models::conversation::{DbConversationDetail, DbConversationSummary};
use crate::models::folder::FolderDetail;
use crate::models::message::{ContentBlock, MessageTurn, TurnRole};
use crate::native_ui::backend_bridge::{
    extract_model_option, BackendBridge, PendingPermissionCard, PendingQuestionCard, UiCommand,
    UiUpdate,
};
use crate::native_ui::badges::{
    agent_display_name, folder_badge_chars, format_plain_duration, format_plain_tokens,
    model_badge,
};
use crate::native_ui::composer::{render_composer, ComposerAction, ComposerState};
use crate::native_ui::message_list::{
    render_message_feed, LiveTurnBuffer, MessageListAction, MessageViewportState,
};
use crate::native_ui::sidebar::{render_sidebar, SidebarAction, SidebarState};
use crate::native_ui::theme::{
    apply_theme, badge_color_for_folder, setup_fonts, WarmPaperPalette, DEFAULT_BASE_FONT_PX,
    MAX_BASE_FONT_PX, MIN_BASE_FONT_PX,
};

pub struct CodegNativeApp {
    bridge: BackendBridge,
    data_dir: PathBuf,
    base_font_px: f32,

    folders: Vec<FolderDetail>,
    conversations: Vec<DbConversationSummary>,
    agents: Vec<AcpAgentInfo>,

    active_conversation_id: Option<i32>,
    active_folder_id: Option<i32>,
    active_detail: Option<DbConversationDetail>,

    active_connection_id: Option<String>,
    live_config_options: Vec<SessionConfigOptionInfo>,
    live_modes: Option<SessionModeStateInfo>,
    live_usage: Option<(u64, u64)>,
    live_turn: LiveTurnBuffer,
    pending_permission: Option<PendingPermissionCard>,
    pending_question: Option<PendingQuestionCard>,

    sidebar: SidebarState,
    viewport: MessageViewportState,
    composer: ComposerState,

    header_renaming: bool,
    header_rename_buf: String,

    banner_message: Option<(String, bool, Instant)>,
    auto_smoke_exit_secs: Option<f64>,
    started_at: Instant,
}

impl CodegNativeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        data_dir: PathBuf,
        auto_smoke_exit_secs: Option<f64>,
    ) -> Self {
        setup_fonts(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, DEFAULT_BASE_FONT_PX);

        let bridge = BackendBridge::start(cc.egui_ctx.clone(), data_dir.clone())
            .expect("failed to start native backend bridge");

        Self {
            bridge,
            data_dir,
            base_font_px: DEFAULT_BASE_FONT_PX,
            folders: Vec::new(),
            conversations: Vec::new(),
            agents: Vec::new(),
            active_conversation_id: None,
            active_folder_id: None,
            active_detail: None,
            active_connection_id: None,
            live_config_options: Vec::new(),
            live_modes: None,
            live_usage: None,
            live_turn: LiveTurnBuffer::default(),
            pending_permission: None,
            pending_question: None,
            sidebar: SidebarState::default(),
            viewport: MessageViewportState::default(),
            composer: ComposerState::default(),
            header_renaming: false,
            header_rename_buf: String::new(),
            banner_message: Some(("正在初始化本地引擎与会话列表…".to_string(), false, Instant::now())),
            auto_smoke_exit_secs,
            started_at: Instant::now(),
        }
    }

    fn set_banner(&mut self, msg: impl Into<String>, is_err: bool) {
        self.banner_message = Some((msg.into(), is_err, Instant::now()));
    }

    fn adjust_font(&mut self, ctx: &egui::Context, delta: f32, reset: bool) {
        if reset {
            self.base_font_px = DEFAULT_BASE_FONT_PX;
        } else {
            self.base_font_px =
                (self.base_font_px + delta).clamp(MIN_BASE_FONT_PX, MAX_BASE_FONT_PX);
        }
        apply_theme(ctx, self.base_font_px);
        self.viewport.mark_dirty();
    }

    fn active_folder(&self) -> Option<&FolderDetail> {
        let fid = self
            .active_folder_id
            .or_else(|| self.active_detail.as_ref().map(|d| d.summary.folder_id))?;
        self.folders.iter().find(|f| f.id == fid)
    }

    fn apply_snapshot(&mut self, snap: LiveSessionSnapshot) {
        self.live_modes = snap.modes;
        self.live_config_options = snap.config_options.unwrap_or_default();
        if let Some((_, cur, _)) = extract_model_option(&self.live_config_options) {
            self.composer.preferred_model = Some(cur.clone());
            self.live_turn.model_name = Some(cur);
        }
        if let Some(u) = snap.usage {
            self.live_usage = Some((u.used, u.size));
        }
        if let Some(perm) = snap.pending_permission {
            self.pending_permission = Some(permission_card_from_json(
                snap.connection_id.clone(),
                perm.request_id,
                &perm.tool_call,
                perm.options,
                perm.queued,
            ));
        } else {
            self.pending_permission = None;
        }
        if let Some(q) = snap.pending_question {
            self.pending_question = Some(PendingQuestionCard::new(
                snap.connection_id.clone(),
                q.question_id,
                q.questions,
            ));
        } else {
            self.pending_question = None;
        }

        // Recover any mid-turn streaming blocks
        if let Some(live_msg) = snap.live_message {
            self.live_turn.reset();
            self.live_turn.active = true;
            for b in live_msg.content {
                match b {
                    LiveContentBlock::Text { text, .. } => self.live_turn.push_text(&text),
                    LiveContentBlock::Thinking { text, .. } => self.live_turn.push_thinking(&text),
                    LiveContentBlock::ToolCallRef { tool_call_id } => {
                        if let Some(tc) = snap
                            .active_tool_calls
                            .iter()
                            .find(|t| t.id == tool_call_id)
                        {
                            let out = tc.output.as_ref().map(|o| match o {
                                ToolCallOutput::Text { content } => content.clone(),
                                ToolCallOutput::Error { message } => message.clone(),
                                ToolCallOutput::Json { value } => {
                                    serde_json::to_string_pretty(value).unwrap_or_default()
                                }
                            });
                            let inp = tc
                                .input
                                .as_ref()
                                .map(|v| serde_json::to_string_pretty(v).unwrap_or_default());
                            self.live_turn.upsert_tool(
                                tc.id.clone(),
                                Some(tc.label.clone()),
                                Some(format!("{:?}", tc.status).to_ascii_lowercase()),
                                inp,
                                out.or_else(|| tc.content.clone()),
                                false,
                            );
                        }
                    }
                    LiveContentBlock::Plan { .. } => {}
                }
            }
            self.viewport.mark_dirty();
        }
    }

    fn process_updates(&mut self) {
        let updates = self.bridge.drain_updates();
        for upd in updates {
            match upd {
                UiUpdate::InitialReady {
                    data_dir,
                    folders,
                    conversations,
                    agents,
                } => {
                    self.data_dir = data_dir;
                    self.folders = folders;
                    self.conversations = conversations;
                    self.agents = agents;
                    self.set_banner(
                        format!(
                            "已就绪：{} 个目录 · {} 条对话（纯 Rust 原生无 WebView）",
                            self.folders.len(),
                            self.conversations.len()
                        ),
                        false,
                    );
                    if self.active_conversation_id.is_none() {
                        if let Some(first_folder) = self
                            .folders
                            .iter()
                            .find(|f| f.kind != crate::db::entities::folder::FolderKind::Chat)
                        {
                            self.active_folder_id = Some(first_folder.id);
                        }
                        if let Some(first_conv) = self.conversations.first() {
                            self.active_conversation_id = Some(first_conv.id);
                            self.bridge.send(UiCommand::OpenConversation {
                                conversation_id: first_conv.id,
                                mark_reviewed: false,
                            });
                        }
                    }
                }
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                } => {
                    self.folders = folders;
                    self.conversations = conversations;
                    if let Some(active_id) = self.active_conversation_id {
                        if let Some(updated_sum) =
                            self.conversations.iter().find(|c| c.id == active_id)
                        {
                            if let Some(detail) = &mut self.active_detail {
                                detail.summary = updated_sum.clone();
                            }
                        }
                    }
                }
                UiUpdate::ConversationLoaded {
                    detail,
                    live_connection_id,
                    snapshot,
                } => {
                    self.active_conversation_id = Some(detail.summary.id);
                    self.active_folder_id = Some(detail.summary.folder_id);
                    self.composer.selected_agent = detail.summary.agent_type;
                    if let Some(m) = &detail.summary.model {
                        self.composer.preferred_model = Some(m.clone());
                    }
                    self.active_connection_id = live_connection_id;
                    self.live_turn.reset();
                    self.live_config_options.clear();
                    self.live_modes = None;
                    self.pending_permission = None;
                    self.pending_question = None;
                    self.active_detail = Some(*detail);
                    self.header_renaming = false;
                    if let Some(snap) = snapshot {
                        self.apply_snapshot(*snap);
                    }
                    self.viewport.mark_dirty();
                    self.viewport.scroll_to_bottom();
                }
                UiUpdate::ConversationCreated {
                    conversation_id,
                    folder_id,
                    agent_type,
                } => {
                    self.active_conversation_id = Some(conversation_id);
                    self.active_folder_id = Some(folder_id);
                    self.composer.selected_agent = agent_type;
                    self.active_connection_id = None;
                    self.live_turn.reset();
                    self.bridge.send(UiCommand::OpenConversation {
                        conversation_id,
                        mark_reviewed: false,
                    });
                }
                UiUpdate::FolderOpened {
                    folder,
                    imported_count,
                } => {
                    self.active_folder_id = Some(folder.id);
                    self.set_banner(
                        format!(
                            "已打开目录「{}」并导入 {} 条历史对话",
                            folder.alias.as_deref().unwrap_or(&folder.name),
                            imported_count
                        ),
                        false,
                    );
                }
                UiUpdate::ConnectionEstablished {
                    conversation_id,
                    folder_id,
                    agent_type,
                    connection_id,
                    snapshot,
                } => {
                    let same_conv = conversation_id.is_none()
                        || conversation_id == self.active_conversation_id
                        || self.active_folder_id == Some(folder_id);
                    if same_conv {
                        self.active_connection_id = Some(connection_id);
                        self.composer.selected_agent = agent_type;
                        if let Some(snap) = snapshot {
                            self.apply_snapshot(*snap);
                        }
                    }
                }
                UiUpdate::AcpEnvelope(env) => {
                    let for_active = self.active_connection_id.as_deref()
                        == Some(env.connection_id.as_str());
                    match &env.payload {
                        AcpEvent::ConversationLinked {
                            conversation_id,
                            folder_id,
                            ..
                        } => {
                            if self.active_conversation_id.is_none()
                                && self.active_folder_id == Some(*folder_id)
                            {
                                self.active_conversation_id = Some(*conversation_id);
                                self.active_connection_id = Some(env.connection_id.clone());
                            }
                        }
                        AcpEvent::ContentDelta {
                            text,
                            parent_tool_use_id,
                        } => {
                            if for_active && parent_tool_use_id.is_none() {
                                self.live_turn.push_text(text);
                                self.viewport.mark_dirty();
                            }
                        }
                        AcpEvent::Thinking {
                            text,
                            parent_tool_use_id,
                        } => {
                            if for_active && parent_tool_use_id.is_none() {
                                self.live_turn.push_thinking(text);
                                self.viewport.mark_dirty();
                            }
                        }
                        AcpEvent::ToolCall {
                            tool_call_id,
                            title,
                            status,
                            raw_input,
                            raw_output,
                            content,
                            ..
                        } => {
                            if for_active {
                                self.live_turn.upsert_tool(
                                    tool_call_id.clone(),
                                    Some(title.clone()),
                                    Some(status.clone()),
                                    raw_input.clone(),
                                    raw_output.clone().or_else(|| content.clone()),
                                    false,
                                );
                                self.viewport.mark_dirty();
                            }
                        }
                        AcpEvent::ToolCallUpdate {
                            tool_call_id,
                            title,
                            status,
                            raw_input,
                            raw_output,
                            raw_output_append,
                            content,
                            ..
                        } => {
                            if for_active {
                                self.live_turn.upsert_tool(
                                    tool_call_id.clone(),
                                    title.clone(),
                                    status.clone(),
                                    raw_input.clone(),
                                    raw_output.clone().or_else(|| content.clone()),
                                    raw_output_append.unwrap_or(false),
                                );
                                self.viewport.mark_dirty();
                            }
                        }
                        AcpEvent::SessionConfigOptions { config_options } => {
                            if for_active {
                                self.live_config_options = config_options.clone();
                                if let Some((_, cur, _)) =
                                    extract_model_option(&self.live_config_options)
                                {
                                    self.composer.preferred_model = Some(cur.clone());
                                    self.live_turn.model_name = Some(cur);
                                }
                            }
                        }
                        AcpEvent::SessionModes { modes } => {
                            if for_active {
                                self.live_modes = Some(modes.clone());
                            }
                        }
                        AcpEvent::ModeChanged { mode_id } => {
                            if for_active {
                                if let Some(m) = &mut self.live_modes {
                                    m.current_mode_id = mode_id.clone();
                                }
                            }
                        }
                        AcpEvent::UsageUpdate { used, size } => {
                            if for_active {
                                self.live_usage = Some((*used, *size));
                            }
                        }
                        AcpEvent::PermissionRequest {
                            request_id,
                            tool_call,
                            options,
                            queued,
                        } => {
                            if for_active {
                                self.pending_permission = Some(permission_card_from_json(
                                    env.connection_id.clone(),
                                    request_id.clone(),
                                    tool_call,
                                    options.clone(),
                                    *queued,
                                ));
                            }
                        }
                        AcpEvent::PermissionResolved { .. } => {
                            if for_active {
                                self.pending_permission = None;
                            }
                        }
                        AcpEvent::QuestionRequest {
                            question_id,
                            questions,
                        } => {
                            if for_active {
                                self.pending_question = Some(PendingQuestionCard::new(
                                    env.connection_id.clone(),
                                    question_id.clone(),
                                    questions.clone(),
                                ));
                            }
                        }
                        AcpEvent::QuestionResolved { .. } => {
                            if for_active {
                                self.pending_question = None;
                            }
                        }
                        AcpEvent::TurnComplete { .. } => {
                            if for_active {
                                self.live_turn.reset();
                                if let Some(cid) = self.active_conversation_id {
                                    self.bridge.send(UiCommand::OpenConversation {
                                        conversation_id: cid,
                                        mark_reviewed: false,
                                    });
                                }
                            }
                        }
                        AcpEvent::Error { message, .. } => {
                            if for_active {
                                self.live_turn.error_message = Some(message.clone());
                                self.viewport.mark_dirty();
                            }
                            self.set_banner(format!("Agent 提示: {message}"), true);
                        }
                        _ => {}
                    }
                }
                UiUpdate::ImportSummary {
                    imported,
                    updated,
                    created_folders,
                } => {
                    self.set_banner(
                        format!(
                            "本地历史导入完成：新增 {imported} 条，更新 {updated} 条，新建目录 {created_folders} 个"
                        ),
                        false,
                    );
                }
                UiUpdate::ToastInfo(msg) => self.set_banner(msg, false),
                UiUpdate::ToastError(err) => self.set_banner(err, true),
            }
        }
    }

    fn handle_sidebar_actions(&mut self, actions: Vec<SidebarAction>) {
        for act in actions {
            match act {
                SidebarAction::OpenConversation(id) => {
                    self.active_conversation_id = Some(id);
                    self.bridge.send(UiCommand::OpenConversation {
                        conversation_id: id,
                        mark_reviewed: true,
                    });
                }
                SidebarAction::CreateConversation {
                    folder_id,
                    agent_type,
                } => {
                    self.bridge.send(UiCommand::CreateConversation {
                        folder_id,
                        agent_type,
                        title: None,
                    });
                }
                SidebarAction::OpenFolderWithAlias {
                    path,
                    alias,
                    default_agent,
                } => {
                    self.bridge.send(UiCommand::OpenFolderWithAlias {
                        path,
                        alias,
                        default_agent,
                    });
                }
                SidebarAction::TogglePin {
                    conversation_id,
                    pinned,
                } => {
                    self.bridge.send(UiCommand::TogglePin {
                        conversation_id,
                        pinned,
                    });
                }
                SidebarAction::ToggleStar {
                    conversation_id,
                    starred,
                } => {
                    self.bridge.send(UiCommand::ToggleStar {
                        conversation_id,
                        starred,
                    });
                }
                SidebarAction::ToggleHidden {
                    conversation_id,
                    hidden,
                } => {
                    self.bridge.send(UiCommand::ToggleHidden {
                        conversation_id,
                        hidden,
                    });
                }
                SidebarAction::RenameConversation {
                    conversation_id,
                    title,
                } => {
                    self.bridge.send(UiCommand::RenameConversation {
                        conversation_id,
                        title,
                    });
                }
                SidebarAction::MarkCompleted(conversation_id) => {
                    self.bridge.send(UiCommand::MarkCompleted { conversation_id });
                }
                SidebarAction::DeleteConversation(conversation_id) => {
                    if self.active_conversation_id == Some(conversation_id) {
                        self.active_conversation_id = None;
                        self.active_detail = None;
                        self.active_connection_id = None;
                        self.live_turn.reset();
                        self.viewport.mark_dirty();
                    }
                    self.bridge.send(UiCommand::DeleteConversation { conversation_id });
                }
                SidebarAction::ImportLocalHistory => {
                    self.set_banner("正在扫描本机历史会话（含 Antigravity 双目录）…", false);
                    self.bridge.send(UiCommand::ImportOpenFoldersAndScan);
                }
            }
        }
    }

    fn handle_composer_actions(&mut self, actions: Vec<ComposerAction>) {
        for act in actions {
            match act {
                ComposerAction::SendPrompt(text) => {
                    let Some(folder) = self.active_folder().cloned() else {
                        self.set_banner("请先选择或打开一个项目目录", true);
                        continue;
                    };
                    let agent_type = self
                        .active_detail
                        .as_ref()
                        .map(|d| d.summary.agent_type)
                        .unwrap_or(self.composer.selected_agent);
                    let ext_id = self
                        .active_detail
                        .as_ref()
                        .and_then(|d| d.summary.external_id.clone());

                    // Optimistic user turn append so UI responds instantaneously
                    if let Some(detail) = &mut self.active_detail {
                        detail.turns.push(MessageTurn {
                            id: format!("optimistic-{}", uuid::Uuid::new_v4()),
                            role: TurnRole::User,
                            blocks: vec![ContentBlock::Text { text: text.clone() }],
                            timestamp: chrono::Utc::now(),
                            usage: None,
                            duration_ms: None,
                            model: None,
                            completed_at: None,
                            agent_message_id: None,
                        });
                    }
                    self.live_turn.reset();
                    self.live_turn.active = true;
                    self.live_turn.model_name = self.composer.preferred_model.clone();
                    self.viewport.mark_dirty();
                    self.viewport.scroll_to_bottom();

                    self.bridge.send(UiCommand::SendPrompt {
                        conversation_id: self.active_conversation_id,
                        folder_id: folder.id,
                        agent_type,
                        working_dir: folder.path,
                        external_session_id: ext_id,
                        connection_id: self.active_connection_id.clone(),
                        text,
                        preferred_model: self.composer.preferred_model.clone(),
                        client_message_id: format!("native-{}", uuid::Uuid::new_v4()),
                    });
                }
                ComposerAction::ChangeAgent(at) => {
                    if let Some(detail) = &self.active_detail {
                        if detail.summary.agent_type != at {
                            // Switch agent for a fresh conversation under same folder
                            let fid = detail.summary.folder_id;
                            self.bridge.send(UiCommand::CreateConversation {
                                folder_id: fid,
                                agent_type: at,
                                title: None,
                            });
                        }
                    }
                }
                ComposerAction::ChangeModel {
                    connection_id,
                    config_id,
                    value_id,
                } => {
                    self.bridge.send(UiCommand::SetConfigOption {
                        connection_id,
                        config_id,
                        value_id,
                    });
                }
                ComposerAction::ChangeMode {
                    connection_id,
                    mode_id,
                } => {
                    self.bridge.send(UiCommand::SetMode {
                        connection_id,
                        mode_id,
                    });
                }
                ComposerAction::CancelTurn(connection_id) => {
                    self.bridge.send(UiCommand::CancelTurn { connection_id });
                }
            }
        }
    }
}

impl eframe::App for CodegNativeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.process_updates();

        if let Some(secs) = self.auto_smoke_exit_secs {
            if self.started_at.elapsed().as_secs_f64() >= secs {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }

        // Global zoom shortcuts: Cmd+= / Cmd+- / Cmd+0
        let mut zoom_delta = 0.0f32;
        let mut zoom_reset = false;
        ctx.input(|i| {
            if i.modifiers.command {
                if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
                    zoom_delta = 1.5;
                } else if i.key_pressed(Key::Minus) {
                    zoom_delta = -1.5;
                } else if i.key_pressed(Key::Num0) {
                    zoom_reset = true;
                }
            }
        });
        if zoom_reset || zoom_delta.abs() > 0.1 {
            self.adjust_font(ctx, zoom_delta, zoom_reset);
        }

        // Left sidebar panel
        let mut sidebar_actions = Vec::new();
        egui::SidePanel::left("codeg_left_sidebar")
            .default_width(340.0)
            .min_width(270.0)
            .max_width(480.0)
            .frame(
                egui::Frame::NONE
                    .fill(WarmPaperPalette::BG_SIDEBAR)
                    .inner_margin(egui::Margin::same(12))
                    .stroke(Stroke::new(1.0_f32, WarmPaperPalette::BORDER)),
            )
            .show(ctx, |ui| {
                sidebar_actions = render_sidebar(
                    ui,
                    &mut self.sidebar,
                    &self.folders,
                    &self.conversations,
                    self.active_conversation_id,
                    self.composer.selected_agent,
                    self.base_font_px,
                );
            });
        self.handle_sidebar_actions(sidebar_actions);

        // Main center workspace (NO top tab bar)
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(WarmPaperPalette::BG_PAPER)
                    .inner_margin(egui::Margin::same(14)),
            )
            .show(ctx, |ui| {
                let aux_px = (self.base_font_px - 2.0).max(15.5);

                // Compact header bar: folder badge + inline double-click editable title + plain stats + font zoom
                egui::Frame::NONE
                    .fill(WarmPaperPalette::BG_CARD)
                    .stroke(Stroke::new(1.0_f32, WarmPaperPalette::BORDER))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(egui::Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(folder) = self.active_folder() {
                                let badge = folder_badge_chars(folder.alias.as_deref(), &folder.name);
                                let bg = badge_color_for_folder(&folder.color);
                                egui::Frame::NONE
                                    .fill(bg)
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::symmetric(7, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(badge)
                                                .size(aux_px)
                                                .color(WarmPaperPalette::BG_CARD)
                                                .strong(),
                                        );
                                    });
                            }

                            if let Some(detail) = &self.active_detail {
                                let title_str = detail
                                    .summary
                                    .title
                                    .as_deref()
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("新对话");

                                if self.header_renaming {
                                    let resp = ui.add(
                                        egui::TextEdit::singleline(&mut self.header_rename_buf)
                                            .desired_width(320.0),
                                    );
                                    if (resp.lost_focus()
                                        && ui.input(|i| i.key_pressed(Key::Enter)))
                                        || ui.button(RichText::new("保存").size(aux_px)).clicked()
                                    {
                                        let trimmed = self.header_rename_buf.trim().to_string();
                                        if !trimmed.is_empty() {
                                            self.bridge.send(UiCommand::RenameConversation {
                                                conversation_id: detail.summary.id,
                                                title: trimmed,
                                            });
                                        }
                                        self.header_renaming = false;
                                    }
                                } else {
                                    let lbl = ui.add(
                                        egui::Label::new(
                                            RichText::new(title_str)
                                                .size(self.base_font_px + 1.0)
                                                .strong(),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                    );
                                    if lbl.double_clicked() {
                                        self.header_renaming = true;
                                        self.header_rename_buf = title_str.to_string();
                                    }
                                }

                                let (m_code, m_col) = model_badge(
                                    detail.summary.model.as_deref(),
                                    detail.summary.agent_type,
                                );
                                egui::Frame::NONE
                                    .fill(m_col)
                                    .corner_radius(CornerRadius::same(6))
                                    .inner_margin(egui::Margin::symmetric(6, 2))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(m_code)
                                                .size(aux_px)
                                                .color(WarmPaperPalette::BG_CARD)
                                                .strong(),
                                        );
                                    });
                            } else {
                                ui.label(
                                    RichText::new("CodeG1 · 护眼原生工作台")
                                        .size(self.base_font_px + 1.0)
                                        .strong(),
                                );
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.button(RichText::new("A+").size(aux_px)).clicked() {
                                    self.adjust_font(ctx, 1.5, false);
                                }
                                if ui
                                    .button(
                                        RichText::new(format!("{}px", self.base_font_px as i32))
                                            .size(aux_px),
                                    )
                                    .on_hover_text("恢复默认 19px 字号 (Cmd+0)")
                                    .clicked()
                                {
                                    self.adjust_font(ctx, 0.0, true);
                                }
                                if ui.button(RichText::new("A-").size(aux_px)).clicked() {
                                    self.adjust_font(ctx, -1.5, false);
                                }

                                if let Some(folder) = self.active_folder().cloned() {
                                    if ui
                                        .button(RichText::new("+ 新对话").size(aux_px).strong())
                                        .clicked()
                                    {
                                        self.bridge.send(UiCommand::CreateConversation {
                                            folder_id: folder.id,
                                            agent_type: self.composer.selected_agent,
                                            title: None,
                                        });
                                    }
                                }
                            });
                        });

                        // Second line: Plain-language stats bar + banner
                        ui.add_space(4.0);
                        ui.horizontal_wrapped(|ui| {
                            if let Some(detail) = &self.active_detail {
                                let stats_str = format_plain_session_stats(
                                    detail,
                                    self.live_usage,
                                );
                                ui.label(
                                    RichText::new(stats_str)
                                        .size(aux_px)
                                        .color(WarmPaperPalette::TEXT_SECONDARY),
                                );
                            }
                            if let Some((msg, is_err, ts)) = &self.banner_message {
                                if ts.elapsed().as_secs() < 12 || *is_err {
                                    ui.separator();
                                    ui.label(
                                        RichText::new(msg)
                                            .size(aux_px)
                                            .color(if *is_err {
                                                WarmPaperPalette::ERROR
                                            } else {
                                                WarmPaperPalette::ACCENT
                                            }),
                                    );
                                }
                            }
                        });
                    });

                ui.add_space(8.0);

                // Message list viewport (leaves bottom ~175px for composer)
                let composer_reserve = 175.0;
                let msg_area_height = (ui.available_height() - composer_reserve).max(180.0);
                let mut list_actions = Vec::new();
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), msg_area_height),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        let empty_turns = Vec::new();
                        let turns = self
                            .active_detail
                            .as_ref()
                            .map(|d| &d.turns)
                            .unwrap_or(&empty_turns);
                        let agent_type = self
                            .active_detail
                            .as_ref()
                            .map(|d| d.summary.agent_type)
                            .unwrap_or(self.composer.selected_agent);

                        list_actions = render_message_feed(
                            ui,
                            &mut self.viewport,
                            turns,
                            &self.live_turn,
                            agent_type,
                            self.pending_permission.as_ref(),
                            self.pending_question.as_mut(),
                            self.base_font_px,
                        );
                    },
                );

                for act in list_actions {
                    match act {
                        MessageListAction::RespondPermission {
                            connection_id,
                            request_id,
                            option_id,
                        } => {
                            self.pending_permission = None;
                            self.bridge.send(UiCommand::RespondPermission {
                                connection_id,
                                request_id,
                                option_id,
                            });
                        }
                        MessageListAction::SubmitQuestion {
                            connection_id,
                            question_id,
                            answer,
                        } => {
                            self.pending_question = None;
                            self.bridge.send(UiCommand::AnswerQuestion {
                                connection_id,
                                question_id,
                                answer,
                            });
                        }
                        MessageListAction::CopyText(text) => {
                            ctx.copy_text(text.clone());
                            if let Ok(mut cb) = arboard::Clipboard::new() {
                                let _ = cb.set_text(text);
                            }
                            self.set_banner("代码已复制到剪贴板", false);
                        }
                    }
                }

                ui.add_space(6.0);

                // Composer
                let has_target_folder = self.active_folder().is_some();
                let composer_actions = render_composer(
                    ui,
                    &mut self.composer,
                    &self.agents,
                    self.active_connection_id.as_deref(),
                    &self.live_config_options,
                    self.live_modes.as_ref(),
                    self.live_turn.active,
                    has_target_folder,
                    self.base_font_px,
                );
                self.handle_composer_actions(composer_actions);
            });
    }
}

fn format_plain_session_stats(
    detail: &DbConversationDetail,
    live_usage: Option<(u64, u64)>,
) -> String {
    let mut parts = vec![
        format!("{} 轮对话", detail.turns.len()),
        agent_display_name(detail.summary.agent_type).to_string(),
    ];

    if let Some(stats) = &detail.session_stats {
        if let Some(u) = &stats.total_usage {
            let total_in = u.input_tokens + u.cache_read_input_tokens;
            parts.push(format!(
                "已读≈{} · 已答≈{}",
                format_plain_tokens(total_in),
                format_plain_tokens(u.output_tokens)
            ));
        }
        if stats.total_duration_ms > 0 {
            parts.push(format!("耗时 {}", format_plain_duration(stats.total_duration_ms)));
        }
        if let (Some(used), Some(max)) =
            (stats.context_window_used_tokens, stats.context_window_max_tokens)
        {
            if max > 0 {
                let pct = (used as f64 * 100.0 / max as f64).min(100.0);
                parts.push(format!("上下文记忆占用 {pct:.0}%"));
            }
        }
    } else if let Some((used, size)) = live_usage {
        if size > 0 {
            let pct = (used as f64 * 100.0 / size as f64).min(100.0);
            parts.push(format!("实时上下文 {pct:.0}%"));
        }
    }

    parts.join(" · ")
}

fn permission_card_from_json(
    connection_id: String,
    request_id: String,
    tool_call: &serde_json::Value,
    options: Vec<crate::acp::types::PermissionOptionInfo>,
    queued: u32,
) -> PendingPermissionCard {
    let tool_title = tool_call
        .get("title")
        .and_then(|v| v.as_str())
        .or_else(|| tool_call.get("kind").and_then(|v| v.as_str()))
        .unwrap_or("执行受控操作")
        .to_string();

    let tool_detail = tool_call
        .get("rawInput")
        .or_else(|| tool_call.get("content"))
        .map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            other => serde_json::to_string_pretty(other).unwrap_or_default(),
        })
        .unwrap_or_default();

    PendingPermissionCard {
        connection_id,
        request_id,
        tool_title,
        tool_detail,
        options,
        queued,
    }
}
