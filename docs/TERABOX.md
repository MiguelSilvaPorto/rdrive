# TeraBox no Rdrive

O rclone oficial ainda não inclui backend TeraBox. O Rdrive implementa o
suporte TeraBox **nativamente em Rust**, no crate `rdrive-terabox`:

- `TeraBoxClient` fala diretamente com a API web do TeraBox usando o cookie de
  sessão extraído do browser (listar, quota, metadados, download com Range,
  upload em blocos, criar pasta, apagar, copiar e mover).
- Um **bridge WebDAV local** (`127.0.0.1`, porta aleatória, prefixo secreto
  gerado por execução) expõe cada remote TeraBox ao rclone oficial, que usa o
  backend WebDAV nativo para montar, explorar, transferir e cachear como em
  qualquer outra nuvem.
- O rclone.conf continua a guardar os remotes como `type = terabox` com a
  opção `cookie`; para comandos de dados o Rdrive gera um `rclone-bridge.conf`
  temporário que reescreve esses remotes para `type = webdav` apontando ao
  bridge local. Não é necessário compilar nem instalar nenhum fork do rclone.

O snapshot congelado do backend Go do PR aberto
[`rclone/rclone#8508`](https://github.com/rclone/rclone/pull/8508) continua em
`vendor/rclone-terabox/` apenas como referência/auditoria (ver
`vendor/UPSTREAM.lock.json`). Não é usado em runtime, não é atualizado
automaticamente e não depende de o PR ou o repositório de origem continuarem
online.

## 1. Extrair o cookie do TeraBox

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
     fiável; o cliente Rust também aceita apenas o valor `ndus`.

## 2. Criar a nuvem

1. No modal **Nova nuvem** do Rdrive, provedor **TeraBox**, nome à escolha
   (ex.: `terabox`).
2. Cola o cookie no campo **Cookie** (obrigatório) e clica **Criar remote**.
   - O Rdrive aceita e normaliza automaticamente o cookie completo copiado
     pela extensão (`ndus=...; lang=en`), com prefixo `Cookie:`, atributos
     (`Path=/; HttpOnly`), várias linhas, JSON ou `cookies.txt` (Netscape), ou
     apenas o valor `ndus`. O header guardado em `rclone.conf` fica sempre
     normalizado com `ndus` primeiro.
   - Se colares o cookie por engano no campo **Nome**, o Rdrive move-o
     automaticamente para **Cookie**; nomes de remote com espaços ou
     caracteres inválidos são ajustados sozinhos (ex.: `Meu Projeto` →
     `Meu_Projeto`).
   - Se faltar o cookie `ndus`, a app mostra um erro claro antes de criar o
     remote.
3. O Rdrive guarda o remote em `rclone.conf` e inicia automaticamente o bridge
   WebDAV local. A nuvem aparece nos cartões e podes **Montar** (Unidade de rede
   ou Disco local), **Explorar**, **Transferir**, ver **Armazenamento** e
   **Cache** como nas outras nuvens.

### Renovar o cookie

O cookie do TeraBox dura normalmente cerca de um ano (ou menos se terminares
sessão). Quando expirar, as operações falham com erro de autenticação:

1. Volta a iniciar sessão em `terabox.com` no browser.
2. Copia novamente o cookie com a extensão.
3. No cartão do remote TeraBox no Rdrive, clica **Atualizar cookie**, cola o
   novo cookie e guarda.
   - Se o remote estiver montado, desmonte e volta a montar para aplicar a
     nova sessão.
   - Em alternativa, remove e cria o remote outra vez com o novo cookie.

## Limitações e notas

- Integração não oficial (API web do TeraBox); pode mudar sem aviso.
- **Limite seguro de 2 GiB por ficheiro** (catálogo do Rdrive): o cliente Rust
  recusa ficheiros maiores para evitar bloqueios da conta; nas transferências
  o Rdrive divide automaticamente ficheiros maiores em partes + manifesto
  `.rdrive-manifest.json` (com SHA-256 e tamanhos) para respeitar o limite.
- Uploads não suportam streaming: usar cache VFS `writes` ou `full` na montagem.
- Nomes de ficheiros sem emoji; o TeraBox não distingue maiúsculas/minúsculas.
- Velocidades dependem do plano TeraBox.
- O cliente Rust tenta novamente pedidos de rede que falhem/timeout e preserva
  a data de modificação das pastas na listagem WebDAV (o backend Go original
  devolvia datas vazias nas pastas).
- **Índice de metadados em segundo plano**: a bridge mantém um índice leve
  (apenas listagens `/api/list`, sem descarregar ficheiros) em memória e em
  `%LOCALAPPDATA%\rdrive\terabox-index\<remote>.json`, atualizado por um
  crawler sequencial com limites por ciclo (40 pastas / 15 s, pausa de 35 ms
  entre pedidos) e refresco de entradas com mais de 5 minutos. `PROPFIND` e
  `Getattr` usam o índice quando disponível, pelo que a descoberta/eliminação
  recursiva no Explorador do Windows (ex.: pasta com centenas de itens) deixa
  de esperar por dezenas de chamadas à API; criações/remoções/upload feitos
  pelo mount atualizam o índice localmente.
- A bridge WebDAV usa porta e token persistentes (`%LOCALAPPDATA%\rdrive\terabox-bridge.json`)
  para que montagens adotadas após reinício/hot-swap continuem a funcionar; ao
  arrancar, montagens TeraBox adoptadas de um processo anterior são desmontadas
  e remontadas automaticamente com a configuração atual do bridge (evita
  montagens “fantasma” com EIO/eliminações penduradas).
- Ver também `docs/OAUTH_BRANDING.md` para credenciais próprias noutros provedores.
