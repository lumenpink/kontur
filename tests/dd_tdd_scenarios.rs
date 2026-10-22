//! Matriz de Testes Determinísticos Obrigatórios (DD-TDD) — GOST v1.6.0
//! Executados 100% offline contra adaptadores simulados em memória (milissegundos).

use kontur::adapters::MockForgeClient;
use kontur::core::{RemoteIssue, SyncEngine, TargetForge, TicketOrigin};
use kontur::store::{InMemoryStore, Store};

/// Cenário 1: test_out_of_order_webhook_during_outage
/// Simula queda de link WAN -> criação do Ticket A na forge externa -> retorno do link WAN ->
/// criação do Ticket B via webhook em tempo real -> execução do reconcile.
/// Assegura que o cursor last_polled_at não foi corrompido pelo Ticket B e que o Ticket A foi resgatado integralmente.
#[test]
fn test_out_of_order_webhook_during_outage() {
    let repo = "kvant";
    let mut store = InMemoryStore::default();
    let mut forge = MockForgeClient::default();

    // Baseline: last_polled_at at timestamp 1000
    store
        .set_last_polled(repo, TargetForge::GitHub, 1000)
        .unwrap();

    // Outage period: Ticket A created externally at timestamp 1200
    let ticket_a = RemoteIssue {
        id: 101,
        title: "Ticket A during outage".to_string(),
        body: "Created while WAN link was down".to_string(),
        is_open: true,
        updated_at: 1200,
    };
    // Live webhook: Ticket B created in real time at timestamp 2000
    let ticket_b = RemoteIssue {
        id: 102,
        title: "Ticket B live webhook".to_string(),
        body: "Arrived via real-time webhook".to_string(),
        is_open: true,
        updated_at: 2000,
    };

    forge.remote_issues.insert(
        (repo.to_string(), TargetForge::GitHub),
        vec![ticket_a.clone(), ticket_b.clone()],
    );

    let mut engine = SyncEngine::new(store, forge, "kontur-bot");

    // Live webhook for Ticket B arrives first (real-time stream)
    engine
        .handle_webhook_issue(
            repo,
            TicketOrigin::GitHub,
            ticket_b.id,
            &ticket_b.title,
            &ticket_b.body,
            ticket_b.is_open,
        )
        .unwrap();

    // CRITICAL: Webhook MUST NOT update last_polled_at!
    let cursor_after_webhook = engine
        .store
        .get_last_polled(repo, TargetForge::GitHub)
        .unwrap();
    assert_eq!(
        cursor_after_webhook, 1000,
        "Webhook event must NEVER corrupt last_polled_at cursor"
    );

    // WAN recovery: reconcile runs with lookback buffer
    let processed = engine.reconcile(repo, TargetForge::GitHub).unwrap();
    assert_eq!(
        processed, 2,
        "Reconcile should process Ticket A and idempotently update Ticket B"
    );

    // Assert Ticket A was rescued and exists in Baquara local tickets
    let tickets = engine.store.get_tickets(repo).unwrap();
    assert_eq!(
        tickets.len(),
        2,
        "Both Ticket A and Ticket B must exist locally without duplication"
    );

    let has_ticket_a = tickets.iter().any(|t| t.title == "Ticket A during outage");
    let has_ticket_b = tickets.iter().any(|t| t.title == "Ticket B live webhook");
    assert!(has_ticket_a, "Ticket A was not rescued!");
    assert!(has_ticket_b, "Ticket B was lost!");

    // Cursor should now be safely at Ticket B timestamp 2000
    let final_cursor = engine
        .store
        .get_last_polled(repo, TargetForge::GitHub)
        .unwrap();
    assert_eq!(
        final_cursor, 2000,
        "Cursor should advance to newest reconciled issue timestamp"
    );
}

/// Cenário 2: test_infinite_webhook_echo_prevention
/// Simula comentário criado localmente -> replicado no GitHub -> GitHub dispara webhook de novo
/// comentário de volta para o kontur. Assegura descarte por colisão no comment_ledger com zero chamadas extras de API.
#[test]
fn test_infinite_webhook_echo_prevention() {
    let repo = "lauda";
    let store = InMemoryStore::default();
    let forge = MockForgeClient::default();
    let mut engine = SyncEngine::new(store, forge, "kontur-bot");

    let comment_body = "Comentário legítimo postado no Baquara local.";
    let content_hash = kontur::core::simple_hash(comment_body.trim());

    // Local mutation: kontur records hash before dispatching outbox
    engine
        .store
        .record_comment(repo, 501, comment_body, &content_hash, 1500)
        .unwrap();

    // Echo arrives seconds later from GitHub webhook
    let handled = engine
        .handle_webhook_comment(
            repo,
            999,     // remote comment id from GitHub
            "lumen", // external author username
            comment_body,
            1502,
        )
        .unwrap();

    // Assert: Handled is false (dropped due to hash collision in comment_ledger)
    assert!(
        !handled,
        "Echo webhook MUST be dropped immediately upon content_hash collision"
    );

    // Test bot author echo drop
    let bot_handled = engine
        .handle_webhook_comment(
            repo,
            1000,
            "kontur-bot",
            "Qualquer mensagem enviada pelo bot",
            1505,
        )
        .unwrap();
    assert!(
        !bot_handled,
        "Bot author comments MUST be dropped to prevent loops"
    );
}

