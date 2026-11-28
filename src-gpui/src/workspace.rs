//! Main GPUI workspace coordinating sidebar, compact single-row header,
//! mode switcher (`浅色` | `深色` | `护眼大字`), virtualized message feed,
//! inline permission/question cards, IME-safe composer, and Tokio `UiUpdate` events.

use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use codeg_lib::acp::question::QuestionAnswer;
use codeg_lib::acp::session_state::{LiveContentBlock, LiveSessionSnapshot, ToolCallOutput};
use codeg_lib::acp::types::{AcpAgentInfo, AcpEvent, SessionConfigOptionInfo, SessionModeStateInfo};
use codeg_lib::db::entities::folder::FolderKind;
use codeg_lib::models::agent::AgentType;
use codeg_lib::models::conversation::{DbConversationDetail, DbConversationSummary};
use codeg_lib::models::folder::FolderDetail;
use codeg_lib::models::message::{ContentBlock, MessageTurn, TurnRole};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, TextareaState};
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, actions, div, prelude::FluentBuilder as _, px,
};

use crate::backend_bridge::{
    BackendBridge, PendingPermissionCard, PendingQuestionCard, UiCommand, UiUpdate,
    extract_model_option,
};
use crate::badges::{format_plain_duration, format_plain_tokens};
use crate::composer::render_composer;
use crate::feed::{
    FeedRow, LiveTurnBuffer, build_feed_rows, render_feed_row, render_message_region,
    render_permission_banner, render_question_banner,
};
use crate::sidebar::{SidebarAction, SidebarMode, SidebarModel, render_sidebar};
use crate::theme::{
    AppearanceMode, UiPalette, UiPreferences, UiTypography, apply_theme, render_segmented_pill,
};

actions!(codeg_ws, [ZoomIn, ZoomOut, ZoomReset, QuitApp]);

pub fn register_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("cmd-q", QuitApp, None),
    ]);
    cx.on_action(|_: &QuitApp, cx| cx.quit());
}

pub struct CodegWorkspace {
    data_dir: PathBuf,
    prefs: UiPreferences,
    bridge: BackendBridge,

    folders: Vec<FolderDetail>,
    conversations: Vec<DbConversationSummary>,
    agents: Vec<AcpAgentInfo>,

    active_conversation_id: Option<i32>,
    active_folder_id: Option<i32>,
    active_detail: Option<DbConversationDetail>,

    active_connection_id: Option<String>,
    selected_agent: AgentType,
    preferred_model: Option<String>,
    live_config_options: Vec<SessionConfigOptionInfo>,
    live_modes: Option<SessionModeStateInfo>,
    live_usage: Option<(u64, u64)>,
    live_turn: LiveTurnBuffer,
    pending_permission: Option<PendingPermissionCard>,
    pending_question: Option<PendingQuestionCard>,

    sidebar: SidebarModel,
    search_input: Entity<InputState>,
    search_query: String,
    rename_input: Entity<InputState>,
    header_renaming: bool,
    header_rename_input: Entity<InputState>,

    scroller_state: Entity<MessageScrollerState>,
    feed_rows: Vec<FeedRow>,
    user_row_indices: Vec<usize>,
    user_cursor: Option<usize>,
    expanded_outputs: HashSet<String>,
    expanded_inputs: HashSet<String>,

    composer_textarea: Entity<TextareaState>,

    banner: Option<(SharedString, bool, Instant)>,
    _subscriptions: Vec<Subscription>,
}

