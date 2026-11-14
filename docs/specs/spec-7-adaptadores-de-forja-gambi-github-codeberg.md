# Especificação Técnica — Ticket #7: Adaptadores de Forja (Gambi, GitHub, Codeberg)

- **Ticket:** #7
- **Branch:** `feat/7-adaptadores-de-forja-gambi-github-codeberg`
- **Autoridade Normativa:** GOST v3.0.0 / Lilya v2.1.0 (`gost-profile-border`)

---

## 1. Contexto & Motivação

O `kontur` (`kt`) necessita sincronizar tickets e espelhar issues entre o nó central soberano (Gambi — Forgejo) e os espelhos externos (Codeberg e GitHub). No Ticket #6, foi construída a infraestrutura de persistência determinística com `FileStore`.

Atualmente, `src/adapters.rs` implementa apenas `MockForgeClient` para testes unitários em memória. O Ticket #7 introduz o adaptador de produção `SystemForgeClient`, responsável pela comunicação com as APIs remotas, cálculo do Lookback Buffer e reescrita de referências cruzadas (`#ID`).

---

## 2. Decisão Arquitetural

```mermaid
flowchart LR
    SyncEngine["SyncEngine (core)"] -->|"fetch_issues_since(repo, target, since - lookback)"| Adapter["SystemForgeClient (adapters)"]
    Adapter -->|"GET /api/v1/repos/.../issues"| Gambi["Gambi (Forgejo Central)"]
    Adapter -->|"GET /api/v1/repos/.../issues"| Codeberg["Codeberg (Espelho)"]
    Adapter -->|"GET /repos/.../issues"| GitHub["GitHub (Espelho)"]
```

### 2.1 Princípios de Comunicação
1. **Zero Dependências Externas (std puro):**
   - Utilização de `std::process::Command` para despachar requisições via `curl` hermético com timeout estrito (`--max-time 15`, `--silent`, `--show-error`), garantindo compatibilidade total com compilação estática musl sem vincular bibliotecas C (como OpenSSL).
2. **Lookback Buffer Obrigatório (15 minutos / 900s):**
   - Na consulta de issues modificadas desde `last_polled_at`, o timestamp de busca efetivo é `since.saturating_sub(900)`. Isso previne a perda de eventos em casos de divergência de relógio ou latência de propagação.
3. **Parsing Determinístico de Issues:**
   - Extração dos campos essenciais: `id` / `number`, `title`, `body`, `state` (`open` vs `closed`) e `updated_at`.
   - Conversão de carimbo temporal ISO 8601 (`YYYY-MM-DDTHH:MM:SSZ`) para Unix timestamp em segundos sem dependência de crates externas.
4. **Resiliência a Erros de Rede:**
   - Qualquer falha de transporte (timeout, 401, 502) retorna `Result::Err`, permitindo que o `SyncEngine` mantenha o ledger inalterado para reprocessamento na próxima rodada.

---

## 3. Árvore de Decisões e Alternativas Descartadas (Para a Natasha)

- **Alternativa Descartada 1: Utilização de `reqwest` + `tokio`.**
  - *Motivo do Descarte:* Introduziria centenas de dependências assíncronas no `Cargo.toml`, aumentando drasticamente o tempo de compilação na CI e o tamanho do binário de 300KB para mais de 12MB.
- **Alternativa Descartada 2: Buscar sempre sem Lookback Buffer (`since = last_polled_at`).**
  - *Motivo do Descarte:* Cria janelas cegas onde issues criadas em forjas com relógios ligeiramente dessincronizados são ignoradas permanentemente.
- **Alternativa Descartada 3: Embutir credenciais em arquivos de configuração locais.**
  - *Motivo do Descarte:* Violação de segurança. Tokens são lidos estritamente das variáveis de ambiente canônicas (`GAMBI_TOKEN`, `FORGEJO_TOKEN`, `GITHUB_TOKEN`, `CODEBERG_TOKEN`).

---

## 4. Critérios de Aceite e Matriz de Testes (Fase 4 - Red Test)

1. `test_parse_iso8601_to_unix`:
   - Converte carimbos ISO 8601 com fuso UTC determinístico para Unix timestamp em segundos.
2. `test_parse_forge_issues_json`:
   - Converte payload JSON típico de GitHub e Forgejo em `Vec<RemoteIssue>` com parsing tolerante a corpos vazios ou nulos.
3. `test_lookback_buffer_calculation`:
   - Valida que `since` recebe desconto determinístico de 900s sem causar underflow para valores inferiores a 900.
4. `test_system_forge_client_construction`:
   - Constrói o adaptador real `SystemForgeClient` preservando domínio e proprietário primário.
5. `test_mutation_iso8601_leap_year_and_boundaries`:
   - Assegura validação de anos bissextos e rejeição de meses e dias fora dos limites.
6. `test_mutation_json_parser_unicode_and_empty`:
   - Valida tolerância a arrays vazios e unescaping de sequências unicode.

## 5. Status e Resultados da Validação
- Status: Aprovado no Quality Gate (Fase 8).
- `fmt`, `clippy` e testes incrementais 100% verdes com 0 advertências.
- Suíte `test_adapters` (6/6), `test_file_store` (4/4) e `dd_tdd_scenarios` (7/7) passando com 100% de conformidade.
