# Ordem 1: varredura de massa do clause

Estado: pré-registro gravado antes da grade real. Resultados desta rodada
devem ser acrescentados neste documento sem reescrever hipótese, grade,
critérios ou limites. Nenhum parâmetro desta ordem vira padrão.

## Pergunta e hipótese

A medição de mecanismo anterior encontrou massa clause dominada pelo
unigrama explícito e massa de ordem 2 quase nula. A Ordem 1 pergunta se
três parâmetros de contabilidade explicam esse quadro:

1. peso do unigrama explícito;
2. support mínimo que escala cada ordem por
   `min(1, soma_do_contexto / support)`;
3. poda mínima de candidato por contagem no contexto.

Hipótese mecânica: baixar o peso de unigrama escala o unigrama contra
todas as ordens por igual. Baixar support ajuda mais contextos de soma
menor e pode mudar a razão entre ordem 2 e ordem 1. Baixar a poda só
ajuda onde o candidato ouro aparece com contagem abaixo do limiar atual.
Se essas assinaturas não recuperarem ordem 2, a próxima ordem deve olhar
chave de contexto, profundidade e fallback, antes de retreino.

## Escopo do tratamento

As flags opt-in são `--peso-unigrama`, `--support-minimo` e
`--poda-minima`, em `gerar` e `chat`. Sem flag, o padrão histórico segue
peso de unigrama 0,10, support 500 e poda 2, salvo ambiente válido já
existente lido na construção do cubo.

O tratamento alcança somente o cubo clause. Sentence, paragraph, text e
visões fatoradas não recebem os parâmetros. Isso evita contaminar
cascata e fatorado e separa a pergunta de massa clause das demais
arquiteturas. Valor inválido encerra o binário com código 2.

## Pré-registro legível por máquina

O desenho congelado está em `eval/ordem1_pre_registro.json`. Ele fixa
grade, seleção held-out, prompts, seeds, finalistas, métricas, critérios
e proibições. Mudança depois de ver número precisa ser registrada como
desvio, com motivo e efeito na leitura.

## Etapa A: held-out por artigo

Fonte: seção `wiki_held_out` de
`docs/manifesto-artefatos/split-mistura-v7.txt`.

Seleção: 48 artigos com menores SHA-256 de seed 20261222, byte zero e
nome do artigo, com desempate por nome. Teto de 1.500 tokens brutos por
artigo. Frases são separadas por ponto, exclamação e interrogação, com
descarte de trecho de até 10 caracteres e filtro histórico de frase em
inglês.

Compilação: somente formas do inventário persistido no GGUF. Forma fora
do inventário não cria id novo, vira fronteira de segmento e entra na
contagem de OOV. Token avaliado é todo token conhecido a partir da
segunda posição de cada segmento. Isso inclui pontuação interna e alvo
lex zero quando eles existem no segmento.

O binário `mede_massa_heldout` grava cache JSONL por token com hit,
soma do contexto, contagem do ouro, número de candidatos e somas de
contagem por faixa de frequência para poda 0, 1 e 2. A grade inteira é
álgebra sobre esse cache, sem recarregar o modelo por célula.

Endpoint primário: delta pareado de NLL do token ouro na distribuição
clause crua sem GRAPH, contra baseline, com média por artigo como
unidade. Endpoint secundário: delta pareado de NLL legado de
`prob_lex_fast_with_sum`. Os dois estimandos são registrados porque o
denominador legado difere do total da distribuição de geração.
Divergência material entre eles bloqueia promoção e vira resultado.
Probabilidade zero entra no NLL com piso de 1e-12, como em
`seq_logprob`, e a taxa de zero é reportada separadamente.

Grade primária fatorial de 32 células:

| Fator | Valores |
|---|---|
| Peso de unigrama | 0,10; 0,03; 0,01; 0,003 |
| Support mínimo | 500; 100; 20; 5 |
| Poda mínima | 2; 1 |

Mais cinco células diagnósticas extremas fora da família primária:
sem unigrama, support 1, sem poda, contexto máximo e contexto quase
máximo, conforme o JSON de pré-registro.

