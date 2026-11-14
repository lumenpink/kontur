//! Testes Unitários e de Integração: Adaptadores de Forja (#7)
//! Valida parsing de ISO 8601, desserialização de issues JSON e cálculo do lookback buffer.

use kontur::adapters::{
    SystemForgeClient, lookback_since, parse_forge_issues_json, parse_iso8601_to_unix,
};
use kontur::core::RemoteIssue;

#[test]
fn test_parse_iso8601_to_unix() {
    // 2026-01-01T00:00:00Z = 1767225600
    let ts1 = parse_iso8601_to_unix("2026-01-01T00:00:00Z");
    assert_eq!(ts1, Some(1767225600));

    // 2026-11-14T12:00:00Z = 1794657600
    let ts2 = parse_iso8601_to_unix("2026-11-14T12:00:00Z");
    assert_eq!(ts2, Some(1794657600));

    // Formato inválido deve retornar None sem entrar em pânico
    assert_eq!(parse_iso8601_to_unix("invalid-date-string"), None);
    assert_eq!(parse_iso8601_to_unix(""), None);
}

#[test]
fn test_lookback_buffer_calculation() {
    // Lookback buffer canônico é 15 minutos (900 segundos)
    assert_eq!(lookback_since(2000), 1100);
    assert_eq!(lookback_since(900), 0);
    assert_eq!(lookback_since(500), 0); // Proteção contra underflow
}

#[test]
fn test_parse_forge_issues_json() {
    let json_payload = r#"[
        {
            "id": 101,
            "number": 1,
            "title": "Primeira issue de teste",
            "body": "Descrição detalhada com caracteres especiais",
            "state": "open",
            "updated_at": "2026-01-01T00:00:00Z"
        },
        {
            "id": 102,
            "number": 2,
            "title": "Segunda issue fechada",
            "body": null,
            "state": "closed",
            "updated_at": "2026-11-14T12:00:00Z"
        }
    ]"#;

    let issues: Vec<RemoteIssue> = parse_forge_issues_json(json_payload).expect("parse failed");
    assert_eq!(issues.len(), 2);

    assert_eq!(issues[0].id, 1);
    assert_eq!(issues[0].title, "Primeira issue de teste");
    assert_eq!(
        issues[0].body,
        "Descrição detalhada com caracteres especiais"
    );
    assert!(issues[0].is_open);
    assert_eq!(issues[0].updated_at, 1767225600);

    assert_eq!(issues[1].id, 2);
    assert_eq!(issues[1].title, "Segunda issue fechada");
    assert_eq!(issues[1].body, "");
    assert!(!issues[1].is_open);
    assert_eq!(issues[1].updated_at, 1794657600);
}

#[test]
fn test_system_forge_client_construction() {
    let client = SystemForgeClient::new("gambi.2lp.in", "lumen", "token_xyz");
    assert_eq!(client.primary_domain, "gambi.2lp.in");
    assert_eq!(client.primary_owner, "lumen");
}

#[test]
fn test_mutation_iso8601_leap_year_and_boundaries() {
    // 2024 é bissexto -> 29 de fevereiro é válido
    assert!(parse_iso8601_to_unix("2024-02-29T12:00:00Z").is_some());

    // 2026 não é bissexto -> dia 31 em mês de 30 dias ou dia 29 em fevereiro inválido
    assert_eq!(parse_iso8601_to_unix("2026-13-01T00:00:00Z"), None);
    assert_eq!(parse_iso8601_to_unix("2026-00-10T00:00:00Z"), None);
    assert_eq!(parse_iso8601_to_unix("2026-01-00T00:00:00Z"), None);
    assert_eq!(parse_iso8601_to_unix("2026-01-32T00:00:00Z"), None);
    assert_eq!(parse_iso8601_to_unix("2026-01-01T24:00:00Z"), None);
}

#[test]
fn test_mutation_json_parser_unicode_and_empty() {
    // Rejeição de string que não seja array
    assert!(parse_forge_issues_json("{\"error\": \"not found\"}").is_err());

    // Array vazio
    let empty = parse_forge_issues_json("[]").expect("array vazio valido");
    assert_eq!(empty.len(), 0);

    // Escape unicode unescaping
    let json = r#"[{"number": 5, "title": "\u0048\u0065\u006c\u006c\u006f"}]"#;
    let issues = parse_forge_issues_json(json).expect("parse unicode");
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].title, "Hello");
}
