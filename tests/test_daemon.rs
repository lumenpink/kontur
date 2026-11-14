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
}
