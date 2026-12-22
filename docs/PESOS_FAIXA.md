# Pesos por faixa de contagem (2026-11-07)

> **Selo de estado (2026-12-22, C14):** medição histórica de 2026-11-07
> no clone da Fase 0. A forma operacional posterior está em
> `docs/BANDAS_PRODUCAO.md`, com lambdas por faixa estimados em held-out
> e persistidos no GGUF, e o resumo de descobertas e negativos está em
> `docs/DESCOBERTAS.md`. Ajuste novo de escalares só volta como
> experimento com hipótese e critério próprios (I6), não como pendência
> aberta deste documento.

Escopo: item *"pesos por faixa de contagem"* (`FASE1_RESULTADOS.md` §7,
`PLANO_FASES.md` Fase 2 item 3). Antes deste passo só existia a
**medição** estratificada por faixa; agora existe o **modelo**: um vetor
de interpolação por faixa (freq ≥100, med 10–99, rara 1–9), estimado em
held-out.

## Implementação (commit `25f63ca`)

| Parte | Arquivo |
|---|---|
| `lambdas_by_band: Option<[Vec<f32>; 3]>` + `band_of(count)` + `lambda_for(n, alvo)` | `hypercube.rs` |
| `em_train_lambdas_heldout_by_band` (EM separado por banda, mesma contabilidade `gamma/opp` + piso `PRIOR=0.02`) | `hypercube.rs` |
| `prob_lex_fast_with_sum`: lambda da faixa do alvo | `hypercube.rs` |
| `dist_raw`: peso **por candidato** (faixa do próprio candidato) | `hypercube.rs` |
| Persistência compatível: `has_bands (u8)` + 3×NORM floats após o lambda no `cubo blob` e no `save/load` de `.bin` (blobs antigos sem a cauda carregam `None`) | `hypercube.rs`, `triple_grammar.rs` |
| `mede_fase0`: estima, imprime os 3 vetores e re-avalia (global vs por faixa) | `mede_fase0.rs` |
| Regressão: `pesos_por_faixa_somam_um_e_nao_colapsam` (somas=1, sem subnormal, fronteiras 100/10) | `tests/regressao_fase3.rs` (4/4) |

## Medição (clone Fase 0 no uniformizado, `mede_fase0` 300k)

Vetores estimados (somas 1,000000):

| Faixa | Vetor (ordens 1–9) |
|---|---|
| freq | `0.6474 0.0803 0.0479 0.0412 …` |
| med | `0.5081 0.0930 0.0654 0.0590 …` |
| rara | `0.1960 0.1113 0.1013 0.0996 …` |

Doença rarra é mais plana (ordem 1 só 0,196): palavra rara precisa do
contexto mais longo. Frequente é ordem-1-pesada (0,647).

| | Global held-out | Por faixa | Variação |
|---|---|---|---|
| IV agregado | 806,17 | **750,25** | **−56 (−7%)** |
| IV freq (n=225k) | 67,10 | 69,02 | +2 (piorou um pouco) |
| IV med (n=76k) | 23787 | **22419** | −1368 |
| IV rara (n=49k) | 363004 | **209694** | **−153k (−42%)** |

É o primeiro ganho de held-out que aparece: o EM único em held-out
estava **piorando** IV (786→806); por faixa, **melhora** (806→750)
e o ganho mora exatamente onde a PPL mora (a rara).

## Honestidade

- Nem por faixa os held-out estimados batem o **EM em-amostra** do
  `base` (IV 524). In-sample EM no train de 300k continua "melhor" que
  qualquer estimativa em held-out de 3.000 frases — sobreajuste
  clássico ou subamostragem do held-out. A seleção de modelo não deve
  ser só pelo IV; a hierarquia de confiança segue: 300k in-sample é
  teto inflado, held-out por faixa (750) é o número honesto para o
  re-treino completo.
- `train_wikipedia` ainda usa EM em-amostra (sem `freeze_lambda`);
  para persistir bandas no GGUF de produção seria preciso estimá-las
  sobre um held-out dentro do treino — fica como item aberto abaixo.
- KN por visão e Morfessor seguem pendentes (ver `PLANO_FASES.md`).
