//! Persistência local (armazenamento de dados e simulador em memória).

use crate::core::{Comment, OutboxAction, TargetForge, Ticket, TicketKind, TicketOrigin};
use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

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
    fn get_pending_outbox(&self) -> Result<Vec<OutboxAction>, String>;
    fn complete_outbox(&mut self, id: u64) -> Result<(), String>;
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

    fn get_pending_outbox(&self) -> Result<Vec<OutboxAction>, String> {
        Ok(self.outbox.clone())
    }

    fn complete_outbox(&mut self, id: u64) -> Result<(), String> {
        self.outbox.retain(|a| a.id != id);
        Ok(())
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

fn encode_hex(s: &str) -> String {
    s.as_bytes().iter().map(|b| format!("{:02x}", b)).collect()
}

fn decode_hex(hex: &str) -> Option<String> {
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for i in (0..hex.len()).step_by(2) {
        let byte_str = &hex[i..i + 2];
        let byte = u8::from_str_radix(byte_str, 16).ok()?;
        bytes.push(byte);
    }
    String::from_utf8(bytes).ok()
}

fn target_forge_to_str(target: TargetForge) -> &'static str {
    match target {
        TargetForge::Local => "Local",
        TargetForge::GitHub => "GitHub",
        TargetForge::Codeberg => "Codeberg",
    }
}

fn str_to_target_forge(s: &str) -> Option<TargetForge> {
    match s {
        "Local" => Some(TargetForge::Local),
        "GitHub" => Some(TargetForge::GitHub),
        "Codeberg" => Some(TargetForge::Codeberg),
        _ => None,
    }
}

fn ticket_kind_to_str(k: TicketKind) -> &'static str {
    match k {
        TicketKind::Issue => "Issue",
        TicketKind::PullRequest => "PullRequest",
    }
}

fn str_to_ticket_kind(s: &str) -> Option<TicketKind> {
    match s {
        "Issue" => Some(TicketKind::Issue),
        "PullRequest" => Some(TicketKind::PullRequest),
        _ => None,
    }
}

fn ticket_origin_to_str(o: TicketOrigin) -> &'static str {
    match o {
        TicketOrigin::Local => "Local",
        TicketOrigin::GitHub => "GitHub",
        TicketOrigin::Codeberg => "Codeberg",
        TicketOrigin::AnonWeb => "AnonWeb",
        TicketOrigin::AnonMail => "AnonMail",
    }
}

fn str_to_ticket_origin(s: &str) -> Option<TicketOrigin> {
    match s {
        "Local" => Some(TicketOrigin::Local),
        "GitHub" => Some(TicketOrigin::GitHub),
        "Codeberg" => Some(TicketOrigin::Codeberg),
        "AnonWeb" => Some(TicketOrigin::AnonWeb),
        "AnonMail" => Some(TicketOrigin::AnonMail),
        _ => None,
    }
}

/// Implementação persistente do armazenamento em disco (FileStore).
/// Utiliza um arquivo sequencial append-only (ledger) com capacidade de
/// compactação atômica e recuperação resiliente a falhas parciais.
#[derive(Clone)]
pub struct FileStore {
    path: PathBuf,
    inner: InMemoryStore,
}

