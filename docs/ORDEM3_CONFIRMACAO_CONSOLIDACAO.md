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

## Resultados

### Recorte e endpoint

Primário: 96 artigos de `wiki_held_out` não usados nas Ordens 1 e 2, 84.326 tokens avaliados e 490 OOV por modelo. Estresse: 48 artigos de `wiki_excluidos_filtro`, 24.366 tokens e 1.145 OOV por modelo. O primário não é confirmatório limpo: os 570 held-out estimaram lambdas por faixa e formas held-out podem estar no inventário persistido. É replicação em artigos novos para as ordens. O estresse não treinou nem estimou bandas, mas tem viés forte de população por ter falhado no filtro.

Delta é NLL da condição menos referência, média igual por artigo, bootstrap pareado por artigo com 10.000 reamostragens, seed 20261223. Delta negativo melhora.

| Modelo | Baseline NLL token | Soma | Soma e trunca | Consolidado | Consolidado e trunca |
|---|---:|---:|---:|---:|---:|
| v11 | 7,632993 | 6,842239 | 6,721559 | 6,842239 | 6,721559 |
| v12 | 7,642985 | 6,769496 | 6,647689 | 6,769496 | 6,647688 |

| Contraste primário | v11 delta e IC95 | v12 delta e IC95 | Holm |
|---|---|---|---:|
| Soma contra baseline | -0,794318 [-0,835984; -0,754534] | -0,876061 [-0,921265; -0,831002] | 0,000000 |
| Soma e trunca contra soma | -0,119103 [-0,126915; -0,110575] | -0,120223 [-0,128058; -0,111665] | 0,000000 |
| Consolidado contra soma | -0,0000002 [-0,00000022; -0,00000017] | -0,0000004 [-0,00000047; -0,00000040] | equivalência |
| Consolidado e trunca contra soma e trunca | -0,0000002 | -0,0000004 | equivalência |

H1 replicou com folga no critério material de -0,05. H3 também replicou: truncamento adicionou cerca de 0,12 nats por token sob soma, acima do critério de 0,01. H2 passou na margem de equivalência de 0,001. A diferença consolidado contra soma é só requantização.

Estresse descritivo: soma contra baseline delta -0,876412 no v11 e -0,936533 no v12. Soma e trunca contra soma delta -0,137481 e -0,139248. Direção igual, sem alegação confirmatória por viés de população.

Massa média primária: baseline tinha unigrama 0,732858 no v11 e 0,658150 no v12. Soma baixou para 0,361427 e 0,279217, com ordem 1 em 0,614345 e 0,682021 e ordens 2 ou mais em 0,024576 e 0,038762. Soma e trunca teve unigrama 0,422784 e 0,340757. Probabilidade zero ficou 0,036217 nas condições principais.

### Consolidação e custo

A ferramenta offline soma pending, shards clause e table, particiona por hash da chave em 128 buckets, agrega em fluxo ordenado e escreve shards v3 novos. Não sobrescreve originais e recusa saída não vazia ou igual à entrada. O diretório consolidado inclui a table; ligar `--soma-duplicatas-contexto` sobre ele com o GGUF original contaria a table de novo e não foi a condição medida como consolidado.

| Modelo | Registros fontes | Contextos consolidados | Candidatos fontes | Candidatos consolidados | Bytes fontes | Bytes consolidados | Tempo | RSS máximo |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| v11 | 30.863.983 | 25.313.427 | 36.125.968 | 30.832.990 | 732.859.010 | 590.015.332 | 17,0 s | 1.252.320 KB |
| v12 | 30.180.054 | 24.716.997 | 35.594.814 | 30.266.147 | 716.713.578 | 577.071.394 | 25,5 s | 1.258.464 KB |

Disco de shards caiu 19,5% nos dois modelos. Cache primário levou 84,4 s no v11 original e 33,7 s no consolidado; no v12, 112,6 s e 50,2 s. Na geração `--ctx 1.0`, tempo mediano por célula com dois trabalhadores foi baseline 3,634 s, soma 4,021 s e consolidado 3,389 s no v11; baseline 3,592 s, soma 3,994 s e consolidado 3,446 s no v12. Tempo de geração está contaminado por dois trabalhadores e load repetido, mas não houve bloqueio de 3x.

