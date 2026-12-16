# Changelog

Notable user-facing changes to **Rdrive** are documented here. The format is based on
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows
[Semantic Versioning](https://semver.org/). Dates use UTC.

> **Rule:** every feature addition, change, or removal must be recorded under
> `[Não lançado]` in the same task. During a release, `[Não lançado]` becomes the new
> dated version and a new empty `[Não lançado]` section is added at the top.

## [Não lançado]

### Added

- **Teste de ligação/velocidade e catálogo de limites por nuvem**: novo crate `rdrive-speedtest` (upload/download reais de ficheiro único e múltiplos em paralelo, verificação SHA-256, limpeza automática, disponível antes/depois de montar), modal **Velocidade** nos cartões das nuvens, modal **Catálogo de limites**, limite seguro TeraBox de 2 GiB imposto no cliente Rust, e divisão automática de ficheiros acima do limite nas Transferências em partes + manifesto SHA-256 (`docs/SPEEDTEST_LIMITS.md`).
- **Sincronização automática de pastas crash-safe e versionada**: novo crate `rdrive-sync` com watcher recursivo, uploads em staging com verificação SHA-256, armazenamento de objetos endereçados por conteúdo (deduplicação estilo Git), snapshots/versões restauráveis (local + nuvem), jornal persistente para retomar após corte de energia, limpeza/retry de ficheiros corrompidos, verificação completa sob pedido e página **Sincronização** na UI (ver `docs/SYNC.md`).
- **Reescrita 100% Rust (workspace de crates)**: removida a dependência de Tauri/React/TypeScript/Vite/Node; interface nativa em `eframe`/`egui` no crate `rdrive-ui` e binário `rdrive-app`.
- **Arquitetura modular**: crates `rdrive-core`, `rdrive-config`, `rdrive-cache`, `rdrive-rclone`, `rdrive-mount`, `rdrive-transfers`, `rdrive-explorer`, `rdrive-platform`, `rdrive-ui`, `rdrive-app` e `rdrive-dev`.
- **TeraBox: índice de metadados em segundo plano**: crawler leve e sequencial (apenas `/api/list`, limite de 40 pastas/15 s, pausa entre pedidos) com persistência em `%LOCALAPPDATA%\rdrive\terabox-index`; `PROPFIND`/stat usam cache (stale-while-revalidate de 5 min) e mutações locais atualizam o índice, acelerando descoberta/eliminação de pastas grandes no Explorador do Windows.
- **TeraBox: bridge estável e remontagem de montagens adoptadas**: porta/token persistidos em `%LOCALAPPDATA%\rdrive\terabox-bridge.json`; montagens TeraBox adoptadas após reinício/hot-swap são remontadas automaticamente para o bridge atual, corrigindo EIO e eliminações de pastas penduradas no Explorador do Windows.
- **TeraBox: normalização automática do cookie completo e nome do remote**: parser aceita header `Cookie:` completo, atributos, várias linhas, JSON, `cookies.txt` e valor `ndus` isolado; normaliza para `ndus=...; lang=...` antes de guardar/atualizar; move cookie colado no campo Nome para Cookie; ajusta automaticamente nomes de remote inválidos (espaços etc.); feedback no modal e validação ao vivo com cookie completo.
- **Suporte TeraBox nativo em Rust**: crate `rdrive-terabox` com cliente da API web do TeraBox (cookie, quota, listagem, metadados, download com Range, upload em blocos, mkdir, delete, copy/move) e bridge WebDAV local que expõe os remotes ao rclone oficial (backend `webdav`); o rclone.conf mantém `type = terabox` + `cookie` e o Rdrive gera um `rclone-bridge.conf` para operações de dados/montagem; retries de rede, datas de pastas preservadas e renovação de cookie na UI; snapshot Go do PR #8508 congelado em `vendor/rclone-terabox` apenas como referência (sem binários de forks de terceiros em runtime); extensão de browser `extensions/terabox-cookie` para copiar o cookie de sessão (ver `docs/TERABOX.md`).
- **Crate de cache dedicada (`rdrive-cache`)**: cache de metadados com TTL/stale-while-revalidate, single-flight, evicção LRU, invalidação explícita por mutação e proveniência em cada leitura; configuração, inspeção em disco e limpeza segura do cache VFS do rclone; página «Cache» na UI.
- **Suporte Windows + Linux**: montagem via WinFsp numa letra de unidade livre no Windows e FUSE no Linux; deteção de backend por SO e instalação do rclone via `winget`/`pkexec`.
- **Runner de desenvolvimento com hot-swap (`cargo dev`)**: compila em segundo plano mantendo a app aberta e troca instantaneamente para a nova versão quando o build termina.
- **Tray, atalho global `Shift+Alt+D`, autostart, notificações, temas claro/escuro/sistema** na app nativa.

- **Inicialização do Rdrive em Tauri v2 e Rust**: estrutura do aplicativo desktop configurada com arquitetura leve e alto desempenho utilizando Tauri v2 e motor em Rust com gerenciamento do `rclone`.
- **Atalho de Inicialização Simplificado**: adição do script `"app": "tauri dev"` ao `package.json`, permitindo iniciar o aplicativo de forma direta com `npm run app`.
- **Detecção do Ambiente do Sistema**:
  - Verificação automática da presença do binário `rclone` no PATH e captura da versão instalada.
  - Verificação de suporte a **FUSE** (`fusermount`/`fusermount3`) no Linux, com exibição de alertas explicativos e comandos de instalação caso faltem requisitos.
  - Localização e exibição dinâmica do caminho do arquivo de configuração `rclone.conf`.
- **Gerenciamento de Remotes da Nuvem**:
  - Listagem dos armazenamentos em nuvem configurados (Google Drive, OneDrive, Amazon S3, Nextcloud, Dropbox, WebDAV, SFTP, etc.) através do comando `rclone listremotes --long`.
  - Exibição de cards visuais com nome, tipo de nuvem, ponto de montagem ativo e PID do processo associado.
- **Montagem e Desmontagem como Disco Local**:
  - Comando de montagem (`mount_remote`) criando pontos de montagem automáticos em `~/Rdrive/<remote>` com flags de cache VFS total (`--vfs-cache-mode full`, buffers de 64M/512M e retenção de cache de 24h) para leitura e escrita nativas.
  - Comando de desmontagem limpa (`unmount_remote`) executando `fusermount -u` e finalização segura do processo em segundo plano.
  - Hook de encerramento do ciclo de vida da aplicação (`tauri::RunEvent::Exit`), garantindo a desmontagem automática de todos os discos ao fechar o app para evitar pontos de montagem zumbis.
  - Ação **"Abrir Pasta"** utilizando o plugin oficial `@tauri-apps/plugin-opener` para abrir a nuvem montada diretamente no gerenciador de arquivos nativo do sistema operacional.
- **Explorador de Arquivos na Nuvem Interativo**:
  - **Filtro e Busca em Tempo Real**: campo de busca rápida com filtragem instantânea de arquivos e pastas pelo nome.
  - **Alternância de Visualização**: suporte completo a modo **Lista detalhada** e modo **Grade de Cartões** (`Grid`), com prévias de ícones destacados.
  - **Ordenação Dinâmica**: ordenação inteligente com 1 clique por **Nome**, **Tamanho** ou **Data de Modificação** (com sentido ascendente e descendente).
  - **Identificação Visual por Tipo de Arquivo**: ícones e paletas de cores específicas para Imagens, Vídeos, Áudios, Documentos, Arquivos compactados e Código-fonte.
  - **Ações Rápidas por Item**:
    - **Visualizador / Prévia Rápida (`Eye`)**: leitura e exibição instantânea de arquivos de texto, código, logs e notas diretamente em modal nativo dentro do app via `rclone cat`.
    - **Download Direto (`Download`)**: download com 1 clique de qualquer arquivo remoto para a pasta de Downloads local do sistema.
    - **Link de Compartilhamento (`Link2`)**: geração e cópia direta do link público de compartilhamento para a área de transferência.
  - **Navegação Aprimorada**: botão "Subir Pasta" (`ArrowUp`), migalhas de pão interativas (`Breadcrumbs`) e contagem total de itens em tempo real.
- **Barra Lateral Dinâmica Inteligente (Estilo Google Drive)**:
  - Reconstrução dinâmica da barra lateral esquerda ao entrar no explorador de qualquer nuvem, espelhando a experiência completa do Google Drive (`Meu Drive`, `Drives compartilhados`, `Computadores`, `Compartilhados comigo`, `Recentes`, `Com estrela`, `Spam`, `Lixeira` e `Armazenamento`).
  - **Medidor de Cota em Tempo Real**: barra de progresso visual no rodapé da barra lateral exibindo exatamente o espaço ocupado e disponível (ex: *21,29 GB de 5 TB usados*) consultando dinamicamente o `rclone about`.
  - Transição fluida de retorno: ao clicar em **"Voltar aos Meus Drives"**, a barra lateral se restaura instantaneamente para o painel de status do sistema original.
- **Interface Gráfica Moderna**:
  - Layout escuro refinado com React, TypeScript, Tailwind CSS e ícones Lucide.
  - Polling periódico e botão manual de atualização para manter o estado sincronizado em tempo real.

### Changed

- **Navegação do Explorador**: redesenhado para preencher a tela com visual mais espaçoso, limpo e profissional, eliminando o aspecto claustrofóbico e simplificando operações de seleção múltipla, cópia e movimentação.

- N/A yet.

### Fixed

- N/A yet.
