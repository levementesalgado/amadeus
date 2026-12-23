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
