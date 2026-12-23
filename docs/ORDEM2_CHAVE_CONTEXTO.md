# Ordem 2 do AMADEUS: chave de contexto, profundidade e fallback

Estado: pré-registro gravado antes das medições reais e execução concluída.
Pré-registro legível por máquina: `eval/ordem2_pre_registro.json`.
Base: `main` em `b762b5c8275d126f378ea42354232bfbecc17df0`, depois do
merge do PR 5. Nenhum padrão científico muda nesta ordem. Chave cega e
auditoria aberta não foram abertas. Nenhuma amostra cega foi usada.

## Pergunta

A Ordem 1 mediu ordem 2 com hit rate de 0,519648 no v11 e 0,657135 no
v12, mas ouro presente em só 0,097419 e 0,126069 das oportunidades.
Ordens 6 a 9 tiveram hit perto de 1% ou 2%, com soma média alta quando
acertam. A Ordem 2 pergunta por que isso acontece antes de qualquer
retreino.

## Fatos do código antes das medições

Ordem `n` significa os `n` tokens imediatamente anteriores ao alvo. O
alvo não entra na chave. A chave clause dos artefatos é exata e usa a
máscara persistida: v11 `0x13`, lex, morph e punct; v12 `0x11`, lex e
punct. Profundidade de cláusula não entra na chave de nenhum dos dois,
porque `DIM_CLAUSE` está fora das máscaras. Profundidade só pode
estratificar a leitura nesta ordem.

O treino clause indexa cada cláusula separada e prefixa a sequência com
um token raiz resumido da cláusula. A consulta held-out da Ordem 1 e a
geração com contexto usam histórico de frase ou texto, podem atravessar
fronteira de cláusula e não prefixam a raiz da cláusula atual. Esse
desencontro é mensurável por posição na cláusula e por ordem que
atravessa a fronteira.

Fallback não é sequencial. Todas as ordens com hit entram interpoladas,
com peso lambda da faixa do candidato vezes
`min(1, soma_do_contexto / 500)`, poda de candidato com contagem abaixo
de 2 e renormalização implícita quando uma ordem falta. Portanto,
fallback efetivo precisa ser medido como maior ordem com hit, maior
ordem com ouro retido e maior ordem com massa relevante, não como uma
única ordem escolhida.

Duplicata de contexto entre fontes usa semântica histórica de primeiro
acerto. Entre shards, o primeiro shard que acerta vence inteiro. Com
store de shards, a `table` pode ficar sombreada mesmo tendo a chave.
Isso pode esconder candidatos, inclusive o ouro, e subestimar soma e
support. A Ordem 2 mede esse sombreamento e testa soma de fontes só
como opt-in desligado.

## Hipóteses e resultado negativo

H1, sombreamento de shards: somar pending, todos os shards clause e
`table` aumenta presença e retenção do ouro, soma e candidatos, e
melhora NLL. Resultado negativo prático é delta de NLL maior que
`-0,01` nats por token nos dois modelos, ou ganho de presença do ouro
menor que `0,01` absoluto nas ordens 2 e 3.

H2, fronteira de cláusula: contextos que atravessam a fronteira rendem
menos que contextos internos, e truncar ordens que atravessam melhora
NLL no subconjunto afetado. Resultado negativo é truncamento sem ganho
no subconjunto afetado nos dois modelos, ou diferença interna contra
atravessando menor que `0,01` absoluto em presença do ouro.

H3, esparsidade da chave exata: mesmo somando fontes e olhando só
contexto interno, ordem 2 e sobretudo ordem 3 ou maior continuam com
ouro ausente na maioria das oportunidades e contribuição preditiva
pequena. Se soma ou truncamento elevar presença do ouro de ordem 3
para pelo menos `0,20` com contribuição material, esparsidade sozinha
não explica.

H4, profundidade como estratificador: profundidade pode associar com
hit e ouro por posição, fronteira, classe ou frequência, mas não é
causa direta na chave atual. Nenhum teste causal de profundidade entra
nesta ordem.