impl CodegWorkspace {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        data_dir: PathBuf,
        prefs: UiPreferences,
        auto_smoke_exit_secs: Option<f64>,
    ) -> Self {
        let (bridge, mut update_rx) =
            BackendBridge::start(data_dir.clone()).expect("failed to boot Codeg Tokio backend");

        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索对话或目录…"));
        let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入新标题…"));
        let header_rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入新标题…"));

        let composer_textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("输入消息，Enter 发送，Shift+Enter 换行…")
                .auto_grow(2, 6)
        });

        let scroller_state = cx.new(|cx| MessageScrollerState::new(0, cx));

        let mut subscriptions = Vec::new();

        subscriptions.push(cx.subscribe(&search_input, |this, input, ev, cx| {
            if matches!(ev, InputEvent::Change) {
                this.search_query = input.read(cx).value().to_string();
                cx.notify();
            }
        }));

        subscriptions.push(cx.subscribe_in(&rename_input, window, |this, _, ev, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.commit_sidebar_rename(window, cx);
            }
        }));

        subscriptions.push(cx.subscribe_in(
            &header_rename_input,
            window,
            |this, _, ev, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.commit_header_rename(window, cx);
                }
            },
        ));

        subscriptions.push(cx.subscribe_in(
            &composer_textarea,
            window,
            |this, _, ev, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = ev {
                    this.submit_composer_prompt(window, cx);
                }
            },
        ));

        // Event-driven listener from Tokio backend -> GPUI foreground
        cx.spawn(async move |this, cx| {
            while let Some(upd) = update_rx.recv().await {
                if this
                    .update(cx, |ws, cx| ws.on_backend_update(upd, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        if let Some(secs) = auto_smoke_exit_secs {
            cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs_f64(secs))
                    .await;
                let _ = cx.update(|cx| cx.quit());
            })
            .detach();
        }

        let mut sidebar = SidebarModel::default();
        if prefs.sidebar_folders_mode {
            sidebar.mode = SidebarMode::Folders;
        }

        Self {
            data_dir,
            prefs,
            bridge,
            folders: Vec::new(),
            conversations: Vec::new(),
            agents: Vec::new(),
            active_conversation_id: None,
            active_folder_id: None,
            active_detail: None,
            active_connection_id: None,
            selected_agent: AgentType::Antigravity,
            preferred_model: Some("gemini-4-carbon-high".to_string()),
            live_config_options: Vec::new(),
            live_modes: None,
            live_usage: None,
            live_turn: LiveTurnBuffer::default(),
            pending_permission: None,
            pending_question: None,
            sidebar,
            search_input,
            search_query: String::new(),
            rename_input,
            header_renaming: false,
            header_rename_input,
            scroller_state,
            feed_rows: Vec::new(),
            user_row_indices: Vec::new(),
            user_cursor: None,
            expanded_outputs: HashSet::new(),
            expanded_inputs: HashSet::new(),
            composer_textarea,
            banner: None,
            _subscriptions: subscriptions,
        }
    }

    fn set_banner(&mut self, msg: impl Into<SharedString>, is_err: bool, cx: &mut Context<Self>) {
        self.banner = Some((msg.into(), is_err, Instant::now()));
        cx.notify();
    }

    fn set_appearance_mode(&mut self, mode: AppearanceMode, cx: &mut Context<Self>) {
        if self.prefs.mode == mode && self.prefs.font_offset_px == 0.0 {
            return;
        }
        self.prefs.mode = mode;
        self.prefs.font_offset_px = 0.0;
        self.prefs.save(&self.data_dir);
        apply_theme(cx, self.prefs.mode, self.prefs.font_offset_px);
        self.scroller_state.update(cx, |s, cx| s.remeasure(cx));
        cx.notify();
    }

    fn adjust_font(&mut self, delta: f32, reset: bool, cx: &mut Context<Self>) {
        if reset {
            self.prefs.font_offset_px = 0.0;
        } else {
            self.prefs.font_offset_px = (self.prefs.font_offset_px + delta).clamp(-4.0, 10.0);
        }
        self.prefs.save(&self.data_dir);
        apply_theme(cx, self.prefs.mode, self.prefs.font_offset_px);
        self.scroller_state.update(cx, |s, cx| s.remeasure(cx));
        cx.notify();
    }

    fn active_folder(&self) -> Option<&FolderDetail> {
        let fid = self
            .active_folder_id
            .or_else(|| self.active_detail.as_ref().map(|d| d.summary.folder_id))?;
        self.folders.iter().find(|f| f.id == fid)
    }

    fn default_folder_id(&self) -> Option<i32> {
        self.active_folder_id.or_else(|| {
            self.folders
                .iter()
                .find(|f| f.kind != FolderKind::Chat)
                .map(|f| f.id)
        })
    }

    fn rebuild_feed(&mut self, scroll_to_end: bool, cx: &mut Context<Self>) {
        let empty = Vec::new();
        let turns = self
            .active_detail
            .as_ref()
            .map(|d| &d.turns)
            .unwrap_or(&empty);
        let agent_type = self
            .active_detail
            .as_ref()
            .map(|d| d.summary.agent_type)
            .unwrap_or(self.selected_agent);

        let (rows, user_indices) = build_feed_rows(turns, &self.live_turn, agent_type);
        let new_len = rows.len();
        self.feed_rows = rows;
        self.user_row_indices = user_indices;
        if let Some(cur) = self.user_cursor {
            if cur >= self.user_row_indices.len() {
                self.user_cursor = None;
            }
        }

        self.scroller_state.update(cx, |scroller, cx| {
            let old_len = scroller.item_count();
            if scroll_to_end || new_len < old_len || old_len == 0 {
                scroller.reset(new_len, cx);
                scroller.scroll_to_end(cx);
            } else if new_len == old_len && new_len > 0 {
                scroller.remeasure_items(new_len - 1..new_len, cx);
            } else {
                let _ = scroller.append(new_len - old_len, cx);
                if old_len > 0 {
                    scroller.remeasure_items(old_len - 1..new_len, cx);
                }
            }
        });
        cx.notify();
    }

    fn apply_snapshot(&mut self, snap: LiveSessionSnapshot, cx: &mut Context<Self>) {
        self.live_modes = snap.modes;
        self.live_config_options = snap.config_options.unwrap_or_default();
        if let Some((_, cur, _)) = extract_model_option(&self.live_config_options) {
            self.preferred_model = Some(cur.clone());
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
            self.rebuild_feed(false, cx);
        }
    }

    fn on_backend_update(&mut self, upd: UiUpdate, cx: &mut Context<Self>) {
        match upd {
            UiUpdate::InitialReady {
                folders,
                conversations,
                agents,
                ..
            } => {
                self.folders = folders;
                self.conversations = conversations;
                self.agents = agents;
                if self.active_conversation_id.is_none() {
                    if let Some(f) = self.folders.iter().find(|f| f.kind != FolderKind::Chat) {
                        self.active_folder_id = Some(f.id);
                    }
                    if let Some(first_conv) = self.conversations.first() {
                        self.active_conversation_id = Some(first_conv.id);
                        self.bridge.send(UiCommand::OpenConversation {
                            conversation_id: first_conv.id,
                            mark_reviewed: false,
                        });
                    }
                }
                cx.notify();
            }
            UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            } => {
                self.folders = folders;
                self.conversations = conversations;
                if let Some(active_id) = self.active_conversation_id {
                    if let Some(updated) = self.conversations.iter().find(|c| c.id == active_id) {
                        if let Some(detail) = &mut self.active_detail {
                            detail.summary = updated.clone();
                        }
                    }
                }
                cx.notify();
            }
            UiUpdate::ConversationLoaded {
                detail,
                live_connection_id,
                snapshot,
            } => {
                self.active_conversation_id = Some(detail.summary.id);
                self.active_folder_id = Some(detail.summary.folder_id);
                self.selected_agent = detail.summary.agent_type;
                if let Some(m) = &detail.summary.model {
                    self.preferred_model = Some(m.clone());
                }
                self.active_connection_id = live_connection_id;
                self.live_turn.reset();
                self.live_config_options.clear();
                self.live_modes = None;
                self.pending_permission = None;
                self.pending_question = None;
                self.header_renaming = false;
                self.expanded_outputs.clear();
                self.expanded_inputs.clear();
                self.user_cursor = None;
                self.active_detail = Some(*detail);
                self.rebuild_feed(true, cx);
                if let Some(snap) = snapshot {
                    self.apply_snapshot(*snap, cx);
                }
            }
            UiUpdate::ConversationCreated {
                conversation_id,
                folder_id,
                agent_type,
            } => {
                self.active_conversation_id = Some(conversation_id);
                self.active_folder_id = Some(folder_id);
                self.selected_agent = agent_type;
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
                let label = folder
                    .alias
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(&folder.name);
                self.set_banner(
                    SharedString::from(format!("已打开目录「{label}」，导入 {imported_count} 条会话")),
                    false,
                    cx,
                );
            }
            UiUpdate::ConnectionEstablished {
                conversation_id,
                folder_id,
                agent_type,
                connection_id,
                snapshot,
            } => {
                let same = conversation_id.is_none()
                    || conversation_id == self.active_conversation_id
                    || self.active_folder_id == Some(folder_id);
                if same {
                    self.active_connection_id = Some(connection_id);
                    self.selected_agent = agent_type;
                    if let Some(snap) = snapshot {
                        self.apply_snapshot(*snap, cx);
                    }
                    cx.notify();
                }
            }
            UiUpdate::AcpEnvelope(env) => {
                let for_active =
                    self.active_connection_id.as_deref() == Some(env.connection_id.as_str());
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
                            self.rebuild_feed(false, cx);
                        }
                    }
                    AcpEvent::Thinking {
                        text,
                        parent_tool_use_id,
                    } => {
                        if for_active && parent_tool_use_id.is_none() {
                            self.live_turn.push_thinking(text);
                            self.rebuild_feed(false, cx);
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
                            self.rebuild_feed(false, cx);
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
                            self.rebuild_feed(false, cx);
                        }
                    }
                    AcpEvent::SessionConfigOptions { config_options } => {
                        if for_active {
                            self.live_config_options = config_options.clone();
                            if let Some((_, cur, _)) =
                                extract_model_option(&self.live_config_options)
                            {
                                self.preferred_model = Some(cur.clone());
                                self.live_turn.model_name = Some(cur);
                            }
                            cx.notify();
                        }
                    }
                    AcpEvent::SessionModes { modes } => {
                        if for_active {
                            self.live_modes = Some(modes.clone());
                            cx.notify();
                        }
                    }
                    AcpEvent::ModeChanged { mode_id } => {
                        if for_active {
                            if let Some(m) = &mut self.live_modes {
                                m.current_mode_id = mode_id.clone();
                            }
                            cx.notify();
                        }
                    }
                    AcpEvent::UsageUpdate { used, size } => {
                        if for_active {
                            self.live_usage = Some((*used, *size));
                            cx.notify();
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
                            cx.notify();
                        }
                    }
                    AcpEvent::PermissionResolved { .. } => {
                        if for_active {
                            self.pending_permission = None;
                            cx.notify();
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
                            cx.notify();
                        }
                    }
                    AcpEvent::QuestionResolved { .. } => {
                        if for_active {
                            self.pending_question = None;
                            cx.notify();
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
                            self.rebuild_feed(false, cx);
                        }
                        self.set_banner(SharedString::from(format!("Agent 提示: {message}")), true, cx);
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
                    SharedString::from(format!(
                        "历史同步完成：新增 {imported} · 更新 {updated} · 新目录 {created_folders}"
                    )),
                    false,
                    cx,
                );
            }
            UiUpdate::ToastError(err) => self.set_banner(SharedString::from(err), true, cx),
        }
    }

    fn handle_sidebar_action(
        &mut self,
        act: SidebarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match act {
            SidebarAction::OpenConversation(id) => {
                self.active_conversation_id = Some(id);
                self.bridge.send(UiCommand::OpenConversation {
                    conversation_id: id,
                    mark_reviewed: true,
                });
            }
            SidebarAction::NewChat => {
                if let Some(fid) = self.default_folder_id() {
                    self.bridge.send(UiCommand::CreateConversation {
                        folder_id: fid,
                        agent_type: self.selected_agent,
                        title: None,
                    });
                } else {
                    if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                        self.bridge.send(UiCommand::OpenFolder {
                            path: dir.display().to_string(),
                            alias: None,
                            default_agent: Some(self.selected_agent),
                        });
                    }
                }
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
            SidebarAction::PickAndOpenFolder => {
                if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                    self.bridge.send(UiCommand::OpenFolder {
                        path: dir.display().to_string(),
                        alias: None,
                        default_agent: Some(self.selected_agent),
                    });
                }
            }
            SidebarAction::ImportLocalHistory => {
                self.set_banner("正在扫描本地对话历史…", false, cx);
                self.bridge.send(UiCommand::ImportOpenFoldersAndScan);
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
            SidebarAction::BeginInlineRename {
                conversation_id,
                current_title,
            } => {
                self.sidebar.renaming_conv_id = Some(conversation_id);
                self.rename_input.update(cx, |inp, cx| {
                    inp.set_value(current_title, window, cx);
                });
                self.rename_input.focus_handle(cx).focus(window, cx);
                cx.notify();
            }
            SidebarAction::CommitInlineRename => {
                self.commit_sidebar_rename(window, cx);
            }
            SidebarAction::MarkCompleted(conversation_id) => {
                self.bridge
                    .send(UiCommand::MarkCompleted { conversation_id });
            }
            SidebarAction::DeleteConversation(conversation_id) => {
                if self.active_conversation_id == Some(conversation_id) {
                    self.active_conversation_id = None;
                    self.active_detail = None;
                    self.active_connection_id = None;
                    self.live_turn.reset();
                    self.rebuild_feed(false, cx);
                }
                self.bridge
                    .send(UiCommand::DeleteConversation { conversation_id });
            }
            SidebarAction::ToggleFolderCollapse(fid) => {
                if !self.sidebar.collapsed_folders.remove(&fid) {
                    self.sidebar.collapsed_folders.insert(fid);
                }
                cx.notify();
            }
            SidebarAction::ToggleMode(m) => {
                self.sidebar.mode = m;
                self.prefs.sidebar_folders_mode = matches!(m, SidebarMode::Folders);
                self.prefs.save(&self.data_dir);
                cx.notify();
            }
            SidebarAction::ToggleOnlyStarred => {
                self.sidebar.only_starred = !self.sidebar.only_starred;
                cx.notify();
            }
            SidebarAction::ToggleShowHidden => {
                self.sidebar.show_hidden_in_recent = !self.sidebar.show_hidden_in_recent;
                cx.notify();
            }
        }
    }

    fn commit_sidebar_rename(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(cid) = self.sidebar.renaming_conv_id.take() {
            let title = self.rename_input.read(cx).value().trim().to_string();
            if !title.is_empty() {
                self.bridge.send(UiCommand::RenameConversation {
                    conversation_id: cid,
                    title,
                });
            }
            cx.notify();
        }
    }

    fn commit_header_rename(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.header_renaming = false;
        if let Some(cid) = self.active_conversation_id {
            let title = self.header_rename_input.read(cx).value().trim().to_string();
            if !title.is_empty() {
                self.bridge.send(UiCommand::RenameConversation {
                    conversation_id: cid,
                    title,
                });
            }
        }
        cx.notify();
    }

    fn submit_composer_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer_textarea.read(cx).value().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(folder) = self.active_folder().cloned() else {
            self.set_banner("请先在左侧选择或打开一个项目目录", true, cx);
            return;
        };

        self.composer_textarea.update(cx, |ta, cx| {
            ta.set_value("", window, cx);
        });

        let agent_type = self
            .active_detail
            .as_ref()
            .map(|d| d.summary.agent_type)
            .unwrap_or(self.selected_agent);
        let ext_id = self
            .active_detail
            .as_ref()
            .and_then(|d| d.summary.external_id.clone());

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
        self.live_turn.model_name = self.preferred_model.clone();
        self.rebuild_feed(true, cx);

        self.bridge.send(UiCommand::SendPrompt {
            conversation_id: self.active_conversation_id,
            folder_id: folder.id,
            agent_type,
            working_dir: folder.path,
            external_session_id: ext_id,
            connection_id: self.active_connection_id.clone(),
            text,
            preferred_model: self.preferred_model.clone(),
            client_message_id: format!("gpui-{}", uuid::Uuid::new_v4()),
        });
    }

    fn jump_prev_prompt(&mut self, cx: &mut Context<Self>) {
        if self.user_row_indices.is_empty() {
            return;
        }
        let pos = match self.user_cursor {
            Some(i) if i > 0 => i - 1,
            _ => self.user_row_indices.len() - 1,
        };
        self.user_cursor = Some(pos);
        let row_idx = self.user_row_indices[pos];
        self.scroller_state.update(cx, |s, cx| {
            s.scroll_to_item(row_idx, cx);
        });
        cx.notify();
    }

    fn jump_next_prompt(&mut self, cx: &mut Context<Self>) {
        if self.user_row_indices.is_empty() {
            return;
        }
        let pos = match self.user_cursor {
            Some(i) if i + 1 < self.user_row_indices.len() => i + 1,
            _ => 0,
        };
        self.user_cursor = Some(pos);
        let row_idx = self.user_row_indices[pos];
        self.scroller_state.update(cx, |s, cx| {
            s.scroll_to_item(row_idx, cx);
        });
        cx.notify();
    }

    fn scroll_bottom(&mut self, cx: &mut Context<Self>) {
        self.scroller_state.update(cx, |s, cx| s.scroll_to_end(cx));
        cx.notify();
    }
}

