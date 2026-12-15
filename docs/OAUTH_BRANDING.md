# Credenciais próprias e configuração por provedor

## Porque aparece "rclone" no login

Por omissão o rclone usa **credenciais partilhadas do próprio projeto rclone**
(client ID/secret). O ecrã de autorização do provedor (Google, Microsoft,
Dropbox, …) é desenhado pelo projeto dono dessas credenciais — por isso mostra
"rclone" e o logótipo do rclone.

Para mostrar o nome e o ícone da **tua** aplicação, tens de criar uma aplicação
no portal de programador desse provedor e usar as tuas credenciais no remote.
O Rdrive já suporta isto de forma **genérica**: o wizard **Nova nuvem** lê as
opções de cada backend diretamente de `rclone config providers`.

## Como funciona no Rdrive (todos os provedores)

No modal **Nova nuvem**, depois de escolheres o provedor:

- **Campos obrigatórios**: aparecem sempre que o backend os declara (ex.: WebDAV
  → `url`; SFTP → `host`; Crypt → `remote` + `password`; Mega → `user` + `pass`).
- **Credenciais próprias da aplicação (opcional)**: aparece para qualquer
  provedor que aceite `client_id` / `client_secret` (Google Drive, OneDrive,
  Dropbox, Box, pCloud, Yandex, HiDrive, Google Photos, …). As credenciais são
  passadas ao `rclone config create` como opções do remote.
- **Outras opções**: as opções não avançadas do backend (ex.: S3 → provider,
  access_key_id, secret_access_key, region, endpoint; SFTP → port, user, key
  file; etc.), com os valores padrão do rclone como placeholder.
- Opções avançadas continuam disponíveis via `rclone config` ou
  `rclone config update <remote> <chave> <valor>`.

Campos em branco usam os valores padrão do rclone (e, nos OAuth, as
credenciais partilhadas do rclone).

## Exemplo: Google Drive / Google Photos

1. Abre o [Google Cloud Console](https://console.cloud.google.com/) e cria um
   projeto.
2. Ativa a **Google Drive API** (ou Photos Library API) em *APIs & Services*.
3. Em *OAuth consent screen / Branding*:
   - **App name:** `Rdrive`
   - **App logo:** `assets/icons/oauth-logo-120.png` (120×120 px)
   - **Audience:** `External` (em Testing adiciona a tua conta em Test users)
4. Em *Credentials → Create credentials → OAuth client ID*:
   - **Application type:** `Desktop app`
   - Copia o **Client ID** e o **Client Secret**.
5. No Rdrive: **Nova nuvem → Google Drive → Credenciais próprias da aplicação**
   → cola os dois campos → **Autorizar no navegador**.

Remote já existente:

```bash
rclone config update miguel client_id O_TEU_ID client_secret O_TEU_SECRET
```

e depois **Reautenticar** na app.

> Enquanto a app não for verificada pelo Google, o ecrã pode mostrar o aviso
> normal de "aplicação não verificada". A verificação é feita no Google Cloud
> Console.

## Outros provedores

Os nomes dos campos e o portal variam por provedor (o rclone só mostra
`client_id`/`client_secret` nos backends que os suportam):

| Provedor | Onde criar a aplicação | Observações |
|---|---|---|
| OneDrive / SharePoint | Microsoft Entra ID → App registrations | Suporta `client_id` e `client_secret`; alguns tenants exigem consentimento do admin. |
| Dropbox | Dropbox App Console | App type "Scoped access"; adiciona o redirect URI indicado pelo rclone. |
| Box | Box Developer Console | OAuth app com redirect URI do rclone. |
| pCloud | pCloud App Console | `client_id`/`client_secret` próprios. |
| Yandex Disk | Yandex OAuth | Registo de aplicação OAuth. |
| HiDrive | HiDrive / IONOS Developer Console | `client_id`/`client_secret`. |
| Google Photos | Google Cloud Console | Igual ao Drive, com a Photos Library API ativa. |

Provedores sem OAuth (S3, WebDAV, SFTP, FTP, Crypt, Local, etc.) não têm
credenciais OAuth: usa os campos obrigatórios/opções mostrados pelo wizard
(ou `rclone config` para opções avançadas). Nesses casos o "ecrã de login" não
existe — a autenticação é feita com os dados que introduzes no formulário.
