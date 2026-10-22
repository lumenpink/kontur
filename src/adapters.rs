//! Adaptadores de comunicação externa e clientes simulados para testes.

use crate::core::{RemoteIssue, TargetForge};
use std::collections::HashMap;

pub trait ForgeClient {
    fn fetch_issues_since(
        &self,
        repo: &str,
        target: TargetForge,
        since: u64,
    ) -> Result<Vec<RemoteIssue>, String>;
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

        // Strict chronological ordering as required by spec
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
