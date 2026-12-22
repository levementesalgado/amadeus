# Síntese — AMADEUS por módulos e aplicações reais (2026-11-07)

> **Selo de estado (2026-12-22, C14):** síntese histórica de
> 2026-11-07 sobre módulos e aplicações possíveis. O mapa atual do
> código e do caminho medido está em `README.md` e
> `docs/ARQUITETURA.md`. Aplicações e extensões listadas abaixo sem
> chamador no caminho validado são especulativas (I7), não TODO aberto,
> e só voltam com pergunta, métrica e critério próprios.

> Uma leitura inteira do repositório (`src/`, `tests/`, `src/bin/`,
> `docs/`) com o objetivo de juntar os módulos em **aplicações reais
> totais**: o que o modelo faz hoje, de ponta a ponta, e o que cada
> módulo aporta. Módulo órfão (sem chamador no caminho validado) é
> marcado como tal — não como feature.

## 0. O que o AMADEUS é hoje

Motor de inferência **100% Rust, CPU-only**, de uma **gramática tabular
sobre sequências numéricas `Token7` (20 B)** — não é rede neural
tradicional, não usa retropropagação. Do texto até a saída:

```text
texto → Compiler → Vec<Token7> → assign_dependencies() →
  ├─ GRAPH / semântica (random indexing u32 + relações declarativas)
  ├─ CUBO (HyperCube/hierarchical/factored) → próximo lex
  ├─ T2 multi-hop (head+avô → morph/style)
  ├─ T3 cascata (5 níveis) → confirma lexical
  ├─ SNN (7 saídas POS, STDP) → repondera T3
  └─ Compiler::decompile → texto
```

Modelo de produção atual: `training/wikipedia_resampled_prod.gguf`
(574 MB, bandas 9/9 verificadas, prompt 6/6, SNN 84% held-out) —
ver `docs/BANDAS_PRODUCAO.md`. O transformer denso foi movido para a
branch `transformer-orfao` (Fase 3); `quant/` e `tensor/` ficaram na
`main` por serem compartilhados.

## 1. Núcleo (caminho medido)

| Módulo | Papel na aplicação | Arquivo |
|---|---|---|
| `Token7` | unidade em memória (10 campos, `repr(C)`, 20 B) | `token7.rs` |
| `Compiler` + `AffixVocabulary` (84/217/521) | texto ⇄ tokens; raiz `prefixo+raiz+sufixo` ou opaca; `classify_root` Exact/Variant/Inventory/Opaque | `compiler.rs`, `morph_vocab.rs` |
| `syntax` + `syntax_ast` | `assign_dependencies()` → `syn_off`/`syn_func`; profundidade de oração | `syntax.rs`, `syntax_ast.rs` |
| `HyperCube` (`pack8d` u128, JM + EM, poda `cnt<2`, Hamming 0.75, `lex` 24 bits, `kn_discount` opt-in) | distribuição do próximo lex | `hypercube.rs` |
| `CtxTable`/`Candidate`/`Slot` + `ShardStore` (mmap, v3, leitura v2) | 3,6 GB → 1,0 GB; `memmap2`, 50 B→26 B por entrada | `ctx_table.rs`, `shard.rs`, `compact.rs` |
| `HierarchicalCubo` (clause 9 / sentence 4 / paragraph 64 / text 4) | 4 níveis; resumos sobem | `hierarchical.rs` |
| `FactoredCube` (lex4 + cls9 + mix4) + `generate_two_phase` | Bilmes–Kirchhoff; Brown et al. (classe escolhe slot, léxico por último) | `factored.rs`, `triple_grammar.rs` |
| `SNN` (7 POS, STDP) + `generate_with_snn` | entra no 3º passo, repondera T3; **fora da PPL** (pré-SNN). Persistida no GGUF, usada por `gerar` se salva | `snn.rs`, `triple_grammar.rs:1259` |
| `TripleGrammar` (`lex_forms` + `form_to_id` + `lexicon.all`, lambdas por faixa) | grafo, T2/T3, save/load GGUF v6 com leitura v5, lambdas por faixa (f/med/rara) | `triple_grammar.rs` |
| `GGUF` / `quant` / `tensor` | `amadeus.lexicon.*`, `cubo.*.blob`, `factored.*.blob`, `snn.*`; ops tensoriais compartilhadas | `quant/`, `tensor/` |
| `hako` | emite Hako (DSL que transpila para Rust) a partir do IR de kernels Amadeus; validado pelo compilador Hako | `hako/mod.rs` |

Aplicações diretas (validadas hoje): `gerar` (texto→texto com seed/temp),
`mede_fase0` (PPL por artigo + KN + fatorado + por faixa), `train_wikipedia`
(treino com split + bandas persistidas), `benchmark_wikipedia` (avaliação),
`controle_ngram` (baseline honesta), `harness_medicao` (+ `mede_cubo`,
`mede_compiler`) para reproduzir números do artigo.

**Bug real já corrigido nesta releitura:** o GGUF de produção chegou a
persistir banda rara truncada (8/9 floats) por flag de 1 byte → tamanho %4;
corrigido para u32 com teste (`regressao_fase3.rs`).