H5, repetição em ordens altas: hits de ordens 6 a 9 concentram soma e
retenção por trechos repetidos ou boilerplate. Distribuição ampla por
artigos e contextos, mediana perto da média e contribuição estável
enfraquecem essa leitura.

## Desenho

Etapa A usa os mesmos 48 artigos held-out da Ordem 1, seed `20261222`,
teto de 1.500 tokens brutos por artigo, modelos v11 e v12 separados,
compilação só com inventário persistido e OOV como fronteira de
segmento. Condições primárias: baseline histórico, soma de duplicatas,
truncamento de fronteira e soma mais truncamento. Diagnósticas: sem
ordem 2, sem ordens 3 a 9, somente ordens 1 e 2, e sem poda com soma
de duplicatas.

Endpoint primário é delta pareado de NLL do token ouro na distribuição
clause crua sem GRAPH, média por artigo, contra baseline. Bootstrap
pareado por artigo usa 10.000 reamostragens e seed `20261222`. Holm
corrige as três comparações primárias por modelo. NLL legado entra como
secundário. Probabilidade zero usa piso `1e-12` e taxa de zero é
reportada separada.

Métricas por ordem separam oportunidade, hit histórico e somado,
presença do ouro, retenção após poda 2, contagem do ouro, soma e
candidatos com média, mediana e quantis, fontes com a chave, primeiro
shard, ouro só em fonte posterior, ouro só na `table`, massa da ordem,
contribuição leave-one-order-out e fallback efetivo. Estratos incluem
contexto interno contra atravessando fronteira, posição na cláusula,
profundidade, faixa do ouro, classes morfológicas, faixa de soma e
artigo.

A intervenção de geração é só `--soma-duplicatas-contexto`, opt-in
desligado em `gerar` e `chat`, escopo clause. Desligado preserva a
semântica histórica e precisa de equivalência contra a base. Ligado
soma fontes da mesma chave sem trocar chave, lambda, support, poda ou
padrão. Truncamento de fronteira entra como contrafactual de cache
nesta ordem, não como flag de geração.

Etapa B roda guardas nos 12 prompts de desenvolvimento e 6 sondas da
Ordem 1, seeds 7, 101 e 1009, `n` 60, explore 0, diagnóstico ligado,
reset ligado e continuação ligada. Condições: baseline e soma de
duplicatas. Modo primário `--ctx 1.0`; cascata como secundário; SNN
pura como controle negativo. Métrica automática é guarda de mecanismo,
não prova de coerência.

## Critérios

NLL material exige delta menor ou igual a `-0,05` nats por token,
intervalo bootstrap excluindo zero após Holm e mesma direção nos dois
modelos. Mecanismo material exige ganho absoluto de pelo menos `0,05`
em presença ou retenção do ouro em ordem 2 ou 3, ou recuperação de
pelo menos metade da lacuna entre hit e ouro presente. Tempo mediano
de geração mais que três vezes o baseline bloqueia recomendação de
padrão sem otimização. Nenhum padrão muda nesta ordem. Retreino só é
recomendado se soma de fontes e fronteira não explicarem e a chave
exata continuar esparsa, com baseline novo e manifesto.

## Limites

Held-out foi reutilizado para bandas e contém vazamento lexical no
inventário persistido. Ele serve para mecanismo pareado, não para
promover padrão. Cache held-out mede distribuição clause sem GRAPH,
temperatura, KN ou continuação KN. Prompts de desenvolvimento e sondas
são guardas, não conjunto confirmatório nem julgamento humano. Pares
mínimos continuam sem escore de sentença no binário atual.

## Reprodutibilidade

Artefatos grandes ficam fora do Git. Hashes esperados:

| Artefato | SHA-256 |
|---|---|
| v11 GGUF | `ceff9e279ba04074b1504973b160d4df5e46a93f108b62e104b9efdad9763f50` |
| v12 GGUF | `a14c44dcd1fbb3eb0463523e7a4ce961d85296fa36528ea5a450b58232191514` |
| corpus-manifest | `2c8a576b7549079e2ff7875e7c75da87194c012f3dd0a0872303f327c0a11eb0` |

