# Diagramas da AMADEUS

Esquemas da tokenização de bits, da compressão de memória, do fluxo de geração
e da estrutura de classes. Cada seção traz a imagem (SVG/PNG, gerada por
`docs/diagramas/gerar_svg.py`) e uma versão Mermaid equivalente, que renderiza
direto no GitHub e em editores com suporte a Mermaid.

Os números são os medidos no corpus da Wikipédia (7,67 M contextos brutos,
1,167 M contextos de oração no shard) e na tabela sintética de 200 mil
contextos. Nada aqui é estimativa de projeto: é o que o código faz hoje.

> **Estado:** 2026-11-12 (Fase 7). O mapa completo está em
> [`ARQUITETURA.md`](ARQUITETURA.md); os achados medidos, em
> [`DESCOBERTAS.md`](DESCOBERTAS.md). Os diagramas 01–03 continuam válidos;
> o UML (04) foi refeito para incluir `FactoredCube`, `top_p` e os campos
> novos do `HyperCube`.

| Arquivo | Conteúdo |
|---|---|
| `diagramas/01-token7.svg` | `Token7` (20 B), bitfield `morph`, `pack8d` (128 bits) |
| `diagramas/02-memoria.svg` | `CtxTable`, quantização de `cnt`, shard v3 e mmap |
| `diagramas/03-geracao.svg` | fluxo de geração, laço, descompilação, 4 níveis |
| `diagramas/04-uml.svg` | UML de classes e relações |

Para regerar as imagens:

```bash
python3 docs/diagramas/gerar_svg.py
for f in docs/diagramas/0*.svg; do
  rsvg-convert -z 1.4 "$f" -o "${f%.svg}.png"
done
```

---

## 1. Tokenização de bits

![Token7, morph e pack8d](diagramas/01-token7.svg)

*(versão PNG: `diagramas/01-token7.png`)*

### 1.1 `Token7` em memória

Struct `repr(C)`, sem padding: **20 bytes** contíguos.

| Offset | Campo | Tipo | Bytes | Papel |
|---:|---|---|---:|---|
| 0 | `lex` | `u32` | 4 | raiz / lexema (não a forma) |
| 4 | `graph` | `u32` | 4 | assinatura semântica (random indexing) |
| 8 | `morph` | `u16` | 2 | flexão — bitfield abaixo |
| 10 | `syn_off` | `i16` | 2 | distância sintática (negativa = à esquerda) |
| 12 | `style` | `u16` | 2 | registro / estilo |
| 14 | `semantic` | `u16` | 2 | classe semântica |
| 16 | `syn_func` | `u8` | 1 | função sintática 0–15 |
| 17 | `orth` | `u8` | 1 | fonologia ortográfica |
| 18 | `punct` | `u8` | 1 | pontuação |
| 19 | `phonetic` | `u8` | 1 | classe fonética |

Serialização: `to_flat`/`from_flat` usam 10×`u32`. `from_flat` também aceita o
formato antigo de 8×`u32` (ângulo em `flat[7]`, `phonetic`/`semantic` zerados).

### 1.2 Bitfield `morph` (u16)

```mermaid
packet-beta
0-2: "class"
3-3: "gender"
4-4: "number"
5-7: "tense"
8-10: "person"
11-14: "subtype"
15-15: "livre"
```

- `class`: `0=SUBST 1=VERBO 2=ADJ 3=ART 4=PREP 5=PONT 6=OUTRO`
- `gender`: `0=M 1=F`  ·  `number`: `0=singular 1=plural`
- `subtype` (11–14): pronome, numeral, advérbio, conjunção, interjeição,
  crase, clítico.

### 1.3 `pack8d` — contexto de 128 bits (`u128`)

Cada token do histórico vira uma chave de 128 bits. A chave **não cresceu**:
`PHONETIC` e `SEMANTIC` ocupam bits que já estavam livres.

```mermaid
packet-beta
0-15: "LEX_HASH"
16-31: "MORPH"
32-35: "SYN_BIN"
36-39: "SYN_FUNC"
40-43: "PUNCT"
44-51: "STYLE"
52-55: "CLAUSE"
56-63: "ORTH"
64-95: "GRAPH"
96-103: "PHONETIC"
104-119: "SEMANTIC"
120-127: "livre"
```

- `LEX_HASH = (lex ^ (lex >> 16)) & 0xFFFF`
- `SYN_BIN`: `syn_off` categorizado em 5 faixas (`0`, `-1`, `-3`, `-7`, resto)
- `CLAUSE`: profundidade de oração no momento do token
- `GRAPH`: 32 bits da assinatura semântica, base da similaridade por Hamming

---

