//! Warm eye-care paper theme and macOS CoreText PingFang typography.
//!
//! Strictly avoids dark mode, pure `#FFFFFF` white backgrounds, saturated neon
//! colors, and tiny text (<15px). Default prose font is 19px with Menlo 17px
//! for code blocks.

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{Hsla, SharedString, rgb, rgba};
use gpui_kit::{App, px};

pub const DEFAULT_BASE_FONT_PX: f32 = 19.0;
pub const MIN_BASE_FONT_PX: f32 = 16.0;
pub const MAX_BASE_FONT_PX: f32 = 26.0;
pub const AUX_FONT_FLOOR_PX: f32 = 15.0;

pub struct WarmPalette;

impl WarmPalette {
    /// Main canvas warm paper (`#f5efe2`).
    pub fn canvas() -> Hsla {
        rgb(0xf5efe2).into()
    }
    /// Left sidebar warm parchment (`#ebe3d3`).
    pub fn sidebar() -> Hsla {
        rgb(0xebe3d3).into()
    }
    /// Sidebar hover surface (`#e2d8c3`).
    pub fn sidebar_hover() -> Hsla {
        rgb(0xe2d8c3).into()
    }
    /// Card / composer / popover surface (`#faf6ec`).
    pub fn card() -> Hsla {
        rgb(0xfaf6ec).into()
    }
    /// Code block & tool output surface (`#ede5d5`).
    pub fn muted() -> Hsla {
        rgb(0xede5d5).into()
    }
    /// User prompt bubble (`#efe3ce`).
    pub fn user_bubble() -> Hsla {
        rgb(0xefe3ce).into()
    }
    /// Primary charcoal ink (`#2a2620`).
    pub fn ink() -> Hsla {
        rgb(0x2a2620).into()
    }
    /// Secondary / thinking ink (`#5c5448`).
    pub fn ink_muted() -> Hsla {
        rgb(0x5c5448).into()
    }
    /// Thinking guide rail (`#b59e82`).
    pub fn thinking_rail() -> Hsla {
        rgb(0xb59e82).into()
    }
    /// Subtle warm border (`#dcd2be`).
    pub fn border() -> Hsla {
        rgb(0xdcd2be).into()
    }
    /// Muted terracotta primary (`#9e5628`).
    pub fn primary() -> Hsla {
        rgb(0x9e5628).into()
    }
    pub fn primary_hover() -> Hsla {
        rgb(0x8c4a21).into()
    }
    pub fn primary_active() -> Hsla {
        rgb(0x7a3f1b).into()
    }
    /// Soft accent wash (`#e8d5bd`).
    pub fn accent_soft() -> Hsla {
        rgb(0xe8d5bd).into()
    }
    /// Focus star amber (`#c47d18`).
    pub fn star_amber() -> Hsla {
        rgb(0xc47d18).into()
    }
    /// Pending-review soft slate blue (`#3a6b8c`).
    pub fn pending_review() -> Hsla {
        rgb(0x3a6b8c).into()
    }
    /// In-progress warm amber (`#c26a28`).
    pub fn in_progress() -> Hsla {
        rgb(0xc26a28).into()
    }
    /// Success sage green (`#3d6e4c`).
    pub fn success() -> Hsla {
        rgb(0x3d6e4c).into()
    }
    /// Error brick red (`#a63a32`).
    pub fn error() -> Hsla {
        rgb(0xa63a32).into()
    }
    /// Soft error card background (`#f3dfd9`).
    pub fn error_bg() -> Hsla {
        rgb(0xf3dfd9).into()
    }
    /// Text selection highlight (`#e5cdb0` @ 65%).
    pub fn selection() -> Hsla {
        rgba(0xe5cdb0a6).into()
    }
}

pub fn warm_font_px(base_font_px: f32) -> f32 {
    base_font_px.clamp(MIN_BASE_FONT_PX, MAX_BASE_FONT_PX)
}

pub fn warm_aux_px(base_font_px: f32) -> f32 {
    (warm_font_px(base_font_px) - 2.5).max(AUX_FONT_FLOOR_PX)
}

pub fn warm_mono_px(base_font_px: f32) -> f32 {
    (warm_font_px(base_font_px) - 2.0).max(AUX_FONT_FLOOR_PX)
}

