# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed
- **deps:** desacoplar crates relativas locais (`resenha`, `urupema`) e expor binário canônico longo `kontur` ao lado de `kt` (closes #5)
- **ci:** migrar gostver para lilya e padronizar esteira ci (closes #4)

### Fixed
- **ci:** atualizar KOLLONTAI-018 com bypass de CI e instalar hooks na esteira (closes #11).
- Configuração de `[profile.release]` com LTO e strip, e linking estático `+crt-static` para musl libc (closes #2).

### Added
- Inicialização do repositório em conformidade com o padrão GOST.