Modelos v11 e v12 rodam inteiros e separados. Bootstrap pareado por
artigo usa 10.000 reamostragens e seed 20261222. Holm corrige as 31
comparações primárias contra baseline dentro de cada modelo.

Limite central: este held-out já foi usado na estimação histórica das
bandas de lambda. Ele serve para mecanismo pareado e decisão sobre a
próxima investigação. Ele não serve, sozinho, para promover parâmetro a
padrão.

## Etapa B: guardas de geração

Finalistas saem só da etapa A, pela regra congelada no JSON: baseline,
melhor NLL no v11, melhor NLL com fração média de unigrama entre 0,20 e
0,60, maior massa de ordem 2 ou maior sem perder NLL e melhores cantos
de um fator só. Deduplicação preserva a ordem da regra. Máximo de sete
condições, aplicadas aos dois modelos.

Prompts: 12 de desenvolvimento, um por estrato inicial, e seis sondas,
listados por id no JSON. Seeds pareadas 7, 101 e 1009. Cada célula usa
`n` 60, explore 0, diagnóstico de mecanismo ligado, reset ligado e
continuação ligada. Modo primário é `--ctx 1.0`.

Secundários congelados: cascata `--sem-snn` em baseline, melhor NLL e
melhor faixa de unigrama; SNN pura como controle negativo em baseline e
melhor NLL; superfície lex e morph em baseline e melhor NLL no modo
primário, para medir fallback sem confundir a grade principal.

Fatorado fica fora da grade de guardas pelo custo e porque o tratamento
tem escopo clause. Equivalência com parâmetros no padrão continua
obrigatória nos modos viáveis, incluindo fatorado e duas fases.

Métricas de geração: massa por ordem e componente, hit rate por ordem,
entropia, suporte, poda relativa, lastro, distinct de 1 a 4, loop de 4
gramas, maior n-grama repetido, taxa de número, markup, código e
pontuação, eco do prompt, frases, palavras por frase, tempo de parede,
tempo interno e fallback de superfície quando aplicável.

Métrica automática é mecanismo e guarda. Ela não prova coerência, não
substitui julgamento humano e não escolhe texto bonito como vencedor.

## Critérios de decisão

NLL material exige delta menor ou igual a menos 0,05 nats por token,
intervalo bootstrap excluindo zero após Holm e mesma direção no v12.

Massa material exige queda de pelo menos 0,35 na fração média de
unigrama, massa de ordem 2 ou maior de pelo menos 0,05 e pelo menos 10
vezes a baseline.

Loop, distinct, número, zeros do ouro, falhas e tempo limitam qualquer
leitura favorável. Nenhum parâmetro vira padrão nesta ordem. O resultado
recomenda faixa para experimento confirmatório, descarta faixa com
evidência ou declara inconclusivo.

A Ordem 2, chave de contexto, profundidade e fallback, continua
necessária se os parâmetros não explicarem ordem 2 ou se hit rate, soma
de contexto e ouro ausente apontarem para a chave. Retreino só entra
depois dessa leitura, com baseline novo e manifesto.

## Reprodutibilidade

Artefatos grandes ficam fora do Git. Hashes esperados:

| Artefato | SHA-256 |
|---|---|
| v11 GGUF | `ceff9e279ba04074b1504973b160d4df5e46a93f108b62e104b9efdad9763f50` |
| v12 GGUF | `a14c44dcd1fbb3eb0463523e7a4ce961d85296fa36528ea5a450b58232191514` |
| corpus-manifest | `2c8a576b7549079e2ff7875e7c75da87194c012f3dd0a0872303f327c0a11eb0` |

Comandos literais, ambiente, hashes antes e depois, arquivos brutos fora
do Git com SHA-256, resumos regeneráveis, falhas e desvios devem entrar
na seção de resultados. Nenhum GGUF, shard, corpus ou pacote cego entra
no PR.

## Proibições desta ordem

Não abrir chave cega. Não abrir auditoria aberta. Não usar amostras
cegas para ajuste. Não trocar padrão científico. Não apagar resultado
negativo. Não promover parâmetro a padrão.

## Resultados

Pendente até a execução da grade pré-registrada.
