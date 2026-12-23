# Ordem 8 do AMADEUS: portão ampliado de número e dígito

Estado: pré-registro gravado antes de medir. Pré-registro legível por
máquina: `eval/ordem8_pre_registro.json`. Base: `main` em
`9494bc9eed46f68a85fe5681748ff703b473aa1f`, merge do PR 17 da Ordem 7
autorizado por Mateus. Nenhum padrão muda nesta ordem. Sem merge sem
ordem de Mateus.

## Pergunta

A Ordem 7 mediu o portão estreito de número em inferência: quebras
médias de 3,208 para 2,986, queda de 0,222 abaixo do critério de 0,3;
número sem função de 0,903 para 0,479; número puro residual zero. O
resíduo foi forma com dígito fora da definição estreita, tipo
`18h27min`, `1942-43`, `300px` e `q7289913`. Ampliar a definição para
qualquer forma emitida contendo dígito fecha esse resíduo e passa no
critério, sem dano inaceitável quando número é legítimo no prompt?

Isto é intervenção nova declarada, não reinterpretacão do resultado da
Ordem 7. Filtro de ruído numérico no corpus continua resultado
negativo anterior e não é reaberto: aqui o portão é em inferência, sem
tocar treino, inventário ou contagem.

## Intervenções opt-in

Duas flags novas em `gerar` e `chat`, desligadas por padrão, escopo
modo SNN. Desligadas, comportamento atual exato e equivalência
obrigatória contra a condição padrão da Ordem 7 nos mesmos prompts.

Um lexema é bloqueado quando qualquer forma que ele pode emitir
contém dígito ASCII: a forma de `lex_forms` ou qualquer forma do par
lex/morph em `id_morph_form`. A regra é conservadora de propósito,
para a superfície corrigida não reintroduzir dígito por reparo de
morph. Se a amostragem atual escolher lexema bloqueado, ele é
substituído pelo lexema não bloqueado de maior `log p` na distribuição
clause do passo, desempate por menor lexema, mesmo mecanismo de
substituição do portão estreito da Ordem 7. A amostragem atual roda
igual e consome o mesmo RNG. Contador de bloqueios registrado.

1. `--coerencia-portao-digito`: bloqueio total. Vale mesmo quando o
   prompt contém dígito ou pede número. Mede o teto do ganho e o dano
   máximo em número legítimo.
2. `--coerencia-portao-digito-excecao`: bloqueio com exceção do
   prompt. Desarma quando o prompt contém dígito ou pedido numérico
   explícito do léxico fechado pré-registrado: `quantos`, `quantas`,
   `quanto`, `quanta`, `que ano`, `a que horas`, `qual é a
   temperatura`, `temperatura`, `data`, `ano`, `hora`, `horas`,
   `preço`, `custa`, `idade`, `distância`, `quilômetros`, `gramas`,
   `metros`, `litros`, `por cento`. Fora isso, bloqueia igual ao
   total. Nos prompts de desenvolvimento sem número, exceção e total
   são idênticos por construção, então exceção só é medida no
   conjunto de número legítimo.

O portão estreito existente, `--coerencia-portao-numero`, entra como
contraste para isolar o efeito da ampliação.

## Desenho

Dois conjuntos de prompts:

1. Desenvolvimento: mesmos 24 prompts das Ordens 5 a 7,
   `eval/prompts_ordem5.jsonl`, contaminação de desenvolvimento
   declarada. Condições: `padrao_atual`, `portao_estreito`,
   `portao_ampliado_total`.
2. Número legítimo novo: 12 prompts em
   `eval/prompts_ordem8_numero_legitimo.jsonl`, seis com dígito no
   prompt e seis pedindo número sem dígito, estratos data, hora,
   medida, distância, versão ou temperatura e quantidade. Condições:
   `padrao_atual`, `portao_estreito`, `portao_ampliado_total`,
   `portao_ampliado_excecao`.

Modelos v11 e v12 regenerados, shards consolidados, `--ctx 1.0
--continuar --reset-geracao --diagnostico-mecanismo`, n 60, reps 3,
seed base 7, seeds efetivas 7, 8 e 9. Superfície corrigida é o padrão
de emissão em todas as condições.

Total: desenvolvimento 3 condições por 2 modelos por 24 prompts por
3 reps, 432 células; número legítimo 4 condições por 2 modelos por
12 prompts por 3 reps, 288 células. Total 720 células em 240
processos. Textos brutos fora do Git.

## Métricas e critérios

Rubrica heurística da Ordem 5 sem alteração para comparabilidade:
quebras médias e por tipo, primeira quebra grave, retenção de
entidades, distinct-1 e 2, loop de 4-gramas, taxa de número, frases,
maior frase, palavras. Métricas novas desta ordem: taxa de textos com
qualquer token contendo dígito, taxa de tokens com dígito, quebra de
dígito sem função (token com dígito quando o prompt não contém dígito
nem pedido numérico do léxico fechado), presença de dígito no
conjunto legítimo e retenção do dígito exato do prompt quando houver.
Guardas: entropia, massa por ordem, hit de contexto, fallback e
reparo de superfície, bloqueios por processo, tempo de parede.
Exemplos pareados literais.