Comandos literais, ambiente, hashes antes e depois, brutos fora do Git
com SHA-256, falhas e desvios entram na seção de resultados. Nenhum
GGUF, shard, corpus ou pacote cego entra no PR.

## Resultados

### Resumo da decisão

A causa dominante do ouro ausente dado hit não era a chave exata
sozinha. Era a leitura parcial das fontes. O mesmo contexto aparece em
muitas janelas de spill, mas a consulta histórica devolve só a primeira
fonte que acerta. Somar pending, todos os shards clause e `table`
melhorou o NLL primário em `-0,764094` nats por token no v11 e
`-0,832940` no v12. Os intervalos bootstrap por artigo excluem zero e
Holm ficou em `0,000000` nas três comparações primárias dos dois
modelos, porque nenhum bootstrap cruzou zero em 10.000 reamostragens.

Isso passa com folga o critério material pré-registrado de `-0,05`.
Mesmo assim, nenhum padrão muda nesta ordem. A flag continua opt-in
desligada. Promover soma de fontes, consolidar shards ou truncar
fronteira exige confirmatório com recorte não reutilizado para bandas e
decisão separada de Mateus.

Truncar ordens que atravessam fronteira também melhorou NLL, em
`-0,031055` no v11 e `-0,032325` no v12. Somar fontes e truncar deu
`-0,889518` e `-0,959471`. O truncamento continua só contrafactual de
cache nesta ordem, sem flag de geração.

### Etapa A executada

Foram os mesmos 48 artigos da Ordem 1, 41.490 tokens brutos, 39.467
tokens avaliados por modelo e 197 OOV. Cache v11 levou 31,06 s e cache
v12 levou 37,50 s. O v11 tem 123 shards clause, 30.777.614 registros
de contexto em shards e 86.369 contextos na `table`. O v12 tem 120
shards clause, 30.006.816 registros em shards e 173.238 contextos na
`table`. Registros em shards não são contextos distintos globais,
porque a mesma chave pode repetir entre janelas.

| Modelo | Condição | NLL | Delta | IC95 do delta | Holm |
|---|---|---:|---:|---|---:|
| v11 | baseline | 7,693950 | 0,000000 | referência | referência |
| v11 | soma duplicatas | 6,912877 | -0,764094 | [-0,815543; -0,712833] | 0,000000 |
| v11 | trunca fronteira | 7,662621 | -0,031055 | [-0,034258; -0,027871] | 0,000000 |
| v11 | soma e trunca | 6,786595 | -0,889518 | [-0,941874; -0,837398] | 0,000000 |
| v12 | baseline | 7,688751 | 0,000000 | referência | referência |
| v12 | soma duplicatas | 6,842635 | -0,832940 | [-0,891898; -0,774879] | 0,000000 |
| v12 | trunca fronteira | 7,656156 | -0,032325 | [-0,035639; -0,029035] | 0,000000 |
| v12 | soma e trunca | 6,715290 | -0,959471 | [-1,018376; -0,900605] | 0,000000 |

NLL legado seguiu a mesma direção. Soma de duplicatas deu delta legado
de `-0,825202` no v11 e `-0,907757` no v12. Soma e truncamento deu
`-0,940897` e `-1,025047`. Taxa de probabilidade zero ficou
`0,038817` nos dois modelos e em todas as condições, porque esses
tokens já tinham unigrama zero e nenhuma ordem recuperou o ouro.

Massa média mudou de forma grande. No v11, unigrama caiu de `0,727167`
para `0,360475`, ordem 1 subiu de `0,271509` para `0,614787` e ordens
2 ou maiores subiram de `0,001323` para `0,024738`. No v12, unigrama
caiu de `0,656036` para `0,283589`, ordem 1 subiu de `0,341172` para
`0,677558` e ordens 2 ou maiores subiram de `0,002792` para
`0,038853`. A leitura antiga de massa dominada por unigrama estava
contaminada pela soma parcial do contexto.

### Mecanismo por ordem

