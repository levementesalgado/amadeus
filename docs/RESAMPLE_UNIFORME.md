# Corpus uniformizado: resample + re-treino + re-medição (2026-11-07)

Escopo: item *"rodar `resample_dump.py --k 3000 --out
training/wikipedia_resampled` sobre o dump inteiro e re-treinar; re-medir"*
(`FASE1_RESULTADOS.md`, `PLANO_FASES.md`). O corpus anterior era o começo
do dump (viés alfabético: `Astronomia`, `América Latina`, …; 2.464 arquivos,
46 MB, 6,5M palavras).

## Resample (`tools/resample_dump.py`, seed 42)

```
python3 tools/resample_dump.py --k 3000 --out training/wikipedia_resampled
```

- Escaneadas **2.821.872** páginas → elegíveis **279.923** (9,9%),
  descartadas (pouco textual/listagem) **2.541.949** → reservatório **3.000**
  (27 MB, **3,42M palavras**, `resample_log.json` no dir).
- Amostra sem viés alfabético: `Victor Hugo`, `Dualidade de Pontryagin`,
  `Planejamento urbano na Austrália`, …
- **Mistura narrativa v6 = 0** (`training/narrative/` não existe no disco).
  O treino desta vez é wiki-only; a mistura fica pendente de corpus
  narrativo próprio (ver `PLANO_FASES.md`).
- Limpeza falhou em 13 resquícios wikitexto (`align=left`, `style="…`,
  `categoria:…` viram "palavras" de superfície) — ver fumaça abaixo.

## Treino no uniformizado (com parametrizadores novos, commit `fccad16`)

```bash
AMADEUS_SPILL_THRESHOLD=500000 ./target/release/train_wikipedia \
  --max-tokens 14000000 \
  --wiki-dir training/wikipedia_resampled \
  --spill-dir training/spills/resample \
  --out-bin training/wikipedia_resampled.bin \
  --out-gguf training/wikipedia_resampled.gguf
```

- **3.896M tokens compilados** (135k frases), GGUF **634 MB**,
  exit 0. Sem spill em `/tmp`: a primeira tentativa morreu (exit 101,
  sem panic) porque o **tmpfs de 2 GB encheu** (três spills acumulados) —
  o flush falhava no meio da linha. Spills agora em `training/spills/`
  (disco, 43 GB livres). `/tmp` liberado.
- Lambdas finais do treino completo (EM em-amostra):
  `0.7489 0.0314 … 0.0314` — **ordem 1 domina**, ordens 2–9 no piso
  uniforme. No alfabético v5b era `0.185/0.367/0.211/0.039…` mais
  equilibrado. No uniformizado pequeno (3,9M em 3.000 tópicos), os
  contextos de ordem ≥2 são mais esparsos e o EM colapsa para o unigram;
  ver `TODO_lambda.md` para o mecanismo.
- SNN em treino: top-1 93,8% (época 2) — **não comparável** com held-out.

## Re-medição — clone da Fase 0 no uniformizado (300k, held-out por artigo)

`mede_fase0 --wiki-dir training/wikipedia_resampled
--gguf training/wikipedia_resampled.gguf`. **Atenção:** held-out é outro
conjunto de artigos (2584/302 de 2886, vocab 36.773 tipos vs 30.665), então
a comparação direta com v5b não é par-a-par; serve como número de regressão
e de comparabilidade interna (KN no mesmo held-out).

| Métrica | Uniformizado | v5b (alfabético) |
|---|---|---|
| AMADEUS PPL_lex IV | **524,36** | 761,55 |
| AMADEUS PPL_palavra IV | **713,29** | 1018,27 |
| KN5 IV (controle, mesmo held-out) | **755,29** | 747,95 |
| Fatorado IV | **322,49** (0,61×) | 451,54 (0,59×) |
| OOV superfície / lex | 13,67% / 9,87% | 12,41% / 9,39% |
| SNN held-out vs majoritária | **78,92%** / 38,26% | 76,61% / 31,94% |
| Prompt dourado `lex_forms`/`all` | **6/6 / 6/6** | 6/6 / 6/6 |
| Top-1000 `lex_forms`/`all` | 842 / **987** | 852 / 1000 |
| Lambdas held-out (congelado→held-out IV) | 786,47→806,17 (piorou) | 1172→1208 (piorou) |
| IV freq/med/rara (lambdas held-out) | 67 / 23787 / **363004** | 104 / 26351 / 400751 |

**Leituras:**

- No uniformizado AMADEUS **volta a bater o KN** na palavra (713 vs 755),
  como na Fase 1 (704 vs 747) e ao contrário do v5b (1018 vs 747). O corpus
  uniforme (menos localmente redundante) favorece a generalização e
  desfavorece a contagem repetitiva do alfabético.
- `lexicon.all` 987/1000: as 13 faltas são **artefatos wikitexto**
  (`align=left`, `style="text-align:center`, `categoria:filmes`, …) que
  a limpeza `resample_dump.py` não removeu e que contam como "palavras"
  de superfície no top-1000. Em português, cobertura efetiva é 1000/1000.
  O fix de limpeza (strip de atributos `align=`/`style=`/`width=`/
  `categoria:`) fica listado como dívida do script.
- Held-out EM volta a piorar IV (+2,5%). É a **segunda vez** que
  `em_train_lambdas_heldout` (3 iters) não ajuda no held-out de 300k
  (Fase 1 quick 50k ajudou 466→457). O refinamento honesto seguinte é
  **pesos por faixa de contagem** (abaixo), não "mais iters do EM único".
- Shape por faixa persiste: freq 67, rara 363k. A PPL agregada 524 esconde
  o racha a rara.
- Opacas 95,1% (=v5b 95,0%), redução 7,3%: o uniformizado não mexe na
  morfologia (521 raízes de 2026).

**Sanidade:** `gerar "o Brasil é um país grande" --n 12 --seed 7` →
`O brasil é um país grande fabrizio abdicou…`, zero `<unk>`. Mesmo padrão
do v5b (início coerente, deriva depois).

## Arquivos

| | |
|---|---|
| Corpus | `training/wikipedia_resampled/` (3000 + `resample_log.json`, git-ignored via `training/`) |
| Modelo | `training/wikipedia_resampled.gguf` (634 MB) + `.bin`, spill `training/spills/resample/` |
| Original | `training/wikipedia_grammar.gguf` (1.2 GB, v5b) intacto; `spills/v5b/` no disco |

## Pendências (próximos passos da pauta)

- **Pesos de interpolação por faixa de contagem** (freq/med/rara) no
  `HyperCube` — estima em held-out, separado por banda; mede de novo.
- KN por visão (Fase 2 item 3); Morfessor/RSLP para as 95% opacas.
- Fix de limpeza no `resample_dump.py` para os 13 artefatos (ou re-clean
  do corpus pronto) — baixo impacto, só fecha o top-1000 formal.
- Mistura narrativa v6 (não há `training/narrative/`).
