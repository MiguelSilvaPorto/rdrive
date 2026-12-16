# Compilar na nuvem sem o `target` na nuvem

Compilar dentro de um drive montado é lento (milhares de arquivos pequenos em
`target/` ou `node_modules/`). O Rdrive detecta isso e mantém **só os
artefatos** num disco local; o código-fonte continua na nuvem.

## Como funciona
1. A cada 3 s o `rdrive-buildguard` olha os processos. Se `cargo`/`rustc`
   (ou `npm|pnpm|yarn|bun install/add/ci...`) tem diretório de trabalho dentro de
   um drive montado, acha a raiz do projeto (workspace mais externo, senão o
   `Cargo.toml`/`package.json` mais próximo).
2. Mostra notificação do sistema + pop-up no Rdrive (uma vez por projeto/sessão)
   explicando o problema e propondo a pasta local
   (`%LOCALAPPDATA%\Rdrive\build-cache\<projeto>-<hash>\target`).
3. **Compilar no disco local**:
   - Rust: grava `.cargo/config.toml` com `build.target-dir` (linha marcada com
     `# rdrive-redirect`; adicionada ao `.git/info/exclude` para não ir pro git).
   - Node: cria um *junction* (Windows) / symlink `node_modules` → pasta local.
     Se o drive não aceitar links, o pop-up mostra o erro. Uma `node_modules`
     já existente e cheia na nuvem precisa ser apagada antes.
4. Depois: cancele a compilação em andamento e rode de novo.

## Configuração (Definições → Compilação em nuvem)
- ligar/desligar o aviso;
- pasta local padrão dos artefatos;
- lista de projetos redirecionados, com **Desfazer**;
- "Nunca para este projeto" pode ser revertido ali.

## Limitações
- Detecção por processo: só vê builds do mesmo usuário em execução.
- O `target` antigo na nuvem não é apagado automaticamente.
- Junction/symlink em `node_modules` depende do suporte do drive montado.

## Node em drives sem suporte a links: cópia local sincronizada
O WinFsp recusa junction e symlink, então `node_modules` não pode ser
redirecionado. Para projetos Node o pop-up oferece **Criar cópia local**:
1. copia o projeto (sem `node_modules`) para `…\build-cache\<projeto>-<hash>\workspace\<pasta>`;
2. cria uma Sincronização local → nuvem do projeto, com `node_modules` excluído
   (cópia e monitoramento ignoram a pasta);
3. a sincronização envia criações, edições **e exclusões** feitas na cópia; só
   apaga na nuvem arquivos que ela mesma enviou antes (arquivos que existem só
   na nuvem não são tocados).
Abra a cópia no editor e rode `npm install` nela. Edições feitas direto na
nuvem **não** voltam para a cópia (sincronização é de mão única).
A sincronização aparece na página Sincronização e pode ser pausada/removida lá.

## Conflitos (edição na nuvem x edição local)
Antes de sobrescrever um arquivo **já sincronizado antes**, o motor confere o
hash dele na nuvem. Se a nuvem mudou desde a última sincronização (ex.: edição
em outro PC) e você também mudou o arquivo localmente, a versão da nuvem é
preservada como `nome.nuvem-conflito-AAAAMMDD-HHMMSS.ext` ao lado do original e
só então a sua versão é gravada. A página Sincronização mostra o aviso.
- Não conferimos arquivos novos (nunca sincronizados): isso evita um hash na
  nuvem por arquivo na primeira sincronização.
- Se não for possível ler o hash na nuvem (sem internet), nada é sobrescrito e a
  sincronização tenta de novo depois.
- A mudança feita só na nuvem continua não chegando na cópia local.
