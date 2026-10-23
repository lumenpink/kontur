# Especificação Técnica: Otimização de Binário e Linking Estático musl

- **Ticket**: #2
- **Escopo**: Configuração do perfil `[profile.release]` e flags de linking estático com musl libc no utilitário de fronteira `kontur` (`kt`).

## 1. Contexto e Motivação
A ausência de configurações explícitas em `[profile.release]` gera binários CLI desnecessariamente volumosos, sem LTO máximo e com símbolos DWARF desnecessários em produção. Além disso, a compilação contra o target `*-unknown-linux-musl` sem `-C target-feature=+crt-static` gera dependência do carregador dinâmico musl libc.

## 2. Requisitos Técnicos
1. `Cargo.toml`:
   - `opt-level = "z"` (otimização agressiva para utilitário de terminal/borda).
   - `lto = "fat"`.
   - `codegen-units = 1`.
   - `panic = "abort"`.
   - `strip = true`.
2. `.cargo/config.toml`:
   - Configurar `rustflags = ["-C", "target-feature=+crt-static"]` para os targets `x86_64-unknown-linux-musl` e `aarch64-unknown-linux-musl`.
