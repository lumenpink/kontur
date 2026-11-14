//! Domínio central determinístico do Kontur (SyncEngine, QuotaGovernor, PoWValidator).

use crate::crypto::{Sha256, hmac_sha256_hex};
use std::collections::HashMap;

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
    Sha256::digest_hex(data.as_bytes())
}

/// Sanitização rápida de Markdown e corpos de comentários / issues,
/// eliminando scripts, iframes e links de esquemas inseguros.
pub fn sanitize_markdown(content: &str) -> String {
    let sanitized = content
        .replace("<script>", "")
        .replace("</script>", "")
        .replace("<script ", "")
        .replace("<iframe>", "")
        .replace("</iframe>", "")
        .replace("<iframe ", "")
        .replace("javascript:", "");
    sanitized.trim().to_string()
}

/// Reescreve menções a tickets `#local_id` para a numeração correspondente
/// na forge de destino `#remote_id`.
pub fn rewrite_ticket_mentions(text: &str, mapping: &HashMap<u64, u64>) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '#' {
            let mut num_str = String::new();
            while let Some(&next_ch) = chars.peek() {
                if next_ch.is_ascii_digit() {
                    num_str.push(next_ch);
                    chars.next();
                } else {
                    break;
                }
            }

            if !num_str.is_empty() {
                if let Ok(id) = num_str.parse::<u64>()
                    && let Some(target_id) = mapping.get(&id)
                {
                    result.push_str(&format!("#{}", target_id));
                    continue;
                }
                result.push('#');
                result.push_str(&num_str);
            } else {
                result.push('#');
            }
        } else {
            result.push(ch);
        }
    }

    result
}

/// Validador criptográfico de desafios Proof-of-Work (PoW) para submissões anônimas.
#[derive(Debug, Clone)]
pub struct PoWValidator {
    secret: Vec<u8>,
    difficulty_bits: u32,
    validity_secs: u64,
}

impl PoWValidator {
    pub fn new(secret: &[u8], difficulty_bits: u32, validity_secs: u64) -> Self {
        Self {
            secret: secret.to_vec(),
            difficulty_bits,
            validity_secs,
        }
    }

    pub fn generate_challenge(&self, salt: &str, now_ts: u64) -> String {
        let payload = format!("{}:{}", now_ts, salt);
        let sig = hmac_sha256_hex(&self.secret, payload.as_bytes());
        format!("{}:{}:{}", now_ts, salt, sig)
    }

    pub fn verify_challenge_and_solution(
        &self,
        token: &str,
        nonce: u64,
        now_ts: u64,
    ) -> Result<bool, &'static str> {
        let parts: Vec<&str> = token.split(':').collect();
        if parts.len() != 3 {
            return Err("Token com formato inválido");
        }
        let ts: u64 = parts[0].parse().map_err(|_| "Timestamp inválido")?;
        let salt = parts[1];
        let sig = parts[2];

        // 1. Janela de expiração
        if now_ts < ts || now_ts.saturating_sub(ts) > self.validity_secs {
            return Err("Desafio expirado");
        }

        // 2. Validação da assinatura HMAC
        let payload = format!("{}:{}", ts, salt);
        let expected_sig = hmac_sha256_hex(&self.secret, payload.as_bytes());
        if sig != expected_sig {
            return Err("Assinatura HMAC inválida");
        }

        // 3. Validação do cálculo PoW
        let input = format!("{}:{}", token, nonce);
        let digest = Sha256::digest(input.as_bytes());
        let zero_bits = count_leading_zero_bits(&digest);
        if zero_bits < self.difficulty_bits {
            return Err("Dificuldade PoW insuficiente");
        }

        Ok(true)
    }
}

pub fn count_leading_zero_bits(bytes: &[u8]) -> u32 {
    let mut count = 0;
    for &b in bytes {
        if b == 0 {
            count += 8;
        } else {
            count += b.leading_zeros();
            break;
        }
    }
    count
}

/// Governador de taxa (Token Bucket) para cadenciar mutações de saída em APIs externas.
#[derive(Debug, Clone)]
pub struct QuotaGovernor {
    pub capacity: f64,
    pub tokens: f64,
    pub refill_rate_per_sec: f64,
    pub last_refill_ts: u64,
}

