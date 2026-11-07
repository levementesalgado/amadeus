# Fase 3 — Higiene: documento ↔ código (2026-11-07)

> **Escopo.** Fase 3 não mede qualidade nova. Fecha divergências entre o que
> o README/relato diziam e o que o código medido (Fases 0–2) realmente faz,
> e trava regressão para a Fase 2 não regredir silenciosamente.
> Método: leitura direta do fonte (`grep`, `sed`), contagem por
> `morph_vocab.rs`, `cargo check --all-targets` e testes direcionados.
> **Não foi rodada bateria completa de testes.**

**Vereditos em uma frase:**

1. **521 raízes = inventário embutido** (`morph_vocab.rs` `ROOTS`), não
   `underworld/lingua/raizes/*.txt` — mas `underworld/` **existe** (brinquedo
   de 40 palavras). O README dizia que não existia; corrigido.
2. **`CollatzOscillator` seed 27 existe** no código, mas **não toca a PPL/CUBO
   medida** — só `ConsciousnessState`/`Constitution`/`Pedagogy`.
3. **SNN 7 saídas POS existe** (`snn.rs` `n_out = 7`), mas o 82,8% do README é
   **histórico v6**; o medido em held-out (Fase 0) é **73,06% vs 36,42%**
   majoritária. SNN **não aparece** na PPL de cláusula.
4. **Sem `/proc` no caminho medido** — só nos binários de medição
   (`baseline_transformer`, `mede_cubo`, `harness_medicao`) para RSS. Correto
   por desenho; documentado agora.
5. **Transformer órfão movido** para a branch `transformer-orfao`.
   Na `main` ficam só AMADEUS-M + `quant` + `tensor` + `hako`.

## 1. Underworld / inventário (521)

**Contagem direta do fonte** (`morph_vocab.rs`):

| Constante | Ns. |
|---|---|
| `PREFIXES` | 84 |
| `SUFFIXES` | 217 |
| `ROOTS` | 521 |

Confirma o número do README §4 — e confirma que ele veio do **código**,
não do `mede_compiler` antigo (82/180/429, histórico).

**`underworld/lingua/raizes/*.txt` hoje:** 8 arquivos × 5 palavras = **40**
palavras, `excecoes.txt` vazio (0 bytes). Conteúdo de exemplo: `o, a, os, as,
um` (artigos), `casa, mão, livro, água, tempo` (substantivos),
`ser, ter, fazer, ir, dizer` (verbos). É um **seed de palavras-função**,
não um corpus.

**Como o `Compiler` carrega** (`compiler.rs:571`):

```rust
pub fn new(underworld_path: &str) -> Self {
    let base = format!("{}/lingua/raizes", underworld_path);
    ...
    c.load_all();          // lê os 8 *.txt (se existirem)
    c.rebuild_indexes();
    ...
    affixes: AffixVocabulary::new(),   // 84 + 217 + 521 embutidos
}
```

Ordem de resolução (`resolve_root`, `compiler.rs:770`):

1. raiz já registrada (exata/variante temática, via `root_to_id`/`lexicon`
   — inclui as 40 palavras do `underworld/`);
2. **raiz do inventário morfológico** (`affixes.root_to_id` — as 521);
3. palavra inteira vira **raiz opaca**.

`classify_root` expõe a origem (`Exact`/`Variant`/`Inventory`/`Opaque`) e
é o que mede a cobertura (38,7% inventário, 43,7% opaca no corpus embutido).

**Bug registrado na higiene (não corrigido nesta fase):** os 8 arquivos do
`underworld/` reusam ids **1–5 por arquivo**. `load_roots` indexa `roots[id]`
por esse id, então cada arquivo sobrescreve o anterior nesse vetor — só o
último (`verbos.txt`) sobrevive em `roots[1..5]`. O `lexicon: HashMap<forma,
…>` preserva as 40 palavras por forma, mas `roots`/`lemma` por id colidem.
Impacto hoje: baixo (40 palavras de exemplo), mas é colisão real de ids se
alguém expandir o `underworld/` sem renumerar. Arquivado como lacuna no
README §12.

**O que estava desatualizado e foi corrigido no README:**

- §4: "`underworld/` **não existe** no repo" → agora diz que existe (40
  palavras de seed), que o inventário embutido é a fonte primária e que o
  `Compiler::new("underworld")` carrega os dois caminhos.
- §12: "`training/empty_underworld/`" → não existe no disco; a entrada
  virou "'`underworld/` é só seed (40 palavras) + colisão de ids 1–5".