## 2. Compressão de memória

![Do HashMap ao shard v3](diagramas/02-memoria.svg)

*(versão PNG: `diagramas/02-memoria.png`)*

### 2.1 Os três estágios

```mermaid
flowchart LR
    A["FxHashMap&lt;u64, Vec&lt;(u32, f32)&gt;&gt;<br/>182 B / contexto (medido)<br/>7,67 M ctx ≈ 2,0 GB"]
    B["CtxTable em RAM<br/>index u32 + Slot 20 B + Candidate 6 B<br/>200 mil ctx = 50 B / contexto"]
    C["Shard v3 em disco (mmap)<br/>índice 13,06 MB na RAM<br/>26,45 MB no disco"]
    A -- "≈4× menos" --> B
    B -- "spill acima de 1 M ctx" --> C
```

### 2.2 `CtxTable`: índice quente + arena fria

| Parte | Elemento | Tamanho | Observação |
|---|---|---:|---|
| `index` | `u32` por balde | 4 B | sondagem linear, carga ~2/3–3/4 |
| `slots` | `Slot` | 20 B | `key_lo u32`, `key_hi u32`, `sum f32`, `off u32`, `len u32` |
| `items` | `Candidate` | 6 B | `lex u32` + `cnt u16` quantizado |

O `Slot` tem **20 bytes** porque a chave `u64` é dividida em dois `u32`. Com um
`u64` único o alinhamento forçaria padding e o registro voltaria a 24 B. `cap`
é derivado de `len`, então não ocupa campo próprio.

### 2.3 Quantização de `cnt`

O `Candidate` guarda a contagem em `u16`, log-quantizada:

```text
q = round( ln(1 + c) · 4096 )        →  u16
c = exp(q / 4096) − 1                (decode na borda)
```

- cobre `c` até ≈ 8,9 M
- erro relativo ≈ 1/4096 (0,02%)
- decode só em probabilidade, dump GGUF e debug

Comparativo de pegada por contexto:

```mermaid
xychart-beta
    title "Bytes por contexto"
    x-axis ["HashMap", "CtxTable 200k", "sentence Wikipédia"]
    y-axis "bytes" 0 --> 200
    bar [182, 50, 38]
```

### 2.4 Shard v3

```text
magic    : [u8; 8]   "AMDSHRD3"
n_ctx    : u32
n_cands  : u32
total_lex: f32
por contexto:
  ctx     : u64
  sum     : f32
  n_cand  : u32
  (lex : u32, cnt : u16) * n_cand    ordenado por lex, cnt log-quantizado
```

- Escrita nova é sempre v3.
- **v2 continua legível**: magic `AMDSHRD2`, candidato `(lex u32, cnt f32)` de
  8 B; os registros são convertidos para um buffer `scratch` do shard na
  primeira consulta. Por isso `lookup`/`get_key` recebem `&mut self`.
- O índice em RAM não guarda a chave (lê do próprio mmap): `u32` por balde +
  `u32` de offset por contexto.

---

## 3. Geração de conteúdo

![Fluxo de geração](diagramas/03-geracao.svg)

*(versão PNG: `diagramas/03-geracao.png`)*

### 3.1 Laço de geração

```mermaid
flowchart TD
    S["Seed: Vec&lt;Token7&gt;"] --> D["assign_dependencies()<br/>preenche syn_off / syn_func"]
    D --> K["compute_clause_depths()<br/>profundidade por token"]
    K --> P["pack8d(token, depth) → u128"]
    P --> H["chave() FxHash → CtxKey u64"]
    H --> L["HyperCube::lookup_ctx<br/>pending → shards (mmap) → table"]
    L --> I["Interpolação Jelinek–Mercer<br/>λ por ordem + peso do unigram"]
    I --> A["sample_lex_modulated<br/>temperatura · exploração · Hamming(graph)"]
    A --> R["refine_token + concordância<br/>morph/style via T2 agreement"]
    R --> N["SNN + T3 coesão<br/>amostragem coesa; fallback lexical"]
    N --> T["Token7 final → append"]
    T --> Q{"lex == 0<br/>ou max_len?"}
    Q -- "não" --> D
    Q -- "sim" --> X["decompile(tokens) → String<br/>pontos internos viram novas frases"]
```

Notas do laço:

- o contexto é recalculado a cada token porque a profundidade de oração pode
  mudar quando a pontuação entra;
- `lookup_ctx` consulta primeiro o `pending` (ainda em RAM), depois os shards
  via mmap e por fim a `table` — nessa ordem, para não perder contexto recém-treinado;
