//! Testes Unitários e de Integração: FileStore Determinístico (#6)
//! Valida persistência sequencial (ledger append-only), compactação atômica e resiliência a corrupção.

use kontur::core::{TargetForge, TicketOrigin};
use kontur::store::{FileStore, Store, TicketMappingParams};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

fn temp_db_path(name: &str) -> PathBuf {
    let mut p = std::env::temp_dir();
    p.push(format!(
        "kontur_test_{}_{}.ledger",
        name,
        std::process::id()
    ));
    if p.exists() {
        let _ = fs::remove_file(&p);
    }
    p
}

#[test]
fn test_file_store_lifecycle_and_recovery() {
    let db_path = temp_db_path("lifecycle");
    let repo = "kvant";

    // 1. Criar e povoar FileStore
    {
        let mut store = FileStore::open(&db_path).expect("Falha ao abrir FileStore");

        // Polling cursor
        store
            .set_last_polled(repo, TargetForge::GitHub, 1234567)
            .expect("set_last_polled");

        // Ticket mapping
        let params = TicketMappingParams {
            repo,
            origin: TicketOrigin::GitHub,
            remote_id: 42,
            title: "Fix quantum buffer alignment",
            body: "Detailed description with symbols: #10 & <script>alert(1)</script>",
            is_open: true,
            state_hash: "hash_state_123",
            triaged: false,
        };
        let local_id = store
            .find_or_create_ticket_mapping(&params)
            .expect("find_or_create_ticket_mapping");
        assert_eq!(local_id, 1);

        // Record comment
        store
            .record_comment(repo, 42, "Looks good to me!", "hash_comment_abc", 987654)
            .expect("record_comment");

        // Outbox queue
        store
            .enqueue_outbox(
                repo,
                TargetForge::GitHub,
                "add_comment",
                "{\"body\":\"test\"}",
            )
            .expect("enqueue_outbox");
    }

    // 2. Reabrir novo FileStore a partir do mesmo arquivo no disco
    {
        let mut store = FileStore::open(&db_path).expect("Falha ao reabrir FileStore");

        // Validar recuperação de cursor
        assert_eq!(
            store
                .get_last_polled(repo, TargetForge::GitHub)
                .expect("get_last_polled"),
            1234567
        );

        // Validar recuperação de ticket
        let tickets = store.get_tickets(repo).expect("get_tickets");
        assert_eq!(tickets.len(), 1);
        assert_eq!(tickets[0].local_id, 1);
        assert_eq!(tickets[0].gh_id, Some(42));
        assert_eq!(tickets[0].title, "Fix quantum buffer alignment");
        assert_eq!(tickets[0].state_hash, "hash_state_123");
        assert!(!tickets[0].triaged);

        // Validar recuperação de comentário
        assert!(store.has_comment_hash(repo, "hash_comment_abc").unwrap());
        assert!(!store.has_comment_hash(repo, "non_existent_hash").unwrap());

        // Validar fila outbox
        let outbox = store.get_outbox_queue(repo).expect("get_outbox_queue");
        assert_eq!(outbox.len(), 1);
        assert_eq!(outbox[0].target_forge, TargetForge::GitHub);
        assert_eq!(outbox[0].action_type, "add_comment");

        // Marcar ticket como triaged e verificar persistência
        store
            .set_ticket_triaged(repo, 1, true)
            .expect("set_ticket_triaged");
    }

    // 3. Reabrir e verificar se a mutação de triagem persistiu
    {
        let store = FileStore::open(&db_path).expect("Falha ao reabrir após triaged");
        let tickets = store.get_tickets(repo).expect("get_tickets");
        assert_eq!(tickets.len(), 1);
        assert!(tickets[0].triaged);
    }

    let _ = fs::remove_file(&db_path);
}

#[test]
fn test_file_store_atomic_compaction() {
    let db_path = temp_db_path("compaction");
    let repo = "banca";

    let mut store = FileStore::open(&db_path).expect("open store");

    // Inserir ticket inicial
    let params1 = TicketMappingParams {
        repo,
        origin: TicketOrigin::Codeberg,
        remote_id: 10,
        title: "Initial Title",
        body: "Initial Body",
        is_open: true,
        state_hash: "hash_v1",
        triaged: false,
    };
    store.find_or_create_ticket_mapping(&params1).unwrap();

    // Atualizar mesmo ticket com novo título e hash
    let params2 = TicketMappingParams {
        repo,
        origin: TicketOrigin::Codeberg,
        remote_id: 10,
        title: "Updated Title",
        body: "Updated Body",
        is_open: false,
        state_hash: "hash_v2",
        triaged: true,
    };
    store.find_or_create_ticket_mapping(&params2).unwrap();

    // Executar compactação atômica
    store.compact().expect("Falha na compactação");

    // Reabrir e garantir paridade
    let reopened = FileStore::open(&db_path).expect("reopen");
    let tickets = reopened.get_tickets(repo).unwrap();
    assert_eq!(tickets.len(), 1);
    assert_eq!(tickets[0].title, "Updated Title");
    assert_eq!(tickets[0].state_hash, "hash_v2");
    assert!(!tickets[0].is_open);

    let _ = fs::remove_file(&db_path);
}

#[test]
fn test_file_store_resilience_to_truncated_tail() {
    let db_path = temp_db_path("resilience");
    let repo = "mayak";

    {
        let mut store = FileStore::open(&db_path).unwrap();
        store
            .set_last_polled(repo, TargetForge::Local, 5000)
            .unwrap();
    }

    // Injetar lixo / linha truncada no final do arquivo
    {
        let mut f = OpenOptions::new().append(true).open(&db_path).unwrap();
        f.write_all(b"\nPOLLED mayak INCOMPLETE_DATA_TRUNCAT")
            .unwrap();
    }

    // Reabertura não deve entrar em pânico e deve preservar o registro íntegro
    let store = FileStore::open(&db_path).expect("Deveria recuperar com resiliência");
    assert_eq!(
        store.get_last_polled(repo, TargetForge::Local).unwrap(),
        5000
    );

    let _ = fs::remove_file(&db_path);
}

#[test]
fn test_file_store_nested_directory_auto_creation() {
    let mut db_path = std::env::temp_dir();
    db_path.push(format!("kontur_nested_{}", std::process::id()));
    db_path.push("subdir");
    db_path.push("ledger.kontur");

    // Parent dir does not exist yet
    if db_path.parent().unwrap().exists() {
        let _ = fs::remove_dir_all(db_path.parent().unwrap());
    }

    let mut store = FileStore::open(&db_path).expect("Deveria criar subdiretórios automaticamente");
    store
        .set_last_polled("nested_repo", TargetForge::GitHub, 9999)
        .unwrap();

    assert_eq!(
        store
            .get_last_polled("nested_repo", TargetForge::GitHub)
            .unwrap(),
        9999
    );

    let _ = fs::remove_dir_all(db_path.parent().unwrap().parent().unwrap());
}
