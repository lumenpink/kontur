# kontur

Controlador de Telemetria, Acoplamento e Sincronia de Fronteira

## 📋 Conformidade GOST

Este projeto adota a norma **[GOST](https://codeberg.org/lumenpink/gost)** (Gosplan Standard for Technical Software).
- **Versão GOST:** `1.1.0`
- **Linguagens declaradas:** `rust`
- **Licença:** `CC0-1.0`

## 🚀 Como Iniciar

```bash
# Clonar o repositório
git clone <url-do-repositorio>
cd kontur

# Verificar conformidade
cccp check

# Compilação otimizada de release
cargo build --release

# Compilação estática universal (static-pie) contra musl libc
cargo build --release --target x86_64-unknown-linux-musl
```

## 📄 Licença

Distribuído sob a licença [CC0-1.0](./LICENSE).
