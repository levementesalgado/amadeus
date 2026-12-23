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

## Resultados executados

864 células, 0 falhas, 288 processos, coleta em 1.248 s com
paralelismo 3. Textos brutos fora do Git, SHA-256
`63d94fb6ef300c97426c2476eda76f9c44c39f79bdeda66caf8cff4ad6bb4218`.
Resumo fora do Git, SHA-256
`39541d50fe6207ed9082e620f8d4dcf030da9c42c05953c8c12387bf08cdcb16`.
Binário `gerar` SHA-256
`a462efbdcd68ab86aa66577e709b8c3adbea6985583e09bf561a9b29f4db75f5`.
Equivalência desligado exata: `padrao_atual` idêntico à condição
`superficie_corrigida` da Ordem 6 em 144/144 células. As flags novas
não contaminam desligadas.

| Condição | Quebras | Q/60 pal. | Sem grave | Retenção | Número | Parada | Repetição | Distinct-1 | Palavras | Tempo med. |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Padrão atual | 3,208 | 3,477 | 0,028 | 0,012 | 0,903 | 0,660 | 0,000 | 0,862 | 55,1 | 12,7 s |
| Reranqueio | 3,736 | 6,587 | 0,104 | 0,007 | 0,347 | 0,729 | 0,938 | 0,458 | 53,2 | 13,5 s |
| Portão número | 2,986 | 3,105 | 0,104 | 0,026 | 0,479 | 0,757 | 0,000 | 0,844 | 57,5 | 14,6 s |
| Reranqueio+número | 3,688 | 3,939 | 0,132 | 0,014 | 0,000 | 0,868 | 0,965 | 0,459 | 56,1 | 14,9 s |
| Reranqueio+número+entidades | 3,479 | 3,744 | 0,167 | 0,064 | 0,000 | 0,819 | 0,896 | 0,435 | 55,8 | 15,8 s |
| Parada natural | 1,792 | 7,719 | 0,361 | 0,008 | 0,611 | 0,090 | 0,000 | 0,924 | 20,7 | 6,0 s |

Por modelo, quebras médias padrão, reranqueio, portão, combinação
completa: v11 3,111, 3,708, 2,861, 3,486; v12 3,306, 3,764, 3,111,
3,472. Nenhuma variante passa no critério pré-registrado de queda de
pelo menos 0,3 nos dois modelos com distinct preservado.

### Reranqueio guloso: resultado negativo

A escolha determinística por `log p` clause colapsa: repetição em
93,8% dos textos, loop de 4-gramas médio 0,137, distinct-1 cai de
0,862 para 0,458 e quebras sobem para 3,736. Penalidade de repetição
recente não segura o atrator: o texto entra em frases de alta
probabilidade local repetidas com variação mínima, tipo "de um dos
demais importância da histór do clube de futebol". Reparo de
superfície sobe de 0,155 para 0,829, porque o lexema reranqueado
quase nunca casa com o morph refinado a partir do lexema do CUBO.
Entropia diagnóstica sobe para 8,989 bits porque o histórico
reranqueado sai da distribuição de treino. A hipótese "pontua melhor
do que amostra" falha nesta forma gulosa token a token: probabilidade
local máxima não é coerência, é atrator de boilerplate enciclopédico.
Reranqueio de sequências completas, amostragem com temperatura sobre
escore composto ou busca com feixe continuam hipóteses distintas não
testadas aqui; o guloso determinístico fica registrado como negativo.

### Portão de número: ajuda parcial, abaixo do critério

