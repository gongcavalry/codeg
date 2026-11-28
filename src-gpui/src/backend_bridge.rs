//! Asynchronous Tokio bridge running the Codeg Rust core engine (`AppState`),
//! pushing updates to GPUI's foreground event loop via `tokio::sync::mpsc`.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use codeg_lib::acp::question::{QuestionAnswer, QuestionSpec};
use codeg_lib::acp::session_state::LiveSessionSnapshot;
use codeg_lib::acp::types::{
    AcpAgentInfo, EventEnvelope, PermissionOptionInfo, PromptInputBlock, SessionConfigOptionInfo,
    SessionModeStateInfo,
};
use codeg_lib::app_state::AppState;
use codeg_lib::commands::acp::{
    acp_find_connection_for_conversation_core, acp_list_agents_core, build_session_runtime_env,
    verify_agent_installed,
};
use codeg_lib::commands::conversations::{
    create_conversation_core, delete_conversation_with_cleanup_core,
    get_folder_conversation_with_live_core, import_local_conversations_core,
    import_selected_sessions_core, list_all_conversations_core, scan_importable_sessions_core,
    sync_conversation_title_to_channels_core, update_conversation_hidden_core,
    update_conversation_pinned_core, update_conversation_starred_core,
    update_conversation_status_core, update_conversation_title_core, ListAllConversationsOptions,
};
use codeg_lib::commands::folders::{
    list_all_folder_details_core, list_open_folder_details_core, open_folder_core,
    update_folder_alias_core, update_folder_default_agent_core,
};
use codeg_lib::models::agent::AgentType;
use codeg_lib::models::conversation::{
    DbConversationDetail, DbConversationSummary, ScanSessionStatus, SelectedSessionKey,
};
use codeg_lib::models::folder::FolderDetail;
use codeg_lib::web::event_bridge::{
    EventEmitter, WebEventBroadcaster, CONVERSATIONS_BULK_CHANGED_EVENT, CONVERSATION_CHANGED_EVENT,
    FOLDER_CHANGED_EVENT,
};
use tokio::sync::{broadcast, mpsc as tokio_mpsc};

#[derive(Debug, Clone)]
pub enum UiCommand {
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
    OpenFolder {
        path: String,
        alias: Option<String>,
        default_agent: Option<AgentType>,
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
    ToastError(String),
}

pub struct BackendBridge {
    cmd_tx: tokio_mpsc::UnboundedSender<UiCommand>,
    _runtime: tokio::runtime::Runtime,
}

impl BackendBridge {
    pub fn start(data_dir: PathBuf) -> Result<(Self, tokio_mpsc::UnboundedReceiver<UiUpdate>), String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("codeg-gpui-rt")
            .build()
            .map_err(|e| format!("无法初始化 Tokio 运行时: {e}"))?;

        let (cmd_tx, mut cmd_rx) = tokio_mpsc::unbounded_channel::<UiCommand>();
        let (update_tx, update_rx) = tokio_mpsc::unbounded_channel::<UiUpdate>();

        let tx_for_boot = update_tx.clone();
        runtime.spawn(async move {
            let state = match boot_core_state(data_dir.clone()).await {
                Ok(s) => s,
                Err(err) => {
                    let _ = tx_for_boot.send(UiUpdate::ToastError(format!("核心引擎初始化失败: {err}")));
                    return;
                }
            };

            // Forward typed ACP InternalEventBus envelopes
            {
                let mut acp_rx = state.acp_event_bus.subscribe();
                let tx = tx_for_boot.clone();
                tokio::spawn(async move {
                    loop {
                        match acp_rx.recv().await {
                            Ok(env) => {
                                if tx.send(UiUpdate::AcpEnvelope(env)).is_err() {
                                    break;
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(n)) => {
                                tracing::warn!("[gpui] ACP event bus lagged {n} envelopes");
                            }
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                });
            }

            // Forward sidebar change events
            {
                let mut web_rx = state.event_broadcaster.subscribe();
                let st = state.clone();
                let tx = tx_for_boot.clone();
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
                                    if let Ok((folders, conversations)) = load_sidebar_bundle(&st).await {
                                        if tx
                                            .send(UiUpdate::SidebarRefreshed {
                                                folders,
                                                conversations,
                                            })
                                            .is_err()
                                        {
                                            break;
                                        }
                                    }
                                }
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => {
                                if let Ok((folders, conversations)) = load_sidebar_bundle(&st).await {
                                    let _ = tx.send(UiUpdate::SidebarRefreshed {
                                        folders,
                                        conversations,
                                    });
                                }
                            }
                            Err(broadcast::error::RecvError::Closed) => break,
                        }
                    }
                });
            }

            match (load_sidebar_bundle(&state).await, acp_list_agents_core(&state.db).await) {
                (Ok((folders, conversations)), Ok(agents)) => {
                    let _ = tx_for_boot.send(UiUpdate::InitialReady {
                        folders,
                        conversations,
                        agents,
                    });
                }
                (Err(e), _) => {
                    let _ = tx_for_boot.send(UiUpdate::ToastError(format!("读取本地会话列表失败: {e}")));
                }
                (_, Err(e)) => {
                    let _ = tx_for_boot.send(UiUpdate::ToastError(format!("读取 Agent 列表失败: {e}")));
                }
            }

