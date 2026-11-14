//! Adaptadores de comunicação externa e clientes simulados para testes.

use crate::core::{RemoteIssue, TargetForge};
use std::collections::HashMap;

pub const LOOKBACK_SECS: u64 = 900;

/// Aplica o Lookback Buffer obrigatório de 15 minutos (900s) para prevenção de janelas cegas.
pub fn lookback_since(since: u64) -> u64 {
    since.saturating_sub(LOOKBACK_SECS)
}

fn is_leap_year(year: u64) -> bool {
    (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400)
}

/// Converte carimbo temporal ISO 8601 UTC (ex: "2026-11-14T12:00:00Z") para Unix Epoch em segundos.
pub fn parse_iso8601_to_unix(s: &str) -> Option<u64> {
    let s = s.trim();
    if s.len() < 19 {
        return None;
    }
    let date_part = &s[0..10];
    let time_part = &s[11..19];

    let date_parts: Vec<&str> = date_part.split('-').collect();
    if date_parts.len() != 3 {
        return None;
    }
    let year: u64 = date_parts[0].parse().ok()?;
    let month: usize = date_parts[1].parse().ok()?;
    let day: u64 = date_parts[2].parse().ok()?;

    if year < 1970 || month == 0 || month > 12 || day == 0 || day > 31 {
        return None;
    }

    let time_parts: Vec<&str> = time_part.split(':').collect();
    if time_parts.len() != 3 {
        return None;
    }
    let hour: u64 = time_parts[0].parse().ok()?;
    let min: u64 = time_parts[1].parse().ok()?;
    let sec: u64 = time_parts[2].parse().ok()?;

    if hour > 23 || min > 59 || sec > 59 {
        return None;
    }

    let mut days: u64 = 0;
    for y in 1970..year {
        days += if is_leap_year(y) { 366 } else { 365 };
    }

    let month_days = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for m in 1..month {
        if m == 2 && is_leap_year(year) {
            days += 29;
        } else {
            days += month_days[m - 1];
        }
    }
    days += day - 1;

    Some(days * 86400 + hour * 3600 + min * 60 + sec)
}

fn unescape_json_str(s: &str) -> String {
    let mut res = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                match next {
                    '"' => res.push('"'),
                    '\\' => res.push('\\'),
                    '/' => res.push('/'),
                    'n' => res.push('\n'),
                    'r' => res.push('\r'),
                    't' => res.push('\t'),
                    'u' => {
                        let mut hex = String::new();
                        for _ in 0..4 {
                            if let Some(h) = chars.next() {
                                hex.push(h);
                            }
                        }
                        if let Ok(code) = u32::from_str_radix(&hex, 16)
                            && let Some(ch) = char::from_u32(code)
                        {
                            res.push(ch);
                        }
                    }
                    other => res.push(other),
                }
            }
        } else {
            res.push(c);
        }
    }
    res
}

fn extract_json_field_str(obj: &str, field: &str) -> Option<String> {
    let target = format!("\"{}\"", field);
    let idx = obj.find(&target)?;
    let rest = &obj[idx + target.len()..];
    let colon_idx = rest.find(':')?;
    let after_colon = rest[colon_idx + 1..].trim_start();
    if after_colon.starts_with("null") {
        return Some(String::new());
    }
    if !after_colon.starts_with('"') {
        return None;
    }
    let after_quote = &after_colon[1..];
    let mut end_idx = 0;
    let mut escaped = false;
    for (i, c) in after_quote.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == '"' {
            end_idx = i;
            break;
        }
    }
    let content = &after_quote[..end_idx];
    Some(unescape_json_str(content))
}

fn extract_json_field_num(obj: &str, field: &str) -> Option<u64> {
    let target = format!("\"{}\"", field);
    let idx = obj.find(&target)?;
    let rest = &obj[idx + target.len()..];
    let colon_idx = rest.find(':')?;
    let after_colon = rest[colon_idx + 1..].trim_start();
    let num_str: String = after_colon
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    num_str.parse::<u64>().ok()
}

