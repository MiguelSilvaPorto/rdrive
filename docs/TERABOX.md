# TeraBox no Rdrive

O rclone oficial ainda não inclui backend TeraBox (existe um PR aberto,
[`rclone/rclone#8508`](https://github.com/rclone/rclone/pull/8508)). Por isso o
Rdrive inclui o código-fonte necessário em `vendor/rclone-terabox/`: o rclone
oficial v1.76.1 com o backend `terabox` adicionado localmente, sob licença MIT.

O Rdrive **não descarrega binários de forks de terceiros**: compila o seu
próprio rclone localmente com o Go instalado na máquina. Depois de criado, o
remote TeraBox funciona como qualquer outro: explorador, transferências,
cache, armazenamento, montagem como unidade de rede ou disco local,
auto-remontagem, etc.

## 1. Compilar o suporte TeraBox

Requisitos: **Go 1.26+** no PATH (ou variável `RDRIVE_GO` com o caminho do
executável `go`). Na primeira compilação o Go descarrega os módulos oficiais
listados em `go.mod`/`go.sum`; não é descarregado nenhum binário pronto.

1. Abre o Rdrive → **Nuvem → Nova nuvem**.
2. Em **Provedor**, escolhe **TeraBox**.
3. Clica **Compilar suporte TeraBox**.
   - A app compila `vendor/rclone-terabox` e coloca o binário em
     `%LOCALAPPDATA%\rdrive\bin\rclone.exe` (Windows) ou
     `~/.local/share/rdrive/bin/rclone` (Linux).
   - A primeira compilação pode demorar alguns minutos; as seguintes são
     rápidas.
   - A partir daí, todas as operações rclone do Rdrive usam esse binário
     (continua a suportar Google Drive, OneDrive, etc.).
   - Se o código-fonte não estiver ao lado do executável, define
     `RDRIVE_RCLONE_SRC` com o caminho de `vendor/rclone-terabox`, ou usa
     `RDRIVE_RCLONE` para apontar para um binário rclone já compilado com o
     backend `terabox`.

## 2. Extrair o cookie do TeraBox

O site do TeraBox bloqueia DevTools/F12 e scripting na página, por isso a app
inclui uma extensão de browser que lê os cookies `HttpOnly` via API
`chrome.cookies`.

1. Instala a extensão incluída em `extensions/terabox-cookie/`:
   - Chrome/Edge → `chrome://extensions` → ativa **Modo de programador** →
     **Carregar sem compactação** → escolhe a pasta `extensions/terabox-cookie`
     (ver `extensions/terabox-cookie/README.md`).
2. Abre `https://www.terabox.com/main` e inicia sessão na tua conta.
3. Com a sessão aberta, clica no ícone da extensão **Rdrive TeraBox Cookie**.
4. Clica **Copiar cookie completo** (ou **Copiar só o valor ndus**).
   - O cookie completo (ex.: `ndus=...; BDUSS=...; csrfToken=...`) é o mais
     fiável; o backend também aceita apenas o valor `ndus`.

## 3. Criar a nuvem

1. No modal **Nova nuvem** do Rdrive, provedor **TeraBox**, nome à escolha
   (ex.: `terabox`).
2. Cola o cookie no campo **Cookie** (obrigatório) e clica **Criar remote**.
3. A nuvem aparece nos cartões e podes **Montar** (Unidade de rede ou Disco
   local), **Explorar**, **Transferir**, ver **Armazenamento** e **Cache** como
   nas outras nuvens.

### Renovar o cookie

O cookie do TeraBox dura normalmente cerca de um ano (ou menos se terminares
sessão). Quando expirar, o remote falha com erro de autenticação:

1. Volta a iniciar sessão em `terabox.com` no browser.
2. Copia novamente o cookie com a extensão.
3. No cartão do remote TeraBox no Rdrive, clica **Atualizar cookie**, cola o
   novo cookie e guarda.
   - Se o remote estiver montado, desmonte e volta a montar para aplicar a
     nova sessão.
   - Em alternativa, remove e cria o remote outra vez com o novo cookie.

## Limitações (do backend TeraBox do rclone)

- Integração não oficial (API web do TeraBox); pode mudar sem aviso.
- Ficheiros até 4 GiB em contas gratuitas (128 GiB em premium).
- Uploads não suportam streaming: usar cache VFS `writes` ou `full` na montagem.
- Nomes de ficheiros sem emoji; nomes tratados sem distinção de maiúsculas.
- Velocidades dependem do plano TeraBox.
- Ver também `docs/OAUTH_BRANDING.md` para credenciais próprias noutros provedores.
