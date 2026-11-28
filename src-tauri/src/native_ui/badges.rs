//! Compact BC badges & helper formatters:
//! - 2-letter model badge (`H4`, `C4`, `Op`, `So`, `Cx`, `Gk`, ...)
//! - 2-character Chinese folder badge + >=2 Hanzi validation for new folders
//! - Plain-language token & duration formatters

use egui::Color32;

use crate::models::agent::AgentType;

/// True if `c` is a CJK Unified Ideograph (common Hanzi + Extension A).
pub fn is_hanzi(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}')
}

/// True when `input` contains at least two Hanzi characters (mandatory folder alias rule).
pub fn contains_at_least_two_hanzi(input: &str) -> bool {
    input.chars().filter(|&c| is_hanzi(c)).count() >= 2
}

/// Extract a 2-character badge from `alias` (preferring Hanzi) or `folder_name`.
pub fn folder_badge_chars(alias: Option<&str>, folder_name: &str) -> String {
    let source = alias
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(folder_name.trim());

    let hanzi: String = source.chars().filter(|&c| is_hanzi(c)).take(2).collect();
    if hanzi.chars().count() == 2 {
        return hanzi;
    }

    let chars: String = source
        .chars()
        .filter(|c| !c.is_whitespace())
        .take(2)
        .collect();
    if chars.is_empty() {
        "目录".to_string()
    } else if chars.chars().all(|c| c.is_ascii()) {
        chars.to_ascii_uppercase()
    } else {
        chars
    }
}

/// Compact 2-letter model short code + subtle low-saturation tint color.
pub fn model_badge(model: Option<&str>, agent_type: AgentType) -> (&'static str, Color32) {
    let raw = model.unwrap_or("").trim().to_ascii_lowercase();

    if !raw.is_empty() {
        if raw.contains("hydrogen") || raw.contains("gemini-4-h") {
            return ("H4", Color32::from_rgb(0x46, 0x69, 0x8a));
        }
        if raw.contains("carbon") || raw.contains("gemini-4-c") {
            return ("C4", Color32::from_rgb(0x3f, 0x6e, 0x6b));
        }
        if raw.contains("gemini-3") || raw.contains("3.5-pro") {
            return ("G3", Color32::from_rgb(0x4f, 0x72, 0x85));
        }
        if raw.contains("gemini") {
            return ("Gm", Color32::from_rgb(0x4f, 0x72, 0x85));
        }
        if raw.contains("opus") {
            return ("Op", Color32::from_rgb(0x8e, 0x52, 0x30));
        }
        if raw.contains("sonnet") {
            return ("So", Color32::from_rgb(0x9e, 0x63, 0x35));
        }
        if raw.contains("haiku") {
            return ("Ha", Color32::from_rgb(0x7c, 0x68, 0x45));
        }
        if raw.contains("gpt-6") || raw.contains("gpt6") {
            return ("G6", Color32::from_rgb(0x46, 0x70, 0x54));
        }
        if raw.contains("gpt-5") || raw.contains("gpt5") {
            return ("G5", Color32::from_rgb(0x4d, 0x75, 0x58));
        }
        if raw.contains("gpt-4") || raw.contains("gpt4") {
            return ("G4", Color32::from_rgb(0x55, 0x75, 0x5d));
        }
        if raw.contains("o4") {
            return ("O4", Color32::from_rgb(0x4d, 0x75, 0x58));
        }
        if raw.contains("o3") {
            return ("O3", Color32::from_rgb(0x4d, 0x75, 0x58));
        }
        if raw.contains("codex") {
            return ("Cx", Color32::from_rgb(0x4a, 0x6d, 0x58));
        }
        if raw.contains("deepseek-r1") || raw.contains("reasoner") {
            return ("R1", Color32::from_rgb(0x49, 0x5c, 0x86));
        }
        if raw.contains("deepseek") {
            return ("Ds", Color32::from_rgb(0x49, 0x5c, 0x86));
        }
        if raw.contains("grok") {
            return ("Gk", Color32::from_rgb(0x5c, 0x53, 0x46));
        }
        if raw.contains("kimi") {
            return ("Km", Color32::from_rgb(0x6c, 0x58, 0x7a));
        }
        if raw.contains("qwen") {
            return ("Qw", Color32::from_rgb(0x63, 0x5b, 0x80));
        }
        if raw.contains("composer") {
            return ("Cp", Color32::from_rgb(0x56, 0x65, 0x78));
        }
    }

    match agent_type {
        AgentType::Antigravity => ("Ag", Color32::from_rgb(0x46, 0x69, 0x8a)),
        AgentType::ClaudeCode => ("Cc", Color32::from_rgb(0x94, 0x57, 0x32)),
        AgentType::Codex => ("Cx", Color32::from_rgb(0x4a, 0x6d, 0x58)),
        AgentType::Cursor => ("Cu", Color32::from_rgb(0x56, 0x65, 0x78)),
        AgentType::DeepSeek => ("Ds", Color32::from_rgb(0x49, 0x5c, 0x86)),
        AgentType::Grok => ("Gk", Color32::from_rgb(0x5c, 0x53, 0x46)),
        AgentType::Gemini => ("Gm", Color32::from_rgb(0x4f, 0x72, 0x85)),
        AgentType::OpenCode => ("Oc", Color32::from_rgb(0x63, 0x5d, 0x4d)),
        AgentType::OpenClaw => ("Ow", Color32::from_rgb(0x63, 0x5d, 0x4d)),
        AgentType::Cline => ("Cl", Color32::from_rgb(0x5c, 0x6a, 0x4f)),
        AgentType::Hermes => ("Hm", Color32::from_rgb(0x73, 0x5b, 0x48)),
        AgentType::CodeBuddy => ("Cb", Color32::from_rgb(0x4f, 0x6b, 0x69)),
        AgentType::KimiCode => ("Km", Color32::from_rgb(0x6c, 0x58, 0x7a)),
        AgentType::Pi => ("Pi", Color32::from_rgb(0x6c, 0x5f, 0x48)),
        AgentType::Qoder => ("Qd", Color32::from_rgb(0x4a, 0x68, 0x74)),
        AgentType::Kiro => ("Kr", Color32::from_rgb(0x68, 0x59, 0x75)),
        AgentType::ZCode => ("Zc", Color32::from_rgb(0x5e, 0x61, 0x52)),
        AgentType::Trae => ("Tr", Color32::from_rgb(0x49, 0x6d, 0x61)),
        AgentType::CommandCode => ("Cm", Color32::from_rgb(0x5b, 0x61, 0x6b)),
        AgentType::MiniMaxCode => ("Mm", Color32::from_rgb(0x77, 0x55, 0x61)),
        AgentType::Custom(_) => ("Ai", Color32::from_rgb(0x64, 0x5d, 0x50)),
    }
}

