# TODO — Colapso de `lambda` (EM interpolate): investigado e corrigido

**Status (2026-11-07): investigado com probe sintético, causa confirmada e
correção aplicada em `src/amadeus_m/hypercube.rs`. Dump PT-Wikipedia
`ptwiki-latest-pages-articles.xml.bz2` (2,9 GB) em download para corpus.**

## Sintoma

Treino com `--max-tokens 50000` em `src/bin/train_wikipedia.rs` terminou com:

```text
lambdas por ordem (EM data-driven):
  ordem 1: 1.0000
  ordem 2: 0.0000
  ...
  ordem 9: 0.0000
```

Com `lambda = [1, 0, 0, …]` o `HyperCube::sample_lex` em
`src/amadeus_m/hypercube.rs` se comporta como unigram puro: a geração
vira amostra de frequências sem contexto, o que explica a "salada" no
fluxo `gerar`.

## Causa confirmada (probe `src/bin/lambda_probe.rs`, descartável)

`HyperCube::train` em `src/amadeus_m/hypercube.rs` chama
`em_train_lambdas` **por chamada** — e `hierarchical.rs` chama
`clause.train` por cláusula (milhares de vezes no treino real).

Um probe com sequência fixa de 10 tokens e `HyperCube::new(9)` repetida
200× reproduziu o colapso antes do fix:

```text
inicial: [0.5010 0.2505 0.1252 0.0626 0.0313 0.0157 0.0078 0.0039 0.0020]
após 1:  [0.5888 0.2392 0.1011 0.0426 0.0176 0.0070 0.0026 0.0009 0.0002]
após 10: [0.8946 0.0932 0.0110 0.0011 0.0001 0.0000 0.0000 0.0000 0.0000]
após 50: [0.9992 0.0008 0.0000 0.0000 0.0000 0.0000 0.0000 0.0000 0.0000]
final:   [1.0, 1.8e-11, 2.0e-23, 3.9e-37, 1e-45, 0.0, 0.0, 0.0, 0.0]
```

Dois efeitos combinados:

1. **Viés de oportunidade.** Em `em_train_lambdas`, `max_n = min(order, i)`:
   ordem `n` só contribui nas posições `i>n`. Para sequência de 10 tokens,
   a ordem 1 aparece 9× e a ordem 9 só 1×. Sem normalização, `gamma_sum`
   já nasce ~9:1 a favor da ordem 1.
2. **Auto-reforço pelo lambda antigo.** A atribuição é `lambda[n]*probs[n] /
   numerador`: quem já tem mais peso ganha mais `gamma`. Combinado com o
   viés de oportunidade, cada passo EM multiplica ordens altas por um
   fator <1 (para `L=10`, ordem 9 por ~0,2 em 1 passo). Repetido milhares
   de vezes, ordens altas sofrem decaimento geométrico até o subnormal
   `1e-45`/`0.0`.

Agravantes:

- Lambda inicial `new` já é `0.5^i` normalizado (`lambda[0]=0.50`,
  `lambda[8]=0.002`), ponto de partida já inclinado.
- `probs[n]` é em-amostra (contagem inserida no mesmo `train` antes do EM):
  para contexto único, `probs[n]=1.0` em todas as ordens — sem sinal
  held-out para distinguir ordens.
- Na geração, `MIN_SUPPORT=3` em `sample_lex_modulated` achata ainda mais
  ordens altas esparsas (`support = sum/3`, ex.: `sum=1` → ×0,33).
- `unigram` acumula `ln_1p` iterado (log-log), então `pu` no denominador
  do EM não é frequência linear — ruído secundário, não causa do colapso.

## Correção aplicada

Em `em_train_lambdas` (`src/amadeus_m/hypercube.rs`):

1. Conta `opp[n]` = oportunidades (posições com `n < max_n`) e usa
   `gamma_avg[n] = gamma_sum[n] / opp[n].max(1)`.
2. Aplica piso Dirichlet uniforme `PRIOR = 0.02`:
   `lambda[n] = (gamma_avg[n] + PRIOR) / sum`.

Probe pós-fix (mesma sequência, 200 repetições):

```text
final: [0.4411 0.1288 0.0895 0.0728 0.0633 0.0570 0.0524 0.0489 0.0462]
```

Estabiliza em vez de colapsar. `cargo test --release
--test ctx_table_test --test shard_parity --test shard_generation`:
26/26, 8/8, 3/3 verdes. Re-treino com corpus novo deve confirmar os
lambdas no GGUF.

Pendências desta frente: held-out para distinguir ordens (hoje ainda
em-amostra) e colisão de `pack8d` em 128 bits para ordem 9 (sparsidade
estrutural). O fix remove o colapso; não torna a ordem 9 densa.

## Corpus (páginas recentes)

- Antes: 25 arquivos, ~1.36 MB.
- Expansão via `pt.wikipedia.org` API (`list=random` + `extracts`)
  alcançou 32 arquivos / 1.5 MB; parou por HTTP 429 (rate-limit).
- Caminho atual: dump oficial `dumps.wikimedia.org/ptwiki/latest/
  ptwiki-latest-pages-articles.xml.bz2` (2,9 GB, 2026-11-01). Plano:
  streaming-parse do XML para texto em `training/wikipedia`, depois
  `train_wikipedia --max-tokens` proporcional ao novo volume.