Recomendar uma variante como candidata a padrão, em decisão separada
de Mateus, só se todas valerem:

1. Desenvolvimento, nos dois modelos: quebras médias caem pelo menos
   0,3 contra `padrao_atual`, critério herdado da Ordem 7 sem
   afrouxar depois de medir.
2. Desenvolvimento: textos com dígito caem para perto de zero, no
   máximo 0,02, nos dois modelos.
3. Distinct-1 não cai mais de 0,05 contra o padrão, loop continua
   perto de zero, retenção de entidades não piora de forma material
   (queda máxima 0,01), tempo mediano até 25% acima do padrão.
4. Número legítimo: a variante recomendada não pode zerar a presença
   de dígito onde o prompt pede número. Para a exceção, presença de
   dígito no conjunto legítimo deve ficar a no máximo 0,15 abaixo do
   padrão atual. Bloqueio total, por construção, falha neste item se
   zerar dígito legítimo e só pode ser recomendado com essa ressalva
   explícita, nunca como padrão silencioso.
5. Equivalência desligado exata contra a Ordem 7.

Se nenhuma variante passar, o resultado negativo entra e a próxima
frente volta a ser reranqueio de sequências, feixe curto,
representação ou corpus, sem maquiagem.

## Resultados executados

720 células, 0 falhas, 240 processos, coleta em 1.088 s com
paralelismo 3. Textos brutos fora do Git, SHA-256
`84b06f356079e212edaab98d020083d427bb889d753c75e73f81569fe2da6be2`.
Resumo fora do Git, SHA-256
`6b0ebe8098b99456786a7975cac3efdf9a49ace59c5d46d9596da94b41a3d1f5`.
Binário `gerar` SHA-256
`1e835ec4f77c03e3faa13367056201e34b6358d0ca6845c13d54d6c331e3fdec`.
Equivalência desligado exata: `padrao_atual` idêntico ao da Ordem 7
em 144/144 células e `portao_estreito` idêntico ao portão da Ordem 7
em 144/144. As flags novas não contaminam desligadas.

Desenvolvimento, 24 prompts sem número:

| Condição | Quebras | Textos c/ dígito | Distinct-1 | Retenção | Loop-4 | Tempo med. |
|---|---:|---:|---:|---:|---:|---:|
| Padrão atual | 3,208 | 0,903 | 0,862 | 0,012 | 0,000 | 12,7 s |
| Portão estreito | 2,986 | 0,479 | 0,844 | 0,026 | 0,000 | 14,7 s |
| Portão ampliado total | 2,542 | 0,007 | 0,841 | 0,026 | 0,000 | 13,8 s |

Por modelo, quebras padrão para ampliado: v11 3,111 para 2,528,
queda de 0,583; v12 3,306 para 2,556, queda de 0,750. Textos com
dígito: v11 0,875 para 0,000; v12 0,931 para 0,014. O único resíduo
de desenvolvimento é `¹lm`, com sobrescrito Unicode que a métrica
Python conta como dígito e o portão ASCII não bloqueia. Distinct-1
cai 0,021 no v11 e 0,020 no v12, dentro do limite de 0,05. Retenção
sobe nos dois modelos. Tempo mediano sobe cerca de 9% no v11 e 8% no
v12, dentro dos 25%. Bloqueios médios por processo: 2,56.

Número legítimo, 12 prompts novos:

| Condição | Quebras | Presença de dígito | Retenção dígito exato | Distinct-1 | Tempo med. |
|---|---:|---:|---:|---:|---:|
| Padrão atual | 2,889 | 0,944 | 0,319 | 0,856 | 12,6 s |
| Portão estreito | 2,597 | 0,639 | 0,306 | 0,856 | 14,1 s |
| Portão ampliado total | 2,528 | 0,083 | 0,167 | 0,843 | 14,1 s |
| Portão ampliado exceção | 2,889 | 0,944 | 0,319 | 0,856 | 12,6 s |

A exceção desarma em todos os prompts legítimos por construção do
léxico fechado e reproduz o padrão atual célula a célula neste
conjunto, sem dano medido. O bloqueio total zera o dígito gerado; a
presença residual de 0,083 é artefato de medição do prompt `o8-01`,
cuja semente decompilada perde uma palavra na remoção do prompt e
vaza o `1822` da semente para o texto medido, não geração nova. O
portão estreito também danifica número legítimo sem dígito no
prompt, presença de 0,944 para 0,639, porque ele só desarma com
número no prompt e não com pedido numérico.

Exemplo pareado v12, desenvolvimento: padrão e ampliado começam
iguais, "da ligava soviética em um trabalham com base espacial
limitar a função torn de cerca quais entendida comporia alta
montanhosa rockers-valentim comporia", e divergem onde o padrão emite
`6` e depois `2016`. O portão remove o dígito sem ganhar sentido: a
sopa continua sopa, só sem número.