impl FileStore {
    pub fn open<P: AsRef<Path>>(path: P) -> Result<Self, String> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }

        let mut inner = InMemoryStore::default();
        if path.exists() {
            let file = File::open(&path).map_err(|e| e.to_string())?;
            let reader = BufReader::new(file);
            for line_res in reader.lines() {
                let line = match line_res {
                    Ok(l) => l,
                    Err(_) => break, // Truncated or unreadable line at EOF
                };
                let trimmed = line.trim();
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    continue;
                }
                let parts: Vec<&str> = trimmed.split_whitespace().collect();
                if parts.is_empty() {
                    continue;
                }
                match parts[0] {
                    "POLLED" if parts.len() == 4 => {
                        let repo = parts[1];
                        if let (Some(target), Ok(ts)) =
                            (str_to_target_forge(parts[2]), parts[3].parse::<u64>())
                        {
                            inner.set_last_polled(repo, target, ts)?;
                        }
                    }
                    "COMMENT" if parts.len() == 6 => {
                        let repo = parts[1];
                        if let (Ok(remote_id), Ok(ts), Some(body)) = (
                            parts[2].parse::<u64>(),
                            parts[4].parse::<u64>(),
                            decode_hex(parts[5]),
                        ) {
                            let hash = parts[3];
                            inner.record_comment(repo, remote_id, &body, hash, ts)?;
                        }
                    }
                    "TICKET" if parts.len() == 12 => {
                        let repo = parts[1];
                        let local_id = parts[2].parse::<u64>().ok();
                        let gh_id = parts[3]
                            .parse::<i64>()
                            .ok()
                            .and_then(|id| if id >= 0 { Some(id as u64) } else { None });
                        let cb_id = parts[4]
                            .parse::<i64>()
                            .ok()
                            .and_then(|id| if id >= 0 { Some(id as u64) } else { None });
                        let kind = str_to_ticket_kind(parts[5]);
                        let origin = str_to_ticket_origin(parts[6]);
                        let triaged = parts[7] == "1";
                        let is_open = parts[8] == "1";
                        let state_hash = parts[9].to_string();
                        let title = decode_hex(parts[10]);
                        let body = decode_hex(parts[11]);

                        if let (Some(local_id), Some(kind), Some(origin), Some(title), Some(body)) =
                            (local_id, kind, origin, title, body)
                        {
                            let ticket = Ticket {
                                repo_slug: repo.to_string(),
                                local_id,
                                gh_id,
                                cb_id,
                                kind,
                                origin,
                                triaged,
                                title,
                                body,
                                is_open,
                                state_hash,
                            };
                            inner.tickets.insert((repo.to_string(), local_id), ticket);
                            let next = inner.next_local_id.entry(repo.to_string()).or_insert(1);
                            if local_id >= *next {
                                *next = local_id + 1;
                            }
                        }
                    }
                    "TRIAGED" if parts.len() == 4 => {
                        let repo = parts[1];
                        if let Ok(local_id) = parts[2].parse::<u64>() {
                            let triaged = parts[3] == "1";
                            let _ = inner.set_ticket_triaged(repo, local_id, triaged);
                        }
                    }
                    "OUTBOX" if parts.len() == 8 => {
                        let id = parts[1].parse::<u64>().ok();
                        let repo = parts[2];
                        let target = str_to_target_forge(parts[3]);
                        let action = parts[4];
                        let attempts = parts[5].parse::<u32>().ok();
                        let next_retry = parts[6].parse::<u64>().ok();
                        let payload = decode_hex(parts[7]);

                        if let (
                            Some(id),
                            Some(target),
                            Some(attempts),
                            Some(next_retry),
                            Some(payload),
                        ) = (id, target, attempts, next_retry, payload)
                        {
                            inner.outbox.push(OutboxAction {
                                id,
                                repo_slug: repo.to_string(),
                                target_forge: target,
                                action_type: action.to_string(),
                                payload_json: payload,
                                attempts,
                                next_retry_at: next_retry,
                            });
                            if id >= inner.next_outbox_id {
                                inner.next_outbox_id = id + 1;
                            }
                        }
                    }
                    "OUTBOX_DONE" => {
                        if let Some(id_str) = parts.get(1) {
                            if let Ok(id) = id_str.parse::<u64>() {
                                inner.outbox.retain(|a| a.id != id);
                            }
                        }
                    }
                    _ => {} // Ignore unknown or malformed lines gracefully
                }
            }
        }

        Ok(Self { path, inner })
    }

    fn append_line(&self, line: &str) -> Result<(), String> {
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(|e| e.to_string())?;
        writeln!(file, "{}", line).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn compact(&mut self) -> Result<(), String> {
        let tmp_path = self.path.with_extension("tmp");
        {
            let mut file = File::create(&tmp_path).map_err(|e| e.to_string())?;
            // Write POLLED
            for ((repo, target), ts) in &self.inner.last_polled {
                writeln!(
                    file,
                    "POLLED {} {} {}",
                    repo,
                    target_forge_to_str(*target),
                    ts
                )
                .map_err(|e| e.to_string())?;
            }
            // Write COMMENTS
            for ((repo, hash), comment) in &self.inner.comments {
                writeln!(
                    file,
                    "COMMENT {} {} {} {} {}",
                    repo,
                    comment.local_comment_id,
                    hash,
                    comment.created_at,
                    encode_hex(&comment.body)
                )
                .map_err(|e| e.to_string())?;
            }
            // Write TICKETS
            for ((repo, _), t) in &self.inner.tickets {
                let gh_str = t.gh_id.map(|v| v as i64).unwrap_or(-1);
                let cb_str = t.cb_id.map(|v| v as i64).unwrap_or(-1);
                writeln!(
                    file,
                    "TICKET {} {} {} {} {} {} {} {} {} {} {}",
                    repo,
                    t.local_id,
                    gh_str,
                    cb_str,
                    ticket_kind_to_str(t.kind),
                    ticket_origin_to_str(t.origin),
                    if t.triaged { "1" } else { "0" },
                    if t.is_open { "1" } else { "0" },
                    t.state_hash,
                    encode_hex(&t.title),
                    encode_hex(&t.body)
                )
                .map_err(|e| e.to_string())?;
            }
            // Write OUTBOX
            for a in &self.inner.outbox {
                writeln!(
                    file,
                    "OUTBOX {} {} {} {} {} {} {}",
                    a.id,
                    a.repo_slug,
                    target_forge_to_str(a.target_forge),
                    a.action_type,
                    a.attempts,
                    a.next_retry_at,
                    encode_hex(&a.payload_json)
                )
                .map_err(|e| e.to_string())?;
            }
            file.flush().map_err(|e| e.to_string())?;
        }

        fs::rename(&tmp_path, &self.path).map_err(|e| e.to_string())?;
        Ok(())
    }
}