| Modelo | Ordem | Hit | Ouro | Ouro dado hit | Ouro somado | Ouro dado hit somado | Mantido | Mantido somado | Fontes médias | Ouro só posterior |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| v11 | 1 | 0,890364 | 0,293790 | 0,329966 | 0,656878 | 0,737763 | 0,195024 | 0,613221 | 89,406 | 0,363088 |
| v11 | 2 | 0,519648 | 0,097419 | 0,187471 | 0,263528 | 0,507128 | 0,036482 | 0,206760 | 22,323 | 0,166109 |
| v11 | 3 | 0,189932 | 0,045351 | 0,238773 | 0,075148 | 0,395656 | 0,013491 | 0,052180 | 3,207 | 0,029797 |
| v11 | 4 | 0,053542 | 0,020221 | 0,377668 | 0,026024 | 0,486043 | 0,002051 | 0,019459 | 0,537 | 0,005803 |
| v11 | 5 | 0,020143 | 0,004411 | 0,218989 | 0,013788 | 0,684533 | 0,000895 | 0,011290 | 0,118 | 0,009377 |
| v11 | 6 | 0,012256 | 0,010533 | 0,859416 | 0,010761 | 0,877984 | 0,008875 | 0,009818 | 0,039 | 0,000228 |
| v11 | 9 | 0,010312 | 0,009967 | 0,966543 | 0,010082 | 0,977695 | 0,009546 | 0,009661 | 0,021 | 0,000115 |
| v12 | 1 | 0,962374 | 0,345605 | 0,359117 | 0,727899 | 0,756358 | 0,241696 | 0,685611 | 98,278 | 0,382294 |
| v12 | 2 | 0,657135 | 0,126069 | 0,191846 | 0,349371 | 0,531658 | 0,054538 | 0,281716 | 32,487 | 0,223302 |
| v12 | 3 | 0,303211 | 0,068570 | 0,226145 | 0,125794 | 0,414874 | 0,012181 | 0,090729 | 6,303 | 0,057225 |
| v12 | 4 | 0,108695 | 0,037716 | 0,346994 | 0,052281 | 0,480992 | 0,006770 | 0,037336 | 1,141 | 0,014565 |
| v12 | 5 | 0,044789 | 0,013727 | 0,306474 | 0,026065 | 0,581956 | 0,003887 | 0,018724 | 0,255 | 0,012338 |
| v12 | 6 | 0,022789 | 0,015800 | 0,693295 | 0,016612 | 0,728959 | 0,011248 | 0,013492 | 0,065 | 0,000813 |
| v12 | 9 | 0,011578 | 0,010236 | 0,884106 | 0,010427 | 0,900662 | 0,009546 | 0,009699 | 0,023 | 0,000192 |

Na ordem 2, a chave aparece em média em 22,323 fontes por oportunidade
no v11 e 32,487 no v12. Múltiplas fontes ocorrem em `0,470713` e
`0,608863` das oportunidades. O ouro estava só em fonte posterior em
`0,166109` e `0,223302` das oportunidades. Soma mediana no hit subiu
de 1 para 31,999 no v11 e de 1 para 50,998 no v12. Candidatos
medianos no hit subiram de 1 para 15 e de 1 para 21.

Hit somado é igual ao hit histórico, porque somar fontes não cria
chave nova. O que muda é a distribuição dentro da chave encontrada.
Isso separa bem os problemas: hit mede existência do contexto em
alguma janela; ouro presente histórico media existência da continuação
na primeira janela.

Fallback efetivo também muda. Maior ordem média com ouro mantido
subiu de `0,292371` para `0,911622` no v11 e de `0,377303` para
`1,117263` no v12. Contribuição leave-one-order-out no baseline foi
pequena nas ordens altas: ordem 3 `0,001559` e `0,003681`, ordem 4
`0,000515` e `0,001243`, ordens 6 a 9 abaixo de `0,0004`. Esses
números são do baseline parcial e não devem ser lidos como teto depois
da soma corrigida.

### Fronteira, profundidade e ordens altas

Contexto de ordem 2 interno à cláusula teve hit `0,614744` no v11 e
`0,775411` no v12. Atravessando fronteira, hit foi `0,000000` e
`0,010814`. Ouro presente interno foi `0,115247` e `0,148794`;
somando fontes, `0,311754` e `0,412960`. Atravessando, ouro presente
foi `0,000000` e `0,001888`.