impl Render for CodegWorkspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = cx.entity().clone();
        let palette = UiPalette::for_mode(self.prefs.mode);
        let typo = UiTypography::resolve(self.prefs.mode, self.prefs.font_offset_px);
        let cur_mode = self.prefs.mode;

        let sidebar_el = render_sidebar(
            &self.sidebar,
            &self.search_input,
            &self.search_query,
            &self.rename_input,
            &self.folders,
            &self.conversations,
            self.active_conversation_id,
            self.selected_agent,
            &palette,
            &typo,
            {
                let ws = ws.clone();
                move |act, window, cx| {
                    ws.update(cx, |this, cx| this.handle_sidebar_action(act, window, cx));
                }
            },
        );

        let folder_name = self.active_folder().map(|f| {
            f.alias
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(f.name.as_str())
                .to_string()
        });
        let active_title = self
            .active_detail
            .as_ref()
            .and_then(|d| d.summary.title.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("新对话")
            .to_string();
        let stats_text = self
            .active_detail
            .as_ref()
            .map(|d| format_session_stats(d, self.live_usage));
        let visible_banner = self
            .banner
            .as_ref()
            .filter(|(_, is_err, ts)| *is_err || ts.elapsed().as_secs() < 6)
            .map(|(m, is_err, _)| (m.clone(), *is_err));
        let active_folder_clone = self.active_folder().cloned();
        let cur_agent = self.selected_agent;

        let rows_empty = self.feed_rows.is_empty();
        let rows_snapshot = self.feed_rows.clone();
        let expanded_out_snap = self.expanded_outputs.clone();
        let expanded_in_snap = self.expanded_inputs.clone();

        let main_area = div()
            .size_full()
            .bg(palette.canvas)
            .flex()
            .flex_col()
            // Compact single-row header (46px)
            .child(
                div()
                    .w_full()
                    .min_h(px(46.))
                    .bg(palette.header_bg)
                    .border_b_1()
                    .border_color(palette.border_subtle)
                    .px_4()
                    .py_1p5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    // Left: breadcrumb folder / title + subtle stats or transient toast
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .when_some(folder_name, |this, fname| {
                                this.child(
                                    div()
                                        .flex_shrink_0()
                                        .max_w(px(150.))
                                        .truncate()
                                        .text_size(px(typo.aux_px))
                                        .text_color(palette.ink_muted)
                                        .child(fname),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(typo.aux_px))
                                        .text_color(palette.ink_muted)
                                        .child("/"),
                                )
                            })
                            .when(self.header_renaming, |this| {
                                let ws = ws.clone();
                                this.child(
                                    div()
                                        .w(px(300.))
                                        .child(Input::new(&self.header_rename_input).small()),
                                )
                                .child(
                                    Button::new("hdr-rename-save")
                                        .ghost()
                                        .compact()
                                        .icon(IconName::Check)
                                        .on_click(move |_, w, cx| {
                                            ws.update(cx, |this, cx| {
                                                this.commit_header_rename(w, cx)
                                            });
                                        }),
                                )
                            })
                            .when(!self.header_renaming, |this| {
                                let ws = ws.clone();
                                let title_for_edit = active_title.clone();
                                this.child(
                                    div()
                                        .id("header-conv-title")
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(typo.body_px + 0.5))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(palette.ink)
                                        .when(self.active_detail.is_some(), |el| {
                                            el.cursor_pointer().on_click(move |ev, w, cx| {
                                                if ev.click_count() >= 2 {
                                                    let t = title_for_edit.clone();
                                                    ws.update(cx, |this, cx| {
                                                        this.header_renaming = true;
                                                        this.header_rename_input.update(
                                                            cx,
                                                            |inp, cx| {
                                                                inp.set_value(t, w, cx);
                                                            },
                                                        );
                                                        this.header_rename_input
                                                            .focus_handle(cx)
                                                            .focus(w, cx);
                                                        cx.notify();
                                                    });
                                                }
                                            })
                                        })
                                        .child(if self.active_detail.is_some() {
                                            active_title
                                        } else {
                                            "Codeg".to_string()
                                        }),
                                )
                            })
                            .when_some(visible_banner, |this, (msg, is_err)| {
                                this.child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(typo.meta_px))
                                        .text_color(if is_err {
                                            palette.error
                                        } else {
                                            palette.ink_secondary
                                        })
                                        .child(format!("· {msg}")),
                                )
                            })
                            .when(self.banner.is_none(), |this| {
                                this.when_some(stats_text, |el, s| {
                                    el.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(typo.meta_px))
                                            .text_color(palette.ink_muted)
                                            .child(format!("· {s}")),
                                    )
                                })
                            }),
                    )
                    // Flexible empty spacer acts as window drag handle without touching buttons
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(20.))
                            .h(px(32.))
                            .window_control_area(gpui_kit::WindowControlArea::Drag),
                    )
                    // Right: [浅色 | 深色 | 护眼大字] neutral segmented pill + A- / A+ + icon New chat
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .rounded_lg()
                                    .bg(palette.seg_bg)
                                    .p(px(2.))
                                    .flex()
                                    .items_center()
                                    .gap_0p5()
                                    .children(
                                        [
                                            AppearanceMode::Light,
                                            AppearanceMode::Dark,
                                            AppearanceMode::EyeCare,
                                        ]
                                        .into_iter()
                                        .map(|mode| {
                                            let ws = ws.clone();
                                            let btn_id = match mode {
                                                AppearanceMode::Light => "theme-light",
                                                AppearanceMode::Dark => "theme-dark",
                                                AppearanceMode::EyeCare => "theme-eyecare",
                                            };
                                            render_segmented_pill(
                                                btn_id,
                                                mode.label(),
                                                cur_mode == mode,
                                                &palette,
                                                typo.aux_px,
                                                move |_, cx| {
                                                    ws.update(cx, |this, cx| {
                                                        this.set_appearance_mode(mode, cx);
                                                    });
                                                },
                                            )
                                        }),
                                    ),
                            )
                            .child(
                                Button::new("font-dec")
                                    .ghost()
                                    .compact()
                                    .label("A-")
                                    .tooltip("缩小字号 (Cmd+-)")
                                    .on_click({
                                        let ws = ws.clone();
                                        move |_, _, cx| {
                                            ws.update(cx, |this, cx| {
                                                this.adjust_font(-1.0, false, cx)
                                            });
                                        }
                                    }),
                            )
                            .child(
                                Button::new("font-inc")
                                    .ghost()
                                    .compact()
                                    .label("A+")
                                    .tooltip("放大字号 (Cmd+=)")
                                    .on_click({
                                        let ws = ws.clone();
                                        move |_, _, cx| {
                                            ws.update(cx, |this, cx| {
                                                this.adjust_font(1.0, false, cx)
                                            });
                                        }
                                    }),
                            )
                            .when_some(active_folder_clone, |this, folder| {
                                let ws = ws.clone();
                                this.child(
                                    Button::new("hdr-new-chat")
                                        .ghost()
                                        .compact()
                                        .icon(IconName::SquarePen)
                                        .tooltip("新建对话")
                                        .on_click(move |_, _, cx| {
                                            ws.update(cx, |this, _| {
                                                this.bridge.send(UiCommand::CreateConversation {
                                                    folder_id: folder.id,
                                                    agent_type: cur_agent,
                                                    title: None,
                                                });
                                            });
                                        }),
                                )
                            }),
                    ),
            )
            // Message feed region (virtualized)
            .child(render_message_region(
                self.scroller_state.clone(),
                rows_empty,
                move |idx, _window, _cx| {
                    let Some(row) = rows_snapshot.get(idx) else {
                        return div().into_any_element();
                    };
                    let ws_out = ws.clone();
                    let ws_in = ws.clone();
                    let ws_toast = ws.clone();
                    render_feed_row(
                        idx,
                        row,
                        cur_mode,
                        &palette,
                        &typo,
                        &expanded_out_snap,
                        &expanded_in_snap,
                        move |key, row_idx, _, cx| {
                            ws_out.update(cx, |this, cx| {
                                if !this.expanded_outputs.remove(&key) {
                                    this.expanded_outputs.insert(key);
                                }
                                this.scroller_state.update(cx, |s, cx| {
                                    s.remeasure_items(row_idx..row_idx + 1, cx);
                                });
                                cx.notify();
                            });
                        },
                        move |key, row_idx, _, cx| {
                            ws_in.update(cx, |this, cx| {
                                if !this.expanded_inputs.remove(&key) {
                                    this.expanded_inputs.insert(key);
                                }
                                this.scroller_state.update(cx, |s, cx| {
                                    s.remeasure_items(row_idx..row_idx + 1, cx);
                                });
                                cx.notify();
                            });
                        },
                        move |msg, _, cx| {
                            ws_toast.update(cx, |this, cx| this.set_banner(msg, false, cx));
                        },
                    )
                    .into_any_element()
                },
                self.user_row_indices.len(),
                self.user_cursor,
                &palette,
                &typo,
                {
                    let ws = cx.entity().clone();
                    move |_, cx| ws.update(cx, |this, cx| this.jump_prev_prompt(cx))
                },
                {
                    let ws = cx.entity().clone();
                    move |_, cx| ws.update(cx, |this, cx| this.jump_next_prompt(cx))
                },
                {
                    let ws = cx.entity().clone();
                    move |_, cx| ws.update(cx, |this, cx| this.scroll_bottom(cx))
                },
            ))
            // Inline permission approval card
            .when_some(self.pending_permission.as_ref(), |this, perm| {
                let ws = cx.entity().clone();
                this.child(render_permission_banner(
                    perm,
                    &palette,
                    &typo,
                    move |cid, rid, oid, _, cx| {
                        ws.update(cx, |this, cx| {
                            this.pending_permission = None;
                            this.bridge.send(UiCommand::RespondPermission {
                                connection_id: cid,
                                request_id: rid,
                                option_id: oid,
                            });
                            cx.notify();
                        });
                    },
                ))
            })
            // Inline ask_user_question card
            .when_some(self.pending_question.as_ref(), |this, card| {
                let ws_s = cx.entity().clone();
                let ws_m = cx.entity().clone();
                let ws_sub = cx.entity().clone();
                this.child(render_question_banner(
                    card,
                    &palette,
                    &typo,
                    move |q_idx, lbl, _, cx| {
                        ws_s.update(cx, |this, cx| {
                            if let Some(q) = &mut this.pending_question {
                                if let Some(slot) = q.selected_single.get_mut(q_idx) {
                                    *slot = Some(lbl);
                                }
                            }
                            cx.notify();
                        });
                    },
                    move |q_idx, lbl, _, cx| {
                        ws_m.update(cx, |this, cx| {
                            if let Some(q) = &mut this.pending_question {
                                if let Some(set) = q.selected_multi.get_mut(q_idx) {
                                    if !set.remove(&lbl) {
                                        set.insert(lbl);
                                    }
                                }
                            }
                            cx.notify();
                        });
                    },
                    move |cid, qid, ans: QuestionAnswer, _, cx| {
                        ws_sub.update(cx, |this, cx| {
                            this.pending_question = None;
                            this.bridge.send(UiCommand::AnswerQuestion {
                                connection_id: cid,
                                question_id: qid,
                                answer: ans,
                            });
                            cx.notify();
                        });
                    },
                ))
            })
            // Antigravity-style clean bottom composer
            .child(render_composer(
                &self.composer_textarea,
                &self.agents,
                self.selected_agent,
                self.preferred_model.as_deref(),
                self.active_connection_id.as_deref(),
                &self.live_config_options,
                self.live_modes.as_ref(),
                self.live_turn.active,
                &palette,
                &typo,
                {
                    let ws = cx.entity().clone();
                    move |at, _, cx| {
                        ws.update(cx, |this, cx| {
                            this.selected_agent = at;
                            if let Some(detail) = &this.active_detail {
                                if detail.summary.agent_type != at {
                                    this.bridge.send(UiCommand::CreateConversation {
                                        folder_id: detail.summary.folder_id,
                                        agent_type: at,
                                        title: None,
                                    });
                                }
                            }
                            cx.notify();
                        });
                    }
                },
                {
                    let ws = cx.entity().clone();
                    move |cid, cfg_id, val_id, _, cx| {
                        ws.update(cx, |this, cx| {
                            this.preferred_model = Some(val_id.clone());
                            this.bridge.send(UiCommand::SetConfigOption {
                                connection_id: cid,
                                config_id: cfg_id,
                                value_id: val_id,
                            });
                            cx.notify();
                        });
                    }
                },
                {
                    let ws = cx.entity().clone();
                    move |cid, mid, _, cx| {
                        ws.update(cx, |this, _| {
                            this.bridge.send(UiCommand::SetMode {
                                connection_id: cid,
                                mode_id: mid,
                            });
                        });
                    }
                },
                {
                    let ws = cx.entity().clone();
                    move |w, cx| {
                        ws.update(cx, |this, cx| this.submit_composer_prompt(w, cx));
                    }
                },
                {
                    let ws = cx.entity().clone();
                    move |cid, _, cx| {
                        ws.update(cx, |this, _| {
                            this.bridge.send(UiCommand::CancelTurn { connection_id: cid });
                        });
                    }
                },
            ));

        div()
            .size_full()
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.adjust_font(1.0, false, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.adjust_font(-1.0, false, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.adjust_font(0.0, true, cx)))
            .child(
                h_resizable("codeg-workspace-split")
                    .child(
                        resizable_panel()
                            .size(px(280.))
                            .size_range(px(220.)..px(440.))
                            .child(sidebar_el),
                    )
                    .child(resizable_panel().child(main_area)),
            )
    }
}

