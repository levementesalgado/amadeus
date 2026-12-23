# Ordem 3 do AMADEUS: confirmação e consolidação

Estado: pré-registro gravado antes das medições reais da Ordem 3, com emenda de grade e multiplicidade também antes das medições.
Pré-registro legível por máquina: `eval/ordem3_pre_registro.json`.
Base: `main` em `c17bcd9391b3b73ecd3d50f530939a60497ec3e8`, depois do
merge do PR 6. Nenhum padrão científico muda nesta ordem. Chave cega e
auditoria aberta não foram abertas. Nenhuma amostra cega foi usada.

## Pergunta

A Ordem 2 encontrou leitura parcial das fontes: somar `pending`, todos
os shards clause e `table` melhorou NLL held-out em 0,764094 no v11 e
0,832940 no v12, nos 48 artigos já usados na Ordem 1. A Ordem 3 pergunta
se o ganho replica em artigos held-out novos para as ordens, se
consolidação offline reproduz a soma em consulta com custo aceitável, se
truncar fronteira de cláusula adiciona ganho e quais parâmetros de massa
vencem depois da soma corrigida.

## Recorte e limite de independência

O recorte primário são 96 artigos da seção `wiki_held_out`, excluindo os
48 artigos das Ordens 1 e 2, selecionados por SHA-256 com seed
`20261223`, teto de 1.500 tokens brutos por artigo.

Isso não é recorte limpo completo. Os 570 artigos held-out estimaram
lambdas por faixa na fase 7.5 do treino regenerado e o inventário
persistido pode conter formas held-out. Portanto, a Ordem 3 é
confirmatória quanto a artigos novos para as ordens e quanto ao
mecanismo, mas não é held-out externo prospectivo.

Como estresse secundário, 48 artigos de `wiki_excluidos_filtro` entram
com a mesma seed e teto. Eles não foram treinados nem usados nas bandas,
mas foram excluídos por tamanho ou filtro de português. O viés de seleção
impede tratar esse recorte como endpoint primário.

## Hipóteses

H1, replicação da soma: somar fontes melhora NLL em pelo menos 0,05
nats por token nos dois modelos, com intervalo bootstrap por artigo
excluindo zero após Holm. Delta maior que -0,01 em qualquer modelo ou
intervalo cruzando zero refuta replicação material neste recorte.

H2, consolidação equivalente: consolidar offline `pending`, shards
clause e `table` em registros únicos por chave reproduz a soma em
consulta, com delta absoluto de NLL até 0,001, sem perda sistemática de
candidatos e com custo de consulta menor ou comparável. Delta absoluto
maior que 0,005 refuta equivalência prática.

H3, truncamento de fronteira: soma com truncamento melhora soma sozinha
em pelo menos 0,01 nats por token nos dois modelos. Ganho menor que
0,002 ou direção oposta não justifica truncamento como candidato a
padrão.

H4, parâmetros sob soma: support, poda, peso de unigrama e escala de
lambdas lidos sob soma parcial podem não ser ótimos sob soma corrigida.
A grade enxuta procura ganho material de pelo menos 0,01 contra
parâmetros históricos sob soma e truncamento, nos dois modelos. Se
nenhuma célula ganha isso, históricos ficam competitivos e sem proposta
de troca.

## Desenho

Condições primárias: baseline histórico, soma de fontes em consulta,
consolidado offline, soma com truncamento de fronteira e consolidado com
truncamento. Endpoint primário é delta pareado de NLL do token ouro na
distribuição clause crua sem GRAPH, média por artigo, bootstrap por
artigo com 10.000 reamostragens e seed `20261223`. Holm corrige as
comparações primárias por modelo.

A grade de parâmetros é secundária e não promove padrão. Base é soma com
truncamento, peso de unigrama 0,10, support 500, poda 2 e lambdas
históricos. Entram fatorial support em 100, 250, 500 e 1000 com poda em
0, 0,5, 0,9999 e 2; peso de unigrama em 0,03, 0,10 e 0,20; e escalas de
lambda para ordem 1, ordem 2 e ordens 3 a 9 pré-registradas no JSON.
Todas as células serão reportadas.

Consolidação escreve diretório novo fora do Git, nunca sobrescreve
shards originais e soma candidatos por lexema com requantização no
formato v3. Custos medidos: tempo e RSS da consolidação, bytes antes e
depois, contextos e candidatos antes e depois, tempo de carga e geração
e índice em RAM quando exposto.

Truncamento de fronteira entra como flag opt-in desligada
`--trunca-fronteira-clausula` em `gerar` e `chat`, somente clause.
Desligado precisa de equivalência contra a base. Cache held-out v3 guarda
mantidos por limiares de poda para baseline e soma, permitindo poda 0,
0,5, 0,9999 e 2 sem nova consulta ao cubo.

Guardas de geração usam 12 prompts de desenvolvimento e 6 sondas, seeds
7, 101 e 1009, `n` 60, explore 0 e modo primário `--ctx 1.0`.
Condições: baseline original, soma original, consolidado, soma com
truncamento e consolidado com truncamento. SNN pura baseline e soma,
seed 7, entra como controle negativo. Métrica automática não prova
coerência nem substitui julgamento humano. Exemplos textuais pareados
entram no relatório local.

## Critérios e decisão

Nenhum padrão muda nesta ordem. O relatório final deve dizer
explicitamente se já há evidência para propor promoção de soma de fontes
a padrão em decisão separada, ou se ainda falta julgamento humano ou
confirmatório limpo. Tempo mediano de geração mais que três vezes o
baseline bloqueia recomendação de padrão sem otimização.

## Reprodutibilidade

Artefatos grandes ficam fora do Git. Hashes esperados de v11, v12,
manifesto do corpus e split estão no pré-registro JSON. Comandos
literais, ambiente, hashes antes e depois, brutos fora do Git com
SHA-256, falhas e desvios entram na seção de resultados. Nenhum GGUF,
shard, corpus ou pacote cego entra no PR.

## Emenda antes das medições

Revisão de suficiência do cache mostrou que poda 0, 0,5 e 0,9999 são a mesma célula sob o invariante do hapax quantizado, salvo candidato sub-hapax ainda não observado. Elas entram como checagem de identidade, não como células independentes. A grade secundária final tem 14 células e 13 contrastes: fatorial support 25, 100 e 500 com poda 0,9999 e 2; peso de unigrama 0,03 e 0,20 na base histórica e no centro support 100 com poda 0,9999; escalas de lambda ordem 1 menor e ordens altas maior nos dois centros, renormalizadas por faixa. Holm corrige os 13 contrastes por modelo. Célula material exige delta até -0,01 nos dois modelos, Holm abaixo de 0,05 nos dois e NLL legado na mesma direção. Finalista de geração é a célula material de menor delta médio entre modelos; se nenhuma for material, o centro é o finalista. Consolidado com truncamento contra soma com truncamento é equivalência secundária com margem absoluta 0,001.