O ganho de truncamento não vem de criar hit de ordem 2. Ele vem
principalmente de remover ordem 1 depois de pontuação e ordens que
atravessam fronteira quase sem hit útil. No início de cláusula, ordem
1 consulta o token de pontuação anterior, acerta sempre neste recorte
e tem ouro presente de só `0,018537` nos dois modelos. Depois de somar
fontes, essa distribuição de pontuação ganha support grande e rouba
massa, por isso soma e truncamento ganha mais que soma sozinha.

Profundidade continua estratificador, não causa. Na ordem 2 do v11,
profundidade 0 teve hit `0,436244` e ouro `0,163318`; profundidade 1
teve hit `0,464365` e ouro `0,081108`; profundidade 2 ou mais teve
hit `0,536468` e ouro `0,094109`. No v12, os mesmos estratos tiveram
hit `0,536719`, `0,576190` e `0,681606`, com ouro `0,177932`,
`0,097370` e `0,126102`. Como `DIM_CLAUSE` está fora da máscara,
isso é associação com posição, classe e frequência.

Ordens 6 a 9 continuam compatíveis com repetição e boilerplate. No
v11, ordem 9 teve 269 hits em só 4 artigos; os 5 artigos com maior
soma concentraram toda a soma dos hits. No v12, ordem 9 teve 302 hits
em 9 artigos e os 5 maiores concentraram `0,998299` da soma. Soma
mediana no hit de ordem 9 foi 44 nos dois modelos, com ouro dado hit
de `0,966543` e `0,884106`. É contexto longo memorizado, não evidência
de generalização ampla.

Esparsidade continua real depois da soma. Ordem 3 com ouro somado
ficou em `0,075148` no v11 e `0,125794` no v12, abaixo do limiar de
`0,20` do pré-registro. Ordem 2 melhorou muito, mas o ouro somado
ainda falta na maioria das oportunidades: `0,263528` e `0,349371`.
Sombreamento explica a maior parte do defeito medido; chave exata
esparsa explica o restante.

Colisão de hash lexical de 24 bits não apareceu no inventário
persistido: 77.071 lex distintos, 77.071 hashes distintos, 0 lex em
colisão nos dois modelos.

### Diagnósticas

Sem ordem 2 piorou NLL em `0,013265` no v11 e `0,014558` no v12. Sem
ordens 3 a 9 piorou em `0,004885` e `0,007444`. Somente ordens 1 e 2
foi idêntico a sem ordens 3 a 9, como esperado.

Sem poda com soma de duplicatas foi diagnóstica fora da família
primária. Ela deu NLL `6,848227` no v11 e `6,775042` no v12, ganho
adicional de cerca de `-0,065` e `-0,070` contra soma com poda 2.
Isso reforça que poda continua relevante depois da soma corrigida,
mas não autoriza trocar poda nesta ordem. Confirmatório de poda
precisa de família própria e recorte novo.

### Etapa B executada

Guardas de geração rodaram 648 células, zero falhas: v11 e v12,
`--ctx 1.0`, cascata e SNN pura, baseline e soma de duplicatas, 18
prompts e sondas, seeds 7, 101 e 1009, `n` 60, explore 0, diagnóstico
ligado, reset ligado e continuação ligada. Três trabalhadores rodaram
em paralelo; tempo de parede inclui carga do modelo e contenção.

No modo primário `--ctx 1.0`:

| Modelo | Condição | Tempo mediano | Unigrama | Ordem 1 | Ordem 2+ | Entropia | Distinct 1 | Número | Rara |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| v11 | baseline | 5,800769 | 0,776002 | 0,222572 | 0,001401 | 9,491367 | 0,823576 | 0,052229 | 0,017125 |
| v11 | soma | 6,464298 | 0,349401 | 0,624799 | 0,025712 | 7,800367 | 0,790541 | 0,049739 | 0,003704 |
| v12 | baseline | 5,567729 | 0,669014 | 0,325259 | 0,005695 | 9,017830 | 0,814839 | 0,044127 | 0,011968 |
| v12 | soma | 6,265045 | 0,220433 | 0,731357 | 0,048159 | 7,574841 | 0,779979 | 0,038051 | 0,008620 |