fn format_session_stats(detail: &DbConversationDetail, live_usage: Option<(u64, u64)>) -> String {
    let mut parts = vec![format!("{} 轮", detail.turns.len())];

    if let Some(stats) = &detail.session_stats {
        if let Some(u) = &stats.total_usage {
            let total_in = u.input_tokens + u.cache_read_input_tokens;
            parts.push(format!(
                "{} / {}",
                format_plain_tokens(total_in),
                format_plain_tokens(u.output_tokens)
            ));
        }
        if stats.total_duration_ms > 0 {
            parts.push(format_plain_duration(stats.total_duration_ms));
        }
        if let (Some(used), Some(max)) = (
            stats.context_window_used_tokens,
            stats.context_window_max_tokens,
        ) {
            if max > 0 {
                let pct = (used as f64 * 100.0 / max as f64).min(100.0);
                parts.push(format!("上下文 {pct:.0}%"));
            }
        }
    } else if let Some((used, size)) = live_usage {
        if size > 0 {
            let pct = (used as f64 * 100.0 / size as f64).min(100.0);
            parts.push(format!("上下文 {pct:.0}%"));
        }
    }

    parts.join(" · ")
}

fn permission_card_from_json(
    connection_id: String,
    request_id: String,
    tool_call: &serde_json::Value,
    options: Vec<codeg_lib::acp::types::PermissionOptionInfo>,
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
