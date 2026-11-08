# Narrativa v6 via Carolina (2026-11-07)

Escopo: item D da Fase 4.

## O que é o Carolina

`carolina-c4ai/corpus-carolina` (HF): corpus aberto de PT-BR contemporâneo
(1970–), 15 GB, 2,11M documentos TEI (XML), headers CC-BY-4.0 (textos
com licenças múltiplas). Cada documento = `text` + `meta`. Taxonomias:
`wik` 5,3 GB (957k docs), `dat` 4,3 GB, `leg` 4,2 GB, `jud` 1 GB,
`uni` 162 MB, `soc` 49 MB, **`pub` 4,5 MB (26 obras)**.

`datasets.load_dataset` está quebrado para este dataset
(`RuntimeError: Dataset scripts are no longer supported`) — a ingestão
baixa os XML `.gz` via `hf_hub_download` direto.

## Ingestão (commit `bb325d4`)

`tools/carolina_load.py` (espelho de `resample_dump.py`, incluindo o fix
de `align=/style=/categoria:`): baixa o XML, extrai `<text>-><p>/<div>`,
aplica `limpar` + `is_low_textual`, exporta um `.txt` por documento.

`pub` (`training/narrative_carolina/`, 3,6 MB): **21 elegíveis** após o
filtro (26 extraídos, 5 descartados por curtos/esboços). É a **narrativa
v6** que faltava (`training/narrative/` nunca existiu). Produção com a
narrativa: `--narrative-dir training/narrative_carolina`.

Escopo recomendado: `pub` (domínio público) + `wik`/`uni` para wiki
adicional. `leg/jud/soc` (jurídico/informal) pedem avaliação de domínio
própria — não misturar de cara. Licença: citar Carolina (Crespo et al.,
arXiv:2303.16098); textos com licenças múltiplas devem ser observadas.

## Treino com narrativa (574→676 MB, 3,95M tokens)

`--wiki-dir training/wikipedia_resampled
--narrative-dir training/narrative_carolina --holdout-frac 0.1`
→ `training/wikipedia_narr.gguf` (676 MB). Bandas persistidas 9/9
(verificado por carga; fatorado também). Tokens 3,95M (era 3,32M
wiki-only: +630k de narrativa).

**Medição honesta:** o `mede` só lê `--wiki-dir` no PPL; a narrativa só
aparece na **fumaça** (prompt/top do GGUF), não no PPL do clone.

- Fumaça: **6/6** nos dois KV; top-1000 **1000/1000** no `lexicon.all`
  (base do clone inalterada, como previsto).
- SNN (GGUF narr): 77,3% (vs 78,7% sem narrativa — cai 1,4 pp, ruído de
  treino ou ruído de literatura; sem retreino de controle não dá para
  separar).
- Geração (`--seed 7`): wiki `"O brasil é um país grande existir
  caravaggio…"` (mesma deriva de antes); narrativa `"Era uma vez nada
  na atendido ="` (termina cedo —coerência narrativa alta, mas curta).

## Estado

- ✅ D (escrito, ingerido, treinado, medido).
- Ver `PLANO_FASES.md` (Fase 4 fechada no que é mecânico).