impl QuotaGovernor {
    pub fn new(capacity: f64, refill_rate_per_sec: f64, now_ts: u64) -> Self {
        Self {
            capacity,
            tokens: capacity,
            refill_rate_per_sec,
            last_refill_ts: now_ts,
        }
    }

    pub fn refill(&mut self, now_ts: u64) {
        if now_ts > self.last_refill_ts {
            let elapsed = (now_ts - self.last_refill_ts) as f64;
            self.tokens = (self.tokens + elapsed * self.refill_rate_per_sec).min(self.capacity);
            self.last_refill_ts = now_ts;
        }
    }

    pub fn try_consume(&mut self, now_ts: u64, cost: f64) -> bool {
        self.refill(now_ts);
        if self.tokens >= cost {
            self.tokens -= cost;
            true
        } else {
            false
        }
    }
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

/// Formata a referência canônica de quarentena: refs/heads/inbox/<forge>-<pr_id>
pub fn format_inbox_ref(forge: &str, pr_id: u64) -> String {
    format!("refs/heads/inbox/{}-{}", forge.to_lowercase(), pr_id)
}

/// Extrai a forja e o identificador do PR de uma referência de quarentena.
pub fn parse_inbox_ref(ref_name: &str) -> Option<(String, u64)> {
    let prefix = "refs/heads/inbox/";
    let sub = ref_name.strip_prefix(prefix)?;
    let dash_idx = sub.rfind('-')?;
    let forge = sub[..dash_idx].to_string();
    let pr_id: u64 = sub[dash_idx + 1..].parse().ok()?;
    Some((forge, pr_id))
}

/// Isola um PR externo criando a ref de quarentena sem modificar a working tree.
pub fn inbox_isolate_ref<P: AsRef<std::path::Path>>(
    repo_path: P,
    forge: &str,
    pr_id: u64,
    commit_sha: &str,
) -> Result<(), String> {
    let ref_name = format_inbox_ref(forge, pr_id);
    let output = std::process::Command::new("git")
        .args(["update-ref", &ref_name, commit_sha])
        .current_dir(repo_path)
        .output()
        .map_err(|e| format!("Falha ao executar git update-ref: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Erro ao criar ref de quarentena: {}",
            stderr.trim()
        ));
    }
    Ok(())
}

/// Lista todas as branches de quarentena ativas em refs/heads/inbox/*.
pub fn inbox_list_refs<P: AsRef<std::path::Path>>(
    repo_path: P,
) -> Result<Vec<(String, u64, String)>, String> {
    let output = std::process::Command::new("git")
        .args([
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            "refs/heads/inbox/*",
        ])
        .current_dir(repo_path)
        .output()
        .map_err(|e| format!("Falha ao executar git for-each-ref: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Erro ao listar refs de quarentena: {}",
            stderr.trim()
        ));
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut list = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() == 2
            && let Some((forge, pr_id)) = parse_inbox_ref(parts[0])
        {
            list.push((forge, pr_id, parts[1].to_string()));
        }
    }
    list.sort_by(|a, b| (a.0.cmp(&b.0)).then_with(|| a.1.cmp(&b.1)));
    Ok(list)
}

/// Remove com segurança uma branch de quarentena após encerramento ou fusão do PR.
pub fn inbox_clean_ref<P: AsRef<std::path::Path>>(
    repo_path: P,
    forge: &str,
    pr_id: u64,
) -> Result<(), String> {
    let ref_name = format_inbox_ref(forge, pr_id);
    let check = std::process::Command::new("git")
        .args(["show-ref", "--verify", "--quiet", &ref_name])
        .current_dir(&repo_path)
        .output()
        .map_err(|e| format!("Falha ao executar git show-ref: {}", e))?;

    if !check.status.success() {
        return Err(format!("Ref de quarentena '{}' inexistente", ref_name));
    }

    let output = std::process::Command::new("git")
        .args(["update-ref", "-d", &ref_name])
        .current_dir(repo_path)
        .output()
        .map_err(|e| format!("Falha ao executar git update-ref -d: {}", e))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(format!(
            "Erro ao remover ref de quarentena: {}",
            stderr.trim()
        ));
    }
    Ok(())
}
