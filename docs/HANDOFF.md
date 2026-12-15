# Rdrive — Handoff

Estado do projeto e notas técnicas. Ver `CHANGELOG.md` para o histórico.

## Arquitetura atual (v0.2 — 100% Rust)

- Workspace Cargo em `crates/` (ver README). O código antigo Tauri/React em `src/` e `src-tauri/` está obsoleto e será removido.
- UI: `rdrive-ui` (`eframe`/`egui`), depende só de `rdrive-core`. Devolve `Vec<UiAction>` a cada frame; `rdrive-app` envia-as ao backend e aplica `BackendEvent` na `ViewModel`.
- Backend: `rdrive-app/src/backend.rs` recebe `UiAction`, chama os crates de domínio e emite `BackendEvent` via `tokio::sync::mpsc`.
- Cache: **todo** o cache de dados cloud passa por `rdrive-cache`. Não criar `HashMap`/`OnceLock` de cache nos outros crates.
  - `CacheManager::lookup` devolve `Fresh`/`Stale`/`Missing`; o explorador emite `ExplorerDone` com `CacheProvenance`.
  - Políticas TTL/SWR em `crates/rdrive-cache/src/policy.rs`.
  - Invalidação após mutações: `rules::after_cloud_mutation` (invalida todas as entradas do remote).
  - Cache VFS do rclone: `crates/rdrive-cache/src/vfs.rs` (`vfs/` e `vfsMeta/`), limpeza bloqueada para remotes montados.
- Mount: `rdrive-mount` com `linux.rs` (FUSE/fusermount) e `windows.rs` (WinFsp/letra livre). `MountManager` guarda PID/ponto de montagem; auto-remontagem via `keep_mounted` + tarefa periódica no backend (20s).
- Explorador: `rdrive-explorer`. Fast-path da pasta montada só para categoria Meu Drive na raiz, com `spawn_blocking` + timeout de 4s; caso contrário `rclone lsjson` em streaming. Recentes/Lixeira usam `rclone backend query` (nunca o mount) com timeout de 25s.
- Tray/atalho global/ciclo de vida em `rdrive-app/src/app.rs`. Fechar a janela esconde para o tray; «Sair» no menu do tray desmonta tudo e interrompe transferências.

- TeraBox: n�o existe no rclone oficial; `rdrive-platform::install_terabox_rclone` compila o c�digo vendorizado em `vendor/rclone-terabox` (rclone oficial v1.76.1 + backend `terabox` do PR #8508, licen�a MIT) com o Go local e instala o bin�rio em `%LOCALAPPDATA%\rdrive\bin\rclone.exe`; `rdrive_rclone::rclone_bin()` prefere esse bin�rio em todos os comandos. O remote usa a op��o `cookie` (extra�da pela extens�o `extensions/terabox-cookie`); `UiAction::UpdateTeraBoxCookie` atualiza o cookie diretamente no `rclone.conf` sem `rclone config update`. Ver `docs/TERABOX.md`.

## Desenvolvimento

- `cargo dev` (crate `rdrive-dev`): observa `crates/` e `Cargo.toml`, compila `rdrive-app` em segundo plano mantendo a app aberta (corre cópias versionadas em `.rdrive-dev/runs/`) e faz hot-swap quando o build tem sucesso.
- Windows com toolchain GNU requer `dlltool.exe`/binutils do MinGW-w64 no `PATH` (ex.: pacote WinLibs via winget).
- `cargo test -p rdrive-cache -p rdrive-mount` cobre cache, regras de invalidação, VFS e argumentos de mount.

## Pendente / ideias

- Testar montagem FUSE real numa máquina Linux (fusermount3) — o ambiente de desenvolvimento atual é Windows.
- Testar montagem WinFsp real no Windows (letra livre, desmontagem).
- Wizard de encriptação (`crypt`) e `bisync`.
- Remover código antigo `src/`/`src-tauri/`/Node assim que a paridade for validada.
- Client ID próprio do Google Drive (opcional) e melhoria do untrash de itens aninhados.
- Persistir/adotar montagens ativas entre reinícios (hoje o estado de mount vive em memória).