**`docs/RELATO_SAIDAS.md` (não reescrito — registro histórico):**
linhas 50–51 dizem que o léxico é construído de `underworld/lingua/raizes`.
Isso era a causa alegada do OOV na época do relato. **Correção desta fase:**
a causa medida nas Fases 0–1 foi (a) cobertura do inventário embutido
(43,7% opacos) + (b) colapso `lex_forms` por id no `save_gguf`, não o
`underworld/` — que só tem 40 palavras. Ver `FASE0_MEDICOES.md` §5 e
`FASE1_RESULTADOS.md`. O relato fica como estava (documento de época);
esta higiene é a correção canônica.

## 2. CollatzOscillator (seed 27)

**Existe no código:**

- `src/amadeus_m/collatz.rs:18` — `pub struct CollatzOscillator { seed, n,
  steps, depth, streak, peak }`, `pub fn new(seed: u64)`.
- `src/amadeus_m/consciousness.rs:340` — `ConsciousnessState::new()` usa
  `CollatzOscillator::new(27)`.
- `mode()` (`collatz.rs:82`): par → `Originalist`, ímpar → `Vanguardist`.
  `step()` faz 3n+1 / n÷2 e reseta no ciclo 4-2-1 (com fallback 27).

**Quem o usa (caminho medido ou ornamento?):**

| Consumidor | Efeito |
|---|---|
| `ConsciousnessState::before_generation` → `collatz.step()` | avança a órbita a cada geração (pedagogia) |
| `constitution.rs:105` `apply_amendments(&collatz)` | peso de voto 0.8/1.2 por modo |
| `pedagogy.rs:107` | orquestra os dois acima |

**Não usa:** `HyperCube`, `TripleGrammar::sample_lex/generate/
generate_two_phase/generate_with_snn`, `mede_fase0`, `gerar`. A PPL
held-out e a geração texto→texto medidas nas Fases 0–2 são **independentes**
do oscilador.

**Frase corrigida no README §9:** continua "`CollatzOscillator` (seed 27,
par=originalista, ímpar=vanguardista)", mas agora com a qualificação
"**só `ConsciousnessState`/`Constitution`; fora da PPL/CUBO medida**".
Presentear como "feito" no caminho gerador seria falso; como componente
da pedagogia/constituição, é feito e está no código.

## 3. SNN (7 saídas POS)

**Estrutura — existe:** `src/amadeus_m/snn.rs:633` — `let n_out = 7;`
`class_labels: Vec<u32> = (0..7)`. Comentário no fonte: `SUBST=0, VERBO=1,
ADJ=2, ART=3, ADV=4, PREP/CONJ=5, PONT=6`. Hidden = 7 neurônios de classe +
até 256 de T3.

**Medido (Fase 0 §4, held-out por artigo):**

| | |
|---|---|
| SNN top-1 | **73,06%** |
| Majoritária | **36,42%** |

**Histórico (README §9/§13, v6):** "~82,8% top-1". **Não é o número atual.**
Na v6 não havia split por artigo; no split atual o número caiu para 73%.
O README agora marca 82,8% como **histórico** e cita 73,06% como medido.

**Onde a SNN entra/não entra:**

- **Não entra na PPL de cláusula.** A distribuição do `HyperCube` é
  pré-SNN; a ablação de dimensões (Fase 0) é o isolamento correto do
  gargalo.
- **Entra na geração** via `generate_with_snn` (`triple_grammar.rs:1259`):
  no 3º passo, `snn_sample_recurrent` + `sample_cohesive` reponderam a
  distribuição T3. Por isso `--sem-snn` vs SNN divergem a partir do 3º
  token (Fase 0 §6).
- **Persistência:** `save_gguf` escreve `snn.synapses_ih/ho/labels` se
  `snn.is_some()`; `load_gguf` (`triple_grammar.rs:2179`) restaura.
  `gerar` lê o GGUF e usa a SNN **só se ela foi salva** (treino chama
  `build_snn()` + `train_snn_iterative(...)` antes de salvar).
- **Não foi treinada em `mede_fase0` para PPL** — o binário só **avalia**
  top-1 com a SNN carregada do GGUF.

## 4. `/proc`

**Busca em `src/` inteira:**

| Local | Motivo |
|---|---|
| `src/bin/baseline_transformer.rs:23,39` | RSS/`/proc/self/stat` (custo transformer) |
| `src/bin/mede_cubo.rs:13,29` | RSS (custo do cubo) |
| `src/bin/harness_medicao.rs:113,128` | RSS, afinidade, `/proc/cpuinfo` |

