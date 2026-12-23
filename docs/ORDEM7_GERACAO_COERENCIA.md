# Ordem 7 do AMADEUS: afinar a geração para coerência

Estado: pré-registro gravado antes de medir. Pré-registro legível por
máquina: `eval/ordem7_pre_registro.json`. Base: `main` em
`b20932ecacaf44268eb789c6ce7faca04afbb6af`, promoção completa mais
superfície corrigida como padrão de emissão. Nenhum padrão muda nesta
ordem. Sem merge sem ordem de Mateus.

## Pergunta

A Ordem 5 mediu quebra imediata e local: retenção de entidades do
prompt 0,006, número sem função em 90,3% dos textos, parada/sintaxe em
66,0%, primeira quebra grave mediana na palavra 0. A Ordem 6 zerou o
fallback de superfície. A geração livre continua incoerente desde a
primeira frase, embora o NLL em teacher forcing seja 5,82 no v11 e
5,72 no v12. A hipótese desta ordem, herdada da recomendação da
Ordem 5: o modelo pontua continuação melhor do que amostra dela.
Decodificação pontuada pela própria distribuição clause, com portão
de número em inferência, retenção de entidades e parada natural,
melhora as guardas de coerência sem retreino?

## Relação com resultados negativos anteriores

Não reabrir sem hipótese distinta, e a distinção fica declarada:

- Top-p já foi negativo para o "sem lastro". Aqui não há truncamento
  de núcleo: há escolha determinística pontuada por objetivo composto
  (log-probabilidade clause, penalidade de repetição recente, portão
  de número, bônus de entidade). É reranqueio, não poda de suporte.
- KN absoluto, modificado e por continuação já foram negativos. Nada
  aqui muda suavização nem contagem.
- Fatorado e cascata como padrão já foram negativos/opt-in. O modo
  medido continua SNN com `--ctx 1.0`.
- Filtro de ruído numérico no corpus já foi negativo. O portão aqui é
  em inferência, condicionado ao prompt não declarar número, sem
  tocar treino nem inventário.
- Decodificação restrita isolada já foi negativa/opt-in. Aqui não se
  exige transição existente em ordem 2; pontua-se o suporte inteiro da
  distribuição clause.

## Intervenções opt-in

Quatro flags novas em `gerar` e `chat`, desligadas por padrão, escopo
modo SNN. Desligadas, comportamento atual exato, equivalência
obrigatória contra a condição padrão da própria coleta e contra
textos da Ordem 6 na condição equivalente.

1. `--coerencia-reranqueio`: depois da amostragem atual, que continua
   consumindo o mesmo RNG, o lexema final é substituído pela escolha
   determinística que maximiza, sobre o suporte da distribuição
   clause do passo, `log p(lex)` menos penalidade de repetição
   (3,0 se o lexema apareceu nos últimos 6 tokens gerados, 1,5 se
   apareceu nos últimos 20 sem estar nos últimos 6). Lexema 0 fica
   fora da escolha para manter o comprimento comparável; parada é
   hipótese separada. Desempate por menor lexema.
2. `--coerencia-portao-numero`: lexema cuja forma de superfície é
   numérica fica proibido quando o prompt não contém número. Com
   reranqueio, sai do suporte pontuado. Sem reranqueio, se a
   amostragem atual escolher número, ele é substituído pelo lexema
   não numérico de maior `log p` clause do passo. Contador de
   bloqueios registrado.
3. `--coerencia-entidades`: bônus de 1,0 em log para lexemas do
   prompt, exceto se o lexema apareceu nos últimos 4 tokens gerados,
   para não virar eco imediato. Só atua junto do reranqueio; sozinha
   é registrada como sem efeito por desenho, não medida como condição
   própria.
4. `--coerencia-parada-natural`: em `gerar`, desliga a retomada do
   `--continuar`: a geração para no primeiro fim de frase natural
   depois de pelo menos 15 tokens novos, ou em `n`. Comprimento
   menor é confusão declarada: quebras por texto caem com texto
   curto, então a leitura usa também palavras por texto e quebras
   por 60 palavras.

Contadores de diagnóstico: reranqueios aplicados, números
bloqueados, escolhas de entidade do prompt.

## Desenho

Mesmos 24 prompts da Ordem 5, `eval/prompts_ordem5.jsonl`, declarados
como conjunto de desenvolvimento já usado nas Ordens 5 e 6:
contaminação de desenvolvimento assumida, resultado não é
confirmatório. Modelos v11 e v12 regenerados, shards consolidados,
`--ctx 1.0 --continuar --reset-geracao --diagnostico-mecanismo`,
n 60, reps 3, seed base 7, seeds efetivas 7, 8 e 9. Superfície
corrigida é o padrão de emissão em todas as condições.

Seis condições:

1. `padrao_atual`: nenhuma flag nova.
2. `reranqueio`: `--coerencia-reranqueio`.
3. `portao_numero`: `--coerencia-portao-numero`.
4. `reranqueio_numero`: reranqueio mais portão.
5. `reranqueio_numero_entidades`: reranqueio, portão e entidades.
6. `parada_natural`: `--coerencia-parada-natural`.

Total: 6 condições, 2 modelos, 24 prompts, 3 reps, 864 células em
288 processos. Textos brutos fora do Git.

## Métricas e critérios

Rubrica heurística da Ordem 5 sem alteração: quebras médias e por
tipo, primeira quebra grave, retenção de entidades, distinct-1 e 2,
loop de 4-gramas, taxa de número, frases, maior frase, palavras.
Guardas de mecanismo: entropia, massa por ordem, hit de contexto,
fallback e reparo de superfície. Custo: tempo de parede por processo.
Exemplos pareados literais por condição.

Recomendar uma variante como candidata a padrão, em decisão separada
de Mateus, só se, contra `padrao_atual` nos dois modelos: quebras
médias caem de forma material (pelo menos 0,3), retenção de entidades
não piora, distinct-1 não cai mais de 0,05, loop continua perto de
zero, tempo mediano sem aumento material (até 25%) e equivalência
desligado exata. Parada natural é julgada por quebras por 60 palavras
e comprimento, não só por quebras por texto. Se nenhuma variante
passar, o resultado negativo entra e a próxima frente volta a ser
arquitetura ou corpus, sem maquiagem.

## Resultados

A preencher depois das medições.
