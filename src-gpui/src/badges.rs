//! Agent display helpers, compact timestamps, plain-language stats, and
//! clean single-line human summaries for tool calls.

use chrono::{DateTime, Local, Utc};
use codeg_lib::models::agent::AgentType;
use gpui_kit::assets::IconName;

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
    fn agent_names_and_plain_stats_work() {
        assert_eq!(agent_display_name(AgentType::Antigravity), "Antigravity");
        assert_eq!(agent_display_name(AgentType::ClaudeCode), "Claude Code");
        assert_eq!(format_plain_tokens(15_400), "1.5万");
        assert_eq!(format_plain_tokens(2_500), "2.5千");
        assert_eq!(format_plain_duration(1_250), "1.2秒");
        assert_eq!(format_plain_duration(65_000), "1分5秒");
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
            Some(r#"{"AbsolutePath":"/Users/dev/project/README.md","StartLine":1}"#),
        );
        assert_eq!(summary2, "/Users/dev/project/README.md");
    }
}
