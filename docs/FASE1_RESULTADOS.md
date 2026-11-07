# Fase 1 — Correções baratas e de alto impacto (2026-11-07)

Escopo implementado em `hypercube.rs`, `compiler.rs`, `triple_grammar.rs`,
`src/bin/gerar.rs`, `src/bin/train_wikipedia.rs`, `src/bin/mede_fase0.rs`,
`tools/resample_dump.py`. Reavaliação com o mesmo held-out da Fase 0
(300k treino, `mede_fase0 --max-train-tokens 300000 --ablate-tokens 60000`).

## Antes → depois (mesmo held-out, IV)

| Métrica | Antes (Fase 0) | Depois (Fase 1) |
|---|---|---|
| AMADEUS PPL_lex IV | 3820,62 | **444,65** |
| AMADEUS PPL_palavra IV | 6038,67 | **703,69** |
| KN5 IV (controle) | 747,95 | 747,95 (inalterado) |
| OOV superfície / lex | 12,41% / 8,50% | iguais (corpus) |
| Prompt dourado | 2/6, 2 tokens, `É país …` | 6 tokens, `<unk>` explícito (GGUF antigo) |

AMADEUS passou de ~8× pior que o KN (6038 vs 747) para **ligeiramente
melhor** na palavra (704 vs 747) no held-out. O salto vem principalmente da
**poda de candidatos raros** (`cnt<2` fora) + **unigram linear** + **lex 24
bits**; o ranking de ablação permanece (clause ainda prejudica, agora −1549
em vez de −35364, porque a poda já mitigou a esparsidade).

## Mudanças por item do plano

### 1. `o`/`um` fora do léxico = bug de `lex_forms`
- **Causa:** `save_gguf` montava `forms[id]` por iteração sobre o
  `compiler_lexicon` (HashMap) com última-escrita-vence por id. Várias
  formas do mesmo id colapsam em uma só — `o/a/os/as`, `um/uma` etc. se
  perdem. O KV `amadeus.lexicon.forms` guarda só 1 forma/id; o tensor
  `lexicon.forms` é numérico (sem strings).
- **Fix:** `form_to_id: HashMap<String,(u32,u16)>` + KV
  `amadeus.lexicon.all` (`forma\tid\tmorph`, ordenado por (id,forma)) em
  `triple_grammar.rs` (save/load). `gerar.rs` usa `form_to_id` (fallback
  para `lex_forms` em GGUF antigo). `FORMAT_VERSION` 4→5.
- **OOV → `<unk>`:** `gerar.rs` não descarta mais; OOV vira `LEX_UNK`
  (`u32::MAX-1`, porque `0` é terminador) com `morph_from_class(guess_class)`.
  Prompt agora compila em 6 tokens (`<unk> <unk> é <unk> país <unk>` no GGUF
  antigo) em vez de 2. Decompila `<unk>` literalmente.
- **Retreino necessário:** GGUF antigo não tem o mapa completo; só o
  re-treino com o `save_gguf` novo recupera `o/um` no léxico persistido.
  Smoke-test no GGUF antigo continua 2/6 por desenho (mathcal /tmp cheio
  impediu re-treino de 14M nesta sessão).

### 2. `explore` 8% uniforme
- `sample_lex_modulated`: explore agora pondera por `dist` (amostragem
  ponderada), não uniforme sobre chaves. `--explore 0` desliga para
  avaliação (knob já existia como parâmetro, agora exposto no `gerar`).
- Queda esperada de salada por palavras raras (não quantificada por PPL,
  que é com explore=0 por construção).

### 3. Poda + `'` + filtro inglês
- **Poda:** `min_cand_count()` (`AMADEUS_MIN_CAND`, padrão 2,0) filtra
  `c.count() < min` em `dist_raw` e em `prob_lex_fast_with_sum` (consistente
  entre amostragem e PPL).
- **`'`:** `compiler.rs:1000` — `is_alphabetic() || '\''` → só
  `is_alphabetic()`. `sha'are` = `sha` `'` `are`. `gerar.rs` também trata
  `'` como separador (`",.!?;:'"`).
- **Inglês:** `is_english_sentence` em `train_wikipedia.rs` (PT_STOP vs EN_STOP
  por frase; descarta frase com EN>6% e PT<2). Aplicado ao split de frases.

### 4. Unigram linear
- `train`: `*count = count.ln_1p()` removido; `*count += 1.0` linear.
  `total_lex` já era linear. Log fica só em `Candidate::encode_cnt` (contexto).
  `unigram_sum` agora soma lineares (= `total_lex`).

### 5. Hamming 0,5 → 0,75
- `HAMMING_THRESHOLD = 0.75` em `hypercube.rs` (dois pontos no spread).
  Com 32 bits aleatórios, `>0,5` ≈43% ao acaso; `>0,75` ≈5%.

### 6. `LEX_HASH` 16 bits
- Mitigação barata: 24 bits (16 baixos + 8 altos em `SH_LEX_HI=120`, bits
  livres). Colisão 1/65536 → 1/16M. **Fatoração completa do contexto só na
  Fase 2** (atua em `pack8d`/`CtxKey`; shards antigos com lex>65535 ficam
  obsoletos — re-treino).

### 7. Lambdas fora do treino online
- `freeze_lambda` (`AMADEUS_FREEZE_LAMBDA=1`) pula o EM por fragmento.
- `em_train_lambdas_heldout` estima uma vez em held-out (sem inserir
  contagens, sobre a tabela congelada). `mede_fase0` reporta
  congelado → held-out (quick 50k: IV 466,99 → 457,75, lambdas
  `0.4946 0.0805 0.0637 … 0.0600`). Pesos por faixa de contagem e KN
  moderado ficam para refinar (Fase 2).

### 8. Corpus (reservoir ao longo do dump)
- `tools/resample_dump.py`: streaming `iterparse` sobre o bz2 2,6 GB,
  reservoir R (seed 42, K=3000 padrão), limpeza wikitexto, filtro
  `is_low_textual` (len<2000, >60% linhas curtas, táxons, desambiguação,
  EN sem PT), `--max-pages` para teste, mistura narrativa (v6).
- Teste rápido: `--k 5 --max-pages 200` → 201 escaneadas, 116 elegíveis,
  84 descartadas, amostra `Arménia/Angola/Ateísmo…` (sem viés alfabético
  de produção). Dump completo **não** foi re-amostrado nesta sessão
  (varredura integral é longa); comando em `docs/PLANO_FASES.md`.
- `/tmp` estourou (2 GB tmpfs) durante o teste: saída foi para
  `training/resample_test` e removida.

## Regressões
- `cargo check --all-targets` limpo (só warnings pré-existentes).
- `cargo test --test ctx_table_test` 26/26.
- `mede_fase0` soma de lambdas = 1, sem subnormal (antes e depois).
- GGUF antigo carrega (fallback `lex_forms`, com `<unk>`).

## O que falta para cerrar a Fase 1 no papel
- Re-treino 14M com `save_gguf` novo para `prompt 6/6` e `top-1000 1000/1000`
  persistidos; re-medir PPL no clone do Fase 0 com lambdas held-out por
  faixa de contagem (vs o EM congelado atual).
- Rodar `python3 tools/resample_dump.py --k 3000 --out training/wikipedia_resampled`
  sobre o dump inteiro e re-treinar; notar narrativas v6 em `training/narrative/`.
