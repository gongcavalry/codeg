//! Clean, minimalist GPUI sidebar modeled after native Codeg and Antigravity:
//! - Crisp selection hierarchy (active pill + 3px vertical accent bar + semibold title)
//! - Clean icon + title + whisper-quiet relative timestamp (no noisy badge clutter)
//! - Collapsible folder tree (`按目录`) with subtle indent guide line and recent feed (`最近`)
//! - Star toggle only visible when starred or via right-click context menu
//! - Double-click inline rename + right-click context menu

use std::collections::{HashMap, HashSet};

use codeg_lib::db::entities::folder::FolderKind;
use codeg_lib::models::agent::AgentType;
use codeg_lib::models::conversation::DbConversationSummary;
use codeg_lib::models::folder::FolderDetail;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{Icon, Selectable, Sizable as _};
use gpui_kit::{
    Anchor, App, ElementId, Entity, InteractiveElement as _, IntoElement, MouseButton,
    ParentElement as _, RenderOnce, Stateful, StatefulInteractiveElement as _, Styled as _, Window,
    div, prelude::FluentBuilder as _, px, rgba,
};

use crate::badges::{agent_icon, compact_relative_time};
use crate::theme::{UiPalette, UiTypography, render_segmented_pill};

#[derive(IntoElement)]
struct SelectableRow {
    inner: Stateful<gpui_kit::Div>,
    is_selected: bool,
}

impl SelectableRow {
    fn new(inner: Stateful<gpui_kit::Div>, is_selected: bool) -> Self {
        Self { inner, is_selected }
    }
}

impl Selectable for SelectableRow {
    fn selected(mut self, selected: bool) -> Self {
        self.is_selected = selected;
        self
    }

    fn is_selected(&self) -> bool {
        self.is_selected
    }
}

impl RenderOnce for SelectableRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        self.inner
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarMode {
    Recent,
    Folders,
}

#[derive(Debug, Clone)]
pub enum SidebarAction {
    OpenConversation(i32),
    NewChat,
    CreateConversation {
        folder_id: i32,
        agent_type: AgentType,
    },
    PickAndOpenFolder,
    ImportLocalHistory,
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
    BeginInlineRename {
        conversation_id: i32,
        current_title: String,
    },
    CommitInlineRename,
    MarkCompleted(i32),
    DeleteConversation(i32),
    ToggleFolderCollapse(i32),
    ToggleMode(SidebarMode),
    ToggleOnlyStarred,
    ToggleShowHidden,
}

pub struct SidebarModel {
    pub mode: SidebarMode,
    pub only_starred: bool,
    pub show_hidden_in_recent: bool,
    pub collapsed_folders: HashSet<i32>,
    pub renaming_conv_id: Option<i32>,
}

impl Default for SidebarModel {
    fn default() -> Self {
        Self {
            mode: SidebarMode::Recent,
            only_starred: false,
            show_hidden_in_recent: false,
            collapsed_folders: HashSet::new(),
            renaming_conv_id: None,
        }
    }
}

fn folder_display_label(f: &FolderDetail) -> &str {
    f.alias
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(f.name.as_str())
}