## Diagnóstico anexo: o eco do prompt e a sopa de letrinhas

Observação de Mateus durante a ordem: a única coisa coerente é a
repetição do prompt, o resto é sopa de letrinhas. Investigação sem
invalidar o pré-registro, usando os brutos desta ordem e sondas
curtas v12 declaradas pós-hoc.

A parte coerente é literalmente a semente impressa, não geração. O
`decompilar_desde` do `gerar` imprime semente mais gerado na mesma
linha; a realização lex/morph só vale para tokens gerados, a semente
sai por `lex_forms`. Por isso "a gravidade mantém os planetas em
órb" é o prompt compilado e decompilado, com `órbita` fora do
inventário de formas e resgatada por prefixo ou subpalavra até
`órb`, e a geração começa depois, em "da ligava soviética". O mesmo
vale para "o cerrado abriga árv reto e gramíne": `retorcidas` vira
`reto` por resgate prefixal reportado, `árvores` e `gramíneas`
truncam na decompilação da semente.

Medido no texto gerado, sem a semente: sobreposição de palavras de
conteúdo do prompt é 0,004 nas primeiras 5 palavras, 0,000 nas
palavras 5 a 10 e no máximo 0,002 nas janelas seguintes. Retenção de
entidades é 0,012. Não há eco gerado para degradar: a coerência
inicial é cópia da semente na apresentação, e o primeiro token
gerado já nasce fora do tópico na maioria das células.

Mecanismo, médias do padrão atual em desenvolvimento: massa
unigrama 0,281, ordem 1 0,635, ordem 2 0,081, ordem 3 0,003, ordens
4 a 9 praticamente zero; entropia 7,74 bits sobre suporte médio de
77.071 lexemas; hit de contexto 0,209 das consultas. Nas sondas
curtas, ordem 1 acerta 100% das consultas, ordem 2 entre 64% e 90%,
ordem 3 entre 5% e 30%, ordens 4 a 9 zero. Ou seja, o contexto útil
efetivo é quase só o token anterior, com um pouco do par anterior. A
chave exata com morph, função sintática, estilo e profundidade de
cláusula raramente casa além disso, e a compilação do prompt usa
morph da primeira forma conhecida mais dependências heurísticas, que
podem não ser as chaves do treino.

A amostragem agrava: temperatura 1,0 e explore 0,08 por etapa, com
lexema final vindo do produto coeso SNN e contexto clause, não
direto da distribuição clause medida. Com entropia perto de 7,7
bits, cada passo sorteia entre dezenas de candidatos plausíveis
locais sem plano de frase; o token sorteado vira contexto do próximo
e o erro se compõe. Prompt conhecido e prompt absurdo com palavras
conhecidas geram sopa parecida nas sondas, com massa e hit
semelhantes: "o Brasil é um país grande" continua "ganho uma
necessidade de assistido social democracia", e "a mesa roxa canta
nuvens de vidro" continua com o mesmo tipo de quebra. Não é falta de
familiaridade com o prompt, é falta de estado e de escolha de
sequência.

Hipótese causal separada do portão: o modelo tem memória local de
ordem 1 e um pouco de ordem 2 utilizável na geração livre, mas a
apresentação mistura semente e gerado, criando ilusão de começo
coerente. Depois da semente, amostragem quente sobre distribuição
larga, sem entidade, tópico ou plano, produz sopa desde o primeiro
token. Portão de dígito limpa um sintoma mensurável; não cria
coerência. As frentes que atacam a causa continuam sendo escolha de
sequência com feixe curto ou reranqueio de sequências completas,
estado de tópico e entidade, e apresentação separando semente de
gerado para não mascarar o defeito.

## Decisão recomendada

O portão ampliado com exceção passa em todos os critérios
pré-registrados: em desenvolvimento ele é idêntico ao total por
construção, queda de quebras de 0,583 e 0,750 nos dois modelos,
textos com dígito 0,007, distinct e tempo dentro dos limites,
retenção sem piora; em número legítimo preserva presença de dígito
do padrão, 0,944 contra 0,944. Recomendar
`--coerencia-portao-digito-excecao` como candidata a padrão em
decisão separada de Mateus, com flag de reversão. Bloqueio total não
é recomendado como padrão porque apaga número legítimo. Nenhum padrão
muda nesta ordem e sem merge sem ordem dele.

Limites: prompts de desenvolvimento contaminados das Ordens 5 a 7;
conjunto legítimo pequeno, 12 prompts; rubrica heurística não é
julgamento humano; exceção depende de léxico fechado e pode falhar
em pedido numérico fora dele ou desarmar em prompt com `ano` ou
`data` sem intenção numérica; sobrescritos e outros dígitos Unicode
fora do ASCII não são bloqueados; texto continua semanticamente
quebrado mesmo sem dígito.
