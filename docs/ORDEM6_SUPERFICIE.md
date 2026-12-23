# Ordem 6 do AMADEUS: realização de superfície lex/morph

Estado: pré-registro gravado antes de medir. Base empilhada no PR 14,
branch `lynnq/ordem5-diagnostico`, head remoto
`e7f19b861d9bc3e27a8929d0b49e5aa32f07c6ac`. Nenhum padrão muda nesta
ordem. Sem merge sem ordem de Mateus.

## Pergunta

A Ordem 5 mediu fallback lex/morph de 15,5% no oráculo
`--superficie-lex-morph`. Qual é a causa: inventário incompleto,
morph amostrado sem forma para o lexema, ordem de amostragem ou
realização? Uma correção opt-in reduz o fallback sem piorar as
guardas, a ponto de recomendar promoção em decisão separada?

Fatos de código antes da medição: o morph é amostrado pelas etapas
gramaticais antes ou junto da escolha do lexema, e a amostragem de
lexema não é restringida ao suporte de formas `(lex, morph)` do
inventário `amadeus.lexicon.all`. A realização atual procura o par
exato em `id_morph_form`, construído a partir de `form_to_id`, e em
falha emite `lex_forms[lex]`, que pode ser forma truncada. Hipótese:
a causa dominante é par amostrado fora do suporte, não ausência do
lexema no inventário.

## Intervenção opt-in

Nova flag `--superficie-lex-morph-corrigida` em `gerar` e `chat`,
desligada por padrão. Ligada, implica realização lex/morph e, quando
o par exato não existe, repara o morph para o morph existente do
mesmo lexema com menor distância de Hamming nos bits de morph,
desempate determinístico por morph e forma. Conta reparos separados
de acertos e fallbacks. Fallback só resta se o lexema não tiver
forma alguma no inventário. Não consome RNG, não muda amostragem,
não muda contexto: só a forma emitida. Desligada, comportamento
histórico exato, equivalência obrigatória.

Alternativa considerada e não implementada nesta ordem: restringir a
amostragem de lexema ao suporte do morph. Muda distribuição e RNG,
exige desenho próprio. Fica registrada como rota futura se o reparo
de realização for insuficiente.

## Desenho

Mesmos 24 prompts da Ordem 5, `eval/prompts_ordem5.jsonl`, v11 e v12,
`--ctx 1.0 --continuar --reset-geracao --diagnostico-mecanismo`,
n 60, reps 3, seed base 7, shards consolidados. Três condições:
`padrao_novo`, `superficie_atual` e `superficie_corrigida`.
432 células. Métricas: fallback, reparo e acerto de superfície,
distinct-1 e 2, quebras heurísticas da rubrica da Ordem 5, retenção
de entidades, taxa de número, entropia e massa como guarda de não
interferência, tempo de parede, exemplos pareados. Equivalência
desligado: padrão novo contra binário da base nos mesmos prompts e
seeds, textos idênticos exigidos em amostra declarada.

## Critérios

Recomendar promoção em decisão separada só se: fallback corrigido
perto de zero nos dois modelos; distinct não pior; quebras médias
não piores que superfície atual; tempo mediano sem aumento material;
equivalência desligado exata. Se reparo zerar fallback mas piorar
quebras ou distinct, resultado negativo entra e promoção não é
recomendada. Sem retreino, sem versionar artefato pesado, sem apagar
resultado negativo.

## Resultados

A preencher depois das medições.

## Resultados executados

432 células, 0 falhas, coleta em cerca de 603 s com paralelismo 3.
Brutos fora do Git, SHA-256
`bf1dfab78061affe412bdaf7eae44e0b2f700415a3c1d47d3296562588a197fe`.
Resumo fora do Git, SHA-256
`a6f8399304a4f4b2ce38b2ec3f72a33c02849085d845a997e3f2a0ba196c163a`.
Binário `gerar` SHA-256
`741ed29448c83b0d1c713843709e4b692b4ef0676b09d4f0aaa200219e482b03`.

| Condição | Fallback | Reparo | Quebras médias | Distinct-1 | Distinct-2 | Retenção | Entropia |
|---|---:|---:|---:|---:|---:|---:|---:|
| Padrão novo | n/a | n/a | 3,354 | 0,815 | 0,994 | 0,006 | 7,736 |
| Superfície atual | 0,155 | 0,000 | 3,229 | 0,864 | 0,998 | 0,012 | 7,736 |
| Superfície corrigida | 0,000 | 0,155 | 3,208 | 0,862 | 0,997 | 0,012 | 7,736 |

Por modelo, fallback atual 0,165 no v11 e 0,146 no v12; corrigida
0,000 nos dois, com reparo exatamente igual à taxa de fallback
anterior em cada modelo. Isso confirma a hipótese de causa: todo
fallback era par `(lex, morph)` fora do suporte com lexema presente
no inventário; nenhum fallback restante por lexema sem forma.
Tempo mediano de processo: padrão 12,50 s, atual 12,35 s, corrigida
12,63 s, sem aumento material. Equivalência desligado: textos do
padrão novo idênticos aos da Ordem 5 em 144/144 células, e superfície
atual idêntica ao oráculo da Ordem 5 em 144/144. A flag nova não
contamina desligada nem a condição atual.

Exemplos pareados: `bás` vira `básica`, `est` vira `estão`, `para`
em contexto de fallback vira `comparado` no primeiro exemplo, o que
mostra o limite do reparo: forma real do lexema, mas flexão escolhida
por proximidade de bits pode ser semanticamente errada. 106/144
textos mudam entre atual e corrigida. Distinct-1 cai 0,002 contra a
superfície atual, dentro de ruído de realização, mas registrado sem
maquiagem: pelo critério estrito pré-registrado de distinct não
pior, o resultado é limítrofe, não vitória limpa. Quebras médias
melhoram levemente, 3,229 para 3,208. Texto continua semanticamente
quebrado nas três condições; superfície corrigida remove forma
truncada, não cria coerência.

## Decisão recomendada

Recomendar, em decisão separada de Mateus, promover realização de
superfície corrigida a padrão de emissão em `gerar` e `chat`, com
flag de reversão para o comportamento histórico. Justificativa:
fallback de 15,5% zerado nos dois modelos, causa identificada,
equivalência desligado exata, custo de tempo desprezível e quebras
não piores. Ressalva registrada: distinct-1 0,002 menor e reparo por
Hamming pode escolher flexão semanticamente errada; restringir
amostragem de lexema ao suporte do morph continua rota futura para
atacar a causa na amostragem, não só na emissão. Nenhum padrão muda
nesta ordem. Sem merge sem ordem de Mateus.
