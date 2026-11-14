# Especificação Técnica — Ticket #6: Arquitetura de Fronteira e FileStore Determinístico

- **Ticket:** #6
- **Branch:** `feat/6-planejamento-e-especificacao-da-sincronizacao-de-tickets-e-alfandega-de-prs`
- **Autoridade Normativa:** GOST v3.0.0 / Lilya v2.1.0 (`gost-profile-border`)

---

## 1. Contexto & Motivação

O `kontur` (`kt`) é o controlador autônomo de telemetria, reconciliação de webhooks, governança de espelhos externos e quarentena de contribuições (`inbox/*`) do ecossistema Tulipa.

Atualmente, o domínio em `src/core.rs` (`SyncEngine`, `QuotaGovernor`, `PoWValidator`) opera com base na trait `Store`, mas conta exclusivamente com o mock `InMemoryStore`. Ao reiniciar o binário ou encerrar o daemon, todo o mapeamento de IDs de tickets (`local_id` <-> `gh_id` / `cb_id`), histórico de hashes de comentários e fila `outbox` são perdidos.

Além disso, para manter a postura de zero dependências externas e linking estático `musl` com tamanho inferior a 2MB, é mandatório que o mecanismo de armazenamento não introduza crates pesadas ou dependências em C (como SQLite).

---

## 2. Topologia do Motor de Fronteira & Decomposição em Fases

Para garantir isolamento de escopo, rastreabilidade e simplicidade na manutenção, o motor de fronteira é dividido em quatro entregáveis canônicos:

```mermaid
flowchart TD
    subgraph KonturDaemon["Daemon & CLI do Kontur (kt)"]
        FS["FileStore (Ledger Append-Only) [#6]"]
        FC["Adaptadores de Forja (Gambi, GitHub, Codeberg) [#7]"]
        INB["Alfandega de PRs (refs/heads/inbox/*) [#8]"]
        DMN["Servidor HTTP de Webhooks & Outbox [#9]"]
    end

    DMN -->|"Persiste ações e hashes"| FS
    DMN -->|"Consulta e sincroniza"| FC
    DMN -->|"Isola branches não auditadas"| INB
    FC -->|"Mapeia IDs e Lookback Buffer"| FS
```

### Matriz de Tickets da Rodada
1. **Ticket #6 (Atual):** Arquitetura geral e implementação do `FileStore` determinístico em append-only ledger + compactação de snapshots.
2. **Ticket #7:** Adaptadores de forja (`ForgeClient`) para Gambi (Forgejo), GitHub e Codeberg com reescrita de menções `#ID` e lookback buffer.
3. **Ticket #8:** Alfândega e quarentena de PRs (`kt inbox isolate` / `kt inbox clean`) isolando refs em `refs/heads/inbox/<forge>-<pr_id>`.
4. **Ticket #9:** Servidor HTTP daemon (`kt daemon`) com `TcpListener` nativo, verificação HMAC-SHA256, rate limiting e processamento de outbox.

---

## 3. Especificação do `FileStore`

O `FileStore` implementa a trait `Store` persistindo eventos em um arquivo de ledger sequencial (`.kontur/ledger.kontur`).

### 3.1 Formato dos Registros do Ledger (Append-Only)
Cada linha do arquivo representa uma mutação atômica, iniciada por um verbo canônico em caixa-alta:

1. **POLLED:** `POLLED <repo> <target_forge> <timestamp>`
   - Registra o cursor temporal da última varredura bem-sucedida.
2. **COMMENT:** `COMMENT <repo> <remote_id> <hash> <timestamp> <body_base64>`
   - Registra hash de conteúdo do comentário para prevenção estrita de webhook echo loops.
3. **TICKET:** `TICKET <repo> <local_id> <gh_id|-1> <cb_id|-1> <kind> <origin> <triaged:0|1> <is_open:0|1> <state_hash> <title_base64> <body_base64>`
   - Mapeia o ticket local com os equivalentes remotos e armazena metadados de estado.
4. **TRIAGED:** `TRIAGED <repo> <local_id> <triaged:0|1>`
   - Atualiza o status de triagem de um ticket já existente.
5. **OUTBOX:** `OUTBOX <id> <repo> <target_forge> <action_type> <attempts> <next_retry_at> <payload_base64>`
   - Enfileira uma ação pendente de despacho para a forja de destino.

### 3.2 Princípios de Resiliência
- **Codificação de Campos com Quebra de Linha:** Textos arbitrários (`body`, `title`, `payload`) são codificados em Base64 ou hex determinístico para assegurar que cada registro ocupe estritamente uma única linha.
- **Recuperação Pós-Falha:** Na inicialização (`FileStore::open(path)`), o arquivo é lido sequencialmente do início ao fim, reconstruindo o estado interno em memória. Se a última linha do arquivo estiver truncada (queda de energia durante escrita), ela é descartada com aviso sem corromper o histórico anterior.
- **Compactação Atômica (`compact`):** Para prevenir crescimento indefinido do ledger, o `FileStore` consolida o estado atual em um arquivo temporário (`ledger.kontur.tmp`) e executa a substituição atômica através da chamada de sistema `std::fs::rename`.

---

## 4. Árvore de Decisões e Alternativas Descartadas (Para a Natasha)

- **Alternativa Descartada 1: Utilização de SQLite (`rusqlite` / `libsqlite3-sys`).**
  - *Motivo do Descarte:* Introduziria dependência do compilador C e da biblioteca SQLite, quebrando a facilidade de compilação cruzada estática em musl puro e inflando o binário em mais de 3.5MB.
- **Alternativa Descartada 2: Arquivo JSON Monolítico com reescrita total a cada mutação.**
  - *Motivo do Descarte:* Re-escrever e sincronizar o arquivo inteiro no disco a cada webhook ou comentário geraria gargalo severo de I/O e risco de corrupção total se o processo recebesse SIGKILL durante a escrita.
- **Alternativa Descartada 3: Implementar todos os subsistemas no Ticket #6.**
  - *Motivo do Descarte:* Um PR gigantesco violaria o princípio de rastreabilidade do GOST DD-TDD, tornando a depuração inviável caso a Natasha precise diagnosticar problemas específicos de quarentena ou persistência no futuro.

---

## 5. Critérios de Aceite e Matriz de Testes (Fase 4 - Red Test)

1. `test_file_store_lifecycle_and_recovery`:
   - Cria um `FileStore`, insere tickets, comentários, cursores `last_polled` e itens `outbox`.
   - Fecha a instância e reabre o mesmo arquivo com uma nova instância `FileStore`.
   - Valida que 100% dos dados foram recuperados com paridade determinística.
2. `test_file_store_atomic_compaction`:
   - Insere múltiplas atualizações para o mesmo ticket e invoca `.compact()`.
   - Assegura que o arquivo compactado preserva o estado final e elimina linhas redundantes.
3. `test_file_store_resilience_to_truncated_tail`:
   - Simula um arquivo corrompido no final (linha incompleta).
   - Reabre o store e garante que todos os registros íntegros foram carregados com sucesso.
4. `test_file_store_nested_directory_auto_creation`:
   - Valida criação transparente de hierarquias de diretórios pais para o ledger.

## 6. Status e Resultados da Validação
- Status: Aprovado no Quality Gate (Fase 8).
- `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` limpos com 0 advertências.
- Suíte `test_file_store` (4/4) e `dd_tdd_scenarios` (7/7) 100% verdes.
- Zero dependências externas em `Cargo.toml`.

