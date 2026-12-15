# Mostrar o nome e o ícone do Rdrive no login do Google

Por omissão o rclone usa um **Client ID partilhado** pertencente ao projeto do
próprio rclone. É por isso que o ecrã de consentimento do Google mostra
**"Prosseguir para rclone"** com o logótipo do rclone — esse ecrã é controlado
pelo projeto Google Cloud associado ao Client ID, não pela aplicação Rdrive.

Para aparecer **"Rdrive"** com o nosso ícone, é preciso criar um Client ID
próprio no Google Cloud e configurá-lo no remote. O Rdrive já suporta isso no
wizard **Nova nuvem**.

## 1. Criar o projeto e o ecrã de consentimento

1. Abre o [Google Cloud Console](https://console.cloud.google.com/) e cria um
   projeto (ex.: `Rdrive`).
2. Ativa a **Google Drive API** em *APIs & Services → Enabled APIs & services*.
3. Em *APIs & Services → OAuth consent screen* (ou *Google Auth Platform →
   Branding*):
   - **App name:** `Rdrive`
   - **User support email** e **Developer contact email:** o teu email
   - **App logo:** carrega `assets/icons/oauth-logo-120.png` (120×120 px,
     gerado por `scripts/generate_icon.py`). É o nosso ícone com o "R" nas
     cores Google.
   - **Audience:** `External`
   - Enquanto estiveres em modo **Testing**, adiciona a tua conta em
     **Test users**.
4. Em *Credentials → Create credentials → OAuth client ID*:
   - **Application type:** `Desktop app`
   - **Name:** `Rdrive Desktop`
   - Copia o **Client ID** e o **Client Secret**.

> Nota: para o Drive são usados scopes sensíveis/restritos. Enquanto a app não
> estiver verificada pelo Google, o ecrã pode mostrar o aviso "Google não
> verificou esta aplicação"; isso é normal em modo de desenvolvimento. A
> verificação é feita no Google Cloud Console e pode ser necessária para
> mostrar o nome/logo a todos os utilizadores sem aviso.

## 2. Usar no Rdrive

1. Na app: **Nuvem → Nova nuvem**.
2. Nome: ex. `gdrive` (ou o nome que quiseres).
3. Provedor: **Google Drive** (em *Login no navegador (OAuth)*).
4. Abre **Credenciais OAuth próprias (opcional)** e cola o **Client ID** e o
   **Client Secret**.
5. Clica **Autorizar no navegador** e conclui o login. O ecrã do Google passa a
   mostrar **Rdrive** e o nosso ícone.

### Remote já existente

- O mais simples é remover o remote na app e criá-lo de novo com as tuas
  credenciais; ou, pela linha de comandos:

```bash
rclone config update miguel client_id O_TEU_CLIENT_ID client_secret O_TEU_SECRET
```

Depois usa **Reautenticar** na app.

Sem credenciais próprias (campos em branco), o Rdrive continua a usar o Client
ID partilhado do rclone — e o login mostrará sempre "rclone".