Tempo mediano de parede subiu cerca de 11% no v11 e 13% no v12, bem
abaixo do bloqueio pré-registrado de três vezes. Hit diagnóstico de
ordem 2 em `--ctx 1.0` subiu de `0,364611` para `0,544741` no v11 e
de `0,584796` para `0,834593` no v12. Esses contadores de geração têm
denominador inflado por recomputações internas e servem como guarda,
não como taxa por token gerado.

Distinct 1 caiu, como esperado quando a distribuição fica menos
difusa. Loop de 4 gramas ficou perto de zero: `0,000285` no v11 com
soma e `0,000000` no v12 com soma em `--ctx 1.0`. Taxa de número caiu
um pouco nos dois modelos. Taxa de pontuação subiu. Métrica automática
não prova coerência nem qualidade humana.

Cascata e SNN pura também tiveram massa de contexto maior e entropia
menor com soma, sem falhas. SNN pura continua controle negativo,
porque a previsão clause é majoritariamente descartada nesse caminho.

### Equivalência desligado

Equivalência contra a base usou binário compilado da árvore do PR 5,
idêntica à árvore do merge `b762b5c`, e binário da branch sem a flag.
Foram 12 prompts de desenvolvimento, seed 7, `n` 60, explore 0, reset
ligado e cinco modos: SNN pura, `--ctx 1.0`, cascata, SNN fatorado e
duas fases. Resultado: 60 de 60 textos iguais por SHA-256, zero
falhas. A primeira tentativa foi interrompida por reinício do runtime
antes de gravar saída; a repetição completa é a registrada.

### Testes

`cargo check --all-targets --locked` passou. `cargo clippy
--all-targets --locked` passou com warnings históricos. Dois warnings
novos introduzidos pelo instrumento foram removidos depois das
medições, sem mudança semântica: alias de tipo e `rfind` no lugar de
filtro equivalente. `cargo test --release --locked` passou com 154
testes, 0 falhas e 0 ignorados.

Testes Python passaram: `ordem2_chave_teste.py`,
`ordem1_varredura_teste.py`, `avaliacao_teste.py`,
`guia_atencao_cego_teste.py`, `verifica_manifesto_teste.py`, validação
de 144 pares mínimos, 24 prompts e 12 sondas.

### Desvios e limites

Nenhum desvio de desenho científico. Desvios operacionais registrados:
a primeira chamada de cache falhou antes de medir porque
`/usr/bin/time` não existe neste ambiente; a medição válida usou
`time` do shell. A primeira equivalência foi interrompida por
reinício do runtime sem arquivo de saída e foi repetida completa.
Limpeza de warnings depois das medições não mudou semântica.

Held-out reutilizado para bandas e vazamento lexical continuam
limitando promoção de padrão. O ganho é grande demais para ser ruído
deste recorte, mas a decisão de padrão precisa de recorte novo,
avaliação de geração separada e escolha explícita entre somar fontes
na consulta, consolidar shards offline e truncar fronteira.

Não houve retreino, troca de chave, troca de padrão, abertura de chave
cega, uso de amostra cega ou versionamento de GGUF, shard, corpus ou
pacote cego.

### Próximo passo justificado

Não retreinar ainda. A Ordem 3 deve ser confirmatória e de
consolidação: recorte held-out novo ou artigos não usados para bandas,
comparando baseline histórico, soma de fontes, consolidação offline de
shards e soma com truncamento de fronteira. Depois da soma corrigida,
revarrer support, poda e lambdas, porque os parâmetros atuais foram
lidos sob soma parcial. Só depois disso faz sentido decidir retreino,
nova chave ou contrato novo de fronteira e raiz.

### Comandos e brutos

Ambiente: Linux x86_64, Python 3.12.3, rustc 1.100.1, cargo 1.100.1.
Commits da branch antes deste documento de resultados:
`747c06f16e347ea0d617a7cbe2fef7c8b1c318c4`,
`85894662a1093bfaa06a452ad435c3640171f64c` e
`b6be45b54e546b862ac4ca2cc03178fd359bd93f`.