Textos pareados consolidado contra soma foram idênticos em 11 de 108 células ctx. NLL e massa quase idênticos não implicam mesmo texto amostrado: requantização muda probabilidades por frações pequenas e a amostragem diverge. Consolidado e trunca contra soma e trunca também teve 11 de 108 textos idênticos.

### Grade de parâmetros sob soma e truncamento

Grade secundária pré-registrada com emenda antes das medições: 14 células e 13 contrastes, Holm por modelo. Base R é support 500, poda 2, peso 0,10 e lambda histórico. Centro C é support 100, poda 0,9999, peso 0,10 e lambda histórico.

Achados materiais nos dois modelos, com Holm abaixo de 0,05 e NLL legado na mesma direção quando indicado:

- Poda 0,9999 contra poda 2 em support 500: delta -0,066768 no v11 e -0,072296 no v12.
- Centro C contra R: delta -0,099777 e -0,117857.
- Support 25 com poda 0,9999 contra R: delta -0,107791 e -0,134268.
- Escala lambda ordens altas maior no centro C: delta -0,023476 e -0,034638 contra C.
- Escala lambda ordem 1 menor no centro C: delta -0,010831 e -0,015719 contra C.
- Peso de unigrama 0,03 piorou em R e C. Peso 0,20 piorou em R e não foi material em C.
- Support menor com poda 2 melhorou NLL primário, mas NLL legado divergiu no v11 e quase zerou no v12; não passa como célula material limpa pelo critério de mesma direção.

Melhor célula da família por NLL médio entre modelos: support 100, poda 0,9999, peso 0,10, escala lambda ordem 1 igual a 1, ordem 2 igual a 2 e ordens 3 a 9 igual a 2, renormalizada por faixa. NLL token 6,602160 no v11 e 6,500009 no v12. Foi a finalista de geração pela regra declarada.

Diagnósticas fora da família: poda 0 e poda 0,5 deram o mesmo NLL token que poda 0,9999 em support 500, delta contra R de -0,065359 no v11 e -0,070248 no v12. Isso sustenta identidade abaixo do hapax neste recorte. Support 5 com poda 0,9999 teve delta token contra R de -0,098985 e -0,129723, sinal para grade futura com support ainda menor, sem alegação confirmatória nesta ordem. Support 1000 piorou.

Nenhum parâmetro foi promovido. Magnitude da finalista no mesmo recorte é otimista por seleção entre células.

### Guardas de geração

720 células, zero falhas: v11 e v12, 12 prompts de desenvolvimento e 6 sondas, seeds 7, 101 e 1009, n 60, explore 0, modo primário `--ctx 1.0`, condições baseline, soma, consolidado, soma e trunca, consolidado e trunca e finalista. Controle negativo SNN pura baseline e soma com seed 7.

Resumo ctx, médias por modelo e condição:

| Modelo e condição | Distinct 1 | Loop 4 | Número | Pontuação | Palavras | Massa unigrama | Entropia bits |
|---|---:|---:|---:|---:|---:|---:|---:|
| v11 baseline | 0,823576 | 0,000000 | 0,052229 | 0,032710 | 61,667 | 0,776002 | 9,491 |
| v11 soma e trunca | 0,783345 | 0,000285 | 0,046495 | 0,050901 | 60,241 | 0,369523 | 7,881 |
| v11 consolidado e trunca | 0,790843 | 0,000285 | 0,049888 | 0,050321 | 59,574 | 0,377260 | 7,879 |
| v11 finalista | 0,793516 | 0,000000 | 0,043252 | 0,048283 | 60,481 | 0,322585 | 7,760 |
| v12 baseline | 0,814839 | 0,000000 | 0,044127 | 0,034648 | 62,111 | 0,669014 | 9,018 |
| v12 soma e trunca | 0,776436 | 0,000000 | 0,037403 | 0,044468 | 62,463 | 0,239952 | 7,633 |
| v12 consolidado e trunca | 0,785854 | 0,000000 | 0,046203 | 0,048066 | 61,185 | 0,248767 | 7,674 |
| v12 finalista | 0,808569 | 0,000000 | 0,042979 | 0,047515 | 60,685 | 0,229417 | 7,637 |

