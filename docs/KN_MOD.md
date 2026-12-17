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

## Forma completa (MOD + continuação), 2026-12-17

Medição da forma completa pedida pelo plano (B da Fase 4):
`AMADEUS_KN_MOD=1 AMADEUS_KN_CONT=1`, mesma receita do v9
(`AMADEUS_MIN_DF=3`, subword, 300k treino / 60k ablação). Descontos e
contagens de continuação estimados por cubo, incluindo as 3 visões do
fatorado:

```
KN-MOD visão lex (ord4): D1=0.810 D2=1.000 D3+=1.000
KN-MOD visão cls (ord9): D1=0.937 D2=1.000 D3+=1.000
KN-MOD visão mix (ord4): D1=0.906 D2=1.000 D3+=1.000
```

| métrica | base (JM por faixa) | KN MOD+CONT |
|---|---:|---:|
| `PPL_lex_IV` | 576,07 | **596,08** (pior) |
| `PPL_palavra(IV)` | 1270,67 | **1314,80** (pior) |
| `PPL_palavra_reconstruida_IV` | 2411,76 | **2514,80** (pior) |
| fatorado IV (pesos iguais) | 408,97 | **418,77** (pior) |

Mesmo veredito da forma parcial, agora com continuação: KN não paga
neste corpus. Os descontos saturam em `D2=D3+=1.0` nas três visões.

Implementação da forma completa (para reprodutibilidade): os descontos
são persistidos no blob do CUBO (`HyperCube::save/load`, seção opcional
depois das bandas; blobs antigos continuam legíveis), estimados no
`train_wikipedia` na Fase 7.6 quando `AMADEUS_KN_MOD=1`, e travados por
`tests/kn_descontos.rs`.