impl Store for FileStore {
    fn get_last_polled(&self, repo: &str, target: TargetForge) -> Result<u64, String> {
        self.inner.get_last_polled(repo, target)
    }

    fn set_last_polled(&mut self, repo: &str, target: TargetForge, ts: u64) -> Result<(), String> {
        self.inner.set_last_polled(repo, target, ts)?;
        self.append_line(&format!(
            "POLLED {} {} {}",
            repo,
            target_forge_to_str(target),
            ts
        ))
    }

    fn has_comment_hash(&self, repo: &str, hash: &str) -> Result<bool, String> {
        self.inner.has_comment_hash(repo, hash)
    }

    fn record_comment(
        &mut self,
        repo: &str,
        remote_id: u64,
        body: &str,
        hash: &str,
        ts: u64,
    ) -> Result<(), String> {
        self.inner.record_comment(repo, remote_id, body, hash, ts)?;
        self.append_line(&format!(
            "COMMENT {} {} {} {} {}",
            repo,
            remote_id,
            hash,
            ts,
            encode_hex(body)
        ))
    }

    fn find_or_create_ticket_mapping(
        &mut self,
        params: &TicketMappingParams<'_>,
    ) -> Result<u64, String> {
        let local_id = self.inner.find_or_create_ticket_mapping(params)?;
        if let Some(t) = self.inner.tickets.get(&(params.repo.to_string(), local_id)) {
            let gh_str = t.gh_id.map(|v| v as i64).unwrap_or(-1);
            let cb_str = t.cb_id.map(|v| v as i64).unwrap_or(-1);
            self.append_line(&format!(
                "TICKET {} {} {} {} {} {} {} {} {} {} {}",
                params.repo,
                local_id,
                gh_str,
                cb_str,
                ticket_kind_to_str(t.kind),
                ticket_origin_to_str(t.origin),
                if t.triaged { "1" } else { "0" },
                if t.is_open { "1" } else { "0" },
                t.state_hash,
                encode_hex(&t.title),
                encode_hex(&t.body)
            ))?;
        }
        Ok(local_id)
    }

    fn set_ticket_triaged(
        &mut self,
        repo: &str,
        local_id: u64,
        triaged: bool,
    ) -> Result<(), String> {
        self.inner.set_ticket_triaged(repo, local_id, triaged)?;
        self.append_line(&format!(
            "TRIAGED {} {} {}",
            repo,
            local_id,
            if triaged { "1" } else { "0" }
        ))
    }

    fn enqueue_outbox(
        &mut self,
        repo: &str,
        target: TargetForge,
        action: &str,
        payload: &str,
    ) -> Result<(), String> {
        self.inner.enqueue_outbox(repo, target, action, payload)?;
        if let Some(a) = self.inner.outbox.last() {
            self.append_line(&format!(
                "OUTBOX {} {} {} {} {} {} {}",
                a.id,
                a.repo_slug,
                target_forge_to_str(target),
                action,
                a.attempts,
                a.next_retry_at,
                encode_hex(payload)
            ))?;
        }
        Ok(())
    }

    fn get_outbox_queue(&self, repo: &str) -> Result<Vec<OutboxAction>, String> {
        self.inner.get_outbox_queue(repo)
    }

    fn get_pending_outbox(&self) -> Result<Vec<OutboxAction>, String> {
        self.inner.get_pending_outbox()
    }

    fn complete_outbox(&mut self, id: u64) -> Result<(), String> {
        self.inner.complete_outbox(id)?;
        self.append_line(&format!("OUTBOX_DONE {}", id))
    }

    fn get_tickets(&self, repo: &str) -> Result<Vec<Ticket>, String> {
        self.inner.get_tickets(repo)
    }
}