Métrica automática é guarda, não prova de coerência. Distinct cai sob soma porque a distribuição fica menos espalhada. Loop continua perto de zero. Texto continua quebrado nos exemplos pareados do relatório local.

Equivalência desligado: binário da branch sem flags novas contra binário base da Ordem 2, v11, 12 prompts, seed 7, n 60, modos SNN pura, ctx, cascata, fatorado e duas fases. 60 de 60 textos iguais por SHA-256, zero falhas.

### Desvios e correções durante a execução

1. Primeira consolidação agregava com HashMap aninhado e ficou lenta demais no primeiro bucket. Processo foi parado, saída parcial removida e agregação trocada para pares ordenados em fluxo. Números finais são da ferramenta corrigida.
2. Primeira análise de cache carregava tokens e métricas demais e sofreu OOM. Analisador foi refeito em fluxo, agregando por artigo sem guardar tokens.
3. Primeira guarda de geração mostrou soma e trunca idêntica à soma no v11. Causa: token gerado pode ter morph amostrado incompatível e punct zerado, então a fronteira não era enxergada. Correção opt-in: binários registram lexemas de ponto, vírgula, ponto e vírgula e dois pontos no cubo clause; truncamento usa lexema ou morph e punct. Células baseline, soma e consolidado foram mantidas; soma e trunca, consolidado e trunca e finalista foram refeitas. Bruto anterior ficou preservado fora do Git como `geracao-bruta-pre-correcao-fronteira.jsonl`.
4. Equivalência desligado foi interrompida por reinício do runtime sem arquivo final e refeita por completo.

### Reprodutibilidade

Base main: `c17bcd9391b3b73ecd3d50f530939a60497ec3e8`. Pré-registro local: `ced0a36`. Instrumento: `965bce6`. Otimização de consolidação e análise: `43c0863`. Correção de fronteira em tokens gerados: `5e8405f`. Hashes finais da branch e do PR ficam no relatório local e na descrição do PR.

Artefatos de entrada, hashes SHA-256 iguais antes e depois:

- v11 GGUF: `ceff9e279ba04074b1504973b160d4df5e46a93f108b62e104b9efdad9763f50`
- v12 GGUF: `a14c44dcd1fbb3eb0463523e7a4ce961d85296fa36528ea5a450b58232191514`
- manifesto do corpus: `2c8a576b7549079e2ff7875e7c75da87194c012f3dd0a0872303f327c0a11eb0`
- split: `e9248d8e502882285e16a2c400dccaa98cf1cf56142da9607eeeafa3d3e1f9ec`

Brutos fora do Git em `~/workspace/amadeus-regen/ordem3/`:

- `selecao.json`: `041cfd6a8062415c84e6c933f3f2ecac74cbfe08c6a54df507bc6ffa86a319d0`
- `analise-cache.json`: `feefcde0da86098c806a1d1291e6fc9d520c85f82a70fded1f6481cf2f2c2afb`
- `geracao-bruta.jsonl`: `0d8298b03c2f4b350a19ae86cbda9f6693087c9909a7d8e9a12a8ae440143462`
- `geracao-resumo.json`: `172461dd9952904d310b4ee987fd24022aae1920a9c4a8590cba6717da3aafad`
- `equivalencia-desligado.json`: `98ac07ef396b6e07577e186d96e74efc03559491504c21dda8495767e7f48913`

Comandos principais, com caminhos locais abreviados por variável:

