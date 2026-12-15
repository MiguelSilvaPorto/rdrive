# Extensão Rdrive TeraBox Cookie

Extensão Manifest V3 para Chrome/Edge que lê os cookies `HttpOnly` do
`terabox.com` (e domínios alternativos do TeraBox) e os copia para a área de
transferência. O site bloqueia DevTools/F12 e scripting na página, mas a API
`chrome.cookies` da extensão consegue aceder aos cookies de sessão.

O cookie **não é enviado para nenhum servidor**: é apenas mostrado como
estado e copiado para o clipboard local.

## Instalar (Chrome / Edge)

1. Abre `chrome://extensions` (ou `edge://extensions`).
2. Ativa **Modo de programador**.
3. Clica **Carregar sem compactação** e escolhe a pasta
   `extensions/terabox-cookie` deste repositório.
4. Fixa o ícone **Rdrive TeraBox Cookie** na barra de ferramentas (opcional,
   mas facilita).

Para Firefox: abrir `about:debugging#/runtime/this-firefox` →
**Carregar add-on temporário** → escolher `manifest.json` nesta pasta.

## Extrair o cookie

1. Abre <https://www.terabox.com/main> no mesmo browser e inicia sessão.
2. Confirma que a página principal do TeraBox carregou (por vezes é preciso
   atualizar a página depois do login).
3. Clica no ícone da extensão **Rdrive TeraBox Cookie**.
4. O estado deve mostrar **“Sessão encontrada: ndus presente”**.
5. Clica **Copiar cookie completo** (recomendado). Em alternativa,
   **Copiar só o valor ndus** também é aceite pelo backend `terabox` do
   rclone.
6. Cola no campo **Cookie** em `Rdrive → Nova nuvem → TeraBox`, ou guarda para
   testar diretamente com o rclone.

Se a extensão não encontrar cookies:

- Confirma que o login foi feito em `terabox.com` (ou `terabox.app`) e não
  apenas na página de partilha.
- Recarrega a página do TeraBox e volta a abrir o popup da extensão.
- Se alteraste recentemente a extensão, recarrega-a em `chrome://extensions`
  (botão ↻).

## Testar o cookie diretamente com o rclone

O cookie completo também pode ser usado diretamente com o binário rclone que
tenha o backend `terabox` (por exemplo o rclone gerido pelo Rdrive em
`%LOCALAPPDATA%\rdrive\bin\rclone.exe` no Windows).

Com o cookie acabado de copiar no clipboard (PowerShell):

```powershell
$rclone = "$env:LOCALAPPDATA\rdrive\bin\rclone.exe"
$cookie = Get-Clipboard
& $rclone config create terabox-teste terabox cookie $cookie --auto-confirm
& $rclone lsd terabox-teste:
& $rclone about terabox-teste:
```

Para remover o remote de teste:

```powershell
& $rclone config delete terabox-teste
```

> O cookie de sessão dá acesso à conta TeraBox. Mantém-no privado e não o
> coloques em issues, logs ou ficheiros partilhados.
