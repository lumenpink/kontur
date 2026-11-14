//! Testes Unitários e de Integração: Servidor HTTP Daemon e Outbox Queue (#9)
//! Valida parsing HTTP, verificação de assinatura HMAC, proteção PoW e despacho outbox.

use kontur::adapters::MockForgeClient;
use kontur::core::{
    HttpRequest, HttpResponse, flush_outbox, handle_http_request, verify_webhook_signature,
};
use kontur::crypto::hmac_sha256_hex;
use kontur::store::{InMemoryStore, Store};

#[test]
fn test_http_request_parsing_and_health_dispatch() {
    let raw = b"GET /health HTTP/1.1\r\nHost: 127.0.0.1:8745\r\nUser-Agent: test\r\n\r\n";
    let req = HttpRequest::parse(raw).expect("parse failed");
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/health");
    assert_eq!(req.header("Host"), Some("127.0.0.1:8745"));

    let mut store = InMemoryStore::default();
    let resp = handle_http_request(&req, &mut store, "test_secret");
    assert_eq!(resp.status_code, 200);
    assert!(resp.body.contains("\"status\":\"ok\""));
    let bytes = resp.to_bytes();
    assert!(bytes.starts_with(b"HTTP/1.1 200 OK\r\n"));
    let _custom = HttpResponse::new(200, "ok");
}

#[test]
fn test_webhook_hmac_verification() {
    let secret = "sovereign_webhook_secret_key";
    let payload = b"{\"action\":\"opened\",\"issue\":{\"number\":10}}";

    let valid_signature = hmac_sha256_hex(secret.as_bytes(), payload);
    assert!(verify_webhook_signature(secret, payload, &valid_signature));
    assert!(verify_webhook_signature(
        secret,
        payload,
        &format!("sha256={}", valid_signature)
    ));

    // Assinatura inválida / alterada
    assert!(!verify_webhook_signature(
        secret,
        payload,
        "invalid_forged_signature_hex"
    ));
}

#[test]
fn test_webhook_endpoint_security_gate() {
    let secret = "secret_123";
    let payload = "{\"action\":\"opened\",\"issue\":{\"number\":42}}";
    let mut store = InMemoryStore::default();

    // 1. Requisição com assinatura ausente -> 401
    let raw_bad = format!(
        "POST /hooks/gh HTTP/1.1\r\nContent-Length: {}\r\n\r\n{}",
        payload.len(),
        payload
    );
    let req_bad = HttpRequest::parse(raw_bad.as_bytes()).unwrap();
    let resp_bad = handle_http_request(&req_bad, &mut store, secret);
    assert_eq!(resp_bad.status_code, 401);

    // 2. Requisição com assinatura válida -> 200
    let sig = hmac_sha256_hex(secret.as_bytes(), payload.as_bytes());
    let raw_good = format!(
        "POST /hooks/gh HTTP/1.1\r\nX-Hub-Signature-256: sha256={}\r\nContent-Length: {}\r\n\r\n{}",
        sig,
        payload.len(),
        payload
    );
    let req_good = HttpRequest::parse(raw_good.as_bytes()).unwrap();
    let resp_good = handle_http_request(&req_good, &mut store, secret);
    assert_eq!(resp_good.status_code, 200);
}

#[test]
fn test_outbox_queue_flush_lifecycle() {
    let mut store = InMemoryStore::default();
    let client = MockForgeClient::default();
    let repo = "kvant";

    store
        .enqueue_outbox(
            repo,
            kontur::core::TargetForge::GitHub,
            "replicate_issue",
            "{\"title\":\"Test\"}",
        )
        .unwrap();

    let initial_queue = store.get_outbox_queue(repo).unwrap();
    assert_eq!(initial_queue.len(), 1);

    // Executar flush determinístico
    let flushed = flush_outbox(&mut store, &client).expect("flush failed");
    assert_eq!(flushed, 1);
    assert_eq!(store.get_outbox_queue(repo).unwrap().len(), 0);
}