```bash
python3 tools/ordem3_confirmacao.py selecionar --split docs/manifesto-artefatos/split-mistura-v7.txt --corpus-dir "$TREINO/mistura_v7" --excluir-lista "$REGEN/ordem2/artigos-heldout.txt" --saida-dir "$REGEN/ordem3"
./target/release/consolida_shards_clause --modelo "$TREINO/wikipedia_v11.gguf" --shards "$TREINO/spills/v11" --saida "$REGEN/ordem3/consolidado-v11" --buckets 128
./target/release/mede_massa_heldout --modelo "$TREINO/wikipedia_v11.gguf" --shards "$TREINO/spills/v11" --corpus-dir "$TREINO/mistura_v7" --artigos-lista "$REGEN/ordem3/artigos-primario.txt" --saida "$REGEN/ordem3/cache-primario-v11.jsonl" --max-tokens-artigo 1500
python3 tools/ordem3_confirmacao.py analisar-cache --cache-v11 "$REGEN/ordem3/cache-primario-v11.jsonl" --cache-v12 "$REGEN/ordem3/cache-primario-v12.jsonl" --cache-consolidado-v11 "$REGEN/ordem3/cache-primario-consolidado-v11.jsonl" --cache-consolidado-v12 "$REGEN/ordem3/cache-primario-consolidado-v12.jsonl" --cache-estresse-v11 "$REGEN/ordem3/cache-estresse-v11.jsonl" --cache-estresse-v12 "$REGEN/ordem3/cache-estresse-v12.jsonl" --saida-json "$REGEN/ordem3/analise-cache.json" --saida-md "$REGEN/ordem3/analise-cache.md"
python3 tools/ordem3_confirmacao.py gerar --bin target/release/gerar --modelo-v11 "$TREINO/wikipedia_v11.gguf" --shards-v11 "$TREINO/spills/v11" --consolidado-v11 "$REGEN/ordem3/consolidado-v11" --modelo-v12 "$TREINO/wikipedia_v12.gguf" --shards-v12 "$TREINO/spills/v12" --consolidado-v12 "$REGEN/ordem3/consolidado-v12" --finalista-json "$REGEN/ordem3/finalista.json" --saida-jsonl "$REGEN/ordem3/geracao-bruta.jsonl" --resumo-json "$REGEN/ordem3/geracao-resumo.json" --trabalhadores 2 --retomar
python3 tools/ordem3_confirmacao.py equivalencia --bin target/release/gerar --bin-base "$ORDEM2/target/release/gerar" --modelo "$TREINO/wikipedia_v11.gguf" --shards "$TREINO/spills/v11" --saida-json "$REGEN/ordem3/equivalencia-desligado.json" --trabalhadores 2
```

Ambiente: Linux x86_64, 4 CPUs, 7,8 GiB RAM, Python 3.12.3, Rust release com `--locked`. Variáveis de ambiente do AMADEUS foram removidas pelo orquestrador nas guardas de geração e equivalência.

Validação: `cargo check --all-targets --locked`, `cargo clippy --all-targets --locked` com warnings históricos e sem warning novo da Ordem 3 após limpeza, `cargo test --release --locked` com 155 testes passando, testes Python de avaliação, guia cego, manifesto e Ordens 1, 2 e 3, 144 pares mínimos, 24 prompts e 12 sondas validados.

### Leitura e próximo passo

A soma de fontes replicou em artigos novos para as ordens e o truncamento adicionou ganho grande sob soma. Consolidação reproduz a soma em NLL, reduz disco e acelera cache e geração mediana. Parâmetros históricos ficaram claramente subótimos sob soma e truncamento: poda abaixo do hapax, support menor e lambda de ordens altas maior melhoraram NLL no recorte.

Já há evidência para propor promoção de soma de fontes, truncamento e consolidação em decisão separada. Ainda falta, antes de executar promoção como padrão, um braço limpo prospectivo com artigos nunca treinados, nunca usados em bandas e fora do inventário, além de julgamento humano do texto. O dump ptwiki local permite esse braço. A finalista de parâmetros deve entrar nesse braço como hipótese única pré-declarada, não como nova busca. Sem esse braço, a conclusão correta é replicação forte com contaminação conhecida, não confirmação limpa.

Nenhum padrão foi trocado nesta ordem. Não houve retreino, troca de chave, abertura de chave cega, uso de amostras cegas ou versionamento de GGUF, shards, corpus ou pacote cego.
