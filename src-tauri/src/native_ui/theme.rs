//! Eye-care warm paper visual system & macOS CJK font setup.
//!
//! Strictly avoids dark mode, pure `#FFFFFF` white backgrounds, saturated neon
//! colors, and tiny text (<15.5px). Default body size is 19px with generous line
//! height and zoom controls (`16px..=26px`).

use std::path::{Path, PathBuf};

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, CornerRadius, Stroke, TextStyle};

/// Warm eye-care paper palette.
pub struct WarmPaperPalette;

impl WarmPaperPalette {
    /// Main canvas background (`#f3ede0`).
    pub const BG_PAPER: Color32 = Color32::from_rgb(0xf3, 0xed, 0xe0);
    /// Card surface (`#faf6ec`).
    pub const BG_CARD: Color32 = Color32::from_rgb(0xfa, 0xf6, 0xec);
    /// Slightly recessed surface for thinking/tool cards & inputs (`#ebe3d0`).
    pub const BG_ELEVATED: Color32 = Color32::from_rgb(0xeb, 0xe3, 0xd0);
    /// Left sidebar paper (`#ece5d5`).
    pub const BG_SIDEBAR: Color32 = Color32::from_rgb(0xec, 0xe5, 0xd5);
    /// User turn tint (`#eee4cf`).
    pub const BG_USER: Color32 = Color32::from_rgb(0xee, 0xe4, 0xcf);
    /// Selected row highlight (`#e4d7be`).
    pub const BG_SELECTED: Color32 = Color32::from_rgb(0xe4, 0xd7, 0xbe);
    /// Hover tint (`#e8dec9`).
    pub const BG_HOVER: Color32 = Color32::from_rgb(0xe8, 0xde, 0xc9);
    /// Code block background (`#e7dec9`).
    pub const BG_CODE: Color32 = Color32::from_rgb(0xe7, 0xde, 0xc9);

    /// Primary charcoal ink (`#2a2620`).
    pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(0x2a, 0x26, 0x20);
    /// Secondary muted ink (`#544d42`).
    pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(0x54, 0x4d, 0x42);
    /// Tertiary ink (`#6b6255`).
    pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x6b, 0x62, 0x55);

    /// Muted terracotta accent (`#9e5628`).
    pub const ACCENT: Color32 = Color32::from_rgb(0x9e, 0x56, 0x28);
    /// Soft accent fill (`#e8d6c0`).
    pub const ACCENT_SOFT: Color32 = Color32::from_rgb(0xe8, 0xd6, 0xc0);
    /// Focus star amber (`#b87616`).
    pub const STAR_AMBER: Color32 = Color32::from_rgb(0xb8, 0x76, 0x16);
    /// Pending-review soft slate blue (`#3a6b8c`).
    pub const PENDING_REVIEW: Color32 = Color32::from_rgb(0x3a, 0x6b, 0x8c);
    /// In-progress warm amber (`#c26a28`).
    pub const IN_PROGRESS: Color32 = Color32::from_rgb(0xc2, 0x6a, 0x28);
    /// Completed sage green (`#3f6f4c`).
    pub const SUCCESS: Color32 = Color32::from_rgb(0x3f, 0x6f, 0x4c);
    /// Error brick red (`#a33b32`).
    pub const ERROR: Color32 = Color32::from_rgb(0xa3, 0x3b, 0x32);
    /// Error tint (`#f2dfd8`).
    pub const BG_ERROR: Color32 = Color32::from_rgb(0xf2, 0xdf, 0xd8);
    /// Subtle hairline border (`#d4c9b2`).
    pub const BORDER: Color32 = Color32::from_rgb(0xd4, 0xc9, 0xb2);
}

pub const DEFAULT_BASE_FONT_PX: f32 = 19.0;
pub const MIN_BASE_FONT_PX: f32 = 16.0;
pub const MAX_BASE_FONT_PX: f32 = 26.0;
/// Never render auxiliary labels below this floor.
pub const AUX_FONT_FLOOR_PX: f32 = 15.5;

/// Candidate macOS CJK font paths in priority order.
pub fn discover_macos_cjk_fonts() -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();

    // Dynamic scan for system PingFang.ttc under MobileAsset Font8.
    let asset_root = Path::new("/System/Library/AssetsV2/com_apple_MobileAsset_Font8");
    if let Ok(entries) = std::fs::read_dir(asset_root) {
        let mut pingfang_candidates: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path().join("AssetData").join("PingFang.ttc"))
            .filter(|p| p.is_file())
            .collect();
        pingfang_candidates.sort();
        if let Some(pf) = pingfang_candidates.pop() {
            found.push(("PingFangSC".to_string(), pf));
        }
    }

    let static_fallbacks = [
        ("STHeitiMedium", "/System/Library/Fonts/STHeiti Medium.ttc"),
        ("STHeitiLight", "/System/Library/Fonts/STHeiti Light.ttc"),
        ("Songti", "/System/Library/Fonts/Supplemental/Songti.ttc"),
        ("HiraginoSansGB", "/System/Library/Fonts/Hiragino Sans GB.ttc"),
    ];
    for (name, path) in static_fallbacks {
        let pb = PathBuf::from(path);
        if pb.is_file() {
            found.push((name.to_string(), pb));
        }
    }

    found
}

