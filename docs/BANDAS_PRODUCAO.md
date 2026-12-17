# Fase 4A — Bandas em produção (2026-11-07)

Escopo: item A da Fase 4 — estimar `lambdas_by_band` **dentro** do
`train_wikipedia` sobre held-out por artigo (nunca treinado), persistir no
GGUF e re-treinar no corpus já limpo (E absorvido aqui).

## Implementação (commit `51d716b`)

- `train_wikipedia` coleta **por arquivo**, faz split FNV-1a (seed 42,
  frac default `--holdout-frac 0.1`) idêntico ao `mede_fase0`.
- Treina gramática só nos arquivos de treino (2576/2886 no uniformizado).
- Fase 7.5: compila o held-out com o compilador de treino, prepara
  `(parsed, depths)` e chama `em_train_lambdas_heldout_by_band(held, 3)`
  na **clause** + nas **3 visões do fatorado**. Pelas bordas do blob
  trailing (já pronto), os vetores vão para `cubo.*.blob` /
  `factored.*.blob`.
- `--holdout-frac 0` desliga (treina 100%, sem bandas) para exatos.
- Nuance de vocabulário: `compiler.compile(held)` registra novas formas
  no léxico salvo (só strings, sem contagens de contexto). Contextos
  held-out nunca entram nas tabelas; o vocabulário salvo inclui formas
  sem massa. Documentado como vazamento só-lexical (não de estatística).

## Treino + medição (corpus limpo, 3000 uniformes)

- Tokens compilados **3.319M** (era 3.896M com 100%: 10% held-out).
- Bandas persistidas (clause):
  - freq `0.4977 0.1491 0.0659 …` (soma 1,000000)
  - med `0.1767 0.1285 0.1107 …`
  - rara `0.1230 0.1150 0.1119 …`
- GGUF `training/wikipedia_resampled_prod.gguf` **574 MB** (era 634 MB).
- `gerar --seed 7`: `O brasil é um país grande sinagoga protagoniza …`
  (6 tokens, zero `<unk>`; `snn: sim`; 53 tok/s).

**Clone da Fase 0 no uniformizado limpo** (`mede_fase0`, 300k, held-out
por artigo do mesmo corpus — números fresh, não do GGUF; fumaça e SNN
são do GGUF de produção):

| Métrica | Prod (limpo+bandas) | Uniformizado sujo |
|---|---|---|
| AMADEUS IV | **704,19** | 524,36 |
| Por faixa IV (held-out do mede) | **978,29** vs global 1054,46 | 750,25 vs 806,17 |
| Rara por faixa | **207636** (vs 359773 global) | 209694 (vs 363004) |
| SNN held-out (GGUF prod) | **84,12%** vs maj. 36,15% | 78,92% (GGUF pré-limpeza) |
| Prompt `lex_forms`/`all` (GGUF) | **6/6 / 6/6** | 6/6 / 6/6 |
| Top-1000 `lex_forms`/`all` (GGUF) | 857 / **1000** | 842 / 987 (13 artefatos) |

**Correção pós-produção (blob):** o primeiro GGUF de produção teve um bug
de serialização: flag de bandas de **1 byte** deixava o blob %4==1 e o
GGUF (dimensionado por `numel=len/4`) truncava o último float — banda
rara com 8/9 escalares (soma 0,892). Corrigido para flag **u32**
(commit `5644df4`), com teste de ida-volta em `regressao_fase3.rs` e
re-treino. O GGUF final (`wikipedia_resampled_prod.gguf`) foi verificado
por carga: **bandas 9/9, somas 1,000000**, fatorado também com bandas.

**Por que 704 > 524?** A limpeza removeu tokens wikitexto estereotipados
(`align=`/`style=`/`categoria:`) que repetiam entre artigos e eram
fáceis de prever; a avaliação agora é sobre palavras reais, mais duras.
SNN subiu 78,9→84,1% no mesmo movimento (menos ruído no treino). O
trade-off 10% de dados por bandas honestas aparece aqui como ~180 IV no
clone fresco (que também perde 10%).

## Estado

- ✅ A (bandas em produção) — cláusula + fatorado persistidos; `mede`
  verifica `lambdas_by_band` carregadas.
- ✅ E (re-treino pós-limpeza) — absorvido no treino acima.
- [x] B (KN por continuação) — pesquisa feita (`docs/PESQUISA_MORFOLOGIA_KN.md`);
  forma completa (MOD+CONT) medida em 2026-12-17 e negativa
  (`docs/KN_MOD.md`): IV 596 vs 576 na cláusula, 419 vs 409 no fatorado.
  Descontos persistidos no GGUF, opt-in, com testes.
- [x] C (morfologia induzida) — Morfessor integrado: 1.074 raízes via
  `AMADEUS_EXTRA_ROOTS`, re-treino de produção e medição em
  `docs/MORFESSOR.md` (opacas 95,1%→94,6%, IV 704→695). Ganho marginal;
  opacas de verdade pedem fallback subpalavra.
- [x] D (narrativa v6) — resolvida com a Carolina `pub`
  (`training/narrative_carolina`, 21 textos, `docs/NARRATIVA_CAROLINA.md`).