            while let Some(cmd) = cmd_rx.recv().await {
                let st = state.clone();
                let tx = update_tx.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_command(&st, &tx, cmd).await {
                        let _ = tx.send(UiUpdate::ToastError(err));
                    }
                });
            }
        });

        Ok((
            Self {
                cmd_tx,
                _runtime: runtime,
            },
            update_rx,
        ))
    }

    pub fn send(&self, cmd: UiCommand) {
        let _ = self.cmd_tx.send(cmd);
    }
}

async fn boot_core_state(data_dir: PathBuf) -> Result<Arc<AppState>, String> {
    std::fs::create_dir_all(&data_dir).map_err(|e| format!("创建数据目录失败: {e}"))?;

    let app_version = env!("CARGO_PKG_VERSION");
    let db = codeg_lib::db::init_database(&data_dir, app_version)
        .await
        .map_err(|e| e.to_string())?;
    codeg_lib::logging::init::apply_persisted_level(&db.conn).await;
    codeg_lib::init_proxy_from_db(&db.conn).await;

    let broadcaster = Arc::new(WebEventBroadcaster::new());
    let event_bus_metrics = Arc::new(codeg_lib::acp::EventBusMetrics::default());
    let acp_event_bus = Arc::new(codeg_lib::acp::InternalEventBus::new(event_bus_metrics));
    let emitter = EventEmitter::web_only(broadcaster.clone(), acp_event_bus.clone());

    let pet_state_handle = codeg_lib::pet_state_mapper::new_pet_state_handle();
    let connection_manager = codeg_lib::app_state::default_connection_manager();
    let cli_runs = codeg_lib::cli_run::CliRunService::new(
        &db,
        &connection_manager,
        emitter.clone(),
        acp_event_bus.clone(),
        data_dir.clone(),
        codeg_lib::cli_run::wire::RuntimeKind::Desktop,
    );
    let cli_access = codeg_lib::cli_run::CliAccess::new(cli_runs.clone(), data_dir.clone());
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
    ) = codeg_lib::app_state::build_delegation_stack(
        &connection_manager,
        db.conn.clone(),
        data_dir.clone(),
    );

    let state = Arc::new(AppState {
        db,
        connection_manager,
        terminal_manager: codeg_lib::app_state::default_terminal_manager(),
        event_broadcaster: broadcaster,
        acp_event_bus,
        emitter,
        data_dir,
        web_server_state: codeg_lib::web::WebServerState::new(),
        chat_channel_manager: codeg_lib::app_state::default_chat_channel_manager(),
        workspace_transfer: Arc::new(
            codeg_lib::workspace_transfer::WorkspaceTransferManager::new_from_env(),
        ),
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
        system_op_lock: codeg_lib::app_state::default_system_op_lock(),
        update_state: codeg_lib::app_state::default_update_state(),
        cli_runs,
        cli_access,
    });
    state
        .connection_manager
        .install_chat_channel(state.chat_channel_manager.clone_ref());

    codeg_lib::commands::delegation::apply_persisted_config(&state.db.conn, &delegation_broker)
        .await;
    codeg_lib::commands::feedback::apply_persisted_feedback_config(
        &state.db.conn,
        &feedback_config,
    )
    .await;
    codeg_lib::commands::question::apply_persisted_question_config(
        &state.db.conn,
        &question_config,
    )
    .await;
    codeg_lib::commands::session_info::apply_persisted_session_info_config(
        &state.db.conn,
        &session_info_config,
    )
    .await;
    codeg_lib::commands::chat_authoring::apply_persisted_chat_authoring_config(
        &state.db.conn,
        &chat_authoring_config,
    )
    .await;

    let terminal_shell_config = state.connection_manager.terminal_shell_config();
    codeg_lib::commands::system_settings::apply_persisted_terminal_settings(
        &state.db.conn,
        &terminal_shell_config,
    )
    .await;

    {
        let listener = codeg_lib::acp::delegation::listener::DelegationListener::new(
            delegation_broker.clone(),
            delegation_tokens,
            Arc::new(codeg_lib::acp::manager::ConnectionManagerParentLookup {
                manager: Arc::new(state.connection_manager.clone_ref()),
            }),
            Arc::new(codeg_lib::acp::manager::ConnectionManagerFeedbackLookup {
                manager: Arc::new(state.connection_manager.clone_ref()),
            }),
            Arc::new(codeg_lib::acp::manager::ConnectionManagerQuestionLookup {
                manager: Arc::new(state.connection_manager.clone_ref()),
            }),
            Arc::new(codeg_lib::commands::session_info::DbSessionInfoLookup::new(
                Arc::new(codeg_lib::db::AppDatabase {
                    conn: state.db.conn.clone(),
                }),
            )),
            Arc::new(codeg_lib::work_task::EngineWorkTaskTools),
            Arc::new(codeg_lib::commands::chat_authoring::DbChatAuthoring::new(
                Arc::new(codeg_lib::db::AppDatabase {
                    conn: state.db.conn.clone(),
                }),
                state.emitter.clone(),
                chat_authoring_config,
            )),
            Arc::new(codeg_lib::acp::browser_tools::NoBrowserTabs),
            Arc::new(codeg_lib::acp::computer_tools::NoComputerDesktop),
            Arc::new(codeg_lib::acp::result_tool::ConnectionManagerResultLookup {
                manager: Arc::new(state.connection_manager.clone_ref()),
            }),
        );
        let service = codeg_lib::acp::delegation::service::DelegationService::new(
            listener,
            delegation_socket_path,
        );
        codeg_lib::acp::delegation::service::install(service.clone());
        tokio::spawn(async move {
            if let Err(e) = service.start().await {
                tracing::error!("[gpui] delegation listener failed: {e}");
            }
        });
    }

    tokio::spawn(codeg_lib::lifecycle_subscriber_task(
        state.db.conn.clone(),
        state.connection_manager.clone_ref(),
        state.acp_event_bus.clone(),
        Some(state.delegation_broker.clone()),
    ));

    if let Some(idle_timeout) = codeg_lib::idle_timeout_from_env() {
        tokio::spawn(codeg_lib::idle_sweep_task(
            state.connection_manager.clone_ref(),
            idle_timeout,
            std::time::Duration::from_secs(codeg_lib::SWEEP_INTERVAL_SECS),
        ));
    }
    tokio::spawn(codeg_lib::scratch_sweep_task());

    if let Some(engine) = codeg_lib::automation::build_engine(
        codeg_lib::db::AppDatabase {
            conn: state.db.conn.clone(),
        },
        state.connection_manager.clone_ref(),
        state.emitter.clone(),
        state.acp_event_bus.clone(),
        state.data_dir.clone(),
    ) {
        tokio::spawn(codeg_lib::automation::run_automation_engine(engine));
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
            "gpui-main".to_string(),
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

async fn handle_command(
    state: &AppState,
    tx: &tokio_mpsc::UnboundedSender<UiUpdate>,
    cmd: UiCommand,
) -> Result<(), String> {
    match cmd {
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
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
            let _ = tx.send(UiUpdate::ImportSummary {
                imported: total_imported,
                updated: total_updated,
                created_folders,
            });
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
                let _ = tx.send(UiUpdate::SidebarRefreshed {
                    folders,
                    conversations,
                });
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
                let snap = if let Some(st) =
                    state.connection_manager.get_state(&info.connection_id).await
                {
                    Some(Box::new(st.read().await.to_snapshot()))
                } else {
                    None
                };
                (Some(info.connection_id), snap)
            } else {
                (None, None)
            };

            let _ = tx.send(UiUpdate::ConversationLoaded {
                detail: Box::new(detail),
                live_connection_id: conn_id,
                snapshot,
            });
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
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
            let _ = tx.send(UiUpdate::ConversationCreated {
                conversation_id: conv_id,
                folder_id,
                agent_type,
            });
        }
        UiCommand::OpenFolder {
            path,
            alias,
            default_agent,
        } => {
            let folder = open_folder_core(&state.db, path)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let folder = if let Some(clean_alias) =
                alias.as_deref().map(str::trim).filter(|s| !s.is_empty())
            {
                update_folder_alias_core(&state.db, folder.id, Some(clean_alias.to_string()))
                    .await
                    .map_err(|e| format!("{e:?}"))?
            } else {
                folder
            };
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
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
            let _ = tx.send(UiUpdate::FolderOpened {
                folder,
                imported_count,
            });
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
                    let _ = tx.send(UiUpdate::ConnectionEstablished {
                        conversation_id,
                        folder_id,
                        agent_type,
                        connection_id: id.clone(),
                        snapshot: snapshot.map(Box::new),
                    });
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
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
        }
        UiCommand::ToggleStar {
            conversation_id,
            starred,
        } => {
            update_conversation_starred_core(&state.db.conn, conversation_id, starred)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
        }
        UiCommand::ToggleHidden {
            conversation_id,
            hidden,
        } => {
            update_conversation_hidden_core(&state.db.conn, conversation_id, hidden)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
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
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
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
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
        }
        UiCommand::DeleteConversation { conversation_id } => {
            delete_conversation_with_cleanup_core(&state.emitter, &state.db.conn, conversation_id)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let (folders, conversations) = load_sidebar_bundle(state).await?;
            let _ = tx.send(UiUpdate::SidebarRefreshed {
                folders,
                conversations,
            });
        }
    }
    Ok(())
}

pub fn extract_model_option(
    options: &[SessionConfigOptionInfo],
) -> Option<(String, String, Vec<(String, String)>)> {
    let opt = options.iter().find(|o| {
        o.category.as_deref() == Some("model") || o.id.eq_ignore_ascii_case("model")
    })?;
    let codeg_lib::acp::types::SessionConfigKindInfo::Select(sel) = &opt.kind else {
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
        }
    }
}
