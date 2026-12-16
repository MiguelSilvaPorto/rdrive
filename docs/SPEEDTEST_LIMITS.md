# Teste de ligação/velocidade e limites por nuvem

## Teste de velocidade (antes ou depois de montar)

Em **Nuvens → cartão da nuvem → Velocidade** abre um teste real contra o remote
(usa o mesmo rclone/bridge Rust, por isso funciona antes ou depois de montar o
disco e mede a velocidade real da rede, não o que o Windows mostra como disco
local).

O teste faz upload e download reais para `remote:.rdrive-speedtest/<id>`:

1. **Ficheiro único**: upload e download de um ficheiro (por omissão 8 MiB),
   com verificação SHA-256 do ficheiro descarregado.
2. **Vários ficheiros em paralelo**: upload e download de N ficheiros
   (por omissão 4 × 2 MiB) com P transferências/checkers simultâneas
   (por omissão 4), também verificados por SHA-256.
3. Mostra **MB/s** e tempo de cada etapa, confirma integridade e limpa a pasta
   temporária remota e os ficheiros locais no fim.

Parâmetros são limitados para evitar testes acidentais muito pesados
(ficheiro único até 512 MiB, até 16 ficheiros paralelos, 128 MiB por ficheiro,
até 16 transferências). O `rclone` usa `--retries 1 --low-level-retries 2`
para um diagnóstico mais realista.

## Catálogo de limites por ficheiro

Em **Nuvens → Catálogo de limites** (ou no cartão de cada nuvem) é mostrado o
limite seguro usado pelo Rdrive. Os principais:

| Provedor | Limite seguro por ficheiro |
|---|---|
| TeraBox | **2 GiB** (conservador, para evitar bloqueios da API não oficial) |
| Microsoft OneDrive | 250 GiB |
| Google Drive | 5 TiB |
| Google Photos | 200 MiB |
| Dropbox | 2 TiB |
| Box | 5 GiB |
| MEGA | 20 GiB |
| Amazon S3 / Azure Blob / B2 | 5 TiB |
| Outros/desconhecido | sem limite forçado (limite do backend) |

## Respeito do limite e divisão automática

- O cliente Rust do TeraBox recusa qualquer upload de ficheiro > 2 GiB com uma
  mensagem clara (não tenta burlar o limite).
- Na página **Transferências**, se o ficheiro local for maior que o limite da
  nuvem escolhida, o Rdrive divide-o automaticamente em partes menores que o
  limite (com margem de 10%) e gera um manifesto
  `<nome>.rdrive-manifest.json` com tamanho, SHA-256 total e SHA-256 de cada
  parte; os ficheiros ficam na pasta de destino como
  `<nome>.rdrive-part0001`, `...part0002`, etc.
- O progresso, pausa, cancelamento e limpeza dos temporários locais funcionam
  como numa transferência normal; o cartão da transferência mostra uma nota
  com o limite e o número de partes.
- Na **Sincronização automática**, ficheiros acima do limite seguro são
  recusados com uma mensagem a indicar a página Transferências (para não
  duplicar silenciosamente um projeto em partes).
