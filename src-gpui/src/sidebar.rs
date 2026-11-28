//! Left sidebar implementing all `bc` branch customizations in crisp GPUI:
//! - `[最近对话 | 按目录]` segmented switch
//! - Live search bar + Starred (`★`) filter + Show-hidden toggle
//! - Pinned section (`置顶`), Recent feed, and Collapsible Folders (`按目录`)
//! - DSH-style 2-letter model badge + 2-character Chinese folder badge
//! - Single-click to open conversation, double-click title to rename inline
//! - Right-click context menu (`Popover` w/ `MouseButton::Right`) for pin/star/hide/complete/delete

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
    ParentElement as _, RenderOnce, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};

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

use crate::badges::{agent_display_name, folder_badge_chars, folder_badge_colors, model_badge};
use crate::theme::{WarmPalette, warm_aux_px};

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
    base_font_px: f32,
    on_action: impl Fn(SidebarAction, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let aux_px = warm_aux_px(base_font_px);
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

    let act_recent = on_action.clone();
    let act_folders = on_action.clone();
    let act_star = on_action.clone();
    let act_hidden = on_action.clone();
    let act_open_dir = on_action.clone();
    let act_import = on_action.clone();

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
                        .pb_1()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .text_size(px(aux_px))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(WarmPalette::primary())
                        .child(Icon::new(IconName::Pin).xsmall())
                        .child("置顶")
                        .into_any_element(),
                );
                for conv in &pinned {
                    scroll_children.push(
                        render_conversation_row(
                            conv,
                            folder_map.get(&conv.folder_id).copied(),
                            active_conversation_id == Some(conv.id),
                            model.renaming_conv_id == Some(conv.id),
                            rename_input,
                            base_font_px,
                            on_action.clone(),
                        )
                        .into_any_element(),
                    );
                }
                if !recent.is_empty() {
                    scroll_children.push(
                        div()
                            .px_2()
                            .pt_3()
                            .pb_1()
                            .text_size(px(aux_px))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(WarmPalette::ink_muted())
                            .child("最近对话")
                            .into_any_element(),
                    );
                }
            }

            if recent.is_empty() && pinned.is_empty() {
                scroll_children.push(
                    div()
                        .p_4()
                        .text_size(px(aux_px))
                        .text_color(WarmPalette::ink_muted())
                        .child("暂无匹配对话。可点击上方“导入历史”同步 Antigravity / Cursor / Claude 会话。")
                        .into_any_element(),
                );
            } else {
                for conv in recent {
                    scroll_children.push(
                        render_conversation_row(
                            conv,
                            folder_map.get(&conv.folder_id).copied(),
                            active_conversation_id == Some(conv.id),
                            model.renaming_conv_id == Some(conv.id),
                            rename_input,
                            base_font_px,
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
                let badge_text = folder_badge_chars(folder.alias.as_deref(), &folder.name);
                let (b_bg, b_fg) = folder_badge_colors(&folder.color, &badge_text);
                let display_label = match folder.alias.as_deref().map(str::trim) {
                    Some(a) if !a.is_empty() => format!("{a} [{}]", folder.name),
                    _ => folder.name.clone(),
                };
                let fid = folder.id;
                let target_agent = folder.default_agent_type.unwrap_or(default_agent);
                let act_toggle = on_action.clone();
                let act_new = on_action.clone();

                scroll_children.push(
                    div()
                        .w_full()
                        .pt_2()
                        .pb_1()
                        .px_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_1p5()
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
                                    .text_color(WarmPalette::ink_muted()),
                                )
                                .child(
                                    div()
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_md()
                                        .bg(b_bg)
                                        .text_color(b_fg)
                                        .text_size(px(aux_px))
                                        .font_weight(gpui_kit::FontWeight::BOLD)
                                        .child(badge_text),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(aux_px))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .text_color(WarmPalette::ink())
                                        .child(display_label),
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

                if !collapsed {
                    let mut sorted_list = list.clone();
                    sorted_list.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
                    for conv in sorted_list {
                        scroll_children.push(
                            render_conversation_row(
                                conv,
                                None,
                                active_conversation_id == Some(conv.id),
                                model.renaming_conv_id == Some(conv.id),
                                rename_input,
                                base_font_px,
                                on_action.clone(),
                            )
                            .into_any_element(),
                        );
                    }
                }
            }
        }
    }

    div()
        .size_full()
        .bg(WarmPalette::sidebar())
        .border_r_1()
        .border_color(WarmPalette::border())
        .p_3()
        .flex()
        .flex_col()
        .gap_2p5()
        // Mode switch row
        .child(
            div()
                .w_full()
                .p_1()
                .rounded_lg()
                .bg(WarmPalette::muted())
                .flex()
                .items_center()
                .gap_1()
                .child({
                    let mut b = Button::new("mode-recent-btn")
                        .flex_1()
                        .label("最近对话");
                    b = if model.mode == SidebarMode::Recent {
                        b.primary()
                    } else {
                        b.ghost()
                    };
                    b.on_click(move |_, w, cx| {
                        act_recent(SidebarAction::ToggleMode(SidebarMode::Recent), w, cx);
                    })
                })
                .child({
                    let mut b = Button::new("mode-folders-btn")
                        .flex_1()
                        .label("按目录");
                    b = if model.mode == SidebarMode::Folders {
                        b.primary()
                    } else {
                        b.ghost()
                    };
                    b.on_click(move |_, w, cx| {
                        act_folders(SidebarAction::ToggleMode(SidebarMode::Folders), w, cx);
                    })
                }),
        )
        // Search + filter row
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_1p5()
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(search_input)
                            .prefix(Icon::new(IconName::Search).small())
                            .cleanable(true),
                    ),
                )
                .child({
                    let mut b = Button::new("filter-star-btn")
                        .icon(IconName::Star)
                        .tooltip("仅看关注对话");
                    if model.only_starred {
                        b = b.primary();
                    } else {
                        b = b.outline();
                    }
                    b.on_click(move |_, w, cx| {
                        act_star(SidebarAction::ToggleOnlyStarred, w, cx);
                    })
                })
                .when(model.mode == SidebarMode::Recent, |this| {
                    let mut b = Button::new("filter-hidden-btn")
                        .icon(if model.show_hidden_in_recent {
                            IconName::Eye
                        } else {
                            IconName::EyeOff
                        })
                        .tooltip("切换显示已隐藏条目");
                    if model.show_hidden_in_recent {
                        b = b.primary();
                    } else {
                        b = b.outline();
                    }
                    this.child(b.on_click(move |_, w, cx| {
                        act_hidden(SidebarAction::ToggleShowHidden, w, cx);
                    }))
                }),
        )
        // Open folder & import history row
        .child(
            div()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .child(
                    Button::new("open-folder-btn")
                        .flex_1()
                        .outline()
                        .small()
                        .icon(IconName::FolderPlus)
                        .label("打开目录")
                        .on_click(move |_, w, cx| {
                            act_open_dir(SidebarAction::PickAndOpenFolder, w, cx);
                        }),
                )
                .child(
                    Button::new("import-history-btn")
                        .flex_1()
                        .outline()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("导入历史")
                        .tooltip("扫描导入 Antigravity / Claude / Codex / Cursor 会话")
                        .on_click(move |_, w, cx| {
                            act_import(SidebarAction::ImportLocalHistory, w, cx);
                        }),
                ),
        )
        // Scrollable list
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scrollbar()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(scroll_children),
        )
}

