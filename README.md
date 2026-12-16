# Rdrive ☁️💽

> **Rdrive** é uma aplicação desktop **100% Rust** (interface nativa com `egui`/`eframe`, sem webview, sem Node, sem JavaScript) para montar e explorar serviços de armazenamento em nuvem usando o **rclone** como motor externo.

---

## ✨ Funcionalidades

- ⚡ **100% Rust**: interface nativa `eframe`/`egui`, um único executável, sem Tauri/React/Electron.
- 🧩 **Workspace modular em crates**: compilação incremental rápida e isolamento de dependências por sistema operativo.
- 🌐 **Multi-nuvem via rclone**: Google Drive, OneDrive, Dropbox, Box, pCloud, Yandex, Mega, HiDrive, etc. (OAuth pelo rclone).
- 📁 **Montagem nativa**:
  - **Linux:** FUSE em `~/Rdrive/<remote>` com `fusermount3`/`fusermount`.
  - **Windows:** WinFsp numa letra de unidade livre (ex.: `R:`).
- 🔄 **Auto-remontagem**: opção "Manter sempre montado" com verificação periódica.
- 🗂 **Explorador de nuvem**: Meu Drive, Drives partilhados, Partilhados comigo, Recentes, Com estrela e Lixeira; listagem progressiva, busca, ordenação, vista lista/grade, pré-visualização de texto, download, link de partilha, copiar/mover/apagar/nova pasta, restaurar e esvaziar lixeira.
- 🗄 **Cache isolado e transparente** (`rdrive-cache`): cache de metadados com proveniência (`cache`, `ao vivo`, `pasta montada`) e inspeção/limpeza segura do cache VFS do rclone em disco.
- ⇅ **Fila de transferências** resumível (pausar/retomar/cancelar), persistida entre arranques.
- 🖥 **Tray, atalho global `Shift+Alt+D`, autostart, notificações, temas claro/escuro/sistema**.
- 🔥 **Hot-swap em desenvolvimento** (`cargo dev`): compila em segundo plano mantendo a app aberta e troca instantaneamente para a nova versão quando o build termina.

---

## 🧱 Arquitetura (Cargo workspace)

```
crates/
  rdrive-core/       tipos de domínio, erros, UiAction, BackendEvent, DTOs de cache
  rdrive-config/     settings.json (tema, onboarding, mount settings, autostart)
  rdrive-cache/      dono único do cache: metadados + config/inspeção/limpeza do VFS do rclone
  rdrive-rclone/     wrapper do CLI rclone (remotes, OAuth, lsjson, backend query, ...)
  rdrive-mount/      montagem/desmontagem (linux.rs / windows.rs) + auto-remontagem
  rdrive-transfers/  fila de transferências resumível
  rdrive-explorer/   orquestração do explorador + invalidação de cache
  rdrive-platform/   deteção de ambiente, instalar rclone, abrir paths, notificações, autostart
  rdrive-ui/         interface egui (depende apenas de rdrive-core)
  rdrive-app/        binário: wiring, canais, tray, atalho global, ciclo de vida
  rdrive-dev/        runner de desenvolvimento com hot-swap
```

Grafo: `rdrive-core` é a base sem I/O; `rdrive-ui` não conhece rclone/tokio; `rdrive-app` é o único que faz o wiring. Tudo passa por mensagens `UiAction` (UI → app) e `BackendEvent` (app → UI).

---

## 📋 Pré-requisitos

- **Rust** (stable). No Windows, com toolchain GNU, é necessário `dlltool`/binutils do MinGW-w64 (ex.: WinLibs) no `PATH`.
- **rclone** instalado e no `PATH` (a app também tem botão para instalar: `pkexec` no Linux, `winget` no Windows).
- **Backend de montagem**:
  - **Linux:** `fuse3` (`sudo apt install fuse3`, `sudo pacman -S fuse3`, `sudo dnf install fuse3`).
  - **Windows:** [WinFsp](https://winfsp.dev/).

---

## 🚀 Desenvolvimento com hot-swap

```bash
cargo dev
```

O `rdrive-dev`:
1. compila o `rdrive-app` e corre uma **cópia versionada** do binário em `.rdrive-dev/runs/` (por isso o Cargo pode substituir o binário em `target/` sem bloquear);
2. observa `crates/` e `Cargo.toml`;
3. quando algo muda, recompila em segundo plano **mantendo a app atual aberta** (usa o cache incremental normal do Cargo);
4. se o build tiver sucesso, abre a nova versão e fecha a antiga instantaneamente; se falhar, a versão antiga continua aberta.

Build direto:

```bash
cargo build -p rdrive-app            # debug
cargo build -p rdrive-app --release  # release
```

---

## ⚙️ Configuração

- **Remotes:** configure pelo botão «Nova nuvem» na app ou por `rclone config`.
- **Definições da app:** `<config_dir>/rdrive/settings.json` (Linux: `~/.config/rdrive`, Windows: `%APPDATA%\rdrive`).
- **Transferências:** `<config_dir>/rdrive/transfers.json`.
- **Cache VFS do rclone:** por omissão `<cache_dir>/rclone` (Linux: `~/.cache/rclone`, Windows: `%LOCALAPPDATA%\rclone`), configurável por remote nas definições de montagem. A página **Cache** da app mostra o que está em disco e permite limpeza segura (apenas com o remote desmontado).

---

## 📖 Documentação & Changelog

- [`docs/CHANGELOG.md`](docs/CHANGELOG.md) — histórico de alterações.
- [`docs/HANDOFF.md`](docs/HANDOFF.md) — notas técnicas.
- [`docs/OAUTH_BRANDING.md`](docs/OAUTH_BRANDING.md) — credenciais próprias por provedor e como mostrar o nome/ícone do Rdrive no login OAuth.
- [`docs/TERABOX.md`](docs/TERABOX.md) — integração TeraBox via rclone com backend `terabox` + extensão de cookie.
- [`docs/SYNC.md`](docs/SYNC.md) — sincronização automática de pastas crash-safe, verificação SHA-256 e versionamento estilo Git.
- [`docs/SPEEDTEST_LIMITS.md`](docs/SPEEDTEST_LIMITS.md) — teste de velocidade upload/download e catálogo de limites por nuvem (TeraBox 2 GiB + divisão automática).
