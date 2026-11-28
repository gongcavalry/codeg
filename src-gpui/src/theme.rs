//! Appearance modes, color palettes, typography scaling, and local persistence.
//!
//! Defaults to clean, minimalist `Light` mode (`14.5px` prose / `13.5px` sidebar)
//! matching native Codeg / Antigravity aesthetics for general users, while
//! providing one-click `Dark` and `EyeCare` (`#f3ede0` warm paper, `19px`
//! large print) modes persisted locally in `<CODEG_DATA_DIR>/ui-appearance.json`.

use std::path::{Path, PathBuf};

use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::{App, Hsla, SharedString, px, rgb, rgba};
use serde::{Deserialize, Serialize};

pub const DEFAULT_STANDARD_BODY_PX: f32 = 14.5;
pub const MIN_STANDARD_BODY_PX: f32 = 12.5;
pub const MAX_STANDARD_BODY_PX: f32 = 22.0;

pub const DEFAULT_EYECARE_BODY_PX: f32 = 19.0;
pub const MIN_EYECARE_BODY_PX: f32 = 16.5;
pub const MAX_EYECARE_BODY_PX: f32 = 26.0;
pub const EYECARE_FONT_FLOOR_PX: f32 = 15.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum AppearanceMode {
    #[default]
    Light,
    Dark,
    EyeCare,
}

