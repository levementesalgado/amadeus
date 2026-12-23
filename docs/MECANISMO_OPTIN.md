# Instrumento de mecanismo e realização opt-in

Estado: implementado depois da análise de onde atacar a coerência. A
superfície corrigida da Ordem 6 foi promovida a padrão de emissão e o
portão ampliado de dígito com exceção da Ordem 8 foi promovido a padrão
em `gerar` e `chat` por decisão de Mateus em 2026-12-23; ver
`docs/PROMOCAO_SUPERFICIE.md` e `docs/PROMOCAO_PORTAO_DIGITO.md`.
As demais flags seguem opt-in.

## Objetivo

Medir onde a coerência vaza sem trocar o padrão: massa por ordem e
componente, explore por etapa, realização de superfície por lex e morph,
reset de estado, parâmetros por etapa, mistura de distribuições no T2
multi-hop e religação opt-in de shards hierárquicos.

## Flags em gerar e chat

Todas desligadas por padrão, salvo superfície corrigida, portão de
dígito com exceção e valores por etapa quando informados.

| Flag | Efeito quando ligada ou informada |
|---|---|
| `--diagnostico-mecanismo` | registra massa clause por ordem, unigrama, GRAPH, poda relativa, entropia, suporte, candidato no suporte e explore por etapa |
| `--superficie-lex-morph` | volta à superfície atual da Ordem 6: par exato ou fallback para `lex_forms[lex]` |
| `--superficie-lex-morph-corrigida` | superfície corrigida explícita, padrão de emissão |
| `--sem-superficie-corrigida`, `--emissao-historica` | revertem para emissão histórica `lex_forms[lex]` |
| `--coerencia-portao-digito-excecao` | portão ampliado com exceção explícito, padrão |
| `--coerencia-portao-digito` | bloqueio total de dígito opt-in, sem exceção |
| `--sem-coerencia-portao-digito`, `--sem-portao-digito` | revertem para geração sem portão |
| `--explore-gramatical-ponderado` | explore de T2 e T3 amostra por contagem, não uniforme entre chaves |
| `--mistura-t2-multi-hop` | mistura distribuições do avô e do head no T2, sem média de bitfield |
| `--reset-geracao` | reseta estado volátil e RNG por repetição no gerar e por turno no chat |
| `--hier-shards` | religa shards sentence, paragraph e text no load |
| `--temp-cubo T` | temperatura da amostragem clause e fatorada |
| `--temp-t2 T` | temperatura da concordância T2 |
| `--temp-t3 T` | temperatura da seleção lexical T3 |
| `--temp-coesao T` | temperatura da amostragem coesa SNN |
| `--explore-cubo E` | explore da amostragem clause e fatorada |
| `--explore-t2 E` | explore da concordância T2 |
| `--explore-t3 E` | explore da seleção lexical T3 |
| `--explore-snn E` | explore da classe SNN |
| `--peso-unigrama W` | peso opt-in do unigrama somente no clause, Ordem 1 |
| `--support-minimo S` | support opt-in somente no clause, Ordem 1 |
| `--poda-minima C` | poda opt-in somente no clause, Ordem 1 |
| `--soma-duplicatas-contexto` | soma pending, shards e table da mesma chave clause, Ordem 2 |

Sem flag por etapa, temperatura e explore usam os valores globais atuais.
A cascata hierárquica interna de `generate` continua com temperatura e
explore fixos históricos nos níveis sentence, paragraph e text. Parâmetros
por etapa alcançam clause, fatorado, T2, T3, coesão e SNN nos caminhos de
`TripleGrammar`.

## Diagnóstico de massa

`HyperCube::diagnostico_massa` recomputa a distribuição clause crua sem
amostrar e sem consumir RNG. Componentes:

1. massa por ordem de contexto, de ordem 1 até a ordem do cubo;
2. massa do unigrama explícito;
3. massa adicionada pela modulação GRAPH;
4. massa podada relativa, estimada para candidatos abaixo da contagem
   mínima e excluídos da distribuição;
5. entropia em bits da distribuição normalizada antes da temperatura;
6. tamanho do suporte com massa positiva;
7. candidato do contexto dentro do suporte e probabilidade normalizada.

Frações de ordem, unigrama e GRAPH somam 1 antes da temperatura. O teste
unitário usa tolerância de 1e-9 em f64 para os componentes agregados. A
distribuição histórica continua em f32. Massa podada relativa não entra
na soma principal, porque ela foi excluída da distribuição.

Limite: diagnóstico ligado custa uma recomputação da distribuição clause
por token amostrado nos caminhos instrumentados e pode tocar shards e
contadores de lookup. Ele é instrumento de medição, não caminho de
produção. Em cascata e duas fases, o diagnóstico clause é registrado por
prefixo como mecanismo de contexto; ele não descreve sozinho a distribuição
interna completa da hierarquia ou das visões fatoradas.

Explore por etapa conta tentativas e disparos em clause, T2, T3, SNN e
amostragem direta fatorada. Contadores não consomem RNG.

## Realização por lex e morph

Com reversão histórica, a emissão continua `lex_forms[lex]`. Sem flag,
a emissão padrão é a superfície corrigida da Ordem 6.

Ligada, `TripleGrammar::realizar_forma` procura o par exato lex e morph
em `id_morph_form`, ignorando só o bit de continuação subword. Acerto
exige forma não vazia dentro do suporte do par. Fallback devolve
`lex_forms[lex]`. Contadores de acertos e fallbacks contam só tokens
gerados no gerar e tokens novos no chat.

