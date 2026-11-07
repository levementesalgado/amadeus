# KN absoluto por visão: resultado negativo (2026-11-07)

Experimento: `AMADEUS_KN_DISCOUNT=0.5` (desconto absoluto sobre
`count`, `max(cnt-D, eps)`, em `dist_raw` e `prob_lex_fast_with_sum`) no
clone da Fase 0 sobre o uniformizado, 300k, mesmo held-out.

| | Sem KN (D=0) | Com KN (D=0,5) |
|---|---|---|
| AMADEUS IV | 524,36 | **534,96** (+10) |
| Fatorado IV | 322,49 | **337,40** (+15) |
| Por faixa IV | 750,25 | **766,30** (+16) |

**KN absoluto uniforme não ajuda** — piora levemente em todos. O item
"Fase 2 item 3: Kneser-Ney modificado" continua **pendente como KN
baseado em continuação** (não em desconto absoluto) e, se relatado,
por visão (lex/cls/mix) com D distintos — o desconto absoluto foi
descartado por medição, não mantido por padrão (opt-in continua
disponível via `AMADEUS_KN_DISCOUNT`).

## Limpeza do resample (13 artefatos)

O top-1000 do uniformizado perdia 13 itens em `lexicon.all` para resquícios
wikitexto (`align=left`, `style="text-align:center"`, `categoria:filmes`,
…). Fix em `resample_dump.py::limpar` (strip de
`align/style/class/width/height/valign/bgcolor/colspan/rowspan` e
`categoria:`) + re-clean in-place dos 3.000 arquivos (2769 alterados, 0
restam). O GGUF `wikipedia_resampled.gguf` foi treinado **antes** desta
limpeza — o efeito é só formal (13 tokens de lixo), não retreinei por
isso. Re-treino com corpus limpo fica como item de custo-benefício
baixo.