impl AppearanceMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Light => "浅色",
            Self::Dark => "深色",
            Self::EyeCare => "护眼大字",
        }
    }

    pub fn is_dark(self) -> bool {
        matches!(self, Self::Dark)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiPreferences {
    #[serde(default)]
    pub mode: AppearanceMode,
    #[serde(default)]
    pub font_offset_px: f32,
    #[serde(default)]
    pub sidebar_folders_mode: bool,
}

impl Default for UiPreferences {
    fn default() -> Self {
        Self {
            mode: AppearanceMode::Light,
            font_offset_px: 0.0,
            sidebar_folders_mode: false,
        }
    }
}

impl UiPreferences {
    fn file_path(data_dir: &Path) -> PathBuf {
        data_dir.join("ui-appearance.json")
    }

    pub fn load(data_dir: &Path) -> Self {
        let path = Self::file_path(data_dir);
        let Ok(raw) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    pub fn save(&self, data_dir: &Path) {
        let path = Self::file_path(data_dir);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UiPalette {
    pub canvas: Hsla,
    pub header_bg: Hsla,
    pub sidebar: Hsla,
    pub sidebar_hover: Hsla,
    pub sidebar_active: Hsla,
    pub sidebar_active_bar: Hsla,
    pub sidebar_active_border: Hsla,
    pub card: Hsla,
    pub composer_bg: Hsla,
    pub muted: Hsla,
    pub user_bubble: Hsla,
    pub ink: Hsla,
    pub ink_secondary: Hsla,
    pub ink_muted: Hsla,
    pub thinking_rail: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub primary: Hsla,
    pub primary_hover: Hsla,
    pub primary_active: Hsla,
    pub primary_fg: Hsla,
    pub accent_soft: Hsla,
    pub star_amber: Hsla,
    pub pending_review: Hsla,
    pub in_progress: Hsla,
    pub success: Hsla,
    pub error: Hsla,
    pub error_bg: Hsla,
    pub selection: Hsla,
    pub scrollbar_thumb: Hsla,
    pub scrollbar_thumb_hover: Hsla,
}

impl UiPalette {
    pub fn for_mode(mode: AppearanceMode) -> Self {
        match mode {
            AppearanceMode::Light => Self {
                canvas: rgb(0xffffff).into(),
                header_bg: rgb(0xffffff).into(),
                sidebar: rgb(0xf7f8fa).into(),
                sidebar_hover: rgb(0xeceff3).into(),
                sidebar_active: rgb(0xe3edfd).into(),
                sidebar_active_bar: rgb(0x2563eb).into(),
                sidebar_active_border: rgb(0xc7dafb).into(),
                card: rgb(0xf8f9fb).into(),
                composer_bg: rgb(0xffffff).into(),
                muted: rgb(0xf2f4f7).into(),
                user_bubble: rgb(0xf2f4f7).into(),
                ink: rgb(0x18181b).into(),
                ink_secondary: rgb(0x3f3f46).into(),
                ink_muted: rgb(0x71717a).into(),
                thinking_rail: rgb(0xd4d4d8).into(),
                border: rgb(0xe4e7ec).into(),
                border_subtle: rgb(0xeef0f4).into(),
                primary: rgb(0x2563eb).into(),
                primary_hover: rgb(0x1d4ed8).into(),
                primary_active: rgb(0x1e40af).into(),
                primary_fg: rgb(0xffffff).into(),
                accent_soft: rgb(0xeff6ff).into(),
                star_amber: rgb(0xd97706).into(),
                pending_review: rgb(0x2563eb).into(),
                in_progress: rgb(0xd97706).into(),
                success: rgb(0x16a34a).into(),
                error: rgb(0xdc2626).into(),
                error_bg: rgb(0xfef2f2).into(),
                selection: rgba(0xbfdbfe99).into(),
                scrollbar_thumb: rgba(0x94a3b866).into(),
                scrollbar_thumb_hover: rgba(0x64748b99).into(),
            },
            AppearanceMode::Dark => Self {
                canvas: rgb(0x131417).into(),
                header_bg: rgb(0x131417).into(),
                sidebar: rgb(0x181a1f).into(),
                sidebar_hover: rgb(0x22252c).into(),
                sidebar_active: rgb(0x1e2c46).into(),
                sidebar_active_bar: rgb(0x3b82f6).into(),
                sidebar_active_border: rgb(0x2d426b).into(),
                card: rgb(0x1a1d23).into(),
                composer_bg: rgb(0x1b1e24).into(),
                muted: rgb(0x21252d).into(),
                user_bubble: rgb(0x232730).into(),
                ink: rgb(0xf1f3f5).into(),
                ink_secondary: rgb(0xb8bec9).into(),
                ink_muted: rgb(0x7e8594).into(),
                thinking_rail: rgb(0x343944).into(),
                border: rgb(0x2a2e38).into(),
                border_subtle: rgb(0x20242c).into(),
                primary: rgb(0x3b82f6).into(),
                primary_hover: rgb(0x60a5fa).into(),
                primary_active: rgb(0x2563eb).into(),
                primary_fg: rgb(0xffffff).into(),
                accent_soft: rgb(0x1e293b).into(),
                star_amber: rgb(0xf59e0b).into(),
                pending_review: rgb(0x60a5fa).into(),
                in_progress: rgb(0xf59e0b).into(),
                success: rgb(0x22c55e).into(),
                error: rgb(0xef4444).into(),
                error_bg: rgb(0x2c1618).into(),
                selection: rgba(0x3b82f666).into(),
                scrollbar_thumb: rgba(0x6b728066).into(),
                scrollbar_thumb_hover: rgba(0x9ca3af99).into(),
            },
            AppearanceMode::EyeCare => Self {
                canvas: rgb(0xf3ede0).into(),
                header_bg: rgb(0xf6f1e5).into(),
                sidebar: rgb(0xe7decb).into(),
                sidebar_hover: rgb(0xddd2bc).into(),
                sidebar_active: rgb(0xfaf6ec).into(),
                sidebar_active_bar: rgb(0x9e4718).into(),
                sidebar_active_border: rgb(0xcbb894).into(),
                card: rgb(0xfaf6ec).into(),
                composer_bg: rgb(0xfaf6ec).into(),
                muted: rgb(0xebe2d0).into(),
                user_bubble: rgb(0xe8dbc3).into(),
                ink: rgb(0x24201a).into(),
                ink_secondary: rgb(0x4a4236).into(),
                ink_muted: rgb(0x6b6152).into(),
                thinking_rail: rgb(0xb8a285).into(),
                border: rgb(0xd5cab4).into(),
                border_subtle: rgb(0xe0d6c2).into(),
                primary: rgb(0x9e4718).into(),
                primary_hover: rgb(0x873b12).into(),
                primary_active: rgb(0x70300d).into(),
                primary_fg: rgb(0xfaf6ec).into(),
                accent_soft: rgb(0xe8d6be).into(),
                star_amber: rgb(0xc27810).into(),
                pending_review: rgb(0x2f6385).into(),
                in_progress: rgb(0xbf6522).into(),
                success: rgb(0x336943).into(),
                error: rgb(0xa6362e).into(),
                error_bg: rgb(0xf2dcd6).into(),
                selection: rgba(0xe0c49fa6).into(),
                scrollbar_thumb: rgba(0x9e8c7270).into(),
                scrollbar_thumb_hover: rgba(0x7a6a55aa).into(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UiTypography {
    pub body_px: f32,
    pub sidebar_px: f32,
    pub meta_px: f32,
    pub aux_px: f32,
    pub mono_px: f32,
}

impl UiTypography {
    pub fn resolve(mode: AppearanceMode, offset_px: f32) -> Self {
        match mode {
            AppearanceMode::Light | AppearanceMode::Dark => {
                let body = (DEFAULT_STANDARD_BODY_PX + offset_px)
                    .clamp(MIN_STANDARD_BODY_PX, MAX_STANDARD_BODY_PX);
                Self {
                    body_px: body,
                    sidebar_px: (body - 1.0).max(12.0),
                    aux_px: (body - 2.0).max(11.5),
                    meta_px: (body - 2.5).max(11.0),
                    mono_px: (body - 1.5).max(12.0),
                }
            }
            AppearanceMode::EyeCare => {
                let body = (DEFAULT_EYECARE_BODY_PX + offset_px)
                    .clamp(MIN_EYECARE_BODY_PX, MAX_EYECARE_BODY_PX);
                Self {
                    body_px: body,
                    sidebar_px: (body - 1.5).max(16.0),
                    aux_px: (body - 2.5).max(EYECARE_FONT_FLOOR_PX),
                    meta_px: (body - 3.5).max(EYECARE_FONT_FLOOR_PX),
                    mono_px: (body - 2.0).max(EYECARE_FONT_FLOOR_PX),
                }
            }
        }
    }
}

/// Apply the selected appearance mode and typography scale to GPUI's global Theme.
pub fn apply_theme(cx: &mut App, mode: AppearanceMode, offset_px: f32) {
    let target_mode = if mode.is_dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    if Theme::global(cx).mode != target_mode {
        Theme::change(target_mode, None, cx);
    }

    let p = UiPalette::for_mode(mode);
    let typo = UiTypography::resolve(mode, offset_px);

    Theme::update(cx, |theme| {
        theme.font_family = SharedString::from("PingFang SC");
        theme.mono_font_family = SharedString::from("Menlo");
        theme.font_size = px(typo.body_px);
        theme.mono_font_size = px(typo.mono_px);
        theme.radius = px(8.0);
        theme.radius_lg = px(12.0);
        theme.shadow = false;
        theme.focus_ring = false;

        let c = &mut theme.colors;
        c.background = p.canvas;
        c.foreground = p.ink;
        c.group_box = p.card;
        c.group_box_foreground = p.ink;
        c.popover = p.card;
        c.popover_foreground = p.ink;

        c.sidebar = p.sidebar;
        c.sidebar_foreground = p.ink;
        c.sidebar_border = p.border;
        c.sidebar_accent = p.sidebar_hover;
        c.sidebar_accent_foreground = p.ink;
        c.sidebar_primary = p.primary;
        c.sidebar_primary_foreground = p.primary_fg;

        c.list = p.sidebar;
        c.list_even = p.sidebar;
        c.list_head = p.sidebar;
        c.list_hover = p.sidebar_hover;
        c.list_active = p.sidebar_active;
        c.list_active_border = p.sidebar_active_border;
        c.list_highlight_foreground = p.primary;

        c.muted = p.muted;
        c.muted_foreground = p.ink_muted;
        c.border = p.border;
        c.input = p.border;
        c.ring = p.primary;
        c.caret = p.primary;
        c.selection = p.selection;
        c.link = p.primary;
        c.link_hover = p.primary_hover;
        c.link_active = p.primary_active;

        c.primary = p.primary;
        c.primary_hover = p.primary_hover;
        c.primary_active = p.primary_active;
        c.primary_foreground = p.primary_fg;

        c.secondary = p.muted;
        c.secondary_hover = p.sidebar_hover;
        c.secondary_active = p.accent_soft;
        c.secondary_foreground = p.ink;

        c.accent = p.accent_soft;
        c.accent_foreground = p.ink;

        c.button = p.muted;
        c.button_hover = p.sidebar_hover;
        c.button_active = p.accent_soft;
        c.button_foreground = p.ink;

        c.button_primary = p.primary;
        c.button_primary_hover = p.primary_hover;
        c.button_primary_active = p.primary_active;
        c.button_primary_foreground = p.primary_fg;

        c.danger = p.error;
        c.danger_foreground = p.primary_fg;
        c.success = p.success;
        c.success_foreground = p.primary_fg;
        c.warning = p.in_progress;
        c.warning_foreground = p.primary_fg;
        c.info = p.pending_review;
        c.info_foreground = p.primary_fg;

        c.title_bar = p.header_bg;
        c.title_bar_border = p.border_subtle;
        c.status_bar = p.header_bg;
        c.status_bar_border = p.border_subtle;

        c.table = p.card;
        c.table_even = p.muted;
        c.table_head = p.muted;
        c.table_head_foreground = p.ink;
        c.table_hover = p.sidebar_hover;
        c.table_row_border = p.border_subtle;
        c.scrollbar = p.canvas;
        c.scrollbar_thumb = p.scrollbar_thumb;
        c.scrollbar_thumb_hover = p.scrollbar_thumb_hover;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::Rgba;

    #[test]
    fn default_preferences_are_standard_light_minimalist() {
        let prefs = UiPreferences::default();
        assert_eq!(prefs.mode, AppearanceMode::Light);
        assert!(!prefs.sidebar_folders_mode);
        let typo = UiTypography::resolve(prefs.mode, prefs.font_offset_px);
        assert_eq!(typo.body_px, 14.5);
        assert_eq!(typo.sidebar_px, 13.5);
        assert_eq!(typo.meta_px, 12.0);
        assert_eq!(typo.mono_px, 13.0);
    }

    #[test]
    fn eye_care_palette_and_font_floors_are_enforced() {
        let p = UiPalette::for_mode(AppearanceMode::EyeCare);
        let canvas: Rgba = p.canvas.into();
        let card: Rgba = p.card.into();
        assert!(canvas.r < 0.98 && canvas.b < 0.92, "eye-care canvas must be warm paper");
        assert!(card.r < 0.99 && card.b < 0.96, "eye-care card must never be pure white");

        let typo = UiTypography::resolve(AppearanceMode::EyeCare, -10.0);
        assert_eq!(typo.body_px, MIN_EYECARE_BODY_PX);
        assert!(typo.aux_px >= EYECARE_FONT_FLOOR_PX);
        assert!(typo.meta_px >= EYECARE_FONT_FLOOR_PX);
        assert!(typo.mono_px >= EYECARE_FONT_FLOOR_PX);
    }

    #[test]
    fn active_row_differs_clearly_from_sidebar_in_all_modes() {
        for mode in [AppearanceMode::Light, AppearanceMode::Dark, AppearanceMode::EyeCare] {
            let p = UiPalette::for_mode(mode);
            let sb: Rgba = p.sidebar.into();
            let act: Rgba = p.sidebar_active.into();
            let bar: Rgba = p.sidebar_active_bar.into();
            let delta_bg = (sb.r - act.r).abs() + (sb.g - act.g).abs() + (sb.b - act.b).abs();
            let delta_bar = (sb.r - bar.r).abs() + (sb.g - bar.g).abs() + (sb.b - bar.b).abs();
            assert!(delta_bg > 0.08, "active row background must stand out in {mode:?}");
            assert!(delta_bar > 0.3, "active bar accent must stand out in {mode:?}");
        }
    }
}