/// Register macOS CJK fonts cleanly so Chinese prose and code blocks render crisp.
pub fn setup_fonts(ctx: &Context) {
    let mut fonts = FontDefinitions::default();
    let candidates = discover_macos_cjk_fonts();

    for (name, path) in candidates {
        match std::fs::read(&path) {
            Ok(bytes) => {
                fonts.font_data.insert(name.clone(), FontData::from_owned(bytes).into());
                if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
                    prop.push(name.clone());
                }
                if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
                    mono.push(name);
                }
            }
            Err(err) => {
                tracing::warn!("[native_ui] failed to load font {}: {err}", path.display());
            }
        }
    }

    ctx.set_fonts(fonts);
}

/// Apply warm eye-care paper visuals and typography sizes (enforcing >= 15.5px).
pub fn apply_theme(ctx: &Context, base_font_px: f32) {
    let base = base_font_px.clamp(MIN_BASE_FONT_PX, MAX_BASE_FONT_PX);
    let small = (base - 2.0).max(AUX_FONT_FLOOR_PX);
    let mono = (base - 1.5).max(AUX_FONT_FLOOR_PX);
    let button = (base - 1.0).max(AUX_FONT_FLOOR_PX);
    let heading = base + 3.0;

    let mut style = (*ctx.style()).clone();
    style.text_styles.insert(TextStyle::Body, FontId::proportional(base));
    style.text_styles.insert(TextStyle::Button, FontId::proportional(button));
    style.text_styles.insert(TextStyle::Small, FontId::proportional(small));
    style.text_styles.insert(TextStyle::Monospace, FontId::monospace(mono));
    style.text_styles.insert(TextStyle::Heading, FontId::proportional(heading));

    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.window_margin = egui::Margin::same(12);
    style.spacing.scroll.bar_width = 10.0;

    let mut visuals = egui::Visuals::light();
    visuals.dark_mode = false;
    visuals.panel_fill = WarmPaperPalette::BG_PAPER;
    visuals.window_fill = WarmPaperPalette::BG_CARD;
    visuals.extreme_bg_color = WarmPaperPalette::BG_ELEVATED;
    visuals.faint_bg_color = WarmPaperPalette::BG_SIDEBAR;
    visuals.code_bg_color = WarmPaperPalette::BG_CODE;
    visuals.override_text_color = Some(WarmPaperPalette::TEXT_PRIMARY);
    visuals.hyperlink_color = WarmPaperPalette::ACCENT;
    visuals.warn_fg_color = WarmPaperPalette::IN_PROGRESS;
    visuals.error_fg_color = WarmPaperPalette::ERROR;
    visuals.selection.bg_fill = WarmPaperPalette::ACCENT_SOFT;
    visuals.selection.stroke = Stroke::new(1.0_f32, WarmPaperPalette::ACCENT);

    visuals.widgets.noninteractive.bg_fill = WarmPaperPalette::BG_CARD;
    visuals.widgets.noninteractive.weak_bg_fill = WarmPaperPalette::BG_ELEVATED;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, WarmPaperPalette::BORDER);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, WarmPaperPalette::TEXT_PRIMARY);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8).into();

    visuals.widgets.inactive.bg_fill = WarmPaperPalette::BG_ELEVATED;
    visuals.widgets.inactive.weak_bg_fill = WarmPaperPalette::BG_ELEVATED;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, WarmPaperPalette::BORDER);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, WarmPaperPalette::TEXT_PRIMARY);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(8).into();

    visuals.widgets.hovered.bg_fill = WarmPaperPalette::BG_HOVER;
    visuals.widgets.hovered.weak_bg_fill = WarmPaperPalette::BG_HOVER;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, WarmPaperPalette::ACCENT);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, WarmPaperPalette::TEXT_PRIMARY);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(8).into();

    visuals.widgets.active.bg_fill = WarmPaperPalette::BG_SELECTED;
    visuals.widgets.active.weak_bg_fill = WarmPaperPalette::BG_SELECTED;
    visuals.widgets.active.bg_stroke = Stroke::new(1.5_f32, WarmPaperPalette::ACCENT);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, WarmPaperPalette::TEXT_PRIMARY);
    visuals.widgets.active.corner_radius = CornerRadius::same(8).into();

    style.visuals = visuals;
    ctx.set_style(style);
}

pub fn badge_color_for_folder(color_name: &str) -> Color32 {
    match color_name.trim().to_ascii_lowercase().as_str() {
        "blue" | "sky" | "slate" => Color32::from_rgb(0x4c, 0x6f, 0x8c),
        "green" | "emerald" | "sage" => Color32::from_rgb(0x4a, 0x73, 0x55),
        "amber" | "yellow" | "orange" => Color32::from_rgb(0xa8, 0x6b, 0x2d),
        "red" | "rose" | "coral" => Color32::from_rgb(0x9e, 0x4b, 0x45),
        "purple" | "violet" | "indigo" => Color32::from_rgb(0x6e, 0x58, 0x82),
        "teal" | "cyan" => Color32::from_rgb(0x3d, 0x75, 0x72),
        _ => WarmPaperPalette::ACCENT,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_cjk_fonts_discoverable() {
        let fonts = discover_macos_cjk_fonts();
        assert!(
            !fonts.is_empty(),
            "expected at least one macOS CJK fallback font on disk"
        );
    }

    #[test]
    fn eye_care_palette_never_pure_white_or_dark() {
        assert_ne!(WarmPaperPalette::BG_PAPER, Color32::WHITE);
        assert_ne!(WarmPaperPalette::BG_CARD, Color32::WHITE);
        assert!(WarmPaperPalette::BG_PAPER.r() > 220);
        assert!(WarmPaperPalette::TEXT_PRIMARY.r() < 60);
    }
}