- `lex == 0` é o token de parada. Com `--continuar`, a geração retoma com o
  histórico atual até completar `n` tokens (12 voltas); se o sampler devolve
  0 sem avançar, um ponto é injetado e a sentença seguinte começa;
- `--top-p P` (nucleus) corta a cauda de candidatos antes de amostrar. Medido
  no v9: densidade 1,11 → 1,05 (P=0,9) → 1,02 (P=0,7), mas a fração de
  palavras raras (~60%) quase não muda;
- `AMADEUS_SUBWORD=1`: partes de continuação (`SUB_MORPH_CONT`) só colam na
  palavra anterior se a forma concatenada existir no GGUF; senão viram
  palavras separadas.

### 3.2 Quatro níveis hierárquicos

```mermaid
flowchart TD
    T["text — ordem 4<br/>prevê o resumo do parágrafo"]
    P["paragraph — ordem 64<br/>prevê o resumo da sentença"]
    S["sentence — ordem 4<br/>prevê o resumo da oração"]
    C["clause — ordem 9<br/>prevê o próximo token"]
    K["tokens da oração<br/>alimentam o contexto do nível seguinte"]
    T --> P --> S --> C
    C -.->|"resumo sobe"| S
    S -.->|"resumo sobe"| P
    P -.->|"resumo sobe"| T
    C --> K
```

Cada nível é um `HyperCube` próprio, com ordem e tabela independentes. O nível
de cima condiciona o de baixo; os resumos treinados sobem.

### 3.3 Treino e spill

```mermaid
flowchart LR
    A["HyperCube::train<br/>contextos de ordem 1..N"] --> B["EM aprende λ<br/>interpolação"]
    B --> C{"spill ligado?"}
    C -- "não" --> D["fica em RAM"]
    C -- "sim" --> E["pending acumula<br/>flush a cada AMADEUS_SPILL_THRESHOLD<br/>(default 2 M ctx)"]
    E --> F["flush_pending()<br/>grava shard v3"]
    F --> G["table/pending vazios<br/>leitura por mmap"]
```

`SPILL_MIN_CTX = 1_000_000` no `load_gguf`: um modelo já carregado com ≥ 1 M
contextos no `clause` é migrado automaticamente para `<modelo>_shards` (ou
`--shards`) e o `.cuboshard` é escrito. No treino, o spill só acontece se
`--spill-dir` for passado; o flush é controlado por
`AMADEUS_SPILL_THRESHOLD`.

---

## 4. UML de classes

![UML de classes](diagramas/04-uml.svg)

*(versão PNG: `diagramas/04-uml.png`)*

```mermaid
classDiagram
    class Token7 {
        +u32 lex
        +u32 graph
        +u16 morph
        +i16 syn_off
        +u16 style
        +u16 semantic
        +u8 syn_func
        +u8 orth
        +u8 punct
        +u8 phonetic
        +to_flat() Vec~u32~
        +from_flat() Token7
        +flatten_all()
        +unflatten_all()
    }

    class Compiler {
        +lexicon Map~String, tuple~
        +roots Vec~String~
        +root_to_id Map~String, u32~
        +forms Map~u32, Vec~
        +lemma Map~u32, String~
        +affixes AffixVocabulary
        +compile(text) Vec~Token7~
        +decompile(tokens) String
        +classify_root(word) RootSource
        +save_state() / load_state()
    }

    class AffixVocabulary {
        +prefixos 84
        +sufixos 217
        +raizes 521
        +split(word) decomposicao
        +embedding() XOR
    }

    class SpikingNetwork {
        +membrana
        +pesos
        +MorphEncoding
        +sample_class()
    }

    class TripleGrammar {
        +hier HierarchicalCubo
        +agreement Map
        +lexicon Map
        +graph Map~u32, u32~
        +float graph_alpha
        +snn Option~SpikingNetwork~
        +shard_dir Option~String~
        +lex_forms Vec~String~
        +form_to_id Map~String, tuple~
        +factored Option~FactoredCube~
        +train(tokens)
        +generate(seed, max_len)
        +generate_with_snn(seed, max_len)
        +generate_two_phase(seed, max_len)
        +save_gguf() / load_gguf()
    }

    class HierarchicalCubo {
        +HyperCube clause
        +HyperCube sentence
        +HyperCube paragraph
        +HyperCube text
        +train(tokens)
        +generate(seed, max_len)
        +seed(u64)
    }

    class HyperCube {
        +usize order
        +CtxTable table
        +unigram Map~u32, f32~
        +lambda Vec~f32~
        +pending CtxTable
        +shards Option~ShardStore~
        +float top_p
        +kn_discounts / lambdas_by_band
        +u32 dim_mask
        +train(tokens, depths)
        +lookup_ctx(ctx) CandsView
        +sample_lex()
        +sample_lex_modulated()
        +prob_lex_fast_with_sum()
        +migrate_to_spill(dir)
    }

    class FactoredCube {
        +Vec~HyperCube~ views
        +Vec~f32~ weights
        +Vec~String~ names
        +train(tokens, depths)
        +lex_dist(history, depths)
        +sample_two_phase(...)
        +em_train_weights_heldout()
    }

    class ViewSpec {
        +String name
        +usize order
        +u32 dim_mask
        +f32 weight
        +lex() / cls() / mix()
    }

    class CtxTable {
        +Vec~u32~ index
        +Vec~Slot~ slots
        +Vec~Candidate~ items
        +add(key, lex, delta)
        +get(key) CandsView
        +insert_record(key, sum, items)
        +memory_bytes() / index_bytes()
    }

    class Candidate {
        +u32 lex
        +u16 cnt
        +count() f32
        +set_count(v)
        +new(lex, cnt)
    }

    class ShardStore {
        +PathBuf dir
        +Vec~Shard~ shards
        +flush(table, total_lex) Path
        +get_key(key) CandsView
        +index_bytes() / bytes_on_disk()
    }

    class Shard {
        +Mmap data
        +ShardIndex index
        +u8 version
        +Vec~Candidate~ scratch
        +lookup(key) CandsView
        +open(path)
    }

    Compiler ..> Token7 : produz
    Compiler *-- AffixVocabulary
    TripleGrammar ..> Compiler : ids/forms
    TripleGrammar *-- HierarchicalCubo
    TripleGrammar *-- "0..1" FactoredCube : fatorado
    HierarchicalCubo *-- "4" HyperCube
    FactoredCube *-- "3" HyperCube : visões
    FactoredCube ..> ViewSpec : from_specs
    HyperCube *-- CtxTable
    CtxTable *-- "0..n" Candidate
    HyperCube *-- "0..1" ShardStore
    ShardStore *-- "0..n" Shard
    TripleGrammar ..> SpikingNetwork : opcional
```

