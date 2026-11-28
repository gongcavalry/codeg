//! Asynchronous bridge connecting `egui` UI with the Rust core backend (`AppState`).
//!
//! All SQLite queries, transcript parsing, ACP process spawning, and event bus
//! subscriptions run on a dedicated multi-threaded Tokio runtime. The GUI thread
//! only sends `UiCommand` messages and drains `UiUpdate` notifications cleanly,
//! guaranteeing zero disk/network blocking on the render loop.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc};

use tokio::sync::{broadcast, mpsc as tokio_mpsc};

use crate::acp::question::{QuestionAnswer, QuestionSpec};
use crate::acp::session_state::LiveSessionSnapshot;
use crate::acp::types::{
    AcpAgentInfo, EventEnvelope, PermissionOptionInfo, PromptInputBlock, SessionConfigOptionInfo,
    SessionModeStateInfo,
};
use crate::app_state::AppState;
use crate::commands::acp::{
    acp_find_connection_for_conversation_core, acp_list_agents_core, build_session_runtime_env,
    verify_agent_installed,
};
use crate::commands::conversations::{
    create_conversation_core, delete_conversation_with_cleanup_core,
    get_folder_conversation_with_live_core, import_local_conversations_core,
    import_selected_sessions_core, list_all_conversations_core, scan_importable_sessions_core,
    sync_conversation_title_to_channels_core, update_conversation_hidden_core,
    update_conversation_pinned_core, update_conversation_starred_core,
    update_conversation_status_core, update_conversation_title_core, ListAllConversationsOptions,
};
use crate::commands::folders::{
    list_all_folder_details_core, list_open_folder_details_core, open_folder_core,
    update_folder_alias_core, update_folder_default_agent_core,
};
use crate::models::agent::AgentType;
use crate::models::conversation::{
    DbConversationDetail, DbConversationSummary, ScanSessionStatus, SelectedSessionKey,
};
use crate::models::folder::FolderDetail;
use crate::web::event_bridge::{
    EventEmitter, WebEventBroadcaster, CONVERSATIONS_BULK_CHANGED_EVENT, CONVERSATION_CHANGED_EVENT,
    FOLDER_CHANGED_EVENT,
};

#[derive(Debug, Clone)]
pub enum UiCommand {
    RefreshAll,
    ImportOpenFoldersAndScan,
    OpenConversation {
        conversation_id: i32,
        mark_reviewed: bool,
    },
    CreateConversation {
        folder_id: i32,
        agent_type: AgentType,
        title: Option<String>,
    },
    OpenFolderWithAlias {
        path: String,
        alias: String,
        default_agent: Option<AgentType>,
    },
    EnsureConnected {
        conversation_id: Option<i32>,
        folder_id: i32,
        agent_type: AgentType,
        working_dir: String,
        external_session_id: Option<String>,
        preferred_model: Option<String>,
    },
    SendPrompt {
        conversation_id: Option<i32>,
        folder_id: i32,
        agent_type: AgentType,
        working_dir: String,
        external_session_id: Option<String>,
        connection_id: Option<String>,
        text: String,
        preferred_model: Option<String>,
        client_message_id: String,
    },
    SetConfigOption {
        connection_id: String,
        config_id: String,
        value_id: String,
    },
    SetMode {
        connection_id: String,
        mode_id: String,
    },
    CancelTurn {
        connection_id: String,
    },
    RespondPermission {
        connection_id: String,
        request_id: String,
        option_id: String,
    },
    AnswerQuestion {
        connection_id: String,
        question_id: String,
        answer: QuestionAnswer,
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
    MarkCompleted {
        conversation_id: i32,
    },
    DeleteConversation {
        conversation_id: i32,
    },
}

#[derive(Debug)]
pub enum UiUpdate {
    InitialReady {
        data_dir: PathBuf,
        folders: Vec<FolderDetail>,
        conversations: Vec<DbConversationSummary>,
        agents: Vec<AcpAgentInfo>,
    },
    SidebarRefreshed {
        folders: Vec<FolderDetail>,
        conversations: Vec<DbConversationSummary>,
    },
    ConversationLoaded {
        detail: Box<DbConversationDetail>,
        live_connection_id: Option<String>,
        snapshot: Option<Box<LiveSessionSnapshot>>,
    },
    ConversationCreated {
        conversation_id: i32,
        folder_id: i32,
        agent_type: AgentType,
    },
    FolderOpened {
        folder: FolderDetail,
        imported_count: u32,
    },
    ConnectionEstablished {
        conversation_id: Option<i32>,
        folder_id: i32,
        agent_type: AgentType,
        connection_id: String,
        snapshot: Option<Box<LiveSessionSnapshot>>,
    },
    AcpEnvelope(Arc<EventEnvelope>),
    ImportSummary {
        imported: u32,
        updated: u32,
        created_folders: u32,
    },
    ToastInfo(String),
    ToastError(String),
}

pub struct BackendBridge {
    cmd_tx: tokio_mpsc::UnboundedSender<UiCommand>,
    update_rx: mpsc::Receiver<UiUpdate>,
    _runtime: tokio::runtime::Runtime,
}

impl BackendBridge {
    pub fn start(ctx: egui::Context, data_dir: PathBuf) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("codeg-native-rt")
            .build()
            .map_err(|e| format!("无法初始化 Tokio 运行时: {e}"))?;

        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<UiCommand>();
        let (update_tx, update_rx) = mpsc::sync_channel::<UiUpdate>(2048);