Portão sozinho é a melhor variante: quebras 3,208 para 2,986, queda
de 0,222, abaixo dos 0,3 pré-registrados; nos dois modelos, v11
3,111 para 2,861 e v12 3,306 para 3,111. Número sem função cai de
0,903 para 0,479 e taxa de número de 0,052 para 0,019, sem loop,
distinct-1 0,844 contra 0,862, retenção sobe de 0,012 para 0,026.
Números puros residuais: zero. O resíduo é forma com dígito fora da
definição estreita do portão, tipo `18h27min`, `1942-43` e
`04h07min`, que a rubrica conta como número e o portão não bloqueia.
Ampliar a definição para qualquer forma com dígito é ajuste óbvio,
mas seria mudar a intervenção depois de medir: fica como candidata
declarada para ordem própria, não como resultado desta. Tempo
mediano sobe de 12,7 s para 14,6 s, dentro dos 25% do critério.
Parada/sintaxe piora de 0,660 para 0,757: sem número para quebrar a
frase, o texto acumula orações mais longas, maior frase média de
43,5 para 47,4 palavras.

### Entidades: retenção sobe, coerência não

Bônus de entidade eleva retenção de 0,014 para 0,064 na combinação e
escolhe lexema do prompt em média 14,1 vezes por processo, mas dentro
do reranqueio guloso o texto continua em loop, distinct-1 0,435.
Retenção comprada por bônus não vira tópico: a palavra do prompt
reaparece dentro da frase atratora. Sem reranqueio, bônus não tem
mecanismo de atuação nesta implementação, limite declarado.

### Parada natural: texto curto, não texto coerente

Parada natural entrega 20,7 palavras médias contra 55,1, quebras por
texto 1,792 e parada/sintaxe 0,090, mas quebras por 60 palavras
7,719 contra 3,477 do padrão, porque tópico e número continuam
quebrando na primeira frase. Como experiência de leitura, uma frase
curta quebrada é menos cansativa que sessenta tokens quebrados; como
coerência, não melhora. Fica como opção de apresentação, não como
candidata a padrão de geração.

### Exemplos pareados, v12, rep 0

Prompt "a gravidade mantém os planetas em órbita". Padrão: "da ligava
soviética em um trabalham com base espacial limitar a função torn de
cerca quais entendida comporia alta montanhosa rockers-valentim
comporia 6 juntos juntos ajudada põe-se deixar de lisboa o supressão
dificultou de durante est na época de 2016 pesquisou disparo feche".
Reranqueio: "de um dos demais importância da histór do clube de
futebol de salão da cidade do rio grande parte dos estão unidos eo
queira é um dos demais importantes disparo o sua videos e o queira é
um dos demais importância da histórias do clube de futebolistas".
Portão: mesmo começo do padrão, com "6" e "2016" substituídos, sem
ganhar sentido. Parada natural: o começo do padrão até o primeiro
ponto, 29 tokens.

Prompt "as plantas crescem menos quando falta água". Combinação
completa começa "água e o queira é um dos demais importantes da
histór do clube de futebol da cidadãos do rio grande parte dos estava
unidos": a entidade entra, o tópico não.

## Decisão recomendada

Nenhuma variante é recomendada como padrão. Portão de número é a
única com sinal positivo consistente nos dois modelos, mas abaixo do
critério pré-registrado e com definição estreita; promover agora
seria mover a trave depois de medir. Próxima frente, em ordem:

1. Portão ampliado para qualquer forma com dígito, medido como
   intervenção nova declarada, possivelmente combinado com parada
   natural como apresentação. Expectativa honesta: ganho de guardas,
   não de coerência semântica.
2. Decodificação não gulosa pontuada: amostrar K continuações do
   padrão atual e reranquear sequências completas por escore clause
   médio com penalidades, ou feixe curto com penalidade de repetição
   de n-gramas. O negativo desta ordem é do guloso token a token,
   não de todo reranqueio.
3. Se sequências reranqueadas também falharem, o gargalo volta a ser
   representação: contexto exato esparso, sem estado de discurso,
   corpus enciclopédico pequeno. Aí arquitetura e corpus voltam à
   frente, com o diagnóstico de que decodificação local não salva.

Nenhum padrão muda nesta ordem. Sem merge sem ordem de Mateus.