## 2. Em torno do núcleo (usado em treino, não em inferência medida)

| Módulo | Papel | Arquivo |
|---|---|---|
| `semantics` + `phonetics` | relações/figuras declarativas (bits 3–7 de `style`), classe fonética em `phonetic` | `semantics.rs`, `phonetics.rs` |
| `rhetoric` | papel retórico da sentença; fases `generate_text_rhetorical` | `rhetoric.rs` |
| `hmm` (POS não supervisionado, 8 estados) | aprendem classes sem rótulos; caminho experimental de tagging | `hmm.rs` |
| `pcfg` | gramática probabilística de coesão para gerar | `pcfg.rs` |
| `self_play` (`SelfPlayFilter`) | gerar→avaliar→retreinar no que passou (usado no treino, Fase 11) | `self_play.rs` |
| `embedding_compressor` + GRAPH SVD (top-2000, 32D) | Random Indexing + threshold; `EmbeddingCompressor` 4096D→GRAPH 32-bit p/ modelos externos | `embedding_compressor.rs` |
| `dual_loader` | GGUF dual mmap (gramática + LLM comercial). Aplicação: coesão/cotação sem API externa (via `ollama_ls`) | `dual_loader.rs` |
| `underworld` (+ `gen_underworld_gguf`) | grafo próprio de leitura (`pedagogy` + `underworld`); Corpus mutável para self-play | `underworld.rs` |
| ` Agnes` (`agnes_train`, `teacher`) | LLM pedagoga (API, `pick_question/evaluate`); `HumanTeacher/AffectFeedback` — loop pedagógico com humano | `agnes.rs`, `teacher.rs`, `src/bin/agnes_train.rs` |
| `CollatzOscillator` (seed 27, par=Originalista) + `ConsciousnessState` + `Constitution` + `Friction` | só `Pedagogy/Constitution`; **fora da PPL/CUBO** | `collatz.rs`, `consciousness.rs`, `constitution.rs`, `friction.rs` |
| `model`/`affect`/`intent`/`habit`/`recall`/`synthesis`/`sediment`/`multicode`/`config`/`rng` | pilha de embeddings com gating (`MultiCoding`, `HabitMemory`, `SynthesisLayer`…). Uso: variantes temperamentais/`forward_with_gate` com excursão/curiosidade/foco | `model.rs` e irmãos |
| `tools/resample_dump.py` | 2,82M escaneadas → 3.000 uniformes (seed 42); `training/wikipedia_resampled/` | `tools/` |

**Órfãos conhecidos (na `main`, sem chamador no caminho medido):**
`pedagogy`, `consciousness`, `constitution`, `collatz`, `friction`,
`hmm`, `pcfg`, `self_play`, `dual_loader`, `underworld`, `agnes`
(é código vivo, mas não afeta a PPL nem a geração medida). Não removê-los
agora (pendência: mover para outra branch, como o transformer).

## 3. Aplicações reais totais — o que dá para construir hoje

1. **Gerador de texto PT com léxico completo** (`gerar`): prompt dourado
   6/6 sem `<unk>` silencioso; seed determinístico (`--seed`); duas fases
   (`--dois-fases`); comparação com/sem SNN (`--comparar`); temp/explore.
2. **Estimador de perplexidade honesto** (`mede_fase0`): held-out por
   artigo, P(word)=P(lex)P(morph|lex), KN5 D=0,75, fatorado, ablação
   11 dimensões, SNN vs majoritária — e agora **por faixa**
   (freq/med/rara) e **lambdas por faixa** (IV 806→750, rara 363k→209k).
3. **Pipeline de treino auditável** (`train_wikipedia` + resample +
   spill em disco): corpus uniforme, split por hash, bandas estimadas
   em held-out e persistidas, SNN com early stopping. Modelos em
   `training/*.gguf` com fumaça 6/6 + 1000/1000 no `lexicon.all`.
4. **Máquina de verificação** (testes): `lexicon_persistencia`,
   `gguf_roundtrip`, `shard_parity` (v2 legível), `regressao_fase3`
   (lambdas somam 1, bandas ida-volta, prompt dourado).
5. **Extensões prontas para ligar** (código pronto, não medida): retórica,
   HMM, PCFG, self-play, underworld, Agnes/pedagogia, compressor/dual
   (ligar comercial via Ollama sem API). Cada um vira aplicação num
   prompt de ligação (treinar/gerar) — não num rewrite.

> Memória/quant: `CtxTable` 50 B/ctx (200k) / 38 B (`sentence` Wikipédia),
> shard 26,5 MB índice 13,06 MB; `Token7` 20 B; `Candidate` 6 B
> log-quantizado `q=round(ln(1+c)·4096)`.

## 4. Onde estamos na pauta

Fase 4: A (bandas em produção) ✅ + E (re-treino pós-limpeza) ✅; C
(Morfessor) ✅ com 1.074 raízes integradas e medida marginal
(`MORFESSOR.md`); D (narrativa) ✅ via Carolina `pub`; B (KN completo por
visão) ✅ medido e **negativo** (`KN_MOD.md`). Próximos mecânicos, em
ordem: fallback BPE como default → avaliação subjetiva do `--ctx 1.0`.
