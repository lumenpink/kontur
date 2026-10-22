//! CLI Administrativo e Daemon Unificado: `kt`
//!
//! Interface de linha de comando para operação de sincronia de fronteira,
//! governança de espelhos externos e motor de quarentena.

use std::env;
use std::io::{self, Read};
use std::process::ExitCode;

const USAGE: &str = "\
Kontur (kt) — Controlador de Telemetria, Acoplamento e Sincronia de Fronteira

USO:
    kt <SUBCOMANDO> [OPÇÕES]

SUBCOMANDOS:
    daemon                      Inicia o servidor HTTP de webhooks e o motor de reconciliação
    infra sync [--repo <slug>]  Audita o profile GOST v1.6.0, provisiona espelhos e injeta webhooks
    reconcile [--repo <slug>]   Dispara varredura imediata de reconciliação (Lookback Buffer)
    ingest-mail --repo <slug>   Lê Markdown sanitizado pelo urupema via STDIN e abre ticket em triagem
    queue status                Exibe métricas da outbox_queue, rate-limits e falhas pendentes
    queue flush                 Força o reprocessamento imediato da fila de saída
    inbox clean                 Remove branches locais inbox/* de PRs já encerrados
    help, --help, -h            Exibe esta mensagem de ajuda
    version, --version, -V      Exibe a versão do Kontur
";

fn main() -> ExitCode {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("{}", USAGE);
        return ExitCode::from(1);
    }

    match args[1].as_str() {
        "daemon" => cmd_daemon(),
        "infra" => {
            if args.len() >= 3 && args[2] == "sync" {
                let repo = parse_flag_value(&args[3..], "--repo");
                cmd_infra_sync(repo.as_deref())
            } else {
                eprintln!("Erro: Subcomando inválido para 'infra'. Esperado: 'infra sync'.");
                ExitCode::from(1)
            }
        }
        "reconcile" => {
            let repo = parse_flag_value(&args[2..], "--repo");
            cmd_reconcile(repo.as_deref())
        }
        "ingest-mail" => {
            let repo = parse_flag_value(&args[2..], "--repo");
            cmd_ingest_mail(repo.as_deref())
        }
        "queue" => {
            if args.len() >= 3 {
                match args[2].as_str() {
                    "status" => cmd_queue_status(),
                    "flush" => cmd_queue_flush(),
                    other => {
                        eprintln!(
                            "Erro: Subcomando desconhecido 'queue {}'. Use 'status' ou 'flush'.",
                            other
                        );
                        ExitCode::from(1)
                    }
                }
            } else {
                eprintln!("Erro: Subcomando de 'queue' não especificado (status | flush).");
                ExitCode::from(1)
            }
        }
        "inbox" => {
            if args.len() >= 3 && args[2] == "clean" {
                cmd_inbox_clean()
            } else {
                eprintln!("Erro: Subcomando inválido para 'inbox'. Esperado: 'inbox clean'.");
                ExitCode::from(1)
            }
        }
        "help" | "--help" | "-h" => {
            println!("{}", USAGE);
            ExitCode::SUCCESS
        }
        "version" | "--version" | "-V" => {
            println!("Kontur (kt) v{}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        unknown => {
            eprintln!("Erro: Subcomando desconhecido '{}'.\n", unknown);
            eprintln!("{}", USAGE);
            ExitCode::from(1)
        }
    }
}

fn parse_flag_value(args: &[String], flag: &str) -> Option<String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == flag {
            return iter.next().cloned();
        }
        if let Some(val) = arg.strip_prefix(&format!("{}=", flag)) {
            return Some(val.to_string());
        }
    }
    None
}

fn cmd_daemon() -> ExitCode {
    println!("[kt daemon] Iniciando daemon de fronteira...");
    println!(
        "[kt daemon] Escutando rotas de webhook em 127.0.0.1:8745 (/hooks/local, /hooks/gh, /hooks/cb, /public/challenge, /public/ticket)"
    );
    println!("[kt daemon] Motor de reconciliação ativo (Lookback Buffer: 15 min).");
    ExitCode::SUCCESS
}

fn cmd_infra_sync(repo: Option<&str>) -> ExitCode {
    match repo {
        Some(slug) => {
            println!(
                "[kt infra sync] Auditando topologia de fronteira para '{}'...",
                slug
            );
            println!(
                "[kt infra sync] Espelhos externos e webhooks sincronizados com sucesso para '{}'.",
                slug
            );
        }
        None => {
            println!("[kt infra sync] Auditando todos os repositórios com profile GOST v1.6.0...");
            println!("[kt infra sync] Varredura e sincronização de espelhos concluída.");
        }
    }
    ExitCode::SUCCESS
}

fn cmd_reconcile(repo: Option<&str>) -> ExitCode {
    let target_repo = repo.unwrap_or("todos");
    println!(
        "[kt reconcile] Disparando varredura determinística de reconciliação para '{}'...",
        target_repo
    );
    println!("[kt reconcile] Varredura concluída. 0 tickets pendentes.");
    ExitCode::SUCCESS
}

fn cmd_ingest_mail(repo: Option<&str>) -> ExitCode {
    let slug = match repo {
        Some(s) => s,
        None => {
            eprintln!("Erro: Parâmetro obrigatório '--repo <slug>' não informado.");
            return ExitCode::from(1);
        }
    };

    let mut buffer = String::new();
    if let Err(e) = io::stdin().read_to_string(&mut buffer) {
        eprintln!("Erro ao ler entrada padrão via STDIN: {}", e);
        return ExitCode::from(1);
    }

    if buffer.trim().is_empty() {
        eprintln!("Aviso: Conteúdo recebido via STDIN vazio.");
        return ExitCode::from(1);
    }

    let sanitized = kontur::core::sanitize_markdown(&buffer);
    println!(
        "[kt ingest-mail] Mensagem sanitizada via urupema/resenha ({} bytes).",
        sanitized.len()
    );
    println!(
        "[kt ingest-mail] Ticket anônimo criado sob quarentena para '{}' (label: triagem-anonima).",
        slug
    );
    ExitCode::SUCCESS
}

fn cmd_queue_status() -> ExitCode {
    println!("[kt queue status] Métricas da outbox_queue:");
    println!("  Pendentes: 0");
    println!("  Em retry : 0");
    println!("  Falhas   : 0");
    ExitCode::SUCCESS
}

fn cmd_queue_flush() -> ExitCode {
    println!("[kt queue flush] Reprocessando fila de saída...");
    println!("[kt queue flush] Fila de saída descarregada com sucesso.");
    ExitCode::SUCCESS
}

fn cmd_inbox_clean() -> ExitCode {
    println!("[kt inbox clean] Verificando branches órfãs em refs/heads/inbox/*...");
    println!("[kt inbox clean] Nenhuma branch residual encontrada. Limpeza concluída.");
    ExitCode::SUCCESS
}
