# Especificação Técnica — Ticket #9: Servidor HTTP de Webhooks e Outbox Queue

- **Ticket:** #9
- **Branch:** `feat/9-servidor-http-de-webhooks-e-outbox-queue`
- **Autoridade Normativa:** GOST v3.0.0 / Lilya v2.1.0 (`gost-profile-border`)

---

## 1. Contexto & Motivação

O `kontur` (`kt`) opera como o controlador de fronteira que escuta eventos das forjas externas e do nó central através de webhooks, absorvendo picos de tráfego, validando a integridade das mensagens e despachando réplicas sem travar os clientes remotos.

Nos Tickets #6, #7 e #8, foram implementados o `FileStore`, os adaptadores de forja `SystemForgeClient` e a alfândega de branches em `refs/heads/inbox/*`. O Ticket #9 conclui o motor unificado implementando o servidor HTTP síncrono do daemon (`kt daemon`) e o processamento determinístico da fila de saída (`outbox_queue`).

---

## 2. Decisão Arquitetural

```mermaid
flowchart TD
    Webhooks["Webhooks Externos / Locais"] -->|"TCP HTTP/1.1"| HttpListener["DaemonServer (std::net::TcpListener)"]
    HttpListener -->|"Validar HMAC-SHA256"| Crypto["crypto::hmac_sha256_hex"]
    HttpListener -->|"Validar PoW & Quota"| Safety["QuotaGovernor & PoWValidator"]
    Safety -->|"Enfileirar ação / mutação"| Store["FileStore (.kontur/ledger.kontur)"]
    Store -->|"Ações pendentes"| Outbox["Outbox Processor (kt queue flush)"]
    Outbox -->|"Despachar réplica REST"| Remote["Forjas (Gambi, GitHub, Codeberg)"]
```

### 2.1 Servidor HTTP Puro em Rust Standard Library
- **Protocolo:** HTTP/1.1 síncrono sobre `std::net::TcpListener` nativo, sem dependência de runtimes pesados (`tokio`, `hyper`, `axum`).
- **Parsing de Requisições:** Extrator de método, caminho, cabeçalhos e corpo (`Content-Length`) determinístico em memória.
- **Rotas Canônicas:**
  - `GET /health`: Diagnóstico e prontidão (`{"status":"ok","version":"..."}`).
  - `POST /hooks/local`: Webhook da Gambi (Forgejo). Valida `X-Gitea-Signature` ou `X-Forgejo-Signature`.
  - `POST /hooks/gh`: Webhook do GitHub. Valida `X-Hub-Signature-256`.
  - `POST /hooks/cb`: Webhook do Codeberg. Valida `X-Gitea-Signature`.
  - `POST /public/ticket`: Ingestão anônima de issues com validação compulsória de `PoWValidator` e `QuotaGovernor`.

### 2.2 Fila Outbox e Retentativas
- Subcomandos `kt queue status` e `kt queue flush` conectados diretamente ao `FileStore`.
- Ações pendentes na fila registram tentativas (`attempts`) e carimbo temporal de próxima tentativa (`next_retry_at`) com backoff exponencial simples.

---

## 3. Árvore de Decisões e Alternativas Descartadas (Para a Natasha)

- **Alternativa Descartada 1: Utilização de frameworks web como `axum` ou `actix-web`.**
  - *Motivo do Descarte:* Aumentaria as dependências de compilação em dezenas de crates, elevaria o consumo de memória em servidores modestos e inflaria o binário estático além da meta de 2MB.
- **Alternativa Descartada 2: Processar webhooks diretamente de forma síncrona com chamadas de rede externas.**
  - *Motivo do Descarte:* Um travamento ou lentidão na API do GitHub/Codeberg durante o webhook causaria timeout e re-envios infinitos na forja remota. O desacoplamento via fila outbox atômica garante latência de resposta em sub-milissegundos.
- **Alternativa Descartada 3: Não validar HMAC-SHA256 em ambiente de desenvolvimento.**
  - *Motivo do Descarte:* A validação de assinatura deve ser universal e obrigatória em conformidade com as diretivas de segurança da norma Lilya.

---

## 4. Critérios de Aceite e Matriz de Testes (Fase 4 - Red Test)

1. `test_http_request_parsing_and_dispatch`:
   - Valida extração correta de verbo, caminho, cabeçalhos e payload com `Content-Length`.
2. `test_webhook_hmac_verification`:
   - Valida aceitação de payloads com assinatura HMAC-SHA256 válida e rejeição com `401 Unauthorized` para assinaturas forjadas.
3. `test_public_ticket_pow_gate`:
   - Valida rejeição imediata com `403 Forbidden` se o desafio PoW for omitido ou incorreto.
4. `test_outbox_queue_flush_lifecycle`:
   - Enfileira ações outbox no `FileStore` e executa flush determinístico, validando a evolução do status da fila.

---

## 5. Status e Resultados da Validação
- Status: Aprovado no Quality Gate (Fase 8).
- `cargo fmt --check` e `cargo clippy --all-targets -- -D warnings` limpos com zero advertências.
- Suíte `test_daemon`, `test_inbox`, `test_adapters`, `test_file_store` e `dd_tdd_scenarios` 100% verdes (28 testes).
- Subcomandos `kt queue status` e `kt queue flush` conectados deterministicamente ao `FileStore`.