/// Human-friendly agent label in Chinese UI.
pub fn agent_display_name(agent_type: AgentType) -> &'static str {
    match agent_type {
        AgentType::Antigravity => "Antigravity (AGY)",
        AgentType::ClaudeCode => "Claude Code",
        AgentType::Codex => "Codex",
        AgentType::Cursor => "Cursor",
        AgentType::Gemini => "Gemini CLI",
        AgentType::Grok => "Grok",
        AgentType::DeepSeek => "DeepSeek",
        AgentType::OpenCode => "OpenCode",
        AgentType::OpenClaw => "OpenClaw",
        AgentType::Cline => "Cline",
        AgentType::Hermes => "Hermes",
        AgentType::CodeBuddy => "CodeBuddy",
        AgentType::KimiCode => "Kimi Code",
        AgentType::Pi => "Pi",
        AgentType::Qoder => "Qoder",
        AgentType::Kiro => "Kiro",
        AgentType::ZCode => "ZCode",
        AgentType::Trae => "TRAE",
        AgentType::CommandCode => "Command Code",
        AgentType::MiniMaxCode => "MiniMax",
        AgentType::Custom(s) => s,
    }
}

/// Plain-language Chinese formatting for token counts (approx. Chinese chars).
pub fn format_plain_tokens(tokens: u64) -> String {
    if tokens >= 10_000 {
        format!("{:.1}万", tokens as f64 / 10_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}千", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

/// Plain-language duration in Chinese (`1.2秒`, `2分15秒`).
pub fn format_plain_duration(duration_ms: u64) -> String {
    let secs = duration_ms as f64 / 1000.0;
    if secs < 60.0 {
        format!("{secs:.1}秒")
    } else {
        let mins = (duration_ms / 1000) / 60;
        let rem_secs = (duration_ms / 1000) % 60;
        format!("{mins}分{rem_secs}秒")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_badge_short_codes_work() {
        assert_eq!(model_badge(Some("gemini-4-hydrogen-high"), AgentType::Antigravity).0, "H4");
        assert_eq!(model_badge(Some("gemini-4-carbon-high"), AgentType::Antigravity).0, "C4");
        assert_eq!(model_badge(Some("claude-opus-5-5-high"), AgentType::ClaudeCode).0, "Op");
        assert_eq!(model_badge(Some("gpt-5.3-codex"), AgentType::Codex).0, "G5");
        assert_eq!(model_badge(None, AgentType::Antigravity).0, "Ag");
    }

    #[test]
    fn folder_badge_and_hanzi_validation() {
        assert!(!contains_at_least_two_hanzi("codeg"));
        assert!(!contains_at_least_two_hanzi("工a"));
        assert!(contains_at_least_two_hanzi("工具箱"));
        assert_eq!(folder_badge_chars(Some("鱼网人才"), "yu-hr"), "鱼网");
        assert_eq!(folder_badge_chars(None, "bc-tools"), "BC");
    }
}
