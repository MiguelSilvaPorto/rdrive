# Snapshot congelado do rclone + backend TeraBox (Go)

Este diretório é uma **cópia congelada** do código-fonte do rclone oficial
v1.76.1 (`https://github.com/rclone/rclone`, commit
`90b51bb9bccc1df9ab0edb9524b30345315ab00b`) com o backend `terabox` do PR
aberto [`rclone/rclone#8508`](https://github.com/rclone/rclone/pull/8508)
(branch `backend/terabox` de `https://github.com/x1arch/rclone`, commit
`d00cbdf4946b8e80b8c78e9f49b4092214750b38`), sob licença MIT (ver `COPYING`).

## Estado

- **Não é usado em runtime pelo Rdrive.** A implementação ativa é nativa em
  Rust no crate `crates/rdrive-terabox` (cliente TeraBox + bridge WebDAV local
  para o rclone oficial).
- **Não recebe atualizações automáticas.** O ficheiro
  `vendor/UPSTREAM.lock.json` regista os commits de origem e os hashes SHA-256
  dos ficheiros. Mesmo que o PR ou o repositório de origem sejam alterados ou
  apagados, esta cópia permanece no repositório do Rdrive.
- A única alteração local foi o registo do backend em
  `backend/all/all.go` (`_ "github.com/rclone/rclone/backend/terabox"`).

## Referência de build (opcional, apenas para comparar)

```powershell
cd vendor\rclone-terabox
$env:CGO_ENABLED = "0"
go build -trimpath -tags cmount `
  -ldflags "-s -X github.com/rclone/rclone/fs.Version=v1.76.1-rdrive-terabox" `
  -o ..\..\target\rclone-go-ref.exe .
```

O binário resultante serve apenas para comparação/auditoria; o Rdrive não o
instala nem o utiliza.
