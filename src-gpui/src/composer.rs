//! Warm paper composer capsule with native macOS IME-safe `Textarea`,
//! first-class Antigravity (AGY) agent & live 27-model picker, mode switcher,
//! and turn cancellation.

use codeg_lib::acp::types::{AcpAgentInfo, SessionConfigOptionInfo, SessionModeStateInfo};
use codeg_lib::models::agent::AgentType;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::Sizable as _;
use gpui_kit::{
    Anchor, App, Entity, IntoElement, ParentElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use crate::backend_bridge::{extract_mode_options, extract_model_option};
use crate::badges::agent_display_name;
use crate::theme::{WarmPalette, warm_aux_px};

#[allow(clippy::too_many_arguments)]
pub fn render_composer(
    textarea: &Entity<TextareaState>,
    agents: &[AcpAgentInfo],
    selected_agent: AgentType,
    preferred_model: Option<&str>,
    active_connection_id: Option<&str>,
    config_options: &[SessionConfigOptionInfo],
    modes: Option<&SessionModeStateInfo>,
    is_streaming: bool,
    has_target_folder: bool,
    base_font_px: f32,
    on_select_agent: impl Fn(AgentType, &mut Window, &mut App) + Clone + 'static,
    on_select_model: impl Fn(String, String, String, &mut Window, &mut App) + Clone + 'static,
    on_select_mode: impl Fn(String, String, &mut Window, &mut App) + Clone + 'static,
    on_send: impl Fn(&mut Window, &mut App) + Clone + 'static,
    on_cancel: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
    let aux_px = warm_aux_px(base_font_px);
    let agents_owned = agents.to_vec();
    let conn_id_owned = active_connection_id.map(str::to_string);
    let model_info = extract_model_option(config_options);
    let mode_info = modes.map(|m| {
        let (cur, opts) = extract_mode_options(m);
        (cur.to_string(), opts)
    });

    div()
        .w_full()
        .flex()
        .justify_center()
        .px_4()
        .pb_4()
        .pt_2()
        .child(
            div()
                .w_full()
                .max_w(px(920.))
                .rounded_2xl()
                .bg(WarmPalette::card())
                .border_1()
                .border_color(WarmPalette::border())
                .px_4()
                .py_3()
                .flex()
                .flex_col()
                .gap_2()
                // Selector row: Agent + Model + Mode
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(
                            Popover::new("agent-picker-pop")
                                .anchor(Anchor::BottomLeft)
                                .trigger(
                                    Button::new("agent-picker-btn")
                                        .outline()
                                        .small()
                                        .icon(IconName::Bot)
                                        .label(agent_display_name(selected_agent))
                                        .dropdown_caret(true),
                                )
                                .content(move |_pop, _window, cx| {
                                    let preferred_order = [
                                        AgentType::Antigravity,
                                        AgentType::ClaudeCode,
                                        AgentType::Codex,
                                        AgentType::Cursor,
                                        AgentType::Gemini,
                                        AgentType::Grok,
                                        AgentType::DeepSeek,
                                    ];
                                    let mut ordered = Vec::new();
                                    for at in preferred_order {
                                        if let Some(info) =
                                            agents_owned.iter().find(|a| a.agent_type == at)
                                        {
                                            ordered.push((at, info.available));
                                        } else {
                                            ordered.push((at, at == AgentType::Antigravity));
                                        }
                                    }
                                    for info in &agents_owned {
                                        if !preferred_order.contains(&info.agent_type)
                                            && info.enabled
                                        {
                                            ordered.push((info.agent_type, info.available));
                                        }
                                    }

                                    let pop_entity = cx.entity().clone();
                                    let cb = on_select_agent.clone();
                                    div()
                                        .min_w(px(260.))
                                        .max_h(px(360.))
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .children(ordered.into_iter().enumerate().map(
                                            |(idx, (at, avail))| {
                                                let pop_e = pop_entity.clone();
                                                let cb = cb.clone();
                                                let lbl = format!(
                                                    "{}{}",
                                                    agent_display_name(at),
                                                    if avail { " · 已就绪" } else { "" }
                                                );
                                                let mut btn =
                                                    Button::new(("agent-item", idx)).label(lbl);
                                                if at == selected_agent {
                                                    btn = btn.primary();
                                                } else {
                                                    btn = btn.ghost();
                                                }
                                                btn.on_click(move |_, w, cx| {
                                                    pop_e.update(cx, |p, cx| p.dismiss(w, cx));
                                                    cb(at, w, cx);
                                                })
                                            },
                                        ))
                                }),
                        )
                        // Model picker
                        .when_some(
                            conn_id_owned.clone().zip(model_info),
                            |this, (cid, (cfg_id, cur_val, opts))| {
                                let cur_name = opts
                                    .iter()
                                    .find(|(v, _)| v == &cur_val)
                                    .map(|(_, n)| n.clone())
                                    .unwrap_or_else(|| cur_val.clone());
                                let cb = on_select_model.clone();
                                this.child(
                                    Popover::new("model-picker-pop")
                                        .anchor(Anchor::BottomLeft)
                                        .trigger(
                                            Button::new("model-picker-btn")
                                                .outline()
                                                .small()
                                                .label(cur_name)
                                                .dropdown_caret(true),
                                        )
                                        .content(move |_, _, cx| {
                                            let pop_entity = cx.entity().clone();
                                            let cb = cb.clone();
                                            let cid = cid.clone();
                                            let cfg_id = cfg_id.clone();
                                            let cur_val = cur_val.clone();
                                            div()
                                                .min_w(px(300.))
                                                .max_h(px(380.))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .children(opts.iter().enumerate().map(
                                                    |(idx, (val, name))| {
                                                        let pop_e = pop_entity.clone();
                                                        let cb = cb.clone();
                                                        let cid = cid.clone();
                                                        let cfg_id = cfg_id.clone();
                                                        let val = val.clone();
                                                        let mut btn = Button::new(("m-opt", idx))
                                                            .label(name.clone());
                                                        if val == cur_val {
                                                            btn = btn.primary();
                                                        } else {
                                                            btn = btn.ghost();
                                                        }
                                                        btn.on_click(move |_, w, cx| {
                                                            pop_e.update(cx, |p, cx| {
                                                                p.dismiss(w, cx)
                                                            });
                                                            cb(
                                                                cid.clone(),
                                                                cfg_id.clone(),
                                                                val.clone(),
                                                                w,
                                                                cx,
                                                            );
                                                        })
                                                    },
                                                ))
                                        }),
                                )
                            },
                        )
                        .when(
                            active_connection_id.is_none()
                                && selected_agent == AgentType::Antigravity,
                            |this| {
                                this.child(
                                    div()
                                        .px_2p5()
                                        .py_1()
                                        .rounded_md()
                                        .bg(WarmPalette::muted())
                                        .text_size(px(aux_px))
                                        .text_color(WarmPalette::ink_muted())
                                        .child(format!(
                                            "默认模型: {}（发送后实时加载全部 27 个模型）",
                                            preferred_model.unwrap_or("gemini-4-carbon-high")
                                        )),
                                )
                            },
                        )
                        // Mode picker
                        .when_some(conn_id_owned.zip(mode_info), |this, (cid, (cur_id, opts))| {
                            let cur_name = opts
                                .iter()
                                .find(|(id, _)| id == &cur_id)
                                .map(|(_, n)| n.clone())
                                .unwrap_or_else(|| cur_id.clone());
                            let cb = on_select_mode.clone();
                            this.child(
                                Popover::new("mode-picker-pop")
                                    .anchor(Anchor::BottomLeft)
                                    .trigger(
                                        Button::new("mode-picker-btn")
                                            .outline()
                                            .small()
                                            .label(format!("模式: {cur_name}"))
                                            .dropdown_caret(true),
                                    )
                                    .content(move |_, _, cx| {
                                        let pop_entity = cx.entity().clone();
                                        let cb = cb.clone();
                                        let cid = cid.clone();
                                        let cur_id = cur_id.clone();
                                        div()
                                            .min_w(px(220.))
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .children(opts.iter().enumerate().map(
                                                |(idx, (id, name))| {
                                                    let pop_e = pop_entity.clone();
                                                    let cb = cb.clone();
                                                    let cid = cid.clone();
                                                    let id = id.clone();
                                                    let mut btn = Button::new(("mode-opt", idx))
                                                        .label(name.clone());
                                                    if id == cur_id {
                                                        btn = btn.primary();
                                                    } else {
                                                        btn = btn.ghost();
                                                    }
                                                    btn.on_click(move |_, w, cx| {
                                                        pop_e.update(cx, |p, cx| p.dismiss(w, cx));
                                                        cb(cid.clone(), id.clone(), w, cx);
                                                    })
                                                },
                                            ))
                                    }),
                            )
                        }),
                )
                // Multi-line native Textarea with Apple NSTextInputClient IME support
                .child(
                    div().w_full().child(
                        Textarea::new(textarea)
                            .appearance(false)
                            .bordered(false),
                    ),
                )
                // Bottom status + send / stop bar
                .child(
                    div()
                        .w_full()
                        .pt_1()
                        .border_t_1()
                        .border_color(WarmPalette::border())
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .text_size(px(aux_px))
                                .text_color(if active_connection_id.is_some() {
                                    WarmPalette::success()
                                } else {
                                    WarmPalette::ink_muted()
                                })
                                .child(if active_connection_id.is_some() {
                                    "● ACP 实时通道已连接 · Enter 发送 / Shift+Enter 换行"
                                } else if has_target_folder {
                                    "○ 首次发送自动拉起会话 · Enter 发送 / Shift+Enter 换行"
                                } else {
                                    "○ 请先在左侧选择对话或点击“打开目录”"
                                }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .when(is_streaming, |this| {
                                    if let Some(cid) = active_connection_id.map(str::to_string) {
                                        let on_cancel = on_cancel.clone();
                                        this.child(
                                            Button::new("composer-cancel-btn")
                                                .danger()
                                                .icon(IconName::Square)
                                                .label("停止")
                                                .on_click(move |_, w, cx| {
                                                    on_cancel(cid.clone(), w, cx);
                                                }),
                                        )
                                    } else {
                                        this
                                    }
                                })
                                .child(
                                    Button::new("composer-send-btn")
                                        .primary()
                                        .icon(IconName::Send)
                                        .label("发送")
                                        .on_click(move |_, w, cx| on_send(w, cx)),
                                ),
                        ),
                ),
        )
}
