//! DSH-style compact badges, folder Hanzi rules, plain-language stats, and
//! clean single-line human summaries for tool calls.

use chrono::{DateTime, Local, Utc};
use codeg_lib::models::agent::AgentType;
use gpui_kit::assets::IconName;
use gpui_kit::{Hsla, rgb};

pub fn agent_icon(agent_type: AgentType) -> IconName {
    match agent_type {
        AgentType::Antigravity => IconName::Sparkles,
        AgentType::Codex | AgentType::OpenCode | AgentType::Cursor | AgentType::CommandCode => {
            IconName::SquareTerminal
        }
        _ => IconName::Bot,
    }
}

pub fn compact_relative_time(dt: DateTime<Utc>) -> String {
    let now = Utc::now();
    let secs = (now - dt).num_seconds().max(0);
    if secs < 60 {
        return "刚刚".to_string();
    }
    if secs < 3600 {
        return format!("{}m", secs / 60);
    }
    let local_dt = dt.with_timezone(&Local);
    let local_now = now.with_timezone(&Local);
    if local_dt.date_naive() == local_now.date_naive() {
        return format!("{}h", secs / 3600);
    }
    local_dt.format("%m/%d").to_string()
}

/// True if `c` is a CJK Unified Ideograph (common Hanzi + Extension A).
#[allow(dead_code)]
pub fn is_hanzi(c: char) -> bool {
    matches!(c, '\u{3400}'..='\u{4DBF}' | '\u{4E00}'..='\u{9FFF}')
}

/// True when `input` contains at least two Hanzi characters (mandatory folder alias rule).
#[allow(dead_code)]
pub fn contains_at_least_two_hanzi(input: &str) -> bool {
    input.chars().filter(|&c| is_hanzi(c)).count() >= 2
}

/// Extract a 2-character DSH badge from `alias` or `folder_name` (stripping `BC` prefix / `工作区` suffix).
#[allow(dead_code)]
pub fn folder_badge_chars(alias: Option<&str>, folder_name: &str) -> String {
    let raw = alias
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(folder_name.trim());

    let cleaned = raw
        .trim_start_matches("BC")
        .trim_start_matches("bc")
        .trim_end_matches("工作区")
        .trim();
    let src = if cleaned.is_empty() { raw } else { cleaned };

    let hanzi: String = src.chars().filter(|&c| is_hanzi(c)).take(2).collect();
    if hanzi.chars().count() == 2 {
        return hanzi;
    }

    let chars: String = src.chars().filter(|c| !c.is_whitespace()).take(2).collect();
    if chars.is_empty() {
        "目录".to_string()
    } else if chars.chars().all(|c| c.is_ascii()) {
        chars.to_ascii_uppercase()
    } else {
        chars
    }
}

/// Low-saturation DSH light-pill colors `(background, foreground)` for folder badge.
#[allow(dead_code)]
pub fn folder_badge_colors(color_name: &str, badge_text: &str) -> (Hsla, Hsla) {
    let key = color_name.trim().to_ascii_lowercase();
    match key.as_str() {
        "blue" | "sky" | "slate" => (rgb(0xdbe8f4).into(), rgb(0x285173).into()),
        "orange" | "amber" | "yellow" => (rgb(0xf4e4cf).into(), rgb(0x824b18).into()),
        "purple" | "violet" | "indigo" => (rgb(0xe8e0f0).into(), rgb(0x553b73).into()),
        "red" | "rose" | "coral" => (rgb(0xf3dedc).into(), rgb(0x82332e).into()),
        "green" | "emerald" | "sage" => (rgb(0xdbe9de).into(), rgb(0x2d5e3b).into()),
        "teal" | "cyan" => (rgb(0xd9eae8).into(), rgb(0x285c59).into()),
        _ => match badge_text {
            "工具" | "BC" => (rgb(0xdbe8f4).into(), rgb(0x285173).into()),
            "电商" => (rgb(0xf4e4cf).into(), rgb(0x824b18).into()),
            "个人" => (rgb(0xe8e0f0).into(), rgb(0x553b73).into()),
            "公司" => (rgb(0xf3dedc).into(), rgb(0x82332e).into()),
            "共享" => (rgb(0xdbe9de).into(), rgb(0x2d5e3b).into()),
            _ => (rgb(0xe6dfd0).into(), rgb(0x50493e).into()),
        },
    }
}

