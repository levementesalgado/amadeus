# Ordem 9, sequência e estado

Pré-registro em `eval/ordem9_pre_registro.json`, gravado antes de medir.
Pergunta: escolha de sequência completa e estado de entidade/tópico atacam
a causa da Ordem 8, memória efetiva de ordem 1, eco de semente e ausência
de plano, sem o colapso boilerplate do reranqueio guloso da Ordem 7.

Condições opt-in, padrão inalterado: reranqueio de 8 sequências completas
candidatas por escore pré-declarado, feixe curto top-8 clause com penalidade
de repetição e amostragem softmax, estado de entidades com bônus de lexemas
do prompt, e combinações. Apresentação de medição separa semente de gerado;
exemplos pareados mostram só o gerado.

Resultados preenchidos após coleta, sem apagar negativos.

## Resultados

432 células, 0 falhas. Desenvolvimento 24 prompts, novos 12 prompts,
v11 e v12, 1 saída por célula após emenda pré-análise registrada no
pré-registro. Quebras médias, retenção, distinct-1:

| Conjunto | Condição | Quebras | Retenção | Distinct-1 | Loop-4 |
|---|---|---:|---:|---:|---:|
| dev | padrão | 2,521 | 0,031 | 0,840 | 0 |
| dev | sequência | 2,375 | 0,141 | 0,892 | 0 |
| dev | feixe curto | 2,604 | 0,045 | 0,595 | 0 |
| dev | estado | 3,167 | 0,056 | 0,360 | 0,014 |
| dev | feixe+estado | 2,354 | 0,068 | 0,563 | 0,001 |
| dev | sequência+feixe+estado | 2,354 | 0,189 | 0,607 | 0,001 |
| novos | padrão | 2,500 | 0,028 | 0,845 | 0 |
| novos | sequência | 2,208 | 0,083 | 0,896 | 0 |
| novos | feixe curto | 2,417 | 0,000 | 0,587 | 0 |
| novos | estado | 2,917 | 0,056 | 0,370 | 0,015 |
| novos | feixe+estado | 2,542 | 0,056 | 0,546 | 0,004 |
| novos | sequência+feixe+estado | 2,542 | 0,174 | 0,606 | 0,001 |

Sobreposição de conteúdo do prompt nas primeiras 5 palavras sem semente:
padrão 0,005 dev e 0,000 novos; sequência 0,034 e 0,019;
sequência+feixe+estado 0,048 e 0,072. A semente continua fora da medição.

## Leitura

Reranqueio de sequências completas é o único sinal limpo: retenção sobe
nos dois conjuntos e modelos, distinct sobe, loop zero, quebras caem
0,146 no desenvolvimento e 0,292 nos novos. Não passa o critério
pré-registrado de queda maior ou igual a 0,3 nos dois conjuntos e custa
cerca de 8 vezes uma geração. Não vira padrão nesta ordem.

Feixe curto top-8 e estado de entidades são negativos registrados:
distinct-1 cai para 0,55 a 0,60 no feixe e 0,36 a 0,37 no estado,
abaixo do limiar de dano 0,70, com colapso em palavras funcionais.
Estado sozinho ainda tem repetição em cerca de 0,38 a 0,40 dos textos.
A distribuição clause concentra massa em função; restringir a ela
amplifica o atrator, mesmo sem argmax. Bônus de entidade dentro desse
feixe não compensa.

Sequência sobre feixe+estado maximiza retenção, 0,189 e 0,174, mas
herda o dano de distinct. Escolher entre candidatos bons ajuda;
forçar o passo local piora. A causa restante é representação e
amostragem: candidatos do padrão raramente contêm tópico para escolher.

## Recomendação

Nenhuma variante vira padrão. Se Mateus quiser custo de 8 gerações,
reranqueio de sequências é candidato a modo opt-in de qualidade com
escore declarado. Próxima frente causal: gerar candidatos com
diversidade de tópico de verdade, por exemplo condicionamento de
entidade na distribuição inteira sem truncar top-8, ou corpus e
representação. Feixe top-8 e estado como implementados ficam negativos.
