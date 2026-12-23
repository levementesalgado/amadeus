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
