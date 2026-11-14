# Especificação Técnica — Ticket #8: Alfândega e Quarentena de PRs Externos

- **Ticket:** #8
- **Branch:** `feat/8-alfandega-e-quarentena-de-prs-externos`
- **Autoridade Normativa:** GOST v3.0.0 / Lilya v2.1.0 (`gost-profile-border`)

---

## 1. Contexto & Motivação

Contribuições externas (Pull Requests vindos de forks no GitHub, Codeberg ou anônimos) representam vetor primário de ataque de cadeia de suprimentos (*supply chain attack*). Executar esteiras de CI automáticas ou dar checkout automático em código não auditado concede acesso em potencial a segredos de deploy e recursos da rede privada.

O subsistema de **Alfândega e Quarentena** do `kontur` garante que todo PR externo seja retido em uma referência isolada `refs/heads/inbox/<forge>-<pr_id>`, invisível para esteiras de produção e sem privilégios de execução, até que passe por triagem humana formal.

---

## 2. Decisão Arquitetural

```mermaid
flowchart TD
    ExtPR["PR Externo (GitHub/Codeberg)"] -->|"Webhook pull_request.opened"| Kontur["Kontur (kt inbox isolate)"]
    Kontur -->|"git update-ref refs/heads/inbox/..."| IsolatedRef["Branch de Quarentena (inbox/*)"]
    
    subgraph Seguranca["Barreira de Segurança (Zero Execução Automática)"]
        IsolatedRef -.->|"Bloqueado"| CIRunner["Forgejo Runner Privilegiado"]
        IsolatedRef -.->|"Bloqueado"| Production["Ambiente de Deploy"]
    end
    
    Triage["Triagem Humana (kt inbox clean / merge)"] -->|"Auditoria Aprovada"| SafeBranch["Branch feat/* ou fix/*"]
```

### 2.1 Padrão de Nomenclatura e Referências
- **Padrão de Ref:** `refs/heads/inbox/{forge}-{pr_id}` (ex: `inbox/github-42`, `inbox/codeberg-15`).
- **Isolamento Sem Checkout:** O `kontur` manipula refs diretamente via comandos git de baixo nível (`git update-ref`, `git for-each-ref`, `git branch -D`), sem nunca executar `git checkout` na área de trabalho ativa.

### 2.2 Subcomandos de Quarentena (`kt inbox`)
1. **`kt inbox isolate --repo <slug> --forge <forge> --pr <id> --head <sha>`**:
   - Cria ou atualiza a ref de quarentena `refs/heads/inbox/<forge>-<id>` apontando para o commit SHA fornecido.
   - Registra o status de quarentena no `FileStore` local.
2. **`kt inbox list [--repo <slug>]`**:
   - Enumera as branches ativas sob `refs/heads/inbox/*` via `git for-each-ref`.
   - Exibe o identificador do PR, forja de origem, commit SHA e tempo retido.
3. **`kt inbox clean [--repo <slug>]`**:
   - Varre as branches em `refs/heads/inbox/*`.
   - Remove as refs correspondentes a PRs já concluídos, fechados ou rejeitados.

---

## 3. Árvore de Decisões e Alternativas Descartadas (Para a Natasha)

- **Alternativa Descartada 1: Fazer checkout da branch do PR para rodar testes locais imediatamente.**
  - *Motivo do Descarte:* Risco inaceitável de execução de código arbitrário durante build scripts (`build.rs`, hooks ou testes maliciosos).
- **Alternativa Descartada 2: Manter quarentena apenas em tabela de banco de dados sem ref git.**
  - *Motivo do Descarte:* Sem a ref git concreta sob namespace protegido (`inbox/*`), revisores humanos precisariam configurar remotos manuais para auditar o diff do PR.
- **Alternativa Descartada 3: Disparar CI em contêiner com credenciais mascaradas.**
  - *Motivo do Descarte:* Ataques de extração via rede ou exaustão de recursos do host ainda seriam viáveis. A barreira deve ser estrita: zero execução até liberação humana.

---

## 4. Critérios de Aceite e Matriz de Testes (Fase 4 - Red Test)

1. `test_inbox_ref_name_formatting`:
   - Valida que `format_inbox_ref("github", 42)` gera determinística e estritamente `refs/heads/inbox/github-42`.
2. `test_inbox_isolate_ref_creation`:
   - Cria commit em repositório temporário git e executa o isolamento de ref sem alterar a branch atual (`HEAD`).
3. `test_inbox_list_and_clean_lifecycle`:
   - Lista branches de quarentena ativas.
   - Executa `clean` e valida a remoção atômica da ref.

## 5. Status e Resultados da Validação
- Status: Aprovado no Quality Gate (Fase 8).
- `cargo fmt --check` e `cargo clippy --all-targets -- -D warnings` limpos com zero advertências.
- Subcomandos `kt inbox list`, `kt inbox isolate` e `kt inbox clean` integrados ao CLI.
- Suíte `test_inbox`, `test_adapters`, `test_file_store` e `dd_tdd_scenarios` 100% verdes.