/// Realiza a desserialização de arrays JSON de issues retornados por APIs Forgejo e GitHub.
pub fn parse_forge_issues_json(json: &str) -> Result<Vec<RemoteIssue>, String> {
    let json = json.trim();
    if !json.starts_with('[') || !json.ends_with(']') {
        return Err("Payload não é um array JSON".to_string());
    }

    let mut issues = Vec::new();
    let mut depth: usize = 0;
    let mut in_string = false;
    let mut escaped = false;
    let mut obj_start = 0;

    for (i, c) in json.char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
            continue;
        }

        match c {
            '"' => in_string = true,
            '{' => {
                if depth == 0 {
                    obj_start = i;
                }
                depth += 1;
            }
            '}' => {
                if depth == 1 {
                    let obj = &json[obj_start..=i];
                    let number = extract_json_field_num(obj, "number")
                        .or_else(|| extract_json_field_num(obj, "id"))
                        .unwrap_or(0);
                    let title = extract_json_field_str(obj, "title").unwrap_or_default();
                    let body = extract_json_field_str(obj, "body").unwrap_or_default();
                    let state =
                        extract_json_field_str(obj, "state").unwrap_or_else(|| "open".to_string());
                    let is_open = state.to_lowercase() == "open";
                    let updated_str = extract_json_field_str(obj, "updated_at")
                        .or_else(|| extract_json_field_str(obj, "created_at"))
                        .unwrap_or_default();
                    let updated_at = parse_iso8601_to_unix(&updated_str).unwrap_or(0);

                    if number > 0 {
                        issues.push(RemoteIssue {
                            id: number,
                            title,
                            body,
                            is_open,
                            updated_at,
                        });
                    }
                }
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
    }

    issues.sort_by_key(|i| i.updated_at);
    Ok(issues)
}

pub trait ForgeClient {
    fn fetch_issues_since(
        &self,
        repo: &str,
        target: TargetForge,
        since: u64,
    ) -> Result<Vec<RemoteIssue>, String>;

    fn dispatch_action(&self, _action: &crate::core::OutboxAction) -> Result<(), String> {
        Ok(())
    }
}

/// Adaptador real para consumo de APIs remotas via curl determinístico do sistema.
#[derive(Clone, Debug)]
pub struct SystemForgeClient {
    pub primary_domain: String,
    pub primary_owner: String,
    pub token: String,
}

impl SystemForgeClient {
    pub fn new(primary_domain: &str, primary_owner: &str, token: &str) -> Self {
        Self {
            primary_domain: primary_domain.to_string(),
            primary_owner: primary_owner.to_string(),
            token: token.to_string(),
        }
    }
}

impl ForgeClient for SystemForgeClient {
    fn fetch_issues_since(
        &self,
        repo: &str,
        target: TargetForge,
        since: u64,
    ) -> Result<Vec<RemoteIssue>, String> {
        let lookback = lookback_since(since);
        let url = match target {
            TargetForge::Local => {
                format!(
                    "https://{}/api/v1/repos/{}/{}/issues?state=all&limit=50",
                    self.primary_domain, self.primary_owner, repo
                )
            }
            TargetForge::GitHub => {
                format!(
                    "https://api.github.com/repos/{}/{}/issues?state=all&per_page=50",
                    self.primary_owner, repo
                )
            }
            TargetForge::Codeberg => {
                format!(
                    "https://codeberg.org/api/v1/repos/{}/{}/issues?state=all&limit=50",
                    self.primary_owner, repo
                )
            }
        };

        let mut cmd = std::process::Command::new("curl");
        cmd.arg("--silent")
            .arg("--show-error")
            .arg("--fail")
            .arg("--max-time")
            .arg("15");

        if !self.token.is_empty() {
            match target {
                TargetForge::GitHub => {
                    cmd.arg("-H")
                        .arg(format!("Authorization: Bearer {}", self.token));
                    cmd.arg("-H").arg("User-Agent: kontur-kt");
                }
                TargetForge::Local | TargetForge::Codeberg => {
                    cmd.arg("-H")
                        .arg(format!("Authorization: token {}", self.token));
                }
            }
        }
        cmd.arg(&url);

        let output = cmd
            .output()
            .map_err(|e| format!("Falha ao executar curl: {}", e))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("Erro HTTP no transporte curl: {}", stderr.trim()));
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut issues = parse_forge_issues_json(&stdout)?;
        issues.retain(|i| i.updated_at >= lookback);
        issues.sort_by_key(|i| i.updated_at);
        Ok(issues)
    }
}

#[derive(Default, Clone)]
pub struct MockForgeClient {
    pub remote_issues: HashMap<(String, TargetForge), Vec<RemoteIssue>>,
    pub fail_after_count: Option<usize>,
}

impl ForgeClient for MockForgeClient {
    fn fetch_issues_since(
        &self,
        repo: &str,
        target: TargetForge,
        since: u64,
    ) -> Result<Vec<RemoteIssue>, String> {
        let empty = Vec::new();
        let issues = self
            .remote_issues
            .get(&(repo.to_string(), target))
            .unwrap_or(&empty);

        let mut filtered: Vec<RemoteIssue> = issues
            .iter()
            .filter(|i| i.updated_at >= since)
            .cloned()
            .collect();

        filtered.sort_by_key(|i| i.updated_at);

        if let Some(limit) = self.fail_after_count
            && filtered.len() > limit
        {
            let mut partial = filtered;
            partial.truncate(limit);
            return Ok(partial);
        }

        Ok(filtered)
    }
}