/// DSH 2-letter model badge `(code, pill_bg, pill_fg)`.
#[allow(dead_code)]
pub fn model_badge(model: Option<&str>, agent_type: AgentType) -> (&'static str, Hsla, Hsla) {
    let raw = model.unwrap_or("").trim().to_ascii_lowercase();

    let (blue_bg, blue_fg) = (Hsla::from(rgb(0xdbe8f4)), Hsla::from(rgb(0x244e73)));
    let (green_bg, green_fg) = (Hsla::from(rgb(0xdcead8)), Hsla::from(rgb(0x2c5933)));
    let (terra_bg, terra_fg) = (Hsla::from(rgb(0xf2e1d5)), Hsla::from(rgb(0x854322)));
    let (purple_bg, purple_fg) = (Hsla::from(rgb(0xe8dff0)), Hsla::from(rgb(0x583b75)));
    let (red_bg, red_fg) = (Hsla::from(rgb(0xf2dddc)), Hsla::from(rgb(0x873432)));
    let (teal_bg, teal_fg) = (Hsla::from(rgb(0xd8eae7)), Hsla::from(rgb(0x235954)));
    let (stone_bg, stone_fg) = (Hsla::from(rgb(0xe6dfd0)), Hsla::from(rgb(0x4d463b)));

    if !raw.is_empty() {
        if raw.contains("hydrogen") || raw.contains("gemini-4-h") {
            return ("H4", blue_bg, blue_fg);
        }
        if raw.contains("carbon") || raw.contains("gemini-4-c") {
            return ("C4", teal_bg, teal_fg);
        }
        if raw.contains("gemini-3") || raw.contains("3.5-pro") {
            return ("G3", blue_bg, blue_fg);
        }
        if raw.contains("gemini") {
            return ("GM", blue_bg, blue_fg);
        }
        if raw.contains("opus") {
            return ("OP", terra_bg, terra_fg);
        }
        if raw.contains("sonnet") {
            return ("SO", terra_bg, terra_fg);
        }
        if raw.contains("haiku") {
            return ("HA", stone_bg, stone_fg);
        }
        if raw.contains("gpt-6") || raw.contains("gpt6") {
            return ("G6", purple_bg, purple_fg);
        }
        if raw.contains("gpt-5") || raw.contains("gpt5") {
            return ("G5", purple_bg, purple_fg);
        }
        if raw.contains("gpt-4") || raw.contains("gpt4") || raw.contains("gpt") {
            return ("GP", purple_bg, purple_fg);
        }
        if raw.contains("o4") {
            return ("O4", purple_bg, purple_fg);
        }
        if raw.contains("o3") {
            return ("O3", purple_bg, purple_fg);
        }
        if raw.contains("codex") {
            return ("CX", green_bg, green_fg);
        }
        if raw.contains("deepseek-r1") || raw.contains("reasoner") {
            return ("R1", red_bg, red_fg);
        }
        if raw.contains("deepseek") {
            return ("DS", red_bg, red_fg);
        }
        if raw.contains("grok") {
            return ("GK", green_bg, green_fg);
        }
        if raw.contains("kimi-k3") || raw.contains("k3") {
            return ("K3", blue_bg, blue_fg);
        }
        if raw.contains("kimi") {
            return ("KM", purple_bg, purple_fg);
        }
        if raw.contains("qwen") {
            return ("QW", purple_bg, purple_fg);
        }
        if raw.contains("composer") {
            return ("CP", stone_bg, stone_fg);
        }
    }

    match agent_type {
        AgentType::Antigravity => ("AG", blue_bg, blue_fg),
        AgentType::ClaudeCode => ("CC", terra_bg, terra_fg),
        AgentType::Codex => ("CX", green_bg, green_fg),
        AgentType::Cursor => ("CU", stone_bg, stone_fg),
        AgentType::DeepSeek => ("DS", red_bg, red_fg),
        AgentType::Grok => ("GK", green_bg, green_fg),
        AgentType::Gemini => ("GM", blue_bg, blue_fg),
        AgentType::OpenCode => ("OC", stone_bg, stone_fg),
        AgentType::OpenClaw => ("OW", stone_bg, stone_fg),
        AgentType::Cline => ("CL", teal_bg, teal_fg),
        AgentType::Hermes => ("HM", terra_bg, terra_fg),
        AgentType::CodeBuddy => ("CB", teal_bg, teal_fg),
        AgentType::KimiCode => ("KM", purple_bg, purple_fg),
        AgentType::Pi => ("PI", stone_bg, stone_fg),
        AgentType::Qoder => ("QD", blue_bg, blue_fg),
        AgentType::Kiro => ("KR", purple_bg, purple_fg),
        AgentType::ZCode => ("ZC", stone_bg, stone_fg),
        AgentType::Trae => ("TR", teal_bg, teal_fg),
        AgentType::CommandCode => ("CM", stone_bg, stone_fg),
        AgentType::MiniMaxCode => ("MM", red_bg, red_fg),
        AgentType::Custom(_) => ("AI", stone_bg, stone_fg),
    }
}