Legenda: `*--` composição, `..>` dependência/uso. Não há herança no projeto —
todas as relações são de posse ou de dependência.

### 4.1 Onde cada peça vive

| Tipo | Arquivo |
|---|---|
| `Token7` | `src/amadeus_m/token7.rs` |
| `Compiler`, `AffixVocabulary` | `src/amadeus_m/compiler.rs` |
| `TripleGrammar`, `SpikingNetwork` | `src/amadeus_m/triple_grammar.rs` |
| `HierarchicalCubo` | `src/amadeus_m/hierarchical.rs` |
| `HyperCube`, `pack8d` | `src/amadeus_m/hypercube.rs` |
| `FactoredCube`, `ViewSpec` | `src/amadeus_m/factored.rs` |
| `CtxTable`, `Candidate`, `Slot` | `src/amadeus_m/ctx_table.rs` |
| `ShardStore`, `Shard` | `src/amadeus_m/shard.rs` |
| filtro de DF (funções) | `src/amadeus_m/document_freq.rs` |

---

## 5. Resumo dos números

| Item | Valor | Fonte |
|---|---:|---|
| `Token7` | 20 B | `token7.rs` + `assert` |
| `morph` | 16 bits | `token7.rs` |
| `pack8d` | 128 bits | `hypercube.rs` |
| `Candidate` | 6 B | `ctx_table.rs` + `assert` |
| `Slot` | 20 B | `ctx_table.rs` |
| `CtxTable` 200k | 50 B/entrada | `harness_medicao` |
| HashMap antigo | 182 B/entrada | medição no corpus |
| `sentence` (Wikipédia) | 38 B/entrada | `harness_medicao` |
| Índice do shard | 13.057.656 B | shard Wikipédia |
| Shard Wikipédia (v3) | 26.451.966 B | `00000.cuboshard` |
| Limite de spill (`load_gguf`) | 1.000.000 ctx | `triple_grammar.rs` |
| Flush no treino | 2.000.000 ctx (default) | `AMADEUS_SPILL_THRESHOLD` |
| v9 GGUF | 1,2 GB | `training/wikipedia_v9.gguf` |
| v9 shards | 736 MB em 68 arquivos | `training/spills/v9` |
| DF `df < 3` | 68,8% dos tipos / 4,3% dos tokens | `FASE7_QUALIDADE.md` §7.1 |
| top-p 0,9 (v9) | densidade 1,11 → 1,05 | `FASE7_QUALIDADE.md` §5 |
| top-p 0,7 (v9) | densidade 1,11 → 1,02 | `FASE7_QUALIDADE.md` §5 |
