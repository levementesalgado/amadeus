# KN por continuação: implementação mínima, resultado negativo (2026-11-07)

Item B da Fase 4. Pesquisa em `PESQUISA_MORFOLOGIA_KN.md` e
`TRATADO_MATEMATICO.md` §3.6. Desconto absoluto (`D=0,5`) já tinha sido
descartado (`KN_NEGATIVO.md`: 524→535, 322→337); este passo testa a
**continuação** de Kneser & Ney 1995.

## Implementação (commit `f899fbe`, opt-in `AMADEUS_KN_CONT=1`)

- `HyperCube::compute_continuation()` conta contextos distintos por lex
  em `table+pending` (**shards não varridos** — com spill a conta
  subestima; o `mede` treina em memória, então a medição é válida ali).
- Quando ativo, o termo de ordem baixa de `prob_lex_fast_with_sum`
  vira `cnt_cont/total_cont` em vez de `cnt_uni/total`.
- Padrão desligado.

## Medição (300k, sup500 + Morfessor)

| | Sem continuação | Com continuação |
|---|---|---|
| Base IV | 606,02 | **614,22** (+8) |
| Por faixa IV | 634,13 | **641,02** (+7) |
| Fatorado IV | 408,97 | 408,97 (igual) |

Igual no fatorado porque a varredura de medição não computou continuação
nas visões (só no cubo avaliado base). **Veredito: negativo** — a
continuação pura (sem desconto absoluto junto, sem renormalizar o `λ`
para a nova massa) não ajuda neste cubo. A forma completa (modified KN
com `d₁,d₂,d₃₊`, `λ` por contexto, continuação nas 3 visões) fica
como refinamento futuro, não como troca do default.

## Estado B

Feito: pesquisa + absoluto (negativo) + continuação mínima (negativo).
Pendente só a forma completa modificada com shards — custo alto para
ganho incerto. D narrative continua sem corpus no disco.
