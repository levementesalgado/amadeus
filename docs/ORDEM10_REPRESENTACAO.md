# Ordem 10, representação

Pré-registro em `eval/ordem10_pre_registro.json`, gravado antes de medir.
Pergunta: generalização de representação sem retreino ataca a memória
efetiva de ordem 1 e a ausência de tópico das Ordens 8 e 9.

Fato estrutural: v11 clause usa `dim_mask=0x13` (LEX|MORPH|PUNCT) e v12
usa `0x11` (LEX|PUNCT). `syn_bin`, `syn_func` e profundidade de cláusula
não entram na chave clause dos artefatos. Contextos persistidos são
chaves hasheadas, sem contexto original reversível. Zerar MORPH ou PUNCT
só na consulta não casa com chaves treinadas com campo não-zero. Relaxar
a chave exige reconstruir contextos do corpus ou retreinar a visão.

Condições opt-in, padrão inalterado: amostragem da distribuição clause
inteira como controle, entidade do prompt com bônus no suporte inteiro
sem truncar top-k, fatorado persistido existente (lex 4, cls 9, mix 4),
mistura aritmética clause+fatorado no suporte inteiro e mistura com
entidade. Semente separada do gerado na medição.

Resultados preenchidos após coleta, sem apagar negativos.

## Resultados

432 células, 0 falhas após reparo serial de células mortas por OOM na
coleta paralela com fatorado materializado. Desenvolvimento 24 prompts,
novos 12 prompts, v11 e v12, 1 saída por célula. Equivalência desligado
contra a Ordem 9: padrão idêntico em 72/72 textos.

Quebras médias, retenção, distinct-1:

| Conjunto | Condição | Quebras | Retenção | Distinct-1 | Tempo mediano s |
|---|---|---:|---:|---:|---:|
| dev | padrão | 2,521 | 0,031 | 0,840 | 6,7 |
| dev | clause inteira | 2,646 | 0,024 | 0,867 | 7,7 |
| dev | entidade inteira | 2,458 | 0,045 | 0,779 | 7,9 |
| dev | fatorado existente | 2,521 | 0,007 | 0,841 | 11,8 |
| dev | mistura clause+fatorado | 2,458 | 0,005 | 0,857 | 12,7 |
| dev | entidade+mistura | 2,729 | 0,031 | 0,783 | 13,5 |
| novos | padrão | 2,500 | 0,028 | 0,845 | 7,6 |
| novos | clause inteira | 2,917 | 0,014 | 0,843 | 7,4 |
| novos | entidade inteira | 2,667 | 0,028 | 0,780 | 7,9 |
| novos | fatorado existente | 2,458 | 0,014 | 0,845 | 12,7 |
| novos | mistura clause+fatorado | 2,750 | 0,014 | 0,851 | 13,6 |
| novos | entidade+mistura | 2,500 | 0,028 | 0,767 | 51,2 |

Tempo de entidade+mistura nos novos ficou contaminado por contenção e
reparo; não usar como custo limpo. Loop-4 e repetição foram zero em
todas as condições. Textos com dígito não subiram materialmente.

## Leitura

Nenhuma variante sem retreino passa o critério pré-registrado. Entidade
na distribuição inteira evita o colapso de distinct do feixe top-8 da
Ordem 9, distinct 0,779 e 0,780 contra 0,36 a 0,37 do estado truncado,
mas quebras só caem 0,063 no desenvolvimento e sobem 0,167 nos novos;
retenção sobe 0,014 no desenvolvimento e não sobe nos novos.

Fatorado existente e mistura não criam tópico: retenção cai para
0,005 a 0,014. As visões generalizadas já persistidas mudam a sopa, não
a coerência. Clause inteira sozinha piora quebras, então trocar a
escolha coesa pela clause não é ganho.

Teste sintético registrado: relaxar máscara só na consulta não casa com
chave treinada com MORPH; visão relaxada reconstruída casa. Portanto
generalização de chave de verdade exige reconstruir contextos do corpus
ou retreinar a visão, decisão separada. Custo conhecido da regeneração
completa v11/v12 foi cerca de 625 a 691 s de treino por modelo e RSS
máximo perto de 5,7 GB, fora coleta e consolidação; uma visão nova
isolada deve custar menos, mas isso não foi medido nesta ordem e não
promete ganho.

## Recomendação

Nenhuma variante vira padrão. Próxima frente causal, se Mateus autorizar
retreino de visão: reconstruir uma visão clause relaxada e uma visão de
classes a partir do mesmo corpus e split, medir NLL em braço limpo e
geração nos mesmos prompts antes de qualquer promoção. Sem isso, o
reranqueio de sequências da Ordem 9 continua o único sinal limpo, caro.
