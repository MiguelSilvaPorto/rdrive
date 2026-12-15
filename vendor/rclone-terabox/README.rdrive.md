# rclone com backend TeraBox (vendorizado no Rdrive)

Cópia do código-fonte do **rclone oficial v1.76.1**
(`https://github.com/rclone/rclone`, commit
`90b51bb9bccc1df9ab0edb9524b30345315ab00b`) com o backend `terabox` adicionado
localmente.

## Origem do backend TeraBox

Os ficheiros em `backend/terabox/` (e `docs/content/terabox.md`,
`docs/data/backends/terabox.yaml`) foram obtidos do PR aberto
[`rclone/rclone#8508`](https://github.com/rclone/rclone/pull/8508)
("Terabox backend"), branch `backend/terabox` do repositório
`https://github.com/x1arch/rclone` no commit
`d00cbdf4946b8e80b8c78e9f49b4092214750b38`, sob a licença MIT do rclone
(ver `COPYING`).

Alteração local do Rdrive: registo do backend em
`backend/all/all.go` (`_ "github.com/rclone/rclone/backend/terabox"`).

## Snapshot congelado

Este código está **congelado** no repositório do Rdrive: não há atualizações
automáticas nem downloads em runtime do GitHub/PR. O ficheiro
`vendor/UPSTREAM.lock.json` regista os commits de origem e os hashes SHA-256
dos ficheiros. Mesmo que o PR ou o repositório de origem sejam apagados ou
alterados, a cópia necessária continua neste repositório.

## Porque está aqui?

O Rdrive compila este código localmente com o Go instalado na máquina, em vez
de descarregar binários pré-compilados de forks de terceiros. O binário
resultante é colocado em `%LOCALAPPDATA%\rdrive\bin\rclone.exe` (Windows) ou
`~/.local/share/rdrive/bin/rclone` (Linux) e usado em todos os comandos rclone
do Rdrive.

## Build manual

```powershell
cd vendor\rclone-terabox
$env:CGO_ENABLED = "0"   # Windows; usar cgo/tags conforme o SO
go build -trimpath -tags cmount `
  -ldflags "-s -X github.com/rclone/rclone/fs.Version=v1.76.1-rdrive-terabox" `
  -o ..\..\target\rdrive-rclone.exe .
```

O Rdrive executa este build automaticamente a partir de
`Nova nuvem → TeraBox → Compilar suporte TeraBox`.

## Atualizar

Para atualizar o rclone base, substituir o conteúdo desta pasta pelo código
oficial da versão pretendida, voltar a copiar `backend/terabox/` do PR #8508 e
adicionar a linha de import em `backend/all/all.go`.
