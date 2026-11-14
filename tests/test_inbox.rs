//! Testes Unitários e de Integração: Alfândega e Quarentena de PRs (#8)
//! Valida isolamento de refs em inbox/*, listagem e limpeza de branches órfãs.

use kontur::core::{
    format_inbox_ref, inbox_clean_ref, inbox_isolate_ref, inbox_list_refs, parse_inbox_ref,
};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn setup_temp_git_repo(name: &str) -> (PathBuf, String) {
    let mut p = std::env::temp_dir();
    p.push(format!("kontur_inbox_test_{}_{}", name, std::process::id()));
    if p.exists() {
        let _ = fs::remove_dir_all(&p);
    }
    fs::create_dir_all(&p).unwrap();

    // Inicializar repositório git temporário
    Command::new("git")
        .args(["init", "-b", "main"])
        .current_dir(&p)
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "user.name", "Test Comrade"])
        .current_dir(&p)
        .output()
        .unwrap();
    Command::new("git")
        .args(["config", "user.email", "test@2lp.in"])
        .current_dir(&p)
        .output()
        .unwrap();

    fs::write(p.join("README.md"), "# Test Repo").unwrap();
    Command::new("git")
        .args(["add", "README.md"])
        .current_dir(&p)
        .output()
        .unwrap();
    Command::new("git")
        .args(["commit", "-m", "chore: initial commit"])
        .current_dir(&p)
        .output()
        .unwrap();

    let out = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(&p)
        .output()
        .unwrap();
    let head_sha = String::from_utf8_lossy(&out.stdout).trim().to_string();

    (p, head_sha)
}

#[test]
fn test_inbox_ref_name_formatting_and_parsing() {
    assert_eq!(format_inbox_ref("github", 42), "refs/heads/inbox/github-42");
    assert_eq!(
        format_inbox_ref("codeberg", 10),
        "refs/heads/inbox/codeberg-10"
    );

    assert_eq!(
        parse_inbox_ref("refs/heads/inbox/github-42"),
        Some(("github".to_string(), 42))
    );
    assert_eq!(
        parse_inbox_ref("refs/heads/inbox/codeberg-10"),
        Some(("codeberg".to_string(), 10))
    );
    assert_eq!(parse_inbox_ref("refs/heads/main"), None);
    assert_eq!(parse_inbox_ref("refs/heads/inbox/invalid"), None);
    assert_eq!(parse_inbox_ref("refs/heads/inbox/"), None);
    assert_eq!(parse_inbox_ref("refs/heads/inbox/github-notanumber"), None);
    assert_eq!(format_inbox_ref("GitHub", 99), "refs/heads/inbox/github-99");
}

#[test]
fn test_inbox_isolate_list_and_clean_lifecycle() {
    let (repo_dir, head_sha) = setup_temp_git_repo("lifecycle");

    // 1. Isolar PR do GitHub #101 apontando para head_sha
    let res = inbox_isolate_ref(&repo_dir, "github", 101, &head_sha);
    assert!(res.is_ok(), "Falha ao isolar ref: {:?}", res);

    // Isolar segundo PR do Codeberg #202
    let res2 = inbox_isolate_ref(&repo_dir, "codeberg", 202, &head_sha);
    assert!(res2.is_ok(), "Falha ao isolar ref: {:?}", res2);

    // 2. Listar refs em quarentena
    let active = inbox_list_refs(&repo_dir).expect("Falha ao listar refs");
    assert_eq!(active.len(), 2);
    assert!(
        active
            .iter()
            .any(|(forge, id, sha)| forge == "github" && *id == 101 && sha == &head_sha)
    );
    assert!(
        active
            .iter()
            .any(|(forge, id, sha)| forge == "codeberg" && *id == 202 && sha == &head_sha)
    );

    // 3. Limpar ref do PR #101
    let clean_res = inbox_clean_ref(&repo_dir, "github", 101);
    assert!(clean_res.is_ok(), "Falha ao limpar ref: {:?}", clean_res);

    // 4. Verificar que apenas o PR #202 permanece
    let remaining = inbox_list_refs(&repo_dir).expect("Falha ao listar restantes");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].0, "codeberg");
    assert_eq!(remaining[0].1, 202);

    // Mutation test: isolar SHA inexistente deve falhar
    let bad_sha = "1111111111111111111111111111111111111111";
    assert!(inbox_isolate_ref(&repo_dir, "github", 999, bad_sha).is_err());

    // Mutation test: limpar ref inexistente deve falhar
    assert!(inbox_clean_ref(&repo_dir, "github", 9999).is_err());

    let _ = fs::remove_dir_all(&repo_dir);
}
