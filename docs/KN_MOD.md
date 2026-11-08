# KN modificado (Fase 5, item 1) — negativo

Implementação: `HyperCube::compute_kn_discounts` (Chen & Goodman 1998)
estimado do histograma do próprio cubo, opt-in via `AMADEUS_KN_MOD=1`,
descontos `[D1, D2, D3+]` aplicados em `prob_lex_fast_with_sum` e
`dist_raw` (por visão no fatorado).

## Medição (clone da Fase 0, 300k treino / 60k ablação)

| | base | KN MOD |
|---|---|---|
| AMADEUS IV | 606.02 | **621.36** (pior) |
| fatorado IV | 408.97 | **435.20** (pior) |
| por faixa IV | 634.13 | 656.54 (pior) |

Descontos estimados: `D1=0.806, D2=1.000, D3+=1.000` (lex), `0.930/1.000/1.000`
(cls), `0.903/1.000/1.000` (mix) — saturam no clamp de 1.0.

## Diagnóstico

O histograma é degenerado: a maioria das entradas tem count 1, então
`N₂/N₁` e razões afins explodem e `D₂/D₃₊` batem no teto. Desconto
próximo de 1 destrói a massa dos candidatos raros (justo a rara que
ele deveria ajudar). Mesma conclusão de `KN_NEGATIVO.md` e
`KN_CONTINUACAO.md`: neste regime (corpus pequeno, ordens altas), KN
não ganha do JM por faixa. Fica opt-in, default desligado.