Isto não é morfologia canônica forçada, resultado negativo já registrado.
Aqui a escolha de morph feita pelo modelo passa a ser impressa quando o
inventário tem a forma. Se o morph amostrado não existe para o lexema, o
fallback expõe a inconsistência em vez de inventar flexão.

## Explore gramatical ponderado

Desligado, explore de T2 e T3 continua uniforme entre chaves do suporte,
como historicamente.

Ligado, explore de T2 e T3 amostra proporcional à contagem do candidato.
A decisão de disparar explore continua com a mesma taxa da etapa. A
sequência de RNG dentro do ramo de explore muda só com a flag ligada,
porque a amostragem ponderada usa sorteio contínuo em vez de índice
uniforme.

## Mistura T2 multi-hop

Desligada, o multi-hop continua amostrando avô e head separadamente e
fazendo média aritmética de morph e style, comportamento histórico que
pode inventar combinação fora do suporte.

Ligada, cada fonte é temperada e normalizada separadamente. A mistura é
0,4 avô mais 0,6 head sobre a união dos suportes. O par amostrado sempre
existe em pelo menos uma fonte. Explore ligado amostra da união, uniforme
ou ponderado conforme `--explore-gramatical-ponderado`. A sequência de RNG
difere do caminho histórico porque há uma amostragem, não duas.

## Reset de geração

`TripleGrammar::reset_estado_geracao` zera tópico, gráficos recentes,
pilha de cláusulas, membranas da SNN, contadores de diagnóstico e de
superfície. Com seed, reinicia RNG da gramática e RNG hierárquico. Não
toca pesos, tabelas, shards, léxico, parâmetros nem flags. Histórico de
tokens pertence ao chamador.

No gerar, `--reset-geracao` reseta antes de cada repetição com seed mais
índice da repetição. No chat, reseta antes de cada resposta com seed mais
turno e também em `/limpar`, voltando o turno a zero. Histórico textual do
chat continua existindo salvo `/limpar`; reset é de estado interno e RNG,
não apagamento automático da conversa.

## Shards hierárquicos

`--hier-shards` define `hier_shards_opt_in` antes do load. Desligado, o
load religa só clause, como historicamente. Ligado, religa também
sentence, paragraph e text quando os shards prefixados existem. Religar
pode mudar geração em cascata e não cria fronteira de documento. Promoção
a padrão continua decisão científica separada.

## Relação com julgamento cego

Este PR não abre chave, não revela condição, modelo, modo ou seed das
amostras cegas, não ranqueia condições e não ajusta hiperparâmetro pelo
pacote cego. Medições usam prompts de desenvolvimento, sondas e pares
mínimos do instrumento mergeado. Métrica automática é mecanismo e guarda,
não prova de coerência nem substitui julgamento humano.

Trocar padrão, promover contexto ou fatorado, promover religação de
shards, promover recuperação legada e decidir diálogo continuam esperando
notas congeladas e experimento confirmatório.

## Resultados desta rodada

Os números de equivalência desligado, smoke, medições opt-in, testes e CI
ficam registrados no relatório da rodada e no PR. Este documento congela
desenho, flags, padrão, riscos e limites. Resultado negativo ou
inconclusivo deve ser registrado, não apagado.

## Determinismo por seed

A medição de equivalência encontrou divergência intermitente nos modos
fatorado e duas fases com tudo desligado. Repetir o mesmo comando na
branch produziu hashes diferentes entre processos. A causa foi soma em
ordem de iteração de `HashMap` na normalização e na amostragem: a ordem
varia entre processos e a soma em ponto flutuante mudava bits perto de
fronteiras de escolha.

Correção: somas de normalização e amostragem em CUBO, fatorado, duas
fases, T2, T3 e mistura T2 agora acontecem depois de ordenar chaves.
Isto não muda o modelo nem o padrão científico. Muda apenas a ordem
canônica de soma para a seed significar a mesma sequência entre
processos. A equivalência contra a base deve ser lida com esse limite:
a base tinha nondeterminismo intermitente nesses modos, então igualdade
perfeita contra uma execução única da base não é prova completa. O
critério forte é branch repetida em processos separados com hash único e
modos não fatorados iguais à base.


## Ordem 1

Peso de unigrama, support mínimo e poda mínima têm desenho, grade,
critérios e limites em `docs/ORDEM1_VARREDURA_MASSA.md`, com pré-registro
em `eval/ordem1_pre_registro.json`. O padrão histórico era 0,10, 500 e
2; na camada 3 da promoção, `gerar` e `chat` promovem a finalista
0,10, 100 e 0,9999, com escalas lambda 1, 2 e 2. Ver
`docs/PROMOCAO_FINALISTA.md`. O tratamento alcança somente o clause.


## Ordem 2

Na Ordem 2, `--soma-duplicatas-contexto` entrou como opt-in desligada
em `gerar` e `chat`. Na camada 2 da promoção, soma e truncamento de
fronteira viraram padrão; ver `docs/PROMOCAO_SOMA_TRUNCAMENTO.md`.
Desligada por `--sem-soma-duplicatas-contexto` ou `--legado-clause`, a
consulta clause preserva a semântica histórica de primeiro
acerto entre shards e sombreamento da `table`. Ligada, a mesma chave soma
candidatos de `pending`, de todos os shards clause e da `table`, sem trocar
chave, lambda, support, poda ou padrão. Desenho, critérios e limites ficam
em `docs/ORDEM2_CHAVE_CONTEXTO.md`, com pré-registro em
`eval/ordem2_pre_registro.json`.