**Zero ocorrências** em `src/amadeus_m/`, `src/model/`, `src/layers/`,
`src/tokenizer/`, `src/sampler/`. A afirmação "sem `/proc`" é **verdadeira
para o caminho de inferência** e **falsa para os binários de medição** —
que é exatamente o desenho correto: objetificação de RSS exige leitura
do proc; gerar texto não. README §12/§13 agora distinguem ("núcleo sem
`/proc`; só binários de medição leem RSS").

## 5. Transformer órfão

**Diagnóstico (grep de imports):**

- `model`/`layers`/`sampler`/`tokenizer` são usados **só** por
  `src/main.rs` + `src/bin/baseline_transformer.rs` + interdependências
  dentro do próprio caminho transformer (`model/loader.rs ↔ layers/`).
- `amadeus_m` **não** importa nenhum dos quatro. Usa `quant` (GGUF) e
  `tensor` (ops), que são compartilhados e **permanecem** na `main`.
- `hako` não é importado por ninguém fora de `lib.rs`; ficou na `main`
  (73 linhas, isolado, não é transformer).

**Tamanho movido:** `src/main.rs` (99) + `src/model/` (368) +
`src/layers/` (236) + `src/sampler/` (90) + `src/tokenizer/` (115) +
`src/bin/baseline_transformer.rs` (179) ≈ **1.087 linhas** — bate com o
"~1,3 mil" do plano (a diferença é `quant`/`tensor` contam como
compartilhados, não como transformer).

**Ação:** branch **`transformer-orfao`** criada no commit com código +
docs intactos; na `main` os arquivos foram removidos em commit próprio.
A comparação de custo da §10.2 (65,2 vs 31,6 tok/s) fica como **número
histórico medido** — o binário que a reproduz está na branch.

## 6. Regressão travada

`tests/regressao_fase3.rs` (novo, direcionado — não é bateria completa):

1. **Soma de lambdas = 1, sem subnormal.** Treina `HyperCube::new(9)` em
   200 frases sintéticas determinísticas e asserta
   `|sum−1| < 1e-5`, `λ > 0`, `λ ≥ 1e-6` (mata o colapso `1e-45`/`0.0`
   investigado em `TODO_lambda.md`).
2. **Prompt dourado da Fase 0.** `"o Brasil é um país grande"` compilado
   pelo `Compiler` + `TripleGrammar` de brinquedo: as palavras-função
   `o, um` devem resolver (via seed `underworld/` ou inventário), e o
   teste documenta que `brasil, grande` caem em `<unk>` + `guess_class`
   (Fase 1) em vez de sumir — a fumaça que era "2/6 no `lex_forms`" no
   GGUF antigo não pode regredir para "sumiu do léxico".
3. **PPL invariante da Fase 2.** `factored` vs chave única no mesmo corpus
   sintético: `prob_lex` fatorado ≤ chave única × 1,05 (margem para
   ruído de contagem; o ganho de 444→265 medido exige o corpus real —
   ver `PLANO_FASES.md`). Serve como alarme de inversão de wiring.

Comando: `cargo test --release --test regressao_fase3`.

## 7. Correções aplicadas no README (esta fase)

| Seção | Antes | Agora |
|---|---|---|
| §1 | transformer órfão listado como presente | "movido para `transformer-orfao`; `main` só AMADEUS-M" |
| §4 | "`underworld/` não existe" | existe (40 seed) + inventário primário (84/217/521) + colisão de ids |
| §9 | "82,8% top-1" sem qualificação | 82,8% = histórico v6; 73,06% medido (Fase 0) + "SNN fora da PPL" |
| §10.2 | tabela sem rastro de reprodução | nota: binário na branch; números são custo histórico |
| §11 | lista com `baseline_transformer` | removida; nota de preservação na branch |
| §12 | "Corpus Underworld vazio / `empty_underworld/`" | entrada real: seed 40 palavras + colisão ids 1–5 |
| §12/§13 | "sem `/proc`" absoluto | "núcleo sem `/proc`; só binários de medição" |

## 8. Pendências (não são desta fase)

- **Re-treino 14M** com `save_gguf` novo (`form_to_id` + `lexicon.all`,
  lex 24 bits, unigram linear, `factored` persistido) → `prompt 6/6`,
  `top-1000 1000/1000`, lambdas held-out por faixa. Ver `PLANO_FASES.md`
  *Next Move*.
- **`resample_dump.py --k 3000`** sobre o dump 2,6 GB e mistura narrativa v6.
- Fase 2 pendente: KN por visão, Morfessor/RSLP/UniMorph, pesos por faixa.