        let notify_ctx = ctx.clone();
        let emit_update = move |tx: &mpsc::SyncSender<UiUpdate>, msg: UiUpdate| {
            let _ = tx.try_send(msg);
            notify_ctx.request_repaint();
        };

        let tx_for_boot = update_tx.clone();
        let ctx_for_boot = ctx.clone();

        runtime.spawn(async move {
            let state = match boot_core_state(data_dir.clone()).await {
                Ok(s) => s,
                Err(err) => {
                    let _ = tx_for_boot.try_send(UiUpdate::ToastError(format!(
                        "核心引擎初始化失败: {err}"
                    )));
                    ctx_for_boot.request_repaint();
                    return;
                }
            };

            // Forward ACP InternalEventBus envelopes to UI.
            {
                let mut acp_rx = state.acp_event_bus.subscribe();
                let tx = tx_for_boot.clone();
                let ctx_rep = ctx_for_boot.clone();
                tokio::spawn(async move {
                    loop {
                        match acp_rx.recv().await {
                            Ok(env) => {
                                let _ = tx.try_send(UiUpdate::AcpEnvelope(env));
                                ctx_rep.request_repaint();
                            }
                            Err(broadcast::error::RecvError::Lagged(n)) => {
                                tracing::warn!("[native_ui] ACP event stream lagged {n} events");
                            }
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                });
            }

            // Forward sidebar change events from WebEventBroadcaster.
            {
                let mut web_rx = state.event_broadcaster.subscribe();
                let st = state.clone();
                let tx = tx_for_boot.clone();
                let ctx_rep = ctx_for_boot.clone();
                tokio::spawn(async move {
                    loop {
                        match web_rx.recv().await {
                            Ok(ev) => {
                                if matches!(
                                    ev.channel.as_str(),
                                    CONVERSATION_CHANGED_EVENT
                                        | FOLDER_CHANGED_EVENT
                                        | CONVERSATIONS_BULK_CHANGED_EVENT
                                ) {
                                    if let Ok((folders, convs)) = load_sidebar_bundle(&st).await {
                                        let _ = tx.try_send(UiUpdate::SidebarRefreshed {
                                            folders,
                                            conversations: convs,
                                        });
                                        ctx_rep.request_repaint();
                                    }
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => {
                                if let Ok((folders, convs)) = load_sidebar_bundle(&st).await {
                                    let _ = tx.try_send(UiUpdate::SidebarRefreshed {
                                        folders,
                                        conversations: convs,
                                    });
                                    ctx_rep.request_repaint();
                                }
                            }
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                });
            }

            // Initial load
            match (load_sidebar_bundle(&state).await, acp_list_agents_core(&state.db).await) {
                (Ok((folders, conversations)), Ok(agents)) => {
                    let _ = tx_for_boot.try_send(UiUpdate::InitialReady {
                        data_dir: state.data_dir.clone(),
                        folders,
                        conversations,
                        agents,
                    });
                    ctx_for_boot.request_repaint();
                }
                (Err(e), _) => {
                    let _ = tx_for_boot
                        .try_send(UiUpdate::ToastError(format!("读取本地会话列表失败: {e}")));
                    ctx_for_boot.request_repaint();
                }
                (_, Err(e)) => {
                    let _ = tx_for_boot
                        .try_send(UiUpdate::ToastError(format!("读取 Agent 列表失败: {e}")));
                    ctx_for_boot.request_repaint();
                }
            }

            // Command dispatch loop
            while let Some(cmd) = cmd_rx.recv().await {
                let st = state.clone();
                let tx = update_tx.clone();
                let emit = emit_update.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_command(&st, &tx, &emit, cmd).await {
                        emit(&tx, UiUpdate::ToastError(err));
                    }
                });
            }
        });

        Ok(Self {
            cmd_tx,
            update_rx,
            _runtime: runtime,
        })
    }

    pub fn send(&self, cmd: UiCommand) {
        let _ = self.cmd_tx.send(cmd);
    }

    pub fn drain_updates(&self) -> Vec<UiUpdate> {
        let mut out = Vec::new();
        while let Ok(u) = self.update_rx.try_recv() {
            out.push(u);
        }
        out
    }
}

async fn boot_core_state(data_dir: PathBuf) -> Result<Arc<AppState>, String> {
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("创建数据目录失败: {e}"))?;
    std::env::set_var("CODEG_DATA_DIR", &data_dir);

    let app_version = env!("CARGO_PKG_VERSION");
    let db = crate::db::init_database(&data_dir, app_version)
        .await
        .map_err(|e| e.to_string())?;
    crate::logging::init::apply_persisted_level(&db.conn).await;
    crate::init_proxy_from_db(&db.conn).await;

    let broadcaster = Arc::new(WebEventBroadcaster::new());
    let event_bus_metrics = Arc::new(crate::acp::EventBusMetrics::default());
    let acp_event_bus = Arc::new(crate::acp::InternalEventBus::new(event_bus_metrics));
    let emitter = EventEmitter::web_only(broadcaster.clone(), acp_event_bus.clone());

    let pet_state_handle = crate::pet_state_mapper::new_pet_state_handle();
    let connection_manager = crate::app_state::default_connection_manager();
    let cli_runs = crate::cli_run::CliRunService::new(
        &db,
        &connection_manager,
        emitter.clone(),
        acp_event_bus.clone(),
        data_dir.clone(),
        crate::cli_run::wire::RuntimeKind::Desktop,
    );
    let cli_access = crate::cli_run::CliAccess::new(cli_runs.clone(), data_dir.clone());
    let (
        delegation_broker,
        delegation_tokens,
        delegation_socket_path,
        feedback_config,
        question_config,
        session_info_config,
        chat_authoring_config,
        browser_tools_config,
        computer_tools_config,
    ) = crate::app_state::build_delegation_stack(
        &connection_manager,
        db.conn.clone(),
        data_dir.clone(),
    );

    let state = Arc::new(AppState {
        db,
        connection_manager,
        terminal_manager: crate::app_state::default_terminal_manager(),
        event_broadcaster: broadcaster,
        acp_event_bus,
        emitter,
        data_dir,
        web_server_state: crate::web::WebServerState::new(),
        chat_channel_manager: crate::app_state::default_chat_channel_manager(),
        workspace_transfer: Arc::new(crate::workspace_transfer::WorkspaceTransferManager::new_from_env()),
        pet_state: pet_state_handle,
        delegation_broker: delegation_broker.clone(),
        delegation_tokens: delegation_tokens.clone(),
        delegation_socket_path: delegation_socket_path.clone(),
        feedback_config: feedback_config.clone(),
        question_config: question_config.clone(),
        session_info_config: session_info_config.clone(),
        chat_authoring_config: chat_authoring_config.clone(),
        browser_tools_config,
        computer_tools_config,
        computer_service: std::sync::OnceLock::new(),
        system_op_lock: crate::app_state::default_system_op_lock(),
        update_state: crate::app_state::default_update_state(),
        cli_runs,
        cli_access,
    });
    state
        .connection_manager
        .install_chat_channel(state.chat_channel_manager.clone_ref());

    crate::commands::delegation::apply_persisted_config(&state.db.conn, &delegation_broker).await;
    crate::commands::feedback::apply_persisted_feedback_config(&state.db.conn, &feedback_config)
        .await;
    crate::commands::question::apply_persisted_question_config(&state.db.conn, &question_config)
        .await;
    crate::commands::session_info::apply_persisted_session_info_config(
        &state.db.conn,
        &session_info_config,
    )
    .await;
    crate::commands::chat_authoring::apply_persisted_chat_authoring_config(
        &state.db.conn,
        &chat_authoring_config,
    )
    .await;

    let terminal_shell_config = state.connection_manager.terminal_shell_config();
    crate::commands::system_settings::apply_persisted_terminal_settings(
        &state.db.conn,
        &terminal_shell_config,
    )
    .await;

    {
        let listener = crate::acp::delegation::listener::DelegationListener::new(
            delegation_broker.clone(),
            delegation_tokens,
            Arc::new(crate::acp::manager::ConnectionManagerParentLookup {
                manager: Arc::new(state.connection_manager.clone_ref()),
            }),
            Arc::new(crate::acp::manager::ConnectionManagerFeedbackLookup {
                manager: Arc::new(state.connection_manager.clone_ref()),
            }),
            Arc::new(crate::acp::manager::ConnectionManagerQuestionLookup {
                manager: Arc::new(state.connection_manager.clone_ref()),
            }),
            Arc::new(crate::commands::session_info::DbSessionInfoLookup::new(
                Arc::new(crate::db::AppDatabase {
                    conn: state.db.conn.clone(),
                }),
            )),
            Arc::new(crate::work_task::EngineWorkTaskTools),
            Arc::new(crate::commands::chat_authoring::DbChatAuthoring::new(
                Arc::new(crate::db::AppDatabase {
                    conn: state.db.conn.clone(),
                }),
                state.emitter.clone(),
                chat_authoring_config,
            )),
            Arc::new(crate::acp::browser_tools::NoBrowserTabs),
            Arc::new(crate::acp::computer_tools::NoComputerDesktop),
            Arc::new(crate::acp::result_tool::ConnectionManagerResultLookup {
                manager: Arc::new(state.connection_manager.clone_ref()),
            }),
        );
        let service = crate::acp::delegation::service::DelegationService::new(
            listener,
            delegation_socket_path,
        );
        crate::acp::delegation::service::install(service.clone());
        tokio::spawn(async move {
            if let Err(e) = service.start().await {
                tracing::error!("[native_ui] delegation listener failed: {e}");
            }
        });
    }

    tokio::spawn(crate::lifecycle_subscriber_task(
        state.db.conn.clone(),
        state.connection_manager.clone_ref(),
        state.acp_event_bus.clone(),
        Some(state.delegation_broker.clone()),
    ));

    if let Some(idle_timeout) = crate::idle_timeout_from_env() {
        tokio::spawn(crate::idle_sweep_task(
            state.connection_manager.clone_ref(),
            idle_timeout,
            std::time::Duration::from_secs(crate::SWEEP_INTERVAL_SECS),
        ));
    }
    tokio::spawn(crate::scratch_sweep_task());

    if let Some(engine) = crate::automation::build_engine(
        crate::db::AppDatabase {
            conn: state.db.conn.clone(),
        },
        state.connection_manager.clone_ref(),
        state.emitter.clone(),
        state.acp_event_bus.clone(),
        state.data_dir.clone(),
    ) {
        tokio::spawn(crate::automation::run_automation_engine(engine));
    }

    Ok(state)
}

async fn load_sidebar_bundle(
    state: &AppState,
) -> Result<(Vec<FolderDetail>, Vec<DbConversationSummary>), String> {
    let folders = list_all_folder_details_core(&state.db)
        .await
        .map_err(|e| format!("{e:?}"))?;
    let conversations = list_all_conversations_core(
        &state.db.conn,
        &state.emitter,
        &state.chat_channel_manager,
        ListAllConversationsOptions {
            folder_ids: None,
            agent_type: None,
            search: None,
            sort_by: None,
            status: None,
            include_children: false,
        },
    )
    .await
    .map_err(|e| format!("{e:?}"))?;
    Ok((folders, conversations))
}

async fn connect_agent_internal(
    state: &AppState,
    agent_type: AgentType,
    working_dir: String,
    external_session_id: Option<String>,
    preferred_model: Option<String>,
) -> Result<(String, Option<LiveSessionSnapshot>), String> {
    verify_agent_installed(agent_type)
        .await
        .map_err(|e| e.to_string())?;
    let runtime_env = build_session_runtime_env(
        &state.db,
        agent_type,
        external_session_id.as_deref(),
        &state.data_dir,
    )
    .await
    .map_err(|e| e.to_string())?;

    let mut preferred_config = BTreeMap::new();
    if let Some(model) = preferred_model.filter(|s| !s.trim().is_empty()) {
        preferred_config.insert("model".to_string(), model);
    }

    let conn_id = state
        .connection_manager
        .spawn_agent(
            agent_type,
            Some(working_dir),
            external_session_id,
            runtime_env,
            "native-main".to_string(),
            state.emitter.clone(),
            None,
            preferred_config,
        )
        .await
        .map_err(|e| e.to_string())?;

    let snapshot = if let Some(s) = state.connection_manager.get_state(&conn_id).await {
        Some(s.read().await.to_snapshot())
    } else {
        None
    };
    Ok((conn_id, snapshot))
}

async fn handle_command<F>(
    state: &AppState,
    tx: &mpsc::SyncSender<UiUpdate>,
    emit: &F,
    cmd: UiCommand,
) -> Result<(), String>
where
    F: Fn(&mpsc::SyncSender<UiUpdate>, UiUpdate),
{
    match cmd {
        UiCommand::RefreshAll => {
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
        }
        UiCommand::ImportOpenFoldersAndScan => {
            let open_folders = list_open_folder_details_core(&state.db)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let mut total_imported = 0u32;
            let mut total_updated = 0u32;
            for folder in open_folders {
                if let Ok(res) = import_local_conversations_core(
                    &state.db.conn,
                    &state.emitter,
                    &state.chat_channel_manager,
                    folder.id,
                )
                .await
                {
                    total_imported += res.imported;
                    total_updated += res.updated;
                }
            }
            let scan = scan_importable_sessions_core(
                &state.db.conn,
                &state.emitter,
                &state.chat_channel_manager,
            )
            .await
            .map_err(|e| format!("{e:?}"))?;

            let mut selections: Vec<SelectedSessionKey> = Vec::new();
            let mut seen = HashSet::new();
            for folder in &scan.folders {
                for sess in &folder.sessions {
                    if sess.status == ScanSessionStatus::New
                        && seen.insert((sess.agent_type, sess.external_id.clone()))
                    {
                        selections.push(SelectedSessionKey {
                            agent_type: sess.agent_type,
                            external_id: sess.external_id.clone(),
                        });
                    }
                }
            }

            let mut created_folders = 0u32;
            if !selections.is_empty() {
                let res = import_selected_sessions_core(&state.db.conn, &state.emitter, selections)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                total_imported += res.imported;
                total_updated += res.updated;
                created_folders += res.created_folders;
            }

            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
            emit(
                tx,
                UiUpdate::ImportSummary {
                    imported: total_imported,
                    updated: total_updated,
                    created_folders,
                },
            );
        }
        UiCommand::OpenConversation {
            conversation_id,
            mark_reviewed,
        } => {
            let mut detail = get_folder_conversation_with_live_core(
                &state.db.conn,
                &state.connection_manager,
                &state.chat_channel_manager,
                &state.emitter,
                conversation_id,
                None,
            )
            .await
            .map_err(|e| format!("{e:?}"))?;

            if mark_reviewed && detail.summary.status == "pending_review" {
                let _ = update_conversation_status_core(
                    &state.db.conn,
                    conversation_id,
                    "completed".to_string(),
                )
                .await;
                detail.summary.status = "completed".to_string();
                let (folders, conversations) = load_sidebar_bundle(state).await?;
                emit(
                    tx,
                    UiUpdate::SidebarRefreshed {
                        folders,
                        conversations,
                    },
                );
            }

            let live = acp_find_connection_for_conversation_core(
                &state.connection_manager,
                conversation_id,
                detail.summary.external_id.as_deref(),
                detail.summary.agent_type,
            )
            .await
            .ok()
            .flatten();

            let (conn_id, snapshot) = if let Some(info) = live {
                let snap = if let Some(st) = state.connection_manager.get_state(&info.connection_id).await {
                    Some(Box::new(st.read().await.to_snapshot()))
                } else {
                    None
                };
                (Some(info.connection_id), snap)
            } else {
                (None, None)
            };

            emit(
                tx,
                UiUpdate::ConversationLoaded {
                    detail: Box::new(detail),
                    live_connection_id: conn_id,
                    snapshot,
                },
            );
        }
        UiCommand::CreateConversation {
            folder_id,
            agent_type,
            title,
        } => {
            let conv_id = create_conversation_core(&state.db.conn, folder_id, agent_type, title)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
            emit(
                tx,
                UiUpdate::ConversationCreated {
                    conversation_id: conv_id,
                    folder_id,
                    agent_type,
                },
            );
        }
        UiCommand::OpenFolderWithAlias {
            path,
            alias,
            default_agent,
        } => {
            let folder = open_folder_core(&state.db, path)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let folder = update_folder_alias_core(&state.db, folder.id, Some(alias))
                .await
                .map_err(|e| format!("{e:?}"))?;
            let folder = if let Some(at) = default_agent {
                update_folder_default_agent_core(&state.emitter, &state.db, folder.id, Some(at))
                    .await
                    .unwrap_or(folder)
            } else {
                folder
            };
            let imported_count = import_local_conversations_core(
                &state.db.conn,
                &state.emitter,
                &state.chat_channel_manager,
                folder.id,
            )
            .await
            .map(|r| r.imported)
            .unwrap_or(0);
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
            emit(
                tx,
                UiUpdate::FolderOpened {
                    folder,
                    imported_count,
                },
            );
        }
        UiCommand::EnsureConnected {
            conversation_id,
            folder_id,
            agent_type,
            working_dir,
            external_session_id,
            preferred_model,
        } => {
            let (conn_id, snapshot) = connect_agent_internal(
                state,
                agent_type,
                working_dir,
                external_session_id,
                preferred_model,
            )
            .await?;
            emit(
                tx,
                UiUpdate::ConnectionEstablished {
                    conversation_id,
                    folder_id,
                    agent_type,
                    connection_id: conn_id,
                    snapshot: snapshot.map(Box::new),
                },
            );
        }
        UiCommand::SendPrompt {
            conversation_id,
            folder_id,
            agent_type,
            working_dir,
            external_session_id,
            connection_id,
            text,
            preferred_model,
            client_message_id,
        } => {
            let conn_id = match connection_id {
                Some(id) if state.connection_manager.get_state(&id).await.is_some() => id,
                _ => {
                    let (id, snapshot) = connect_agent_internal(
                        state,
                        agent_type,
                        working_dir,
                        external_session_id,
                        preferred_model,
                    )
                    .await?;
                    emit(
                        tx,
                        UiUpdate::ConnectionEstablished {
                            conversation_id,
                            folder_id,
                            agent_type,
                            connection_id: id.clone(),
                            snapshot: snapshot.map(Box::new),
                        },
                    );
                    id
                }
            };

            state
                .connection_manager
                .send_prompt_linked_with_message_id(
                    &state.db,
                    &conn_id,
                    vec![PromptInputBlock::Text { text }],
                    Some(folder_id),
                    conversation_id,
                    None,
                    Some(client_message_id),
                )
                .await
                .map_err(|e| e.to_string())?;
        }
        UiCommand::SetConfigOption {
            connection_id,
            config_id,
            value_id,
        } => {
            state
                .connection_manager
                .set_config_option(&connection_id, config_id, value_id)
                .await
                .map_err(|e| e.to_string())?;
        }
        UiCommand::SetMode {
            connection_id,
            mode_id,
        } => {
            state
                .connection_manager
                .set_mode(&connection_id, mode_id)
                .await
                .map_err(|e| e.to_string())?;
        }
        UiCommand::CancelTurn { connection_id } => {
            state
                .connection_manager
                .cancel(&state.db.conn, &connection_id)
                .await
                .map_err(|e| e.to_string())?;
        }
        UiCommand::RespondPermission {
            connection_id,
            request_id,
            option_id,
        } => {
            state
                .connection_manager
                .respond_permission(&connection_id, &request_id, &option_id)
                .await
                .map_err(|e| e.to_string())?;
        }
        UiCommand::AnswerQuestion {
            connection_id,
            question_id,
            answer,
        } => {
            state
                .connection_manager
                .answer_question(&connection_id, &question_id, answer)
                .await
                .map_err(|e| e.to_string())?;
        }
        UiCommand::TogglePin {
            conversation_id,
            pinned,
        } => {
            update_conversation_pinned_core(&state.db.conn, conversation_id, pinned)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
        }
        UiCommand::ToggleStar {
            conversation_id,
            starred,
        } => {
            update_conversation_starred_core(&state.db.conn, conversation_id, starred)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
        }
        UiCommand::ToggleHidden {
            conversation_id,
            hidden,
        } => {
            update_conversation_hidden_core(&state.db.conn, conversation_id, hidden)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
        }
        UiCommand::RenameConversation {
            conversation_id,
            title,
        } => {
            update_conversation_title_core(&state.db.conn, conversation_id, title)
                .await
                .map_err(|e| format!("{e:?}"))?;
            sync_conversation_title_to_channels_core(
                &state.db.conn,
                &state.chat_channel_manager,
                conversation_id,
            )
            .await;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
        }
        UiCommand::MarkCompleted { conversation_id } => {
            update_conversation_status_core(
                &state.db.conn,
                conversation_id,
                "completed".to_string(),
            )
            .await
            .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
        }
        UiCommand::DeleteConversation { conversation_id } => {
            delete_conversation_with_cleanup_core(&state.emitter, &state.db.conn, conversation_id)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            emit(
                tx,
                UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                },
            );
        }
    }
    Ok(())
}

/// Helper to locate the model config option in live `SessionConfigOptionInfo`.
pub fn extract_model_option(
    options: &[SessionConfigOptionInfo],
) -> Option<(String, String, Vec<(String, String)>)> {
    let opt = options.iter().find(|o| {
        o.category.as_deref() == Some("model")
            || o.id.eq_ignore_ascii_case("model")
    })?;
    let crate::acp::types::SessionConfigKindInfo::Select(sel) = &opt.kind else {
        return None;
    };
    let mut items: Vec<(String, String)> = sel
        .options
        .iter()
        .map(|o| (o.value.clone(), o.name.clone()))
        .collect();
    for g in &sel.groups {
        for o in &g.options {
            if !items.iter().any(|(v, _)| v == &o.value) {
                items.push((o.value.clone(), o.name.clone()));
            }
        }
    }
    Some((opt.id.clone(), sel.current_value.clone(), items))
}

/// Format mode list cleanly.
pub fn extract_mode_options(modes: &SessionModeStateInfo) -> (&str, Vec<(String, String)>) {
    let list = modes
        .available_modes
        .iter()
        .map(|m| (m.id.clone(), m.name.clone()))
        .collect();
    (&modes.current_mode_id, list)
}

#[derive(Debug, Clone)]
pub struct PendingPermissionCard {
    pub connection_id: String,
    pub request_id: String,
    pub tool_title: String,
    pub tool_detail: String,
    pub options: Vec<PermissionOptionInfo>,
    pub queued: u32,
}

#[derive(Debug, Clone)]
pub struct PendingQuestionCard {
    pub connection_id: String,
    pub question_id: String,
    pub questions: Vec<QuestionSpec>,
    pub selected_single: Vec<Option<String>>,
    pub selected_multi: Vec<HashSet<String>>,
    pub free_text: Vec<String>,
}

impl PendingQuestionCard {
    pub fn new(connection_id: String, question_id: String, questions: Vec<QuestionSpec>) -> Self {
        let len = questions.len();
        Self {
            connection_id,
            question_id,
            questions,
            selected_single: vec![None; len],
            selected_multi: vec![HashSet::new(); len],
            free_text: vec![String::new(); len],
        }
    }
}
