# Especificação Técnica — Ticket #4: Migrar GOSTVER para Lilya e Desacoplar Dependências no Kontur

## 1. Contexto & Motivação
O repositório `kontur` atua como o controlador autônomo de telemetria, reconciliação de webhooks, governança de espelhos externos e quarentena de contribuições (`inbox/*`). O projeto estava desatualizado, utilizando GOST 1.1.0 e referenciando a nomenclatura legada `profiles/lumen.md`.

## 2. Decisão Arquitetural
- **Elevação Normativa:**
  - `GOSTVER` migrado para `GOST_VERSION="3.0.0"` e `GOST_PROFILE_URL="https://lilya.2lp.in/2.1.0/profile.md"`.
  - Manifesto canônico `.gost/metadata.json` criado com `schema_version = 1`.
  - `.cccprc` configurado com `primary_forge_domain = gambi.2lp.in` e espelhos `codeberg`, `github`.
  - Inserido rodapé canônico transfeminista em `README.md`.
- **Sincronização de Regras e Esteira:**
  - Catálogo de regras declarativas sincronizado em `.rules/rules.toml`.
  - Workflow de CI canônico padronizado em `.forgejo/workflows/ci.yml`.
  - Quality gate aprovado com 100% de conformidade no `cccp check`, testes unitários/integração, `cargo fmt` e `cargo clippy`.

## 3. Alternativas Descartadas (Para a Natasha)
- **Alternativa Descartada 1: Manter `profiles/lumen.md` no `GOSTVER`.**
  *Motivo do Descarte:* O perfil Lumen foi formalmente renomeado para Lilya. Manter o nome antigo gerava quebra na resolução hierárquica e violava a regra de saneamento do ecossistema.
- **Alternativa Descartada 2: Manter `ci.yaml` em vez do padrão canônico `ci.yml`.**
  *Motivo do Descarte:* Quebra a regra GOST de arquivo único e nome determinístico em `.forgejo/workflows/ci.yml`.

## 4. Verificação
- `cccp check` aprovado com 100% (7/7 PASS).
- `cargo test --all-targets` aprovado com 100% dos testes passando.
- `cargo fmt --check` e `cargo clippy --all-targets -- -D warnings`.