#[test]
fn test_mutation_http_parsing_edge_cases() {
    assert!(HttpRequest::parse(b"").is_err());
    assert!(HttpRequest::parse(b"INVALID").is_err());

    // Suporte a delimitador \n\n
    let req = HttpRequest::parse(b"GET /health HTTP/1.0\nHost: localhost\n\n").unwrap();
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/health");
    assert_eq!(req.header("host"), Some("localhost"));
    assert_eq!(req.header("HOST"), Some("localhost"));
    assert_eq!(req.header("non-existent"), None);

    // Rota desconhecida -> 404
    let mut store = InMemoryStore::default();
    let not_found_req = HttpRequest::parse(b"GET /desconhecido HTTP/1.1\r\n\r\n").unwrap();
    let resp = handle_http_request(&not_found_req, &mut store, "secret");
    assert_eq!(resp.status_code, 404);
}

#[test]
fn test_mutation_webhook_local_and_cb_dispatch() {
    let secret = "mirror_secret";
    let payload = "{\"ref\":\"refs/heads/main\"}";
    let mut store = InMemoryStore::default();
    let sig = hmac_sha256_hex(secret.as_bytes(), payload.as_bytes());

    // 1. /hooks/local com X-Forgejo-Signature
    let raw_local = format!(
        "POST /hooks/local HTTP/1.1\r\nX-Forgejo-Signature: {}\r\nContent-Length: {}\r\n\r\n{}",
        sig,
        payload.len(),
        payload
    );
    let req_local = HttpRequest::parse(raw_local.as_bytes()).unwrap();
    let resp_local = handle_http_request(&req_local, &mut store, secret);
    assert_eq!(resp_local.status_code, 200);

    // 2. /hooks/cb com X-Gitea-Signature
    let raw_cb = format!(
        "POST /hooks/cb HTTP/1.1\r\nX-Gitea-Signature: {}\r\nContent-Length: {}\r\n\r\n{}",
        sig,
        payload.len(),
        payload
    );
    let req_cb = HttpRequest::parse(raw_cb.as_bytes()).unwrap();
    let resp_cb = handle_http_request(&req_cb, &mut store, secret);
    assert_eq!(resp_cb.status_code, 200);

    // 3. /public/ticket sem PoW -> 403
    let raw_pow_missing = b"POST /public/ticket HTTP/1.1\r\n\r\n{}";
    let req_pow = HttpRequest::parse(raw_pow_missing).unwrap();
    let resp_pow = handle_http_request(&req_pow, &mut store, secret);
    assert_eq!(resp_pow.status_code, 403);
}

#[test]
fn test_mutation_file_store_outbox_flush_persistence() {
    let tmp_dir = std::env::temp_dir().join(format!("kt_test_outbox_{}", std::process::id()));
    let db_path = tmp_dir.join("ledger.kontur");
    let repo = "telemetry";
    let client = MockForgeClient::default();

    {
        let mut store = kontur::store::FileStore::open(&db_path).expect("Falha ao criar FileStore");
        store
            .enqueue_outbox(
                repo,
                kontur::core::TargetForge::Local,
                "mirror_sync",
                "{\"status\":\"queued\"}",
            )
            .unwrap();

        assert_eq!(store.get_outbox_queue(repo).unwrap().len(), 1);

        let count = flush_outbox(&mut store, &client).expect("flush failed");
        assert_eq!(count, 1);
        assert_eq!(store.get_outbox_queue(repo).unwrap().len(), 0);
    }

    // Reabrir FileStore a partir do disco e validar que ação foi consumida (OUTBOX_DONE persistido)
    {
        let mut store =
            kontur::store::FileStore::open(&db_path).expect("Falha ao reabrir FileStore");
        assert_eq!(store.get_outbox_queue(repo).unwrap().len(), 0);
        store.compact().expect("compact failed");
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
}
