//! Antigravity-style clean composer capsule with native macOS IME `Textarea`,
//! compact ghost selectors (Agent, Model, Mode) at bottom-left, and Send / Stop at bottom-right.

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
use crate::badges::{agent_display_name, agent_icon};
use crate::theme::{UiPalette, UiTypography};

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
    palette: &UiPalette,
    typo: &UiTypography,
    on_select_agent: impl Fn(AgentType, &mut Window, &mut App) + Clone + 'static,
    on_select_model: impl Fn(String, String, String, &mut Window, &mut App) + Clone + 'static,
    on_select_mode: impl Fn(String, String, &mut Window, &mut App) + Clone + 'static,
    on_send: impl Fn(&mut Window, &mut App) + Clone + 'static,
    on_cancel: impl Fn(String, &mut Window, &mut App) + Clone + 'static,
) -> impl IntoElement {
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
        .px_6()
        .pb_4()
        .pt_1p5()
        .child(
            div()
                .w_full()
                .max_w(px(820.))
                .rounded_2xl()
                .bg(palette.composer_bg)
                .border_1()
                .border_color(palette.border)
                .px_3p5()
                .py_2p5()
                .flex()
                .flex_col()
                .gap_1p5()
                // Input area on top
                .child(
                    div().w_full().child(
                        Textarea::new(textarea)
                            .appearance(false)
                            .bordered(false),
                    ),
                )
                // Compact bottom toolbar: selectors left, Send / Stop right
                .child(
                    div()
                        .w_full()
                        .pt_0p5()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_1()
                                .child(
                                    Popover::new("agent-picker-pop")
                                        .anchor(Anchor::BottomLeft)
                                        .trigger(
                                            Button::new("agent-picker-btn")
                                                .ghost()
                                                .small()
                                                .icon(agent_icon(selected_agent))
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
                                                .min_w(px(240.))
                                                .max_h(px(340.))
                                                .flex()
                                                .flex_col()
                                                .gap_0p5()
                                                .children(ordered.into_iter().enumerate().map(
                                                    |(idx, (at, avail))| {
                                                        let pop_e = pop_entity.clone();
                                                        let cb = cb.clone();
                                                        let lbl = format!(
                                                            "{}{}",
                                                            agent_display_name(at),
                                                            if avail { "" } else { " (未安装)" }
                                                        );
                                                        let mut btn = Button::new(("agent-item", idx))
                                                            .small()
                                                            .label(lbl);
                                                        if at == selected_agent {
                                                            btn = btn.primary();
                                                        } else {
                                                            btn = btn.ghost();
                                                        }
                                                        btn.on_click(move |_, w, cx| {
                                                            pop_e.update(cx, |p, cx| {
                                                                p.dismiss(w, cx)
                                                            });
                                                            cb(at, w, cx);
                                                        })
                                                    },
                                                ))
                                        }),
                                )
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
                                                        .ghost()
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
                                                        .min_w(px(280.))
                                                        .max_h(px(360.))
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .children(opts.iter().enumerate().map(
                                                            |(idx, (val, name))| {
                                                                let pop_e = pop_entity.clone();
                                                                let cb = cb.clone();
                                                                let cid = cid.clone();
                                                                let cfg_id = cfg_id.clone();
                                                                let val = val.clone();
                                                                let mut btn =
                                                                    Button::new(("m-opt", idx))
                                                                        .small()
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
                                                .px_2()
                                                .py_0p5()
                                                .text_size(px(typo.meta_px))
                                                .text_color(palette.ink_muted)
                                                .child(
                                                    preferred_model
                                                        .unwrap_or("gemini-4-carbon-high")
                                                        .to_string(),
                                                ),
                                        )
                                    },
                                )
                                .when_some(
                                    conn_id_owned.zip(mode_info),
                                    |this, (cid, (cur_id, opts))| {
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
                                                        .ghost()
                                                        .small()
                                                        .label(cur_name)
                                                        .dropdown_caret(true),
                                                )
                                                .content(move |_, _, cx| {
                                                    let pop_entity = cx.entity().clone();
                                                    let cb = cb.clone();
                                                    let cid = cid.clone();
                                                    let cur_id = cur_id.clone();
                                                    div()
                                                        .min_w(px(200.))
                                                        .flex()
                                                        .flex_col()
                                                        .gap_0p5()
                                                        .children(opts.iter().enumerate().map(
                                                            |(idx, (id, name))| {
                                                                let pop_e = pop_entity.clone();
                                                                let cb = cb.clone();
                                                                let cid = cid.clone();
                                                                let id = id.clone();
                                                                let mut btn =
                                                                    Button::new(("mode-opt", idx))
                                                                        .small()
                                                                        .label(name.clone());
                                                                if id == cur_id {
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
                                                                        id.clone(),
                                                                        w,
                                                                        cx,
                                                                    );
                                                                })
                                                            },
                                                        ))
                                                }),
                                        )
                                    },
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .when(is_streaming, |this| {
                                    if let Some(cid) = active_connection_id.map(str::to_string) {
                                        let on_cancel = on_cancel.clone();
                                        this.child(
                                            Button::new("composer-cancel-btn")
                                                .danger()
                                                .small()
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
                                        .small()
                                        .icon(IconName::Send)
                                        .label("发送")
                                        .on_click(move |_, w, cx| on_send(w, cx)),
                                ),
                        ),
                ),
        )
}