fn render_conversation_row(
    conv: &DbConversationSummary,
    folder: Option<&FolderDetail>,
    is_active: bool,
    is_renaming: bool,
    rename_input: &Entity<InputState>,
    base_font_px: f32,
    on_action: impl Fn(SidebarAction, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let aux_px = warm_aux_px(base_font_px);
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
            .rounded_xl()
            .bg(WarmPalette::card())
            .border_1()
            .border_color(WarmPalette::primary())
            .p_2()
            .flex()
            .items_center()
            .gap_1p5()
            .child(div().flex_1().min_w_0().child(Input::new(rename_input)))
            .child(
                Button::new(("rename-ok", cid as usize))
                    .primary()
                    .compact()
                    .icon(IconName::Check)
                    .on_click(move |_, w, cx| {
                        on_save(SidebarAction::CommitInlineRename, w, cx);
                    }),
            )
            .into_any_element();
    }

    let (m_code, m_bg, m_fg) = model_badge(conv.model.as_deref(), conv.agent_type);
    let folder_pill = folder.map(|f| {
        let txt = folder_badge_chars(f.alias.as_deref(), &f.name);
        let (bg, fg) = folder_badge_colors(&f.color, &txt);
        (txt, bg, fg)
    });

    let status_dot_color = match conv.status.as_str() {
        "in_progress" => Some(WarmPalette::in_progress()),
        "pending_review" => Some(WarmPalette::pending_review()),
        _ => None,
    };

    let is_starred = conv.starred_at.is_some();
    let is_pinned = conv.pinned_at.is_some();
    let is_hidden = conv.hidden_at.is_some();
    let is_pending_review = conv.status == "pending_review";
    let updated_hm = conv
        .updated_at
        .with_timezone(&chrono::Local)
        .format("%m/%d")
        .to_string();

    let row_bg = if is_active {
        WarmPalette::card()
    } else {
        WarmPalette::sidebar()
    };
    let row_hover = if is_active {
        WarmPalette::card()
    } else {
        WarmPalette::sidebar_hover()
    };

    let act_click = on_action.clone();
    let act_star = on_action.clone();
    let act_menu = on_action.clone();
    let title_for_rename = raw_title.clone();
    let title_for_menu = raw_title.clone();
    let model_hover: SharedString = format!(
        "{} · {}",
        agent_display_name(conv.agent_type),
        conv.model.as_deref().unwrap_or("默认模型")
    )
    .into();

    let row_card = div()
        .id(("conv-row", cid as usize))
        .w_full()
        .rounded_xl()
        .bg(row_bg)
        .when(is_active, |this| {
            this.border_1()
                .border_color(WarmPalette::border())
                .border_l_3()
                .border_color(WarmPalette::primary())
        })
        .hover(move |s| s.bg(row_hover))
        .px_2p5()
        .py_2()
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
        // Folder badge (in Recent mode)
        .when_some(folder_pill, |this, (txt, bg, fg)| {
            this.child(
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .py_0p5()
                    .rounded_md()
                    .bg(bg)
                    .text_color(fg)
                    .text_size(px(aux_px - 1.0))
                    .font_weight(gpui_kit::FontWeight::BOLD)
                    .child(txt),
            )
        })
        // 2-letter model badge
        .child(
            div()
                .flex_shrink_0()
                .px_1p5()
                .py_0p5()
                .rounded_md()
                .bg(m_bg)
                .text_color(m_fg)
                .text_size(px(aux_px - 1.0))
                .font_weight(gpui_kit::FontWeight::BOLD)
                .child(m_code),
        )
        // Conversation title
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px((base_font_px - 1.5).max(15.5)))
                .font_weight(if is_active {
                    gpui_kit::FontWeight::SEMIBOLD
                } else {
                    gpui_kit::FontWeight::NORMAL
                })
                .text_color(WarmPalette::ink())
                .child(raw_title),
        )
        // Pending review / running status dot right before time
        .when_some(status_dot_color, |this, col| {
            this.child(div().flex_shrink_0().size(px(8.)).rounded_full().bg(col))
        })
        // Star mark right after title (never reorders)
        .child(
            div()
                .id(("conv-star", cid as usize))
                .flex_shrink_0()
                .p_1()
                .rounded_md()
                .text_color(if is_starred {
                    WarmPalette::star_amber()
                } else {
                    WarmPalette::ink_muted()
                })
                .on_click(move |_, w, cx| {
                    cx.stop_propagation();
                    act_star(
                        SidebarAction::ToggleStar {
                            conversation_id: cid,
                            starred: !is_starred,
                        },
                        w,
                        cx,
                    );
                })
                .child(Icon::new(IconName::Star).xsmall()),
        )
        .child(
            div()
                .flex_shrink_0()
                .text_size(px((aux_px - 1.5).max(15.0)))
                .text_color(WarmPalette::ink_muted())
                .child(updated_hm),
        );

    let _ = model_hover;

    // Right-click context menu via Popover(MouseButton::Right)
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
                .min_w(px(190.))
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    Button::new(("ctx-open", cid as usize))
                        .ghost()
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
                        .icon(IconName::Star)
                        .label(if is_starred { "取消关注" } else { "关注" })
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
                        .icon(if is_hidden {
                            IconName::Eye
                        } else {
                            IconName::EyeOff
                        })
                        .label(if is_hidden {
                            "在最近恢复显示"
                        } else {
                            "在最近不显示"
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
                            .icon(IconName::CircleCheck)
                            .label("标为已完成")
                            .on_click(move |_, w, cx| {
                                p.update(cx, |s, cx| s.dismiss(w, cx));
                                act_done(SidebarAction::MarkCompleted(cid), w, cx);
                            }),
                    )
                })
                .child(div().h(px(1.)).bg(WarmPalette::border()).my_0p5())
                .child(
                    Button::new(("ctx-del", cid as usize))
                        .danger()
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