#[allow(clippy::too_many_arguments)]
pub fn render_sidebar(
    model: &SidebarModel,
    search_input: &Entity<InputState>,
    search_query: &str,
    rename_input: &Entity<InputState>,
    folders: &[FolderDetail],
    conversations: &[DbConversationSummary],
    active_conversation_id: Option<i32>,
    default_agent: AgentType,
    palette: &UiPalette,
    typo: &UiTypography,
    on_action: impl Fn(SidebarAction, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let folder_map: HashMap<i32, &FolderDetail> = folders.iter().map(|f| (f.id, f)).collect();
    let query = search_query.trim().to_ascii_lowercase();

    let matches_filter = |c: &DbConversationSummary, in_recent: bool| -> bool {
        if model.only_starred && c.starred_at.is_none() {
            return false;
        }
        if in_recent && !model.show_hidden_in_recent && c.hidden_at.is_some() {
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

    let act_new_chat = on_action.clone();
    let act_open_dir = on_action.clone();
    let act_import = on_action.clone();
    let act_recent = on_action.clone();
    let act_folders = on_action.clone();
    let act_star = on_action.clone();
    let act_hidden = on_action.clone();

    let mut scroll_children: Vec<gpui_kit::AnyElement> = Vec::new();

    match model.mode {
        SidebarMode::Recent => {
            let mut pinned: Vec<&DbConversationSummary> = conversations
                .iter()
                .filter(|c| c.pinned_at.is_some() && matches_filter(c, true))
                .collect();
            pinned.sort_by(|a, b| b.pinned_at.cmp(&a.pinned_at));

            let mut recent: Vec<&DbConversationSummary> = conversations
                .iter()
                .filter(|c| c.pinned_at.is_none() && matches_filter(c, true))
                .collect();
            recent.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));

            if !pinned.is_empty() {
                scroll_children.push(
                    div()
                        .px_2()
                        .pt_1()
                        .pb_0p5()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_size(px(typo.meta_px))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(palette.ink_muted)
                        .child(Icon::new(IconName::Pin).xsmall())
                        .child("置顶")
                        .into_any_element(),
                );
                for conv in &pinned {
                    scroll_children.push(
                        render_conversation_row(
                            conv,
                            folder_map.get(&conv.folder_id).copied(),
                            false,
                            active_conversation_id == Some(conv.id),
                            model.renaming_conv_id == Some(conv.id),
                            rename_input,
                            palette,
                            typo,
                            on_action.clone(),
                        )
                        .into_any_element(),
                    );
                }
                if !recent.is_empty() {
                    scroll_children.push(
                        div()
                            .px_2()
                            .pt_2p5()
                            .pb_0p5()
                            .text_size(px(typo.meta_px))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(palette.ink_muted)
                            .child("最近")
                            .into_any_element(),
                    );
                }
            }

            if recent.is_empty() && pinned.is_empty() {
                scroll_children.push(
                    div()
                        .px_3()
                        .py_6()
                        .text_size(px(typo.aux_px))
                        .text_color(palette.ink_muted)
                        .child("暂无会话，点击上方“新建对话”或同步本地历史。")
                        .into_any_element(),
                );
            } else {
                for conv in recent {
                    scroll_children.push(
                        render_conversation_row(
                            conv,
                            folder_map.get(&conv.folder_id).copied(),
                            false,
                            active_conversation_id == Some(conv.id),
                            model.renaming_conv_id == Some(conv.id),
                            rename_input,
                            palette,
                            typo,
                            on_action.clone(),
                        )
                        .into_any_element(),
                    );
                }
            }
        }
        SidebarMode::Folders => {
            let mut folder_convs: HashMap<i32, Vec<&DbConversationSummary>> = HashMap::new();
            for conv in conversations {
                if matches_filter(conv, false) {
                    folder_convs.entry(conv.folder_id).or_default().push(conv);
                }
            }

            let mut ordered_folders: Vec<&FolderDetail> = folders
                .iter()
                .filter(|f| f.kind != FolderKind::Chat)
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

            if ordered_folders.is_empty() {
                scroll_children.push(
                    div()
                        .px_3()
                        .py_6()
                        .text_size(px(typo.aux_px))
                        .text_color(palette.ink_muted)
                        .child("尚未打开任何项目目录，点击右上方文件夹图标添加。")
                        .into_any_element(),
                );
            }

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

                let collapsed = model.collapsed_folders.contains(&folder.id);
                let display_label = folder_display_label(folder).to_string();
                let count_label = list.len().to_string();
                let fid = folder.id;
                let target_agent = folder.default_agent_type.unwrap_or(default_agent);
                let act_toggle = on_action.clone();
                let act_new = on_action.clone();
                let hover_bg = palette.sidebar_hover;

                scroll_children.push(
                    div()
                        .w_full()
                        .pt_1p5()
                        .pb_0p5()
                        .px_1p5()
                        .rounded_md()
                        .hover(move |s| s.bg(hover_bg))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .id(("folder-hdr", fid as usize))
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .cursor_pointer()
                                .on_click(move |_, w, cx| {
                                    act_toggle(SidebarAction::ToggleFolderCollapse(fid), w, cx);
                                })
                                .child(
                                    Icon::new(if collapsed {
                                        IconName::ChevronRight
                                    } else {
                                        IconName::ChevronDown
                                    })
                                    .xsmall()
                                    .text_color(palette.ink_muted),
                                )
                                .child(
                                    Icon::new(IconName::Folder)
                                        .xsmall()
                                        .text_color(palette.ink_muted),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(typo.sidebar_px))
                                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                                        .text_color(palette.ink)
                                        .child(display_label),
                                )
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(typo.meta_px))
                                        .text_color(palette.ink_muted)
                                        .child(count_label),
                                ),
                        )
                        .child(
                            Button::new(("folder-add-conv", fid as usize))
                                .ghost()
                                .compact()
                                .icon(IconName::Plus)
                                .tooltip("在此目录新建对话")
                                .on_click(move |_, w, cx| {
                                    act_new(
                                        SidebarAction::CreateConversation {
                                            folder_id: fid,
                                            agent_type: target_agent,
                                        },
                                        w,
                                        cx,
                                    );
                                }),
                        )
                        .into_any_element(),
                );

                if !collapsed && !list.is_empty() {
                    let mut sorted_list = list.clone();
                    sorted_list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                    let mut child_rows = Vec::with_capacity(sorted_list.len());
                    for conv in sorted_list {
                        child_rows.push(
                            render_conversation_row(
                                conv,
                                None,
                                true,
                                active_conversation_id == Some(conv.id),
                                model.renaming_conv_id == Some(conv.id),
                                rename_input,
                                palette,
                                typo,
                                on_action.clone(),
                            )
                            .into_any_element(),
                        );
                    }
                    scroll_children.push(
                        div()
                            .w_full()
                            .pl_3()
                            .ml_2()
                            .border_l_1()
                            .border_color(palette.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .children(child_rows)
                            .into_any_element(),
                    );
                }
            }
        }
    }

    let hover_action_bg = palette.sidebar_hover;

    div()
        .size_full()
        .bg(palette.sidebar)
        .border_r_1()
        .border_color(palette.border_subtle)
        .px_2p5()
        .pb_2p5()
        .flex()
        .flex_col()
        .gap_2()
        // Top strip for integrated macOS traffic lights + window dragging
        .child(
            div()
                .w_full()
                .h(px(26.))
                .flex_shrink_0()
                .window_control_area(gpui_kit::WindowControlArea::Drag),
        )
        // Row 1: Restrained neutral "新建对话" + open folder + sync history
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .id("sidebar-new-chat")
                        .flex_1()
                        .rounded_lg()
                        .bg(palette.seg_thumb_bg)
                        .border_1()
                        .border_color(palette.border)
                        .hover(move |s| s.bg(hover_action_bg))
                        .px_2p5()
                        .py(px(5.))
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .on_click(move |_, w, cx| {
                            act_new_chat(SidebarAction::NewChat, w, cx);
                        })
                        .child(
                            Icon::new(IconName::SquarePen)
                                .xsmall()
                                .text_color(palette.ink_secondary),
                        )
                        .child(
                            div()
                                .text_size(px(typo.sidebar_px))
                                .font_weight(gpui_kit::FontWeight::MEDIUM)
                                .text_color(palette.ink)
                                .child("新建对话"),
                        ),
                )
                .child(
                    Button::new("open-folder-btn")
                        .ghost()
                        .compact()
                        .icon(IconName::FolderPlus)
                        .tooltip("打开项目目录")
                        .on_click(move |_, w, cx| {
                            act_open_dir(SidebarAction::PickAndOpenFolder, w, cx);
                        }),
                )
                .child(
                    Button::new("import-history-btn")
                        .ghost()
                        .compact()
                        .icon(IconName::RefreshCw)
                        .tooltip("同步 Antigravity / Claude / Codex / Cursor 本地历史")
                        .on_click(move |_, w, cx| {
                            act_import(SidebarAction::ImportLocalHistory, w, cx);
                        }),
                ),
        )
        // Row 2: Search input
        .child(
            div().w_full().child(
                Input::new(search_input)
                    .small()
                    .prefix(Icon::new(IconName::Search).xsmall())
                    .cleanable(true),
            ),
        )
        // Row 3: Clean neutral segmented view switch + subtle Star / Hidden toggles
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .justify_between()
                .gap_1p5()
                .child(
                    div()
                        .flex_1()
                        .rounded_lg()
                        .bg(palette.seg_bg)
                        .p(px(2.))
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            render_segmented_pill(
                                "mode-recent-btn",
                                "最近",
                                model.mode == SidebarMode::Recent,
                                palette,
                                typo.aux_px,
                                move |w, cx| {
                                    act_recent(SidebarAction::ToggleMode(SidebarMode::Recent), w, cx);
                                },
                            )
                            .flex_1(),
                        )
                        .child(
                            render_segmented_pill(
                                "mode-folders-btn",
                                "按目录",
                                model.mode == SidebarMode::Folders,
                                palette,
                                typo.aux_px,
                                move |w, cx| {
                                    act_folders(
                                        SidebarAction::ToggleMode(SidebarMode::Folders),
                                        w,
                                        cx,
                                    );
                                },
                            )
                            .flex_1(),
                        ),
                )
                .child({
                    let hover_bg = palette.sidebar_hover;
                    div()
                        .id("filter-star-btn")
                        .p_1p5()
                        .rounded_md()
                        .border_1()
                        .border_color(if model.only_starred {
                            palette.seg_thumb_border
                        } else {
                            rgba(0x00000000).into()
                        })
                        .bg(if model.only_starred {
                            palette.seg_thumb_bg
                        } else {
                            rgba(0x00000000).into()
                        })
                        .hover(move |s| s.bg(hover_bg))
                        .cursor_pointer()
                        .on_click(move |_, w, cx| {
                            act_star(SidebarAction::ToggleOnlyStarred, w, cx);
                        })
                        .child(Icon::new(IconName::Star).xsmall().text_color(
                            if model.only_starred {
                                palette.star_amber
                            } else {
                                palette.ink_muted
                            },
                        ))
                })
                .when(model.mode == SidebarMode::Recent, |this| {
                    let hover_bg = palette.sidebar_hover;
                    this.child(
                        div()
                            .id("filter-hidden-btn")
                            .p_1p5()
                            .rounded_md()
                            .border_1()
                            .border_color(if model.show_hidden_in_recent {
                                palette.seg_thumb_border
                            } else {
                                rgba(0x00000000).into()
                            })
                            .bg(if model.show_hidden_in_recent {
                                palette.seg_thumb_bg
                            } else {
                                rgba(0x00000000).into()
                            })
                            .hover(move |s| s.bg(hover_bg))
                            .cursor_pointer()
                            .on_click(move |_, w, cx| {
                                act_hidden(SidebarAction::ToggleShowHidden, w, cx);
                            })
                            .child(
                                Icon::new(if model.show_hidden_in_recent {
                                    IconName::Eye
                                } else {
                                    IconName::EyeOff
                                })
                                .xsmall()
                                .text_color(if model.show_hidden_in_recent {
                                    palette.ink
                                } else {
                                    palette.ink_muted
                                }),
                            ),
                    )
                }),
        )
        // Scrollable conversation list
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap(px(2.))
                .children(scroll_children),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_conversation_row(
    conv: &DbConversationSummary,
    folder: Option<&FolderDetail>,
    in_folder_tree: bool,
    is_active: bool,
    is_renaming: bool,
    rename_input: &Entity<InputState>,
    palette: &UiPalette,
    typo: &UiTypography,
    on_action: impl Fn(SidebarAction, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let cid = conv.id;
    let raw_title = conv
        .title
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("新对话")
        .to_string();

    if is_renaming {
        let on_save = on_action.clone();
        return div()
            .w_full()
            .rounded_lg()
            .bg(palette.card)
            .border_1()
            .border_color(palette.border)
            .px_2()
            .py_1()
            .flex()
            .items_center()
            .gap_1()
            .child(div().flex_1().min_w_0().child(Input::new(rename_input).small()))
            .child(
                Button::new(("rename-ok", cid as usize))
                    .ghost()
                    .compact()
                    .icon(IconName::Check)
                    .on_click(move |_, w, cx| {
                        on_save(SidebarAction::CommitInlineRename, w, cx);
                    }),
            )
            .into_any_element();
    }

    let is_starred = conv.starred_at.is_some();
    let is_pinned = conv.pinned_at.is_some();
    let is_hidden = conv.hidden_at.is_some();
    let is_pending_review = conv.status == "pending_review";
    let is_in_progress = conv.status == "in_progress";
    let time_str = compact_relative_time(conv.updated_at);
    let folder_hint = if !in_folder_tree {
        folder.map(|f| folder_display_label(f).to_string())
    } else {
        None
    };

    let row_bg = if is_active {
        palette.sidebar_active
    } else {
        rgba(0x00000000).into()
    };
    let row_border = if is_active {
        palette.sidebar_active_border
    } else {
        rgba(0x00000000).into()
    };
    let row_hover = if is_active {
        palette.sidebar_active
    } else {
        palette.sidebar_hover
    };

    let act_click = on_action.clone();
    let act_star = on_action.clone();
    let act_menu = on_action.clone();
    let title_for_rename = raw_title.clone();
    let title_for_menu = raw_title.clone();
    let border_divider = palette.border_subtle;
    let active_bar_color = palette.sidebar_active_bar;
    let py_val = if typo.body_px >= 17.0 { px(8.) } else { px(6.) };

    let row_card = div()
        .id(("conv-row", cid as usize))
        .w_full()
        .rounded_lg()
        .bg(row_bg)
        .border_1()
        .border_color(row_border)
        .hover(move |s| s.bg(row_hover))
        .pl_1()
        .pr_2()
        .py(py_val)
        .cursor_pointer()
        .on_click(move |ev, w, cx| {
            if ev.click_count() >= 2 {
                act_click(
                    SidebarAction::BeginInlineRename {
                        conversation_id: cid,
                        current_title: title_for_rename.clone(),
                    },
                    w,
                    cx,
                );
            } else {
                act_click(SidebarAction::OpenConversation(cid), w, cx);
            }
        })
        .flex()
        .items_center()
        .gap_1p5()
        // Crisp 3px left selection indicator bar
        .child(
            div()
                .flex_shrink_0()
                .w(px(3.))
                .h(px(16.))
                .rounded_full()
                .when(is_active, |this| this.bg(active_bar_color)),
        )
        // Leading agent glyph or active/pending dot
        .child(if is_in_progress {
            div()
                .flex_shrink_0()
                .size(px(8.))
                .mx(px(3.))
                .rounded_full()
                .bg(palette.in_progress)
                .into_any_element()
        } else if is_pending_review {
            div()
                .flex_shrink_0()
                .size(px(8.))
                .mx(px(3.))
                .rounded_full()
                .bg(palette.pending_review)
                .into_any_element()
        } else {
            Icon::new(agent_icon(conv.agent_type))
                .xsmall()
                .text_color(if is_active {
                    palette.ink
                } else {
                    palette.ink_muted
                })
                .into_any_element()
        })
        // Conversation title
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(typo.sidebar_px))
                .font_weight(if is_active {
                    gpui_kit::FontWeight::SEMIBOLD
                } else {
                    gpui_kit::FontWeight::NORMAL
                })
                .text_color(if is_active {
                    palette.ink
                } else {
                    palette.ink_secondary
                })
                .child(raw_title),
        )
        // Star mark shown only when starred
        .when(is_starred, |this| {
            let act_star = act_star.clone();
            let star_col = palette.star_amber;
            this.child(
                div()
                    .id(("conv-star", cid as usize))
                    .flex_shrink_0()
                    .p_0p5()
                    .rounded_md()
                    .text_color(star_col)
                    .on_click(move |_, w, cx| {
                        cx.stop_propagation();
                        act_star(
                            SidebarAction::ToggleStar {
                                conversation_id: cid,
                                starred: false,
                            },
                            w,
                            cx,
                        );
                    })
                    .child(Icon::new(IconName::Star).xsmall()),
            )
        })
        // Optional subtle folder hint in Recent view
        .when_some(folder_hint, |this, fname| {
            let muted = palette.ink_muted;
            this.child(
                div()
                    .flex_shrink_0()
                    .max_w(px(56.))
                    .truncate()
                    .text_size(px(typo.meta_px))
                    .text_color(muted)
                    .child(fname),
            )
        })
        // Whisper-quiet relative timestamp
        .child(
            div()
                .flex_shrink_0()
                .text_size(px(typo.meta_px))
                .text_color(if is_active {
                    palette.ink_secondary
                } else {
                    palette.ink_muted
                })
                .child(time_str),
        );

    Popover::new(ElementId::Name(format!("conv-ctx-{cid}").into()))
        .mouse_button(MouseButton::Right)
        .anchor(Anchor::TopLeft)
        .trigger(SelectableRow::new(row_card, is_active))
        .content(move |_, _, cx| {
            let pop_entity = cx.entity().clone();
            let act_open = act_menu.clone();
            let act_ren = act_menu.clone();
            let act_pin = act_menu.clone();
            let act_s = act_menu.clone();
            let act_hid = act_menu.clone();
            let act_done = act_menu.clone();
            let act_del = act_menu.clone();
            let t_ren = title_for_menu.clone();

            div()
                .min_w(px(176.))
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    Button::new(("ctx-open", cid as usize))
                        .ghost()
                        .small()
                        .label("打开对话")
                        .on_click({
                            let p = pop_entity.clone();
                            move |_, w, cx| {
                                p.update(cx, |s, cx| s.dismiss(w, cx));
                                act_open(SidebarAction::OpenConversation(cid), w, cx);
                            }
                        }),
                )
                .child(
                    Button::new(("ctx-rename", cid as usize))
                        .ghost()
                        .small()
                        .label("重命名")
                        .on_click({
                            let p = pop_entity.clone();
                            move |_, w, cx| {
                                p.update(cx, |s, cx| s.dismiss(w, cx));
                                act_ren(
                                    SidebarAction::BeginInlineRename {
                                        conversation_id: cid,
                                        current_title: t_ren.clone(),
                                    },
                                    w,
                                    cx,
                                );
                            }
                        }),
                )
                .child(
                    Button::new(("ctx-pin", cid as usize))
                        .ghost()
                        .small()
                        .icon(if is_pinned {
                            IconName::PinOff
                        } else {
                            IconName::Pin
                        })
                        .label(if is_pinned { "取消置顶" } else { "置顶" })
                        .on_click({
                            let p = pop_entity.clone();
                            move |_, w, cx| {
                                p.update(cx, |s, cx| s.dismiss(w, cx));
                                act_pin(
                                    SidebarAction::TogglePin {
                                        conversation_id: cid,
                                        pinned: !is_pinned,
                                    },
                                    w,
                                    cx,
                                );
                            }
                        }),
                )
                .child(
                    Button::new(("ctx-star", cid as usize))
                        .ghost()
                        .small()
                        .icon(IconName::Star)
                        .label(if is_starred { "取消星标" } else { "加星标" })
                        .on_click({
                            let p = pop_entity.clone();
                            move |_, w, cx| {
                                p.update(cx, |s, cx| s.dismiss(w, cx));
                                act_s(
                                    SidebarAction::ToggleStar {
                                        conversation_id: cid,
                                        starred: !is_starred,
                                    },
                                    w,
                                    cx,
                                );
                            }
                        }),
                )
                .child(
                    Button::new(("ctx-hide", cid as usize))
                        .ghost()
                        .small()
                        .icon(if is_hidden {
                            IconName::Eye
                        } else {
                            IconName::EyeOff
                        })
                        .label(if is_hidden {
                            "在最近列表恢复显示"
                        } else {
                            "从最近列表隐藏"
                        })
                        .on_click({
                            let p = pop_entity.clone();
                            move |_, w, cx| {
                                p.update(cx, |s, cx| s.dismiss(w, cx));
                                act_hid(
                                    SidebarAction::ToggleHidden {
                                        conversation_id: cid,
                                        hidden: !is_hidden,
                                    },
                                    w,
                                    cx,
                                );
                            }
                        }),
                )
                .when(is_pending_review, |this| {
                    let p = pop_entity.clone();
                    this.child(
                        Button::new(("ctx-done", cid as usize))
                            .ghost()
                            .small()
                            .icon(IconName::CircleCheck)
                            .label("标为已完成")
                            .on_click(move |_, w, cx| {
                                p.update(cx, |s, cx| s.dismiss(w, cx));
                                act_done(SidebarAction::MarkCompleted(cid), w, cx);
                            }),
                    )
                })
                .child(div().h(px(1.)).bg(border_divider).my_0p5())
                .child(
                    Button::new(("ctx-del", cid as usize))
                        .ghost()
                        .small()
                        .icon(IconName::X)
                        .label("删除对话")
                        .on_click(move |_, w, cx| {
                            pop_entity.update(cx, |s, cx| s.dismiss(w, cx));
                            act_del(SidebarAction::DeleteConversation(cid), w, cx);
                        }),
                )
        })
        .into_any_element()
}
