# Ordem 2 do AMADEUS: chave de contexto, profundidade e fallback

Estado: pré-registro gravado antes das medições reais da Ordem 2.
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

Pendente até a execução pré-registrada terminar.