/// Cenário 3: test_mid_pagination_network_drop
/// Simula reconciliação de páginas onde a conexão morre no item 44.
/// Assegura que o cursor salvou o progresso até o item 44 e a próxima execução retoma do item 45 sem duplicar.
#[test]
fn test_mid_pagination_network_drop() {
    let repo = "hendu";
    let store = InMemoryStore::default();
    let mut forge = MockForgeClient::default();

    // Generate 90 issues across 3 simulated pages (timestamps 101..190)
    let mut all_issues = Vec::new();
    for i in 1..=90 {
        all_issues.push(RemoteIssue {
            id: i,
            title: format!("Issue #{}", i),
            body: format!("Body of issue {}", i),
            is_open: true,
            updated_at: 1000 + i,
        });
    }

    // Step 1: Network drop occurs after item 44
    forge.remote_issues.insert(
        (repo.to_string(), TargetForge::Codeberg),
        all_issues.clone(),
    );
    forge.fail_after_count = Some(44);

    let mut engine = SyncEngine::new(store, forge, "kontur-bot");
    let processed_run1 = engine.reconcile(repo, TargetForge::Codeberg).unwrap();
    assert_eq!(
        processed_run1, 44,
        "Run 1 must process exactly 44 items before simulated drop"
    );

    // Cursor must be saved at item 44 timestamp (1044)
    let cursor_run1 = engine
        .store
        .get_last_polled(repo, TargetForge::Codeberg)
        .unwrap();
    assert_eq!(
        cursor_run1, 1044,
        "Cursor must checkpoint at last successfully processed item"
    );

    // Step 2: Connection restored, full list available
    engine.forge.fail_after_count = None;
    let _processed_run2 = engine.reconcile(repo, TargetForge::Codeberg).unwrap();

    // Total tickets in storage must be exactly 90 with zero duplication
    let tickets = engine.store.get_tickets(repo).unwrap();
    assert_eq!(
        tickets.len(),
        90,
        "Final state must have exactly 90 tickets with no duplicates"
    );

    let final_cursor = engine
        .store
        .get_last_polled(repo, TargetForge::Codeberg)
        .unwrap();
    assert_eq!(final_cursor, 1090, "Cursor must advance to item 90");
}

/// Cenário 4: test_anonymous_quarantine_isolation
/// Garante que um ticket anônimo injetado nunca gera entradas na outbox_queue para GitHub/Codeberg
/// até que o evento de remoção da label triagem-anonima ocorra.
#[test]
fn test_anonymous_quarantine_isolation() {
    let repo = "banca";
    let store = InMemoryStore::default();
    let forge = MockForgeClient::default();
    let mut engine = SyncEngine::new(store, forge, "kontur-bot");

    // Ingest anonymous ticket via web / mail
    let local_id = engine
        .submit_anonymous_ticket(
            repo,
            "Bug report anônimo",
            "Encontrei um defeito na instalação",
            TicketOrigin::AnonWeb,
        )
        .unwrap();

    // Verify ticket created in quarantine (triaged = false)
    let tickets = engine.store.get_tickets(repo).unwrap();
    let anon_ticket = tickets.iter().find(|t| t.local_id == local_id).unwrap();
    assert!(
        !anon_ticket.triaged,
        "Ticket anônimo DEVE iniciar em quarentena (triaged = false)"
    );

    // CRITICAL: outbox_queue MUST be empty for external forges
    let queue = engine.store.get_outbox_queue(repo).unwrap();
    assert!(
        queue.is_empty(),
        "Quarantine violation: outbox_queue must be completely empty during quarantine!"
    );

    // Human triage: release quarantine
    engine.release_quarantine(repo, local_id).unwrap();

    // Now outbox_queue must have replication actions for GitHub and Codeberg
    let queue_after = engine.store.get_outbox_queue(repo).unwrap();
    assert_eq!(
        queue_after.len(),
        2,
        "Outbox queue should have replication entries for GitHub and Codeberg"
    );
    assert!(
        queue_after
            .iter()
            .any(|a| a.target_forge == TargetForge::GitHub)
    );
    assert!(
        queue_after
            .iter()
            .any(|a| a.target_forge == TargetForge::Codeberg)
    );

    let updated_tickets = engine.store.get_tickets(repo).unwrap();
    let updated_ticket = updated_tickets
        .iter()
        .find(|t| t.local_id == local_id)
        .unwrap();
    assert!(
        updated_ticket.triaged,
        "Ticket deve estar marcado como triaged = true após liberação"
    );
}