/// Apply the warm eye-care light theme onto GPUI Component's global Theme.
pub fn apply_warm_paper_theme(cx: &mut App, base_font_px: f32) {
    let base = warm_font_px(base_font_px);
    let mono = warm_mono_px(base);

    // Ensure Light mode is active first (changing mode reloads default light theme).
    if Theme::global(cx).mode.is_dark() {
        Theme::change(ThemeMode::Light, None, cx);
    }

    Theme::update(cx, |theme| {
        theme.font_family = SharedString::from("PingFang SC");
        theme.mono_font_family = SharedString::from("Menlo");
        theme.font_size = px(base);
        theme.mono_font_size = px(mono);
        theme.radius = px(10.0);
        theme.radius_lg = px(14.0);
        theme.shadow = false;
        theme.focus_ring = false;

        let c = &mut theme.colors;
        c.background = WarmPalette::canvas();
        c.foreground = WarmPalette::ink();
        c.group_box = WarmPalette::card();
        c.group_box_foreground = WarmPalette::ink();
        c.popover = WarmPalette::card();
        c.popover_foreground = WarmPalette::ink();

        c.sidebar = WarmPalette::sidebar();
        c.sidebar_foreground = WarmPalette::ink();
        c.sidebar_border = WarmPalette::border();
        c.sidebar_accent = WarmPalette::sidebar_hover();
        c.sidebar_accent_foreground = WarmPalette::ink();
        c.sidebar_primary = WarmPalette::primary();
        c.sidebar_primary_foreground = WarmPalette::card();

        c.list = WarmPalette::sidebar();
        c.list_even = WarmPalette::sidebar();
        c.list_head = WarmPalette::sidebar();
        c.list_hover = WarmPalette::sidebar_hover();
        c.list_active = WarmPalette::card();
        c.list_active_border = WarmPalette::primary();
        c.list_highlight_foreground = WarmPalette::primary();

        c.muted = WarmPalette::muted();
        c.muted_foreground = WarmPalette::ink_muted();
        c.border = WarmPalette::border();
        c.input = WarmPalette::border();
        c.ring = WarmPalette::primary();
        c.caret = WarmPalette::primary();
        c.selection = WarmPalette::selection();
        c.link = WarmPalette::primary();
        c.link_hover = WarmPalette::primary_hover();
        c.link_active = WarmPalette::primary_active();

        c.primary = WarmPalette::primary();
        c.primary_hover = WarmPalette::primary_hover();
        c.primary_active = WarmPalette::primary_active();
        c.primary_foreground = WarmPalette::card();

        c.secondary = WarmPalette::muted();
        c.secondary_hover = WarmPalette::sidebar_hover();
        c.secondary_active = WarmPalette::accent_soft();
        c.secondary_foreground = WarmPalette::ink();

        c.accent = WarmPalette::accent_soft();
        c.accent_foreground = WarmPalette::ink();

        c.button = WarmPalette::muted();
        c.button_hover = WarmPalette::sidebar_hover();
        c.button_active = WarmPalette::accent_soft();
        c.button_foreground = WarmPalette::ink();

        c.button_primary = WarmPalette::primary();
        c.button_primary_hover = WarmPalette::primary_hover();
        c.button_primary_active = WarmPalette::primary_active();
        c.button_primary_foreground = WarmPalette::card();

        c.danger = WarmPalette::error();
        c.danger_foreground = WarmPalette::card();
        c.success = WarmPalette::success();
        c.success_foreground = WarmPalette::card();
        c.warning = WarmPalette::in_progress();
        c.warning_foreground = WarmPalette::card();
        c.info = WarmPalette::pending_review();
        c.info_foreground = WarmPalette::card();

        c.title_bar = WarmPalette::sidebar();
        c.title_bar_border = WarmPalette::border();
        c.status_bar = WarmPalette::sidebar();
        c.status_bar_border = WarmPalette::border();

        c.table = WarmPalette::card();
        c.table_even = WarmPalette::muted();
        c.table_head = WarmPalette::muted();
        c.table_head_foreground = WarmPalette::ink();
        c.table_hover = WarmPalette::sidebar_hover();
        c.table_row_border = WarmPalette::border();
        c.scrollbar = WarmPalette::canvas();
        c.scrollbar_thumb = rgba(0x9e8c7270).into();
        c.scrollbar_thumb_hover = rgba(0x7a6a55aa).into();
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Rgba;

    #[test]
    fn warm_eye_care_palette_and_font_floors() {
        let canvas: Rgba = WarmPalette::canvas().into();
        let card: Rgba = WarmPalette::card().into();
        assert!(canvas.r < 0.99 && canvas.b < 0.94, "canvas must never be pure white");
        assert!(card.r < 0.99 && card.b < 0.96, "card must never be pure white");
        assert_eq!(warm_font_px(DEFAULT_BASE_FONT_PX), 19.0);
        assert!(warm_aux_px(16.0) >= AUX_FONT_FLOOR_PX);
    }
}
