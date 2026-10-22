//! Persistência local (armazenamento de dados e simulador em memória).

use crate::core::{Comment, OutboxAction, TargetForge, Ticket, TicketKind, TicketOrigin};
use std::collections::HashMap;

pub struct TicketMappingParams<'a> {
    pub repo: &'a str,
    pub origin: TicketOrigin,
    pub remote_id: u64,
    pub title: &'a str,
    pub body: &'a str,
    pub is_open: bool,
    pub state_hash: &'a str,
    pub triaged: bool,
}

pub trait Store {
    fn get_last_polled(&self, repo: &str, target: TargetForge) -> Result<u64, String>;
    fn set_last_polled(&mut self, repo: &str, target: TargetForge, ts: u64) -> Result<(), String>;
    fn has_comment_hash(&self, repo: &str, hash: &str) -> Result<bool, String>;
    fn record_comment(
        &mut self,
        repo: &str,
        remote_id: u64,
        body: &str,
        hash: &str,
        ts: u64,
    ) -> Result<(), String>;
    fn find_or_create_ticket_mapping(
        &mut self,
        params: &TicketMappingParams<'_>,
    ) -> Result<u64, String>;
    fn set_ticket_triaged(
        &mut self,
        repo: &str,
        local_id: u64,
        triaged: bool,
    ) -> Result<(), String>;
    fn enqueue_outbox(
        &mut self,
        repo: &str,
        target: TargetForge,
        action: &str,
        payload: &str,
    ) -> Result<(), String>;
    fn get_outbox_queue(&self, repo: &str) -> Result<Vec<OutboxAction>, String>;
    fn get_tickets(&self, repo: &str) -> Result<Vec<Ticket>, String>;
}

#[derive(Default, Clone)]
pub struct InMemoryStore {
    pub last_polled: HashMap<(String, TargetForge), u64>,
    pub comments: HashMap<(String, String), Comment>,
    pub tickets: HashMap<(String, u64), Ticket>,
    pub next_local_id: HashMap<String, u64>,
    pub outbox: Vec<OutboxAction>,
    pub next_outbox_id: u64,
}

impl Store for InMemoryStore {
    fn get_last_polled(&self, repo: &str, target: TargetForge) -> Result<u64, String> {
        Ok(*self
            .last_polled
            .get(&(repo.to_string(), target))
            .unwrap_or(&0))
    }

    fn set_last_polled(&mut self, repo: &str, target: TargetForge, ts: u64) -> Result<(), String> {
        self.last_polled.insert((repo.to_string(), target), ts);
        Ok(())
    }

    fn has_comment_hash(&self, repo: &str, hash: &str) -> Result<bool, String> {
        Ok(self
            .comments
            .contains_key(&(repo.to_string(), hash.to_string())))
    }

    fn record_comment(
        &mut self,
        repo: &str,
        remote_id: u64,
        body: &str,
        hash: &str,
        ts: u64,
    ) -> Result<(), String> {
        let comment = Comment {
            repo_slug: repo.to_string(),
            local_comment_id: remote_id,
            gh_comment_id: Some(remote_id),
            cb_comment_id: None,
            body: body.to_string(),
            content_hash: hash.to_string(),
            created_at: ts,
        };
        self.comments
            .insert((repo.to_string(), hash.to_string()), comment);
        Ok(())
    }

    fn find_or_create_ticket_mapping(
        &mut self,
        params: &TicketMappingParams<'_>,
    ) -> Result<u64, String> {
        // Check if ticket with this remote_id exists
        for ((r, local_id), t) in &mut self.tickets {
            if r == params.repo {
                let matches_remote = match params.origin {
                    TicketOrigin::GitHub => t.gh_id == Some(params.remote_id),
                    TicketOrigin::Codeberg => t.cb_id == Some(params.remote_id),
                    _ => false,
                };
                if matches_remote && params.remote_id != 0 {
                    t.title = params.title.to_string();
                    t.body = params.body.to_string();
                    t.is_open = params.is_open;
                    t.state_hash = params.state_hash.to_string();
                    return Ok(*local_id);
                }
            }
        }

        let next_id = self
            .next_local_id
            .entry(params.repo.to_string())
            .or_insert(1);
        let local_id = *next_id;
        *next_id += 1;

        let ticket = Ticket {
            repo_slug: params.repo.to_string(),
            local_id,
            gh_id: if params.origin == TicketOrigin::GitHub {
                Some(params.remote_id)
            } else {
                None
            },
            cb_id: if params.origin == TicketOrigin::Codeberg {
                Some(params.remote_id)
            } else {
                None
            },
            kind: TicketKind::Issue,
            origin: params.origin,
            triaged: params.triaged,
            title: params.title.to_string(),
            body: params.body.to_string(),
            is_open: params.is_open,
            state_hash: params.state_hash.to_string(),
        };

        self.tickets
            .insert((params.repo.to_string(), local_id), ticket);
        Ok(local_id)
    }

    fn set_ticket_triaged(
        &mut self,
        repo: &str,
        local_id: u64,
        triaged: bool,
    ) -> Result<(), String> {
        if let Some(t) = self.tickets.get_mut(&(repo.to_string(), local_id)) {
            t.triaged = triaged;
            Ok(())
        } else {
            Err("Ticket not found".to_string())
        }
    }

    fn enqueue_outbox(
        &mut self,
        repo: &str,
        target: TargetForge,
        action: &str,
        payload: &str,
    ) -> Result<(), String> {
        self.next_outbox_id += 1;
        self.outbox.push(OutboxAction {
            id: self.next_outbox_id,
            repo_slug: repo.to_string(),
            target_forge: target,
            action_type: action.to_string(),
            payload_json: payload.to_string(),
            attempts: 0,
            next_retry_at: 0,
        });
        Ok(())
    }

    fn get_outbox_queue(&self, repo: &str) -> Result<Vec<OutboxAction>, String> {
        Ok(self
            .outbox
            .iter()
            .filter(|a| a.repo_slug == repo)
            .cloned()
            .collect())
    }

    fn get_tickets(&self, repo: &str) -> Result<Vec<Ticket>, String> {
        Ok(self
            .tickets
            .iter()
            .filter(|((r, _), _)| r == repo)
            .map(|(_, t)| t.clone())
            .collect())
    }
}
