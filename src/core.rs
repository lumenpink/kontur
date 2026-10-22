//! Domínio central determinístico do Kontur (SyncEngine, QuotaGovernor, PoWValidator).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketKind {
    Issue,
    PullRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketOrigin {
    Local,
    GitHub,
    Codeberg,
    AnonWeb,
    AnonMail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TargetForge {
    Local,
    GitHub,
    Codeberg,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ticket {
    pub repo_slug: String,
    pub local_id: u64,
    pub gh_id: Option<u64>,
    pub cb_id: Option<u64>,
    pub kind: TicketKind,
    pub origin: TicketOrigin,
    pub triaged: bool,
    pub title: String,
    pub body: String,
    pub is_open: bool,
    pub state_hash: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    pub repo_slug: String,
    pub local_comment_id: u64,
    pub gh_comment_id: Option<u64>,
    pub cb_comment_id: Option<u64>,
    pub body: String,
    pub content_hash: String,
    pub created_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxAction {
    pub id: u64,
    pub repo_slug: String,
    pub target_forge: TargetForge,
    pub action_type: String,
    pub payload_json: String,
    pub attempts: u32,
    pub next_retry_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteIssue {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub is_open: bool,
    pub updated_at: u64,
}

pub fn simple_hash(data: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:016x}", h)
}

pub struct SyncEngine<S: crate::store::Store, F: crate::adapters::ForgeClient> {
    pub store: S,
    pub forge: F,
    pub bot_username: String,
}

impl<S: crate::store::Store, F: crate::adapters::ForgeClient> SyncEngine<S, F> {
    pub fn new(store: S, forge: F, bot_username: &str) -> Self {
        Self {
            store,
            forge,
            bot_username: bot_username.to_string(),
        }
    }

    pub fn handle_webhook_issue(
        &mut self,
        repo: &str,
        origin: TicketOrigin,
        remote_id: u64,
        title: &str,
        body: &str,
        is_open: bool,
    ) -> Result<u64, String> {
        let hash = simple_hash(&format!("{}:{}:{}", title, body, is_open));
        let params = crate::store::TicketMappingParams {
            repo,
            origin,
            remote_id,
            title,
            body,
            is_open,
            state_hash: &hash,
            triaged: true,
        };
        let local_id = self.store.find_or_create_ticket_mapping(&params)?;
        Ok(local_id)
    }

    pub fn handle_webhook_comment(
        &mut self,
        repo: &str,
        remote_comment_id: u64,
        author: &str,
        body: &str,
        created_at: u64,
    ) -> Result<bool, String> {
        // Drop if comment by bot
        if author == self.bot_username {
            return Ok(false);
        }

        let hash = simple_hash(body.trim());
        // Anti-echo check: if hash exists in comment_ledger, collision -> drop
        if self.store.has_comment_hash(repo, &hash)? {
            return Ok(false); // dropped without API call
        }

        self.store
            .record_comment(repo, remote_comment_id, body, &hash, created_at)?;
        Ok(true)
    }

    pub fn submit_anonymous_ticket(
        &mut self,
        repo: &str,
        title: &str,
        body: &str,
        origin: TicketOrigin,
    ) -> Result<u64, String> {
        let hash = simple_hash(&format!("{}:{}:true", title, body));
        let params = crate::store::TicketMappingParams {
            repo,
            origin,
            remote_id: 0,
            title,
            body,
            is_open: true,
            state_hash: &hash,
            triaged: false,
        };
        let local_id = self.store.find_or_create_ticket_mapping(&params)?;
        Ok(local_id)
    }

    pub fn release_quarantine(&mut self, repo: &str, local_id: u64) -> Result<(), String> {
        self.store.set_ticket_triaged(repo, local_id, true)?;
        // Enqueue to GitHub and Codeberg mirrors
        self.store.enqueue_outbox(
            repo,
            TargetForge::GitHub,
            "CREATE_ISSUE",
            &format!("{{\"local_id\":{}}}", local_id),
        )?;
        self.store.enqueue_outbox(
            repo,
            TargetForge::Codeberg,
            "CREATE_ISSUE",
            &format!("{{\"local_id\":{}}}", local_id),
        )?;
        Ok(())
    }

    pub fn reconcile(&mut self, repo: &str, target: TargetForge) -> Result<usize, String> {
        let last_polled = self.store.get_last_polled(repo, target)?;
        // Lookback buffer: 15 minutes (900 seconds)
        let since = last_polled.saturating_sub(900);

        let issues = self.forge.fetch_issues_since(repo, target, since)?;
        let mut count = 0;

        for issue in issues {
            let origin = match target {
                TargetForge::GitHub => TicketOrigin::GitHub,
                TargetForge::Codeberg => TicketOrigin::Codeberg,
                TargetForge::Local => TicketOrigin::Local,
            };
            let hash = simple_hash(&format!("{}:{}:{}", issue.title, issue.body, issue.is_open));
            let params = crate::store::TicketMappingParams {
                repo,
                origin,
                remote_id: issue.id,
                title: &issue.title,
                body: &issue.body,
                is_open: issue.is_open,
                state_hash: &hash,
                triaged: true,
            };
            self.store.find_or_create_ticket_mapping(&params)?;
            // Advance cursor per-item in storage
            self.store.set_last_polled(repo, target, issue.updated_at)?;
            count += 1;
        }

        Ok(count)
    }
}