Defina `TREINO` como o diretório com GGUF, `spills` e `mistura_v7`.
Defina `SAIDA` fora do Git. A lista de artigos é a mesma da Ordem 1.

```bash
cargo build --release --locked --bin gerar --bin chat --bin mede_massa_heldout

./target/release/mede_massa_heldout \
  --modelo "$TREINO/wikipedia_v11.gguf" \
  --shards "$TREINO/spills/v11" \
  --corpus-dir "$TREINO/mistura_v7" \
  --artigos-lista "$SAIDA/artigos-heldout.txt" \
  --saida "$SAIDA/cache-heldout-v11.jsonl" \
  --max-tokens-artigo 1500

./target/release/mede_massa_heldout \
  --modelo "$TREINO/wikipedia_v12.gguf" \
  --shards "$TREINO/spills/v12" \
  --corpus-dir "$TREINO/mistura_v7" \
  --artigos-lista "$SAIDA/artigos-heldout.txt" \
  --saida "$SAIDA/cache-heldout-v12.jsonl" \
  --max-tokens-artigo 1500

python3 tools/ordem2_chave.py analisar-cache \
  --cache-v11 "$SAIDA/cache-heldout-v11.jsonl" \
  --cache-v12 "$SAIDA/cache-heldout-v12.jsonl" \
  --saida-json "$SAIDA/analise-heldout.json" \
  --saida-md "$SAIDA/analise-heldout.md"

python3 tools/ordem2_chave.py gerar \
  --bin target/release/gerar \
  --modelo-v11 "$TREINO/wikipedia_v11.gguf" \
  --shards-v11 "$TREINO/spills/v11" \
  --modelo-v12 "$TREINO/wikipedia_v12.gguf" \
  --shards-v12 "$TREINO/spills/v12" \
  --saida-jsonl "$SAIDA/geracao-bruta.jsonl" \
  --resumo-json "$SAIDA/geracao-resumo.json" \
  --trabalhadores 3 --retomar

python3 tools/ordem2_chave.py equivalencia \
  --bin target/release/gerar \
  --bin-base "$BIN_BASE" \
  --modelo "$TREINO/wikipedia_v11.gguf" \
  --shards "$TREINO/spills/v11" \
  --saida-json "$SAIDA/equivalencia-v11.json" \
  --trabalhadores 2 --retomar
```

Hashes SHA-256 dos brutos fora do Git:

| Arquivo | SHA-256 |
|---|---|
| artigos-heldout.txt | `036ec52e76ea02e6d1e7242fe52ce32d0a0b0dd0d52eac2213a8d7806840814e` |
| selecao-heldout.json | `a5fd8abfd348e8cfb658c6555b3a397dfb1b4a7a6bdb1af52098c22b84cc34fd` |
| cache-heldout-v11.jsonl | `c058abcb49e73cb8f35649e44406da6a1253a5f84975907d4e39f1eea6be6adc` |
| cache-heldout-v12.jsonl | `1a5fe4168fea1275b09c2d5b29318fc14eea52197b02f39855ce500d7f82e51d` |
| analise-heldout.json | `98d33e89f10a8f6cfc020db39c42ad0db08a34ca2ec76c4045ccd75921fb9982` |
| analise-heldout.md | `40e9f00918ff5abef10dfec708bbc40e4ab4da335f3b9756c5d1293224b19d00` |
| geracao-bruta.jsonl | `6f1a8d9e7b40fb7406ff48b0d93d1976729e5c5d7c6683c79a883485369dfd68` |
| geracao-resumo.json | `9920f886102d62c1da9137b426a2ee9c6e80c50778cea79bc008d29fdb86de70` |
| equivalencia-v11.json | `2bf0a8d8f7ebe7efa0a2d1a457d91d541f4af76c197fe0cf0ff07a0a8014780a` |
| cargo-test-release.log | `95e7dcc1a0510b7eee8ac709984f3baf30db4f948a2699a46408a113d14a9386` |

Hashes de GGUF e manifesto antes e depois foram idênticos.
