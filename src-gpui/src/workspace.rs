//! Main GPUI workspace coordinating sidebar, top header bar (no tab strip),
//! virtualized message feed, inline permission/question cards, IME-safe composer,
//! and live Tokio `UiUpdate` events.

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
use gpui_kit::component::{Sizable as _, WindowExt as _};
use gpui_kit::{
    App, AppContext as _, Context, Entity, Focusable as _, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Window, actions, div, prelude::FluentBuilder as _, px,
};

use crate::backend_bridge::{
    BackendBridge, PendingPermissionCard, PendingQuestionCard, UiCommand, UiUpdate,
    extract_model_option,
};
use crate::badges::{
    agent_display_name, contains_at_least_two_hanzi, folder_badge_chars, folder_badge_colors,
    format_plain_duration, format_plain_tokens, model_badge,
};
use crate::composer::render_composer;
use crate::feed::{
    FeedRow, LiveTurnBuffer, build_feed_rows, render_feed_row, render_message_region,
    render_permission_banner, render_question_banner,
};
use crate::sidebar::{SidebarAction, SidebarModel, render_sidebar};
use crate::theme::{
    DEFAULT_BASE_FONT_PX, MAX_BASE_FONT_PX, MIN_BASE_FONT_PX, WarmPalette, apply_warm_paper_theme,
    warm_aux_px,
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
    bridge: BackendBridge,
    base_font_px: f32,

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
    folder_alias_input: Entity<InputState>,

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
        auto_smoke_exit_secs: Option<f64>,
    ) -> Self {
        let (bridge, mut update_rx) =
            BackendBridge::start(data_dir).expect("failed to boot Codeg Tokio backend");

        let search_input = cx.new(|cx| InputState::new(window, cx).placeholder("搜索对话或目录…"));
        let rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入新标题…"));
        let header_rename_input = cx.new(|cx| InputState::new(window, cx).placeholder("输入新标题…"));
        let folder_alias_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("请输入至少 2 个中文汉字…"));

        let composer_textarea = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("向 Antigravity (AGY) 或其他 Agent 发送消息…")
                .auto_grow(3, 7)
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

        Self {
            bridge,
            base_font_px: DEFAULT_BASE_FONT_PX,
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
            sidebar: SidebarModel::default(),
            search_input,
            search_query: String::new(),
            rename_input,
            header_renaming: false,
            header_rename_input,
            folder_alias_input,
            scroller_state,
            feed_rows: Vec::new(),
            user_row_indices: Vec::new(),
            user_cursor: None,
            expanded_outputs: HashSet::new(),
            expanded_inputs: HashSet::new(),
            composer_textarea,
            banner: Some((
                "正在载入本地工作区与对话历史…".into(),
                false,
                Instant::now(),
            )),
            _subscriptions: subscriptions,
        }
    }

    fn set_banner(&mut self, msg: impl Into<SharedString>, is_err: bool, cx: &mut Context<Self>) {
        self.banner = Some((msg.into(), is_err, Instant::now()));
        cx.notify();
    }

    fn adjust_font(&mut self, delta: f32, reset: bool, cx: &mut Context<Self>) {
        if reset {
            self.base_font_px = DEFAULT_BASE_FONT_PX;
        } else {
            self.base_font_px =
                (self.base_font_px + delta).clamp(MIN_BASE_FONT_PX, MAX_BASE_FONT_PX);
        }
        apply_warm_paper_theme(cx, self.base_font_px);
        self.scroller_state.update(cx, |s, cx| s.remeasure(cx));
        cx.notify();
    }

    fn active_folder(&self) -> Option<&FolderDetail> {
        let fid = self
            .active_folder_id
            .or_else(|| self.active_detail.as_ref().map(|d| d.summary.folder_id))?;
        self.folders.iter().find(|f| f.id == fid)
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
                // Append delta cleanly without resetting entire list state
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
                self.set_banner(
                    SharedString::from(format!(
                        "就绪：{} 个工作区 · {} 条历史对话（GPUI Metal + CoreText 原生引擎）",
                        self.folders.len(),
                        self.conversations.len()
                    )),
                    false,
                    cx,
                );
                if self.active_conversation_id.is_none() {
                    if let Some(f) = self
                        .folders
                        .iter()
                        .find(|f| f.kind != FolderKind::Chat)
                    {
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
                self.set_banner(
                    SharedString::from(format!(
                        "已打开目录「{}」并导入 {} 条历史对话",
                        folder.alias.as_deref().unwrap_or(&folder.name),
                        imported_count
                    )),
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
                        "本地历史导入完成：新增 {imported} 条，更新 {updated} 条，新建目录 {created_folders} 个"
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
                    let path_str = dir.display().to_string();
                    self.open_folder_alias_dialog(path_str, window, cx);
                }
            }
            SidebarAction::ImportLocalHistory => {
                self.set_banner(
                    "正在扫描本机历史（含 Antigravity 双目录 / Claude / Codex / Cursor）…",
                    false,
                    cx,
                );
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

    fn open_folder_alias_dialog(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.folder_alias_input.update(cx, |inp, cx| {
            inp.set_value("", window, cx);
        });
        let alias_entity = self.folder_alias_input.clone();
        let ws = cx.entity().clone();
        let initial_focus = std::cell::Cell::new(true);

        window.open_dialog(cx, move |dialog, window, cx| {
            if initial_focus.replace(false) {
                alias_entity.focus_handle(cx).focus(window, cx);
            }
            let current_val = alias_entity.read(cx).value().to_string();
            let valid = contains_at_least_two_hanzi(&current_val);
            let preview_badge = folder_badge_chars(Some(&current_val), &path);
            let path_for_ok = path.clone();
            let ws_for_ok = ws.clone();
            let alias_for_ok = alias_entity.clone();

            dialog
                .title("打开项目目录（必填 2 汉字别名）")
                .w(px(500.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_size(px(15.5))
                                .text_color(WarmPalette::ink_muted())
                                .child(format!("目录路径: {path}")),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child("徽章预览:")
                                .child(
                                    div()
                                        .px_2()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(WarmPalette::accent_soft())
                                        .text_color(WarmPalette::primary())
                                        .font_weight(gpui_kit::FontWeight::BOLD)
                                        .child(preview_badge),
                                ),
                        )
                        .child(Input::new(&alias_entity))
                        .when(!current_val.is_empty() && !valid, |this| {
                            this.child(
                                div()
                                    .text_size(px(15.0))
                                    .text_color(WarmPalette::error())
                                    .child("规范要求：目录别名至少包含 2 个中文汉字"),
                            )
                        }),
                )
                .on_ok(move |_, window, cx| {
                    let alias = alias_for_ok.read(cx).value().trim().to_string();
                    if !contains_at_least_two_hanzi(&alias) {
                        return false;
                    }
                    ws_for_ok.update(cx, |this, cx| {
                        this.bridge.send(UiCommand::OpenFolderWithAlias {
                            path: path_for_ok.clone(),
                            alias: alias.clone(),
                            default_agent: Some(AgentType::Antigravity),
                        });
                        cx.notify();
                    });
                    let _ = window;
                    true
                })
        });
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
        self.scroller_state
            .update(cx, |s, cx| {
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
        self.scroller_state
            .update(cx, |s, cx| {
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
        let aux_px = warm_aux_px(self.base_font_px);

        let sidebar_el = render_sidebar(
            &self.sidebar,
            &self.search_input,
            &self.search_query,
            &self.rename_input,
            &self.folders,
            &self.conversations,
            self.active_conversation_id,
            self.selected_agent,
            self.base_font_px,
            {
                let ws = ws.clone();
                move |act, window, cx| {
                    ws.update(cx, |this, cx| this.handle_sidebar_action(act, window, cx));
                }
            },
        );

        // Header data
        let folder_badge_info = self.active_folder().map(|f| {
            let txt = folder_badge_chars(f.alias.as_deref(), &f.name);
            let (bg, fg) = folder_badge_colors(&f.color, &txt);
            (txt, bg, fg)
        });
        let active_title = self
            .active_detail
            .as_ref()
            .and_then(|d| d.summary.title.as_deref())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("新对话")
            .to_string();
        let active_model_badge = self
            .active_detail
            .as_ref()
            .map(|d| model_badge(d.summary.model.as_deref(), d.summary.agent_type));
        let stats_text = self
            .active_detail
            .as_ref()
            .map(|d| format_plain_session_stats(d, self.live_usage));
        let visible_banner = self
            .banner
            .as_ref()
            .filter(|(_, is_err, ts)| *is_err || ts.elapsed().as_secs() < 10)
            .map(|(m, is_err, _)| (m.clone(), *is_err));
        let active_folder_clone = self.active_folder().cloned();
        let cur_agent = self.selected_agent;

        // Feed data snapshots for virtual closure
        let rows_empty = self.feed_rows.is_empty();
        let rows_snapshot = self.feed_rows.clone();
        let expanded_out_snap = self.expanded_outputs.clone();
        let expanded_in_snap = self.expanded_inputs.clone();
        let base_font = self.base_font_px;

        let main_area = div()
            .size_full()
            .bg(WarmPalette::canvas())
            .flex()
            .flex_col()
            // Compact clean header (NO tab bar)
            .child(
                div()
                    .w_full()
                    .bg(WarmPalette::card())
                    .border_b_1()
                    .border_color(WarmPalette::border())
                    .px_5()
                    .py_3()
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_2p5()
                                    .when_some(folder_badge_info, |this, (txt, bg, fg)| {
                                        this.child(
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(bg)
                                                .text_color(fg)
                                                .text_size(px(aux_px))
                                                .font_weight(gpui_kit::FontWeight::BOLD)
                                                .child(txt),
                                        )
                                    })
                                    .when(self.header_renaming, |this| {
                                        let ws = ws.clone();
                                        this.child(
                                            div()
                                                .w(px(360.))
                                                .child(Input::new(&self.header_rename_input)),
                                        )
                                        .child(
                                            Button::new("hdr-rename-save")
                                                .primary()
                                                .small()
                                                .label("保存")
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
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(px(self.base_font_px + 1.0))
                                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                                .text_color(WarmPalette::ink())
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
                                                    "CodeG1 · 护眼原生工作台".to_string()
                                                }),
                                        )
                                    })
                                    .when_some(active_model_badge, |this, (code, bg, fg)| {
                                        this.child(
                                            div()
                                                .flex_shrink_0()
                                                .px_2()
                                                .py_0p5()
                                                .rounded_md()
                                                .bg(bg)
                                                .text_color(fg)
                                                .text_size(px(aux_px))
                                                .font_weight(gpui_kit::FontWeight::BOLD)
                                                .child(code),
                                        )
                                    }),
                            )
                            // Right toolbar: New chat + Font size controls
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .when_some(active_folder_clone, |this, folder| {
                                        let ws = ws.clone();
                                        this.child(
                                            Button::new("hdr-new-chat")
                                                .outline()
                                                .small()
                                                .icon(IconName::Plus)
                                                .label("新对话")
                                                .on_click(move |_, _, cx| {
                                                    ws.update(cx, |this, _| {
                                                        this.bridge.send(
                                                            UiCommand::CreateConversation {
                                                                folder_id: folder.id,
                                                                agent_type: cur_agent,
                                                                title: None,
                                                            },
                                                        );
                                                    });
                                                }),
                                        )
                                    })
                                    .child(
                                        Button::new("font-dec")
                                            .ghost()
                                            .small()
                                            .label("A-")
                                            .on_click({
                                                let ws = ws.clone();
                                                move |_, _, cx| {
                                                    ws.update(cx, |this, cx| {
                                                        this.adjust_font(-1.5, false, cx)
                                                    });
                                                }
                                            }),
                                    )
                                    .child(
                                        Button::new("font-reset")
                                            .ghost()
                                            .small()
                                            .label(format!("{}px", self.base_font_px as i32))
                                            .tooltip("恢复 19px 默认字号 (Cmd+0)")
                                            .on_click({
                                                let ws = ws.clone();
                                                move |_, _, cx| {
                                                    ws.update(cx, |this, cx| {
                                                        this.adjust_font(0.0, true, cx)
                                                    });
                                                }
                                            }),
                                    )
                                    .child(
                                        Button::new("font-inc")
                                            .ghost()
                                            .small()
                                            .label("A+")
                                            .on_click({
                                                let ws = ws.clone();
                                                move |_, _, cx| {
                                                    ws.update(cx, |this, cx| {
                                                        this.adjust_font(1.5, false, cx)
                                                    });
                                                }
                                            }),
                                    ),
                            ),
                    )
                    // Second line: Plain stats & status toast
                    .when(stats_text.is_some() || visible_banner.is_some(), |this| {
                        this.child(
                            div()
                                .w_full()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_3()
                                .text_size(px(aux_px))
                                .when_some(stats_text, |el, s| {
                                    el.child(
                                        div()
                                            .text_color(WarmPalette::ink_muted())
                                            .child(s),
                                    )
                                })
                                .when_some(visible_banner, |el, (msg, is_err)| {
                                    el.child(
                                        div()
                                            .text_color(if is_err {
                                                WarmPalette::error()
                                            } else {
                                                WarmPalette::primary()
                                            })
                                            .child(msg),
                                    )
                                }),
                        )
                    }),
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
                        base_font,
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
                self.base_font_px,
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
                    self.base_font_px,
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
                    self.base_font_px,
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
            // Bottom composer capsule
            .child(render_composer(
                &self.composer_textarea,
                &self.agents,
                self.selected_agent,
                self.preferred_model.as_deref(),
                self.active_connection_id.as_deref(),
                &self.live_config_options,
                self.live_modes.as_ref(),
                self.live_turn.active,
                self.active_folder().is_some(),
                self.base_font_px,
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
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.adjust_font(1.5, false, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.adjust_font(-1.5, false, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.adjust_font(0.0, true, cx)))
            .child(
                h_resizable("codeg-workspace-split")
                    .child(
                        resizable_panel()
                            .size(px(330.))
                            .size_range(px(250.)..px(500.))
                            .child(sidebar_el),
                    )
                    .child(resizable_panel().child(main_area)),
            )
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
            parts.push(format!(
                "耗时 {}",
                format_plain_duration(stats.total_duration_ms)
            ));
        }
        if let (Some(used), Some(max)) = (
            stats.context_window_used_tokens,
            stats.context_window_max_tokens,
        ) {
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
