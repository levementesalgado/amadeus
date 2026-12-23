# Promoção, camada 2: soma e truncamento como padrão

Data: 2026-12-23.

Base: branch `lynnq/promocao-deteccao-reversao` do PR 10, detecção de
consolidado e reversão explícita. Esta camada é empilhada sobre ela e
não deve ser mergeada antes dela sem rebase e nova conferência.

## O que muda

Em `gerar` e `chat`, sem nenhuma flag clause:

- soma de fontes clause ligada: a consulta soma `pending`, todos os
  shards clause e `table` da mesma chave em diretório legado;
- truncamento de fronteira de cláusula ligado: ordens que atravessam
  fronteira de cláusula não entram na distribuição clause.

Nada mais muda de padrão nesta camada:

- peso de unigrama continua 0,10;
- support mínimo continua 500;
- poda mínima continua 2;
- escalas lambda continuam 1, 1 e 1;
- parâmetros da finalista da Ordem 3 e 4, support 100, poda 0,9999 e
  escala lambda de ordens altas igual a 2, continuam opt-in;
- consolidação continua formato opcional com marcador, não formato
  recomendado obrigatório;
- chave de contexto, treino, GGUF e shards não mudam.

A troca é só o padrão de `OpcoesClause`, compartilhado por `gerar` e
`chat`. `HyperCube::new` continua com os dois mecanismos desligados
para treino, medição e uso interno da biblioteca; quem promove é a
interface de geração, que aplica `OpcoesClause` sobre o cubo clause.

## Evidência

A decisão vem das Ordens 2 a 4, documentadas em
`docs/ORDEM2_CHAVE_CONTEXTO.md`,
`docs/ORDEM3_CONFIRMACAO_CONSOLIDACAO.md` e
`docs/ORDEM4_BRACO_LIMPO.md`, e da proposta em
`docs/PROPOSTA_PROMOCAO.md`.

No braço limpo da Ordem 4, com 144 artigos novos do dump ptwiki e
108.292 tokens avaliados por modelo, soma contra baseline melhorou o
NLL por artigo em 0,938107 no v11 e 1,023678 no v12. Truncamento sob
soma melhorou mais 0,123014 e 0,123959. Intervalos bootstrap pareados
excluíram zero e Holm ficou em 0,0 nas comparações primárias.

Isso prova previsão local e mecanismo. Não prova coerência, gramática
nem diálogo. O texto gerado continua quebrado, com superfície
morfológica truncada e frases sem fechamento confiável. Promover soma
e truncamento corrige leitura parcial das fontes e contexto fora da
distribuição de treino; não resolve realização de superfície,
coerência global nem estado de discurso.

## Reversão

Flags valem na ordem da linha de comando. Flag explícita posterior
vence `--legado-clause`, e `--legado-clause` posterior restaura o
preset histórico.

- `--legado-clause`: soma desligada, truncamento desligado, peso de
  unigrama 0,10, support 500, poda 2 e escalas lambda 1, 1 e 1. Em
  diretório legado, reproduz o comportamento histórico.
- `--sem-soma-duplicatas-contexto`: desliga só a soma.
- `--sem-trunca-fronteira-clausula`: desliga só o truncamento.
- `--soma-duplicatas-contexto` e `--trunca-fronteira-clausula`
  continuam aceitas e ligam explicitamente, úteis depois de
  `--legado-clause` e em scripts antigos.

Em diretório consolidado com marcador, `--legado-clause` restaura
parâmetros históricos, mas não recria a leitura parcial: `pending` e
`table` já estão embutidos nos shards e o loader os exclui para não
contar de novo. Reversão fiel exige voltar ao diretório legado. Os
binários avisam esse caso. Consolidado antigo sem marcador continua
tratado como legado até adoção com prova, como na camada 1; carregá-lo
com o padrão novo soma `pending` e `table` de novo, então adote com
prova ou use `--sem-soma-duplicatas-contexto` até migrar.

Reversão por commit: reverter esta camada restaura padrões antigos
mantendo detecção de consolidado e flags de reversão da camada 1.

## Migração

Nenhuma migração de artefato é exigida. GGUF e shards legados
continuam válidos e passam a ser lidos com soma em consulta.
Consolidado com marcador continua válido e não conta `pending` nem
`table` de novo. Quem dependia da saída histórica com seed fixa deve
adicionar `--legado-clause` aos comandos, porque o padrão novo muda a
distribuição e portanto o texto amostrado, mesmo com a mesma seed.

Custo esperado: a consulta com soma varre índices de todos os shards.
Nas guardas da Ordem 2, tempo mediano de parede subiu cerca de 11% no
v11 e 13% no v12 no modo `--ctx 1.0`, com load repetido. Consolidação
offline reduz esse custo, mas vira recomendação só em camada
posterior.

## Validação desta camada

Critérios registrados no relatório local da rodada:

- teste unitário do novo padrão sem parâmetros da finalista;
- equivalência legado: binário novo com `--legado-clause` contra
  binário histórico sem flags, v11, 12 prompts, seed 7, n 60, cinco
  modos, critério 60 de 60 textos idênticos;
- equivalência novo padrão: binário novo sem flags contra binário da
  camada 1 com `--soma-duplicatas-contexto
  --trunca-fronteira-clausula`, mesmas células, critério 60 de 60;
- `--sem-soma-duplicatas-contexto --sem-trunca-fronteira-clausula`
  reproduzindo o legado nas mesmas células;
- smoke v12 em `--ctx 1.0`, legado contra novo padrão;
- check, clippy, testes em release, testes Python e CI.

Merge desta camada e das seguintes continua decisão separada.
Julgamento cego pendente não foi aberto nem usado.