pub fn agent_display_name(agent_type: AgentType) -> &'static str {
    match agent_type {
        AgentType::Antigravity => "Antigravity",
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

pub fn format_plain_tokens(tokens: u64) -> String {
    if tokens >= 10_000 {
        format!("{:.1}万", tokens as f64 / 10_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}千", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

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

/// Distill a tool call's name and JSON/raw input into `(IconName, clean_label, clean_one_line_summary)`.
pub fn summarize_tool_call(tool_name: &str, input_preview: Option<&str>) -> (IconName, String, String) {
    let lower = tool_name.to_ascii_lowercase();
    let icon = if lower.contains("command")
        || lower.contains("bash")
        || lower.contains("shell")
        || lower.contains("exec")
    {
        IconName::SquareTerminal
    } else if lower.contains("edit")
        || lower.contains("write")
        || lower.contains("patch")
        || lower.contains("replace")
    {
        IconName::FilePen
    } else if lower.contains("read")
        || lower.contains("view")
        || lower.contains("cat")
        || lower.contains("file")
    {
        IconName::FileText
    } else if lower.contains("search")
        || lower.contains("grep")
        || lower.contains("find")
        || lower.contains("glob")
    {
        IconName::Search
    } else if lower.contains("web") || lower.contains("fetch") || lower.contains("url") {
        IconName::Globe
    } else {
        IconName::Hammer
    };

    let clean_summary = input_preview
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(extract_human_summary_from_input)
        .unwrap_or_default();

    (icon, tool_name.to_string(), clean_summary)
}

fn extract_human_summary_from_input(raw: &str) -> String {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) {
        if let Some(obj) = val.as_object() {
            let preferred_keys = [
                "toolSummary",
                "CommandLine",
                "command",
                "cmd",
                "Path",
                "AbsolutePath",
                "TargetFile",
                "file_path",
                "path",
                "Query",
                "query",
                "Pattern",
                "pattern",
                "url",
                "SearchPath",
                "description",
                "title",
            ];
            for key in preferred_keys {
                if let Some(s) = obj.get(key).and_then(|v| v.as_str()) {
                    let s = s.trim();
                    if !s.is_empty() {
                        return truncate_one_line(s, 96);
                    }
                }
            }
            for (k, v) in obj {
                if let Some(s) = v.as_str() {
                    let s = s.trim();
                    if !s.is_empty() {
                        return truncate_one_line(&format!("{k}: {s}"), 96);
                    }
                }
            }
        }
    }
    truncate_one_line(raw, 96)
}

fn truncate_one_line(s: &str, max_chars: usize) -> String {
    let one_line = s.replace(['\r', '\n'], " ");
    let compact = one_line.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    for (idx, ch) in compact.chars().enumerate() {
        if idx >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_badge_and_folder_badge_rules_work() {
        assert_eq!(model_badge(Some("gemini-4-hydrogen-high"), AgentType::Antigravity).0, "H4");
        assert_eq!(model_badge(Some("gemini-4-carbon-high"), AgentType::Antigravity).0, "C4");
        assert_eq!(model_badge(Some("claude-opus-5-5-high"), AgentType::ClaudeCode).0, "OP");
        assert_eq!(model_badge(Some("gpt-5.3-codex"), AgentType::Codex).0, "G5");
        assert_eq!(model_badge(None, AgentType::Antigravity).0, "AG");

        assert!(!contains_at_least_two_hanzi("codeg"));
        assert!(contains_at_least_two_hanzi("工具箱"));
        assert_eq!(folder_badge_chars(Some("BC工具工作区"), "bc-tools"), "工具");
        assert_eq!(folder_badge_chars(Some("电商"), "bc-commerce"), "电商");
    }

    #[test]
    fn tool_call_summary_distills_json_cleanly() {
        let (_icon, name, summary) = summarize_tool_call(
            "run_command",
            Some(r#"{"CommandLine":"cargo test --lib","WaitMsBeforeAsync":5000}"#),
        );
        assert_eq!(name, "run_command");
        assert_eq!(summary, "cargo test --lib");

        let (_icon2, _name2, summary2) = summarize_tool_call(
            "read_file",
            Some(r#"{"AbsolutePath":"/Users/liling/bc-tools/README.md","StartLine":1}"#),
        );
        assert_eq!(summary2, "/Users/liling/bc-tools/README.md");
    }
}
