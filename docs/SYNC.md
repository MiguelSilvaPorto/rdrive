# Sincronização automática de pastas (crash-safe + versionada)

O Rdrive pode sincronizar **qualquer pasta local** (um projeto, documentos,
etc.) com uma pasta na nuvem, sem depender de cópia manual do Windows nem da
sincronização nativa do OneDrive/Google Drive. O motor é próprio, em Rust
(`crates/rdrive-sync`), e usa o rclone apenas como transporte.

## Como funciona

Cada par de sincronização (pasta local → nuvem:pasta) guarda um manifesto de
ficheiros (caminho relativo → tamanho + SHA-256) e um histórico de versões.

### Upload seguro (estilo Git)

1. **Análise local**: a pasta é percorrida e cada ficheiro é lido e resumido
   com SHA-256.
2. **Staging**: o ficheiro é enviado primeiro para
   `<nuvem>:.rdrive-sync/<pair-id>/staging/<sha256>.part`.
3. **Verificação do staging**: o hash do ficheiro remoto é verificado contra o
   hash local (usando o hash nativo do backend quando disponível, ou
   descarregando e calculando localmente).
4. **Objeto imutável**: só depois de verificado é promovido para
   `<nuvem>:.rdrive-sync/<pair-id>/objects/<sha256>` (deduplicação por conteúdo,
   como no Git).
5. **Promoção para o destino final**: o ficheiro visível em
   `<nuvem>:<pasta>/<rel>` é copiado do objeto verificado e verificado
   novamente antes de a sincronização ser confirmada (opção
   *Verificar integridade na nuvem*).
6. **Snapshot/versão**: no fim de uma sincronização completa com alterações, é
   criado um manifesto imutável local e remoto
   (`.../snapshots/<id>.json`) com o histórico de ficheiros e o snapshot
   anterior como pai.

### Se o PC desligar / faltar a energia

- Um **jornal persistente** (`state.json` escrito atomicamente com `fsync`) é
  gravado antes de cada operação remota (upload, verificação, promoção,
  atualização do destino, remoção, snapshot).
- No arranque seguinte (ou na próxima sincronização), o jornal é recuperado:
  ficheiros parciais/corrompidos em `staging/` ou objetos inválidos são
  removidos; o ficheiro é reenviado/verificado e o destino final é corrigido.
- O destino final nunca é considerado pronto antes da verificação; se um
  ficheiro na nuvem estiver corrompido ou em falta, é apagado e recriado a
  partir do objeto verificado/ficheiro local.
- O ficheiro local é resumido antes e depois do envio: se mudar durante a
  transferência, o envio é abortado e será refeito na próxima passagem.
- O botão **Verificar** faz uma verificação completa do manifesto atual contra
  a nuvem, limpa ficheiros corrompidos/em falta e repara-os a partir do
  objeto/ficheiro local quando o hash local coincide.

### Versões e restauro

O histórico guarda todos os snapshots locais em
`<config>/rdrive/sync/pairs/<pair-id>/snapshots/` e os objetos/manifestos
remotos em `<nuvem>:.rdrive-sync/<pair-id>/`. O botão **Restaurar** numa
versão repõe **a pasta local e a pasta na nuvem** nesse snapshot (os
ficheiros das versões mais recentes continuam preservados nos objetos
endereçados por conteúdo, pelo que não se perde nada até limpeza manual).

### Sincronização automática

- Watcher recursivo (`notify`) com debounce: alterações locais disparam uma
  sincronização em segundos.
- Verificação periódica de segurança a cada 120 s (para apanhar eventos perdidos
  do watcher).
- Pausar/retomar por par; estado em direto na página **Sincronização**.

## Utilização na app

1. **Sincronização → Nova sincronização**.
2. Escolhe o nome, a pasta local (**Escolher...**), a nuvem e a pasta na nuvem.
3. Opções:
   - *Sincronizar automaticamente* (watcher + periódico);
   - *Remover na nuvem ficheiros apagados localmente* (as versões antigas
     ficam no histórico);
   - *Verificar integridade na nuvem após cada envio*.
4. Clica **Criar sincronização**. O estado aparece no cartão do par; usa
   **Sincronizar agora**, **Pausar/Retomar**, **Verificar**, **Histórico de
   versões → Restaurar** ou **Remover** (remover o par não apaga ficheiros).

## Limitações atuais

- Sincronização **local → nuvem** (não faz bidirecional nuvem → local nem
  resolve conflitos de edição em ambos os lados).
- Symlinks são ignorados; pastas vazias não são criadas na nuvem; ficheiros
  temporários `.rdrive-sync-tmp` são ignorados.
- Objetos/versões antigas não são apagados automaticamente (limpeza manual de
  `.rdrive-sync/<pair-id>` na nuvem se necessário).
- A primeira análise lê e calcula SHA-256 de todos os ficheiros (mais lento em
  pastas grandes, mais seguro).
- Ver também `docs/TERABOX.md` para o transporte TeraBox nativo em Rust.
