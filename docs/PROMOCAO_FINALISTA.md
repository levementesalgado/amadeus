# Promoção, camada 3: parâmetros da finalista como padrão

Data: 2026-12-23.

Base empilhada: branch `lynnq/promocao-soma-truncamento` do PR 11,
que por sua vez empilha sobre detecção e reversão do PR 10. Esta
camada não deve ser mergeada antes das anteriores sem rebase e nova
conferência. Merge continua decisão separada.

## O que muda

Em `gerar` e `chat`, sem flag clause, o padrão passa a ser a
finalista das Ordens 3 e 4, sobre soma de fontes e truncamento de
fronteira já promovidos na camada 2:

- peso de unigrama 0,10, sem mudança de valor;
- support mínimo 100, antes 500;
- poda mínima 0,9999, antes 2;
- escalas lambda ordem 1, ordem 2 e ordens 3 a 9 iguais a 1, 2 e 2,
  renormalizadas por faixa, antes 1, 1 e 1.

A troca é só o padrão de `OpcoesClause`, compartilhado por `gerar` e
`chat`. `HyperCube::new`, treino, medição e biblioteca continuam com
os valores históricos e mecanismos desligados; quem promove é a
interface de geração. Variáveis de ambiente históricas de massa não
vencem mais o padrão explícito da finalista em `gerar` e `chat`;
flags explícitas continuam vencendo na ordem da linha de comando.

Consolidação não vira formato recomendado nesta camada. Shard legado
continua válido e é lido com soma em consulta. Consolidado com
marcador continua válido e protegido contra dupla contagem pela
camada 1. Consolidado antigo sem marcador continua tratado como
legado até adoção com prova; carregá-lo com soma padrão conta
`pending` e `table` de novo, então adote com prova ou use
`--sem-soma-duplicatas-contexto` até migrar.

## Evidência

Desenho e limites ficam em `docs/ORDEM3_CONFIRMACAO_CONSOLIDACAO.md`,
`docs/ORDEM4_BRACO_LIMPO.md` e `docs/PROPOSTA_PROMOCAO.md`.

Na Ordem 3, sob soma e truncamento, a grade secundária escolheu a
finalista: support 100, poda 0,9999, peso 0,10 e escalas lambda 1, 2
e 2. Na Ordem 4, ela foi hipótese única pré-declarada em braço limpo
com 144 artigos novos e 108.292 tokens avaliados por modelo. Contra
soma com truncamento e parâmetros históricos, o NLL por artigo
melhorou 0,147222 no v11 e 0,179697 no v12, com intervalos bootstrap
pareados excluindo zero e Holm em 0,0.

Isso prova previsão local e mecanismo. Não prova coerência, gramática
nem diálogo. O texto gerado continua quebrado, com superfície
morfológica truncada, frases sem fechamento confiável e deriva de
tema. Promover a finalista fixa um padrão preditivo melhor; não
resolve realização de superfície, coerência global nem estado de
discurso. Support 5 apareceu forte como diagnóstico fora da família
na Ordem 3 e continua pergunta aberta, sem grade própria.

## Reversão

Flags valem na ordem da linha de comando. Flag explícita posterior
vence `--legado-clause`, e `--legado-clause` posterior restaura o
preset histórico completo.

- `--legado-clause`: soma desligada, truncamento desligado, peso de
  unigrama 0,10, support 500, poda 2 e escalas lambda 1, 1 e 1. Em
  diretório legado, reproduz o comportamento histórico.
- Camada 2 sem finalista: `--support-minimo 500 --poda-minima 2
  --peso-unigrama 0.10 --escala-lambda-ordem1 1
  --escala-lambda-ordem2 1 --escala-lambda-ordens3a9 1`, mantendo
  soma e truncamento ligados.
- `--sem-soma-duplicatas-contexto` e
  `--sem-trunca-fronteira-clausula` desligam só cada mecanismo,
  mantendo os parâmetros que estiverem valendo naquela posição da
  linha de comando.
- Em consolidado com marcador, `--legado-clause` restaura parâmetros
  históricos, mas não recria leitura parcial; reversão fiel exige
  diretório legado. Os binários avisam esse caso.

Reversão por commit: reverter esta camada restaura parâmetros
históricos mantendo soma, truncamento, detecção e reversão das
camadas anteriores.

## Migração e custo

Nenhuma migração de artefato é exigida. Quem dependia da saída da
camada 2 com seed fixa deve passar os parâmetros históricos
explícitos acima; quem dependia da saída histórica completa deve
adicionar `--legado-clause`. A distribuição muda e o texto amostrado
muda mesmo com a mesma seed.

Custo esperado é o da soma em consulta da camada 2, sem nova varredura
estrutural: support e poda mudam pesos e candidatos retidos, escala
lambda muda pesos por faixa. Tempo e memória são guardas da rodada,
não benchmark isolado, porque load repetido e paralelismo contaminam
parede.

## Validação desta camada

Critérios registrados no relatório local da rodada:

- teste unitário do padrão finalista e da reversão explícita e por
  preset, incluindo ordem entre flags;
- equivalência legado: binário novo com `--legado-clause` contra
  textos base históricos, v11, 12 prompts, seed 7, n 60, cinco
  modos, critério 60 de 60 textos idênticos;
- novo padrão contra finalista opt-in equivalente na camada 2, com
  flags explícitas de support, poda, peso e escalas lambda;
- parâmetros históricos explícitos contra padrão da camada 2;
- `--sem-soma-duplicatas-contexto --sem-trunca-fronteira-clausula`
  com parâmetros históricos contra legado;
- smoke v11 e v12, exemplos textuais pareados camada 2 contra
  finalista, tempo de parede como guarda;
- check, clippy, testes em release, testes Python e CI.

Julgamento cego pendente não foi aberto nem usado. Merge desta
camada e promoção da consolidação continuam decisões separadas.
