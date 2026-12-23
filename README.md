# AMADEUS — README unificado (estado revisado em 2026-12-21; medições históricas datadas no texto)

> Documentação consolidada: todos os `.md` do repositório foram unificados neste
> arquivo. O texto histórico foi reescrito para refletir o código atual; onde um
> número antigo ainda é citado, ele é marcado como histórico.
>
> **Mapa completo da arquitetura:** [`docs/ARQUITETURA.md`](docs/ARQUITETURA.md).
> **Achados medidos:** [`docs/DESCOBERTAS.md`](docs/DESCOBERTAS.md).
> **Mapa de todos os documentos:** seção 15 deste README.
> **Reprodutibilidade:** [`docs/REPRODUTIBILIDADE.md`](docs/REPRODUTIBILIDADE.md).
> **Avaliação cega pendente:** [`docs/PROTOCOLO_AVALIACAO_CEGA.md`](docs/PROTOCOLO_AVALIACAO_CEGA.md).

## 1. Visão geral

Amadeus é um motor de inferência **100% Rust, CPU-only**, com duas camadas:

- **Caminho que funciona (AMADEUS-M):** compilador morfológico + gramática
  tabular (CUBO + T2/T3 + SNN) sobre sequências numéricas `Token7`. Não é rede
  neural tradicional, não usa retropropagação.
- **Transformer (histórico):** código órfão foi movido para a branch
  `transformer-orfao` na Fase 3 (2026-11-07), mas essa branch não está mais
  entre as branches remotas auditadas em 2026-12-21. As referências abaixo são
  registro histórico, não instrução de checkout. `src/quant/` (GGUF) e
  `src/tensor/` ficaram na `main` — são compartilhados com o AMADEUS-M.
  Números comparativos de custo estão na seção 10 (binário reproduzível
  na branch).

Pipeline do AMADEUS-M:

```text
texto → Compiler → Vec<Token7> → assign_dependencies() →
  ├─ GRAPH: random indexing (u32) + assinatura semântica
  ├─ CUBO: contexto multidimensional → prediz próximo lex
  ├─ T2 multi-hop: head + avô → MORPH + STYLE
  └─ T3 cascata: 5 níveis de fallback → confirma lexical
```

O único caminho de execução validado hoje:

```bash
cargo run --release --bin train_wikipedia      # gera o modelo
cargo run --release --bin gerar -- --modelo training/wikipedia_v11.gguf --shards training/spills/v11 "o Brasil é um país grande"
cargo run --release --bin benchmark_wikipedia  # avalia
```

**Formato clause recomendado para inferência:** diretório consolidado com
`consolidado-clause.json`, gerado em diretório novo e verificado, com o
legado preservado para treino, spill e reversão fiel. Migração nunca é
silenciosa nem sobrescreve a entrada:

```bash
./target/release/consolida_shards_clause --migrar --modelo training/wikipedia_v11.gguf --shards training/spills/v11 --saida training/consolidado-v11 --buckets 128
./target/release/consolida_shards_clause --verificar --modelo training/wikipedia_v11.gguf --shards training/consolidado-v11
cargo run --release --bin gerar -- --modelo training/wikipedia_v11.gguf --shards training/consolidado-v11 "o Brasil é um país grande"
```

Consolidado antigo sem marcador só deve ser usado depois de adoção com
prova contra o legado. Requantização pode mudar texto amostrado mesmo com
NLL equivalente. Detalhe, custos e reversão em
[`docs/PROMOCAO_CONSOLIDACAO.md`](docs/PROMOCAO_CONSOLIDACAO.md).

**Estado medido em 2026-11-15 (pós-v11):** o modelo medido é
`training/wikipedia_v11.gguf` (1,2 GB) + `training/spills/v11` (58 shards
canônicos + 2 `sentence_`, 662 MB), treinado com a mesma receita do v9 e
`AMADEUS_DIM_MASK=0x13` (LEX|MORPH|PUNCT). A chave do CUBO passou a ser
reproduzível na inferência: o acerto de contexto na geração subiu de 0,10%
no v10 para 11,15% no v11. A PPL no clone da Fase 0 continua sendo a do v9:
`PPL_lex_IV` 608,54 → 576,07; cauda rara ~64% → ~43%
(`docs/FASE7_QUALIDADE.md`). O v12 (`AMADEUS_DIM_MASK=0x11`, LEX|PUNCT)
testou remover a morfologia da chave: 11,37% na geração, contra 11,15% do
v11, sem ganho material. O v11 permanece como modelo medido; o v12 fica
como artefato experimental (`docs/EXPERIMENTO_V12.md`). O experimento de
casos mostrou que a taxa de 11% mede a consulta ao CUBO e não a saída: o
modo SNN descarta a previsão em 98% dos tokens, e os bigramas gerados
quase não existem no corpus (`docs/EXPERIMENTO_CASOS.md`). Condicionar a
SNN ao contexto (`--ctx 1.0`) sobe os bigramas de corpus de 0,4% para
38,2% no v11 e de 2,0% para 45,6% no v12, com lastro muito melhor; fica
opt-in até a avaliação subjetiva (`docs/EXPERIMENTO_SNN_CTX.md`). O subword continua opt-in
(`AMADEUS_SUBWORD=1`); o default é sem subword. `underworld.gguf` (230 KB)
é o modelo-demo PCFG, não o modelo de produção.

**Adições posteriores sem nova promoção de padrão:** em 2026-12-17 entraram
KN completo medido negativo, filtro de ruído opt-in, SNN+fatorado preliminar,
emissão/runtime Hako e documentação de status; em 2026-12-21 entraram GUI
Swing de catálogo/chat e ajustes no gerador. Essas adições não substituem a
avaliação cega pendente nem transformam resultado preliminar em padrão.

## 2. Token7 — representação atual

`Token7` tem **10 campos, `#[repr(C)]`, 20 bytes** (antes: 8 campos, 32 bytes na
serialização plana — texto antigo, superado).

```rust
pub struct Token7 {
    pub lex:      u32, // ID da raiz lexical
    pub graph:    u32, // embedding/assinatura semântica (random indexing)
    pub morph:    u16, // bitfield morfológico (ver abaixo)
    pub syn_off:  i16, // deslocamento para o head (0 = raiz)
    pub style:    u16, // registro + figuras de linguagem (bits 3–7)
    pub semantic: u16, // assinatura semântica compacta (semantics.rs)
    pub syn_func: u8,  // função sintática (0–15)
    pub orth:     u8,  // fonologia ortográfica (ver abaixo)
    pub punct:    u8,  // pontuação
    pub phonetic: u8,  // classe fonética (phonetics.rs)
}
```

- `to_flat` / `from_flat` / `flatten_all` / `unflatten_all`: serialização de
  10×`u32` por token; `from_flat` genérico aceita também o formato antigo de
  8×`u32` (ângulo `graph` em `flat[7]`, `phonetic`/`semantic` zerados).
- Formatos externos: GGUF blob v2 continua válido. `.cuboshard` agora é **v3**
  (candidato quantizado em 6 B); arquivos **v2 continuam sendo lidos** e são
  convertidos na abertura. O `ShardStore`/`Candidate` guarda
  `(lex: u32, cnt: u16)`, não o `Token7` inteiro.

### Bitfield `morph` (u16)

```text
bits 0–2:   class   0=SUBST 1=VERBO 2=ADJ 3=ART 4=PREP 5=PONT 6=OUTRO
bit  3:     gender  0=M 1=F
bit  4:     number  0=singular 1=plural
bits 5–7:   tense   0=presente 1=imperfeito 2=futuro 3=pretérito 4=infinitivo
bits 8–10:  person  0=1ª 1=2ª 2=3ª
bits 11–14: subtype (refinamento das 10 classes gramaticais)
bit  15:    livre
```

`SUBTYPE_*`: `NENHUM=0, PRONOME=1, NUMERAL=2, ADVERBIO=3, CONJUNCAO=4,
INTERJEICAO=5, CRASE=6, CLITICO=7`.

### Funções sintáticas (`syn_func`, 0–15, cabem nos 4 bits do packing)

```text
0 SUJEITO, 1 OD, 2 OI, 3 ADV, 4 ROOT, 5 ADN, 6 PREP, 7 PRED,
8 PRON, 9 CONJ, 10 VOCATIVO, 11 CRASE, 12 COMPLEMENTO_NOMINAL,
13 AGENTE_PASSIVA, 14 APOSTO, 15 CLITICO
```

`SYN_ROOT=4`, `SYN_SUJEITO=0`, `SYN_OD=1`, `SYN_OI=2`, `SYN_ADV=3`,
`SYN_ADN=5`, `SYN_PREP=6`, `SYN_PRED=7`, `SYN_PRON=8`, `SYN_CONJ=9`,
`SYN_VOCATIVO=10`, `SYN_CRASE=11`, `SYN_COMPLEMENTO_NOMINAL=12`,
`SYN_AGENTE_PASSIVA=13`, `SYN_APOSTO=14`, `SYN_CLITICO=15`.

### Campo `orth` (u8)

```text
bits 0–1: capitalização (1 inicial maiúscula, 2 = tudo maiúsculo)
bits 2–3: tonicidade (0 oxítona, 1 paroxítona, 2 proparoxítona, 3 monossílabo)
bits 4–5: nº de sílabas (0 = 1, 1 = 2, 2 = 3, 3 = 4+)
bits 6–7: encontro vocálico (ditongo / tritongo / hiato / nenhum)
```

### Campo `phonetic` (u8)

```text
bits 0–2: classe do 1º fonema | bits 3–5: classe do 2º fonema
bit 6: nasal (m/n) | bit 7: dígrafo (ch, lh, nh, qu, gu, sc)
classes: 0 vazio/h, 1 vogal, 2 oclusiva, 3 fricativa, 4 nasal, 5 líquida, 6 palatal
```

Implementado em `phonetics.rs::fonetica_u8` (sem rigor IPA de propósito —
código de contexto para o CUBO). `fonetica_u16` existe só como referência.

### Campo `semantic` (u16)

```text
bits 0–6: relações presentes (1 por tipo, na ordem de Relacao)
bits 7–9: nº de sentidos (0=1, 1=2, 2=3, 3=4+)
bits 10–13: contagem de vizinhos (≤15)
bits 14–15: polaridade conotativa (1 positiva, 2 negativa, 3 desconhecida)
```

Implementado em `semantics.rs::semantica_u16`.

## 3. Packing do CUBO (`pack8d`, u128)

```text
LEX_HASH(16) | MORPH(16) | SYN_BIN(4) | SYN_FUNC(4) | PUNCT(4) |
STYLE(8) | CLAUSE(4) | ORTH(8) || GRAPH(32) | PHONETIC(8) | SEMANTIC(16) | livre(8)
```

- `LEX_HASH = (lex ^ (lex >> 16)) & 0xFFFF` (16 bits).
- `SYN_BIN` (4 bits): `syn_off` categorizado em 5 faixas.
- `PHONETIC` em bits 96–103, `SEMANTIC` em 104–119. **O tamanho da chave não
  mudou (128 bits)** — a especificidade aumentou dentro do espaço livre que já
  existia (a AVX2 aguenta o cálculo sem estourar cache; o custo real é apenas
  mais contextos distintos na tabela).

## 4. Compiler (`compiler.rs`)

- Entrada: texto → `Vec<Token7>`; saída: `decompile()` reproduz o texto.
- **Decisão de design:** `lex` = raiz (não a forma); formas da mesma raiz
  compartilham `lex`, e o `morph` distingue a flexão.
- **Decomposição:** só aceita `prefixo + raiz + sufixo` se a raiz for conhecida
  (inventário ou variação); senão, a palavra inteira vira raiz opaca.
- **Invariante de descompilação:** `(id, morph)` → exatamente uma forma
  superficial. Colisão => a palavra vira sua própria raiz (separa `o`/`e`,
  `do`/`de`, `ele`/`ela`, etc.).
- `classify_root` / `guess_class`: classes fechadas (pronome, numeral,
  advérbio, conjugação, interjeição, crase) por lista; demais por terminação.
- Hifenizados (`guarda-chuva`, `e-mail`, `levantou-se`) são **um token**; o
  em-dash é descompilado com espaço precedente.
- Persistência: `save_state`/`load_state` com bloco `verb_inf_ending` ao final
  (arquivos antigos sem o bloco continuam carregando).
- `underworld/` é só **seed** (40 palavras de exemplo: 8 arquivos × 5 em
  `lingua/raizes/*.txt` — `o/a/os/as/um`, `casa/mão/livro/água/tempo`,
  `ser/ter/fazer/ir/dizer`, …). `Compiler::new("underworld")` carrega esses
  seeds e, em seguida, o **inventário embutido** (`morph_vocab.rs`):
  a fonte primária de raízes é o inventário, não os arquivos.
  Ver `docs/FASE3_HIGIENE.md` §1 (inclui colisão de ids 1–5 entre os
  arquivos, arquivada como lacuna).

Inventário embutido atual (`morph_vocab.rs`, contagem direta do fonte):
**84 prefixos, 217 sufixos, 521 raízes** no fonte (o `mede_compiler` historicamente
reportou 82/180/429 — número antigo, ver histórico).
Cobertura atual no corpus embutido: 38,7% inventário, 43,7% opaca
(medido em 2026-11-05, seção 10.1).

## 5. Vocabulário morfológico (`morph_vocab.rs`)

- `AffixVocabulary::split` exige `n ≥ 5`, afixos de até 8 letras, raiz ≥ 3 letras;
  sufixo de 1 letra só `a/o/e/s`.
- Sufixos verbais cobrem presente, imperfeito, mais-que-perfeito, condicional e
  futuro, mais particípio/gerúndio (`ando/endo/indo/ado/ido`).
- Embedding morfológico: `palavra = XOR(prefixo, raiz, sufixo)` com hash FNV,
  para similaridade entre formas da mesma raiz.

## 6. Sintaxe (`syntax.rs`, `syntax_ast.rs`)

- `assign_dependencies`: raiz = primeiro verbo (ou token 0).
- Substantivos: aposto (após vírgula, emendado), sujeito vs. OD/OI por posição
  e preposição, complemento nominal.
- **Agente da passiva:** padrão estrutural verbo + preposição + substantivo →
  `SYN_AGENTE_PASSIVA` (heurística sem acesso à grafia `por` nesta camada).
- **Colocação pronominal:**
  - pronome adjacente ao verbo raiz → `SYN_CLITICO` (próclise à esquerda,
    ênclise à direita);
  - token hifenizado com clítico (`levantar-me-ei`) → `SUBTYPE_CLITICO` no
    `morph` do token verbal (a mesóclise exige lexema/grafia, por isso o
    subtipo e não um `syn_func` separado).
- `build_ast`: orações `Coordinated`/`Subordinated`; `syn_name` cobre 0–15.

## 7. Semântica (`semantics.rs`)

- Paredeclarativa pequena: relações (sinônimo, antônimo, homônimo, parônimo,
  polissemia, denotação, conotação) entre palavras conhecidas.
- `assinatura_semantica(word) -> u32`: FNV-1a dos vizinhos rotacionado pela
  tag da relação; antônimos compartilham menos bits que sinônimos.
- Figuras de linguagem: bits 3–7 de `style` (`METAFORA=1<<3 … ANTITESE=1<<7`);
  `figura_lexical` marca potencial lexical, e a detecção de antítese ocorre em
  janela de 6 tokens no `compile()`.
- `Compiler::graph_for` faz XOR da assinatura semântica sobre o `graph`.

## 8. Hipercubo e tabelas de contexto

- `HyperCube` (`hypercube.rs`): contexto → distribuição do próximo `lex`
  (interpolação Jelinek-Mercer sobre ordens, `sample_lex`,
  `sample_lex_modulated` com spread por Hamming do `graph`).
- `CtxTable` (`ctx_table.rs`): **dois níveis** — índice quente `u32` (~4 B/bucket,
  sondagem linear, carga ~2/3–3/4) + arena fria de
  `Candidate { lex: u32, cnt: u16 }` (**6 B**, `repr(C, packed)`). A contagem é
  log-quantizada (`q = round(ln(1+c)·4096)`), com erro relativo ~1/4096.
  Substitui o antigo `FxHashMap<CtxKey, Vec<(u32, f32)>>` (182 B/entrada).
- `ShardStore` (`.cuboshard` v3, lê v2): um arquivo por flush, índice
  contexto→offset em RAM, registros via mmap. Em v3 os candidatos são lidos
  direto do mmap (6 B); v2 é convertido para um buffer interno por shard.
  `shard_parity` e `shard_generation` garantem saída idêntica RAM vs. disco.

Diagramas (tokenização de bits, memória, geração e UML), em SVG/PNG e Mermaid:
[`docs/DIAGRAMAS.md`](docs/DIAGRAMAS.md).

## 9. Tabelas de gramática (Tripla)

| Tabela | Entrada | Saída | O que aprende |
|---|---|---|---|
| CUBO | histórico empacotado (u128) | `lex` | contexto multidimensional → próxima palavra |
| T2 | `(head.morph, head.style, curr_class)` | `morph, style` | concordância com head |
| T2+ | `(avô.morph, avô.style, curr_class)` | `morph, style` | concordância a 2 saltos (0.4 avô + 0.6 head) |
| T3 | `(morph, syn_func, style)` → `class` → `lex` | `lex` | seleção lexical, 5 níveis de fallback |

Outros componentes: `SNN` (spiking 7 outputs POS + STDP; 82,8% top-1 é
histórico da v6 — medido em held-out por artigo na Fase 0: **73,06% vs
36,42%** majoritária; a SNN **não aparece** na PPL de cláusula, só repondera
T3 em `generate_with_snn`), `FactoredCube` (3 visões — lex, cls, mix — com
pesos aprendidos em held-out; geração em duas fases, opt-in),
`EmbeddingCompressor` (4096D → GRAPH 32-bit), `DualGgufLoader`, `ConsciousnessState`, `CollatzOscillator` (seed 27,
par=originalista, ímpar=vanguardista — existe no código, mas só regula
`ConsciousnessState`/`Constitution`; **fora** da PPL/CUBO medida), `PedagogicalLoop` + comando `/porque`, `Teacher`,
`Agnes` (LLM pedagoga via API), `Constitution`, `Friction`, `SyntaxAST`,
`hierarchical` (4 CUBOs oração/sentença/parágrafo/texto), `pcfg`,
`hmm`, `rhetoric`, `underworld`, `multicode`, `habit`, `recall`,
`sediment`, `self_play`, `intent`, `affect`, `synthesis`, `model`.

## 10. Medições (honestas, medido no código)

### 10.1 Harness do compilador (`mede_compiler`, `harness_medicao`)

- **Round-trip: 100% sentenças e 100% tokens** (corpus embutido de 52 sentenças,
  corpus externo de 20 e figurativo de 9).
- Origem da raiz no corpus embutido: ~7,6% exata, ~10,1% variante, ~29,0%
  inventário, 43,7% opaca — é a principal alavanca de cobertura atual.
- Identidade: 238 formas distintas → 210 lex distintos (≈11,8% de redução).
- `harness_medicao`/`mede_cubo` leem `/proc` para RSS (objetificação de
  medição). O núcleo de inferência (`amadeus_m`) não usa `/proc`.

### 10.2 Hipercubo vs. transformer (custo, não qualidade)

Mesmo hardware (4 cores, i5 540, 5,7 GB RAM), 500 tokens, pesos aleatórios.
Binário `baseline_transformer` foi preservado na branch histórica
`transformer-orfao` (Fase 3), ausente das branches remotas auditadas em
2026-12-21; os números abaixo são a tabela histórica medida.

| | tok/s | CPU | uso | tok/s por core | RAM |
|---|---|---|---|---|---|
| Hipercubo (4,64M contextos) | 65,2 | 7,66 s | 100% | 16,3 | 298 MB |
| Transformer (4 cores) | 31,6 | 33,08 s | 209% | 7,9 | 152 MB |
| Transformer (1 core) | 22,6 | 21,97 s | 99% | 5,7 | 152 MB |

Leitura: transformer ganha em RAM; hipercubo ganha 2× em tok/s por core e usa
metade da CPU. Nenhuma comparação de qualidade foi feita (transformer não
treinado neste repo). Gargalo do transformer = embedding quadrático
(2 × vocab × embd); gargalo do hipercubo = explosão combinatória de
contextos (≈7,67M no modelo completo original, deserialização `HashMap`
= 3,6 GB → 1,0 GB com sharding).

### 10.3 Chave canônica

Zero colisões reais em 2.067.373 contextos distintos; “39% de colisão” ingênua
é duplicata no dado (o compilador dá id por posição de frase), e somar
contagens é o comportamento correto de uma tabela de frequência.

## 11. Treinamento e binários

```bash
cargo run --release --bin train_wikipedia -- <args>   # corpus Wikipédia
cargo run --release --bin benchmark_wikipedia        # avalia
cargo run --release --bin gerar -- "prompt"          # gera + densidade/lastro
cargo run --release --bin chat -- --modelo training/wikipedia_v11.gguf --shards training/spills/v11  # chat interativo (só inferência)
cargo run --release --bin chat -- --modelo training/wikipedia_v11.gguf --shards training/spills/v11 --instruct gemma4:e2b-it-qat  # híbrido: AMADEUS dá contexto, instruct responde
cargo run --release --bin mede_fase0 -- --wiki-dir ... --gguf ...  # PPL held-out
cargo run --release --bin train_iterative            # treino iterativo
cargo run --release --bin test_compiler              # decompõe frase em Token7
cargo run --release --bin ollama_ls                  # modelos .gguf do Ollama
cargo run --release --bin agnes_train                # LLM pedagoga (API key)
cargo run --release --bin harness_medicao            # afinidade, RAM/disco, sondas
cargo run --release --bin mede_compiler              # origem/raiz, round-trip, vizinhança
cargo run --release --bin mede_cubo                  # custo do CUBO
cargo run --release --bin controle_ngram             # controle n-gram
# `baseline_transformer` (custo transformer) é histórico da branch `transformer-orfao`, ausente na auditoria de 2026-12-21
cargo run --release --bin diagnose_chave             # diagnóstico da chave canônica
cargo run --release --bin mede_contexto              # acerto de contexto do CUBO por ordem
AMADEUS_DIAG=1 cargo run --release --bin gerar -- "prompt"  # + bigramas, posição e modo SNN
cargo run --release --bin gerar -- --ctx 1.0 "prompt"       # SNN condicionada ao contexto
```

```bash
cargo test --release
cargo test --release --test gguf_characterization
cargo test --release --test gguf_roundtrip
cargo test --release --test shard_parity
cargo test --release --test shard_generation
```

Treino: PCFG (~9K tokens/iteração) + corpus Wikipédia + compilador morfológico.
**Nenhum texto entra no modelo** — a gramática só vê `Vec<Token7>`.

## 12. Lacunas conhecidas

| Lacuna | Impacto | Onde |
|---|---|---|
| Transformer órfão | ~1,1 mil linhas sem binário (movido) | branch histórica `transformer-orfao`, ausente na auditoria de 2026-12-21 |
| `underworld/` é só seed | 40 palavras + colisão de ids 1–5 entre arquivos | `underworld/lingua/raizes/`, `FASE3_HIGIENE.md` §1 |
| Regência exata | heuristicamente estrutural hoje | `syntax.rs` (pretende tabela lexical) |
| Agente da passiva com grafia `por` | heurística verbo+prep+nome | `syntax.rs` |
| Mesóclise completa | só marca o subtipo; não gera nova forma | `compiler.rs::subtype_of` |
| Inventário menor que o uso real | 43,7% opacos no corpus embutido (2026-11-05) | `morph_vocab.rs` |
| Spill só após pico de RAM | OOM com 2 processos simultâneos | `shard.rs` |
| Generalização de contexto | geração acerta 11,15%, contra 81,3% em n-gramas do corpus (em amostra) | `docs/DESCOBERTAS.md` §7, `docs/EXPERIMENTO_V12.md` |
| A taxa de 11% mede a consulta, não a saída | no modo SNN o CUBO é descartado em 98% dos tokens | `docs/EXPERIMENTO_CASOS.md` §Resultado 4 |
| Bigramas gerados quase não existem no corpus | 0,3% a 1,1% no modo padrão; 16% a 22% na cascata e em duas fases | `docs/EXPERIMENTO_CASOS.md` §Resultado 3 |
| `--dois-fases` sozinho é ignorado | só vale com `--sem-snn` | `src/bin/gerar.rs`, `docs/ARQUITETURA.md` §6 |
| `--ctx 1.0` é candidato, não padrão | melhor aderência ao corpus e lastro, mas falta avaliação subjetiva | `docs/EXPERIMENTO_SNN_CTX.md` |

## 13. Histórico (resumo, sem repetir os textos antigos)

- **v5.1:** léxico ~10K, CUBO 174K contextos, T2/T3, GRAPH, inferência ~400
  tok/s, arquivo ~7 MB.
- **v6 / v6.3:** HMM + corpus misto Wikipédia/narrativo (510.291 tokens),
  SNN 7 outputs (82,8% top-1), GRAPH PPMI, CUBO hierárquico 4 níveis, HMM
  balanceado, early stopping. Números da época em `ARCHITECTURE.md` (v6.3).
- **2026-09-12 a 2026-09-14:** benchmarks históricos (ver seções arquivadas).
- **2026-09-28:** remoção do caminho transformer (pesos aleatórios +
  não-conversa), sharding (3,6 GB → 1,0 GB), correção de não-determinismo na
  amostragem (ordenação por lexema), 19 testes de artefato adicionados.
- **Outubro–Novembro de 2026:** `CtxTable` dois níveis, `semantics.rs`
  (relações + figuras), `phonetics.rs`, `phonetic: u8` + `semantic: u16` no
  `Token7` (20 B), packing u128 com `phonetic`/`semantic` nos bits livres,
  `SYN_CLITICO=15` e `SUBTYPE_CLITICO=7`, compilador unificado
  (`train_wikipedia`/`train_iterative` sem `SimpleCompiler` local).
- **2026-11-15 (pós-v11):** descoberta de que a chave do CUBO não era
  reproduzida na inferência. `completar_features`, `id_morph_form` e
  `enriquecer_seed` reconstroem as dimensões; `AMADEUS_DIM_MASK` permite
  treinar com uma chave reproduzível. Acerto de contexto na geração:
  0,10% (v10) → 11,15% (v11, `0x13`). Unidade de contexto do treino e
  morfologia canônica foram testadas e descartadas (10,89% e 11,57%).
  O v12 (`0x11`, sem MORPH) foi treinado e deu 11,37%, sem ganho sobre o
  v11; a morfologia também não era o gargalo.
- **2026-11-15 (experimento de casos):** a falha está na ordem 2 (95% em
  ordem 1, 3% em ordem 2) e já na primeira transição. Os bigramas gerados
  quase não existem no corpus (0,3% no v11). O modo SNN descarta a previsão
  do CUBO em 98% dos tokens; a cascata usa o contexto e sobe para 16% a
  20% de bigramas do corpus. Ver `docs/EXPERIMENTO_CASOS.md`.
- **2026-11-15 (SNN condicionada ao contexto):** produto de especialistas
  entre a distribuição do CUBO e o score coeso (`--ctx W`). Com
  `--ctx 1.0` os bigramas de corpus vão a 38,2% (v11) e 45,6% (v12), e as
  palavras raras por sequência caem de 24 para menos de 1. A hipótese de
  promover a cascata a padrão foi rejeitada por dominância. O padrão segue
  `w = 0` até a avaliação subjetiva (`docs/EXPERIMENTO_SNN_CTX.md`).

## 14. Estrutura de diretórios

```text
underworld/                  # seed (40 palavras; ver FASE3_HIGIENE §1)
  lingua/raizes/             # CSV: substantivos, verbos, adjetivos, …
  lingua/morfologia/         # flexoes, sufixos, composicao
  lingua/sintaxe/            # termos, acessorios, oracoes, relacoes
src/amadeus_m/               # AMADEUS-M (compiler, token7, hypercube, …)
src/bin/                     # binários (ver seção 11)
src/quant/                   # GGUF (compartilhado com o AMADEUS-M)
src/tensor/                  # ops tensoriais (compartilhado com o AMADEUS-M)
# src/model/, src/layers/, src/sampler/, src/tokenizer/, src/main.rs:
# transformer histórico, registrado na branch `transformer-orfao` da Fase 3
tests/                       # gguf_*, shard_*, chave_canonica, grammar_load
```

## 15. Mapa dos documentos

O repositório tem três camadas de leitura: visão geral (este README), mapa
técnico (`docs/ARQUITETURA.md`) e registro experimental (o restante de
`docs/` e o paper). A tabela abaixo diz o que cada arquivo contém e quando
consultá-lo.

### 15.1 Entrada

| Documento | Conteúdo | Quando ler |
|---|---|---|
| `README.md` | visão geral, Token7, packing, medições, binários, lacunas e este mapa | primeiro contato |
| `docs/ARQUITETURA.md` | mapa do código por módulo, fluxo de treino/inferência, formatos GGUF/shard, variáveis de ambiente | antes de mexer no código |
| `docs/DESCOBERTAS.md` | achados medidos das Fases 0 a 7 e a descoberta da chave do CUBO (2026-11-15) | para saber o que já foi provado ou descartado |
| `docs/SINTESE_APLICACOES.md` | leitura do repositório por módulos e aplicações de ponta a ponta | para escolher onde contribuir |
| `paper/memory_you_need_more_this.tex` | artigo de posição em português, 32 páginas, com a AMADEUS como estudo de caso | para o argumento científico |
| `paper/memory_you_need_more_this.pdf` | versão compilada do artigo | leitura sem LaTeX |
| referências inline nos `.tex` | bibliografia do artigo | edição do paper; não há `paper/refs.bib` no estado auditado |
| `paper/Makefile` | compilação do PDF (`make`, `make clean`) | ao editar o artigo |

### 15.2 Planejamento e registro

| Documento | Conteúdo |
|---|---|
| `docs/PLANO_FASES.md` | pauta persistente das fases, critérios de fechamento e itens descartados |
| `docs/REGISTRO_2026-11-07.md` | registro total da sessão de 2026-11-07, modelos da época e veredito gerencial |
| `docs/RELATO_SAIDAS.md` | saídas verbatim da geração, características observáveis e causa no código |
| `docs/TODO_lambda.md` | investigação do colapso de `lambda` no EM, causa confirmada e correção; nome histórico, não TODO aberto |
| `docs/REPRODUTIBILIDADE.md` | manifesto de artefatos, hashes disponíveis, comandos, métricas e limites | antes de reproduzir ou comparar números |
| `docs/PROTOCOLO_AVALIACAO_CEGA.md` | protocolo para decidir `--ctx 1.0` e SNN+fatorado sem viés de modo | antes de trocar qualquer padrão |

### 15.3 Fases e resultados

| Documento | Conteúdo |
|---|---|
| `docs/FASE0_MEDICOES.md` | protocolo de PPL held-out, `pack8d_masked` e ablação das dimensões |
| `docs/FASE1_RESULTADOS.md` | poda, unigram linear, lex de 24 bits e correções de base |
| `docs/FASE3_HIGIENE.md` | alinhamento entre documentação e código, regressões travadas |
| `docs/FASE5_OTIMIZACOES.md` | KN modificado, subword, PPL por palavra e controle sem subword |
| `docs/FASE7_QUALIDADE.md` | filtro de DF, v9, limpeza dos IDs Carolina e qualidade da geração |
| `docs/BANDAS_PRODUCAO.md` | lambdas por faixa estimados em held-out e persistidos no GGUF |
| `docs/PESOS_FAIXA.md` | modelo de pesos por faixa de contagem |
| `docs/GAINS_ESCALARES.md` | varredura dos ganhos escalares do tratado e matriz de geração |
| `docs/RETREINO_14M_V5.md` | re-treino de 14M tokens do v5 e re-medição de prompt/top-1000 |
| `docs/EXPERIMENTO_V12.md` | v12 concluído: chave sem MORPH deu 11,37% na geração, hipótese rejeitada |
| `docs/EXPERIMENTO_CASOS.md` | onde a geração perde o contexto: por ordem, posição, modo e caso; SNN descarta o CUBO |
| `docs/EXPERIMENTO_SNN_CTX.md` | SNN condicionada ao contexto: produto de especialistas, grade de pesos, lastro e decisão |

### 15.4 Experimentos negativos

| Documento | Conteúdo |
|---|---|
| `docs/KN_NEGATIVO.md` | desconto KN absoluto (`D=0,5`): piora a PPL |
| `docs/KN_MOD.md` | KN modificado de Chen & Goodman: piora a PPL |
| `docs/KN_CONTINUACAO.md` | KN por continuação: piora a PPL |

Os três estão resumidos na tabela de resultados negativos do paper e na
seção 7 de `docs/DESCOBERTAS.md`.

### 15.5 Corpus, morfologia e narrativa

| Documento | Conteúdo |
|---|---|
| `docs/RESAMPLE_UNIFORME.md` | resample uniforme do dump, remoção do viés alfabético e re-treino |
| `docs/NARRATIVA_CAROLINA.md` | corpus Carolina, limpeza, narrativa pub e split por artigo |
| `docs/MORFESSOR.md` | indução de raízes com Morfessor e efeito no léxico/PPL |
| `docs/PESQUISA_MORFOLOGIA_KN.md` | pesquisa de morfologia induzida e KN por continuação |
| `tools/resample_dump.py` | resample e limpeza do dump da Wikipédia |
| `tools/carolina_load.py` | carga e limpeza do corpus Carolina |

### 15.6 Teoria e diagramas

| Documento | Conteúdo |
|---|---|
| `docs/TRATADO_MATEMATICO.md` | matemática do pipeline, literatura de referência e propostas escalares |
| `docs/DIAGRAMAS.md` | diagramas de tokenização, memória, geração e UML, com versão Mermaid |
| `docs/diagramas/gerar_svg.py` | gerador dos SVGs/PNGs usados no paper |
| `docs/diagramas/01-token7.*` | bits do Token7 e do packing |
| `docs/diagramas/02-memoria.*` | compressão e hierarquia de memória |
| `docs/diagramas/03-geracao.*` | fluxo de geração |
| `docs/diagramas/04-uml.*` | estrutura de classes |

### 15.7 Código, testes e artefatos

| Caminho | Conteúdo |
|---|---|
| `src/amadeus_m/` | núcleo: `compiler`, `token7`, `hypercube`, `ctx_table`, `shard`, `hierarchical`, `syntax`, `semantics`, `triple_grammar`, SNN |
| `src/bin/` | binários de treino, geração, medição e diagnóstico (seção 11) |
| `src/quant/`, `src/tensor/` | GGUF e operações tensoriais compartilhadas |
| `tests/` | 16 arquivos de integração; contagem estática de 91 testes anotados em `tests/` e 59 em `src/`, total 150, em 2026-12-22 |
| `training/` | GGUFs, `.bin` e shards (fora do git); v11 é o modelo medido, v12 é experimental |
| `underworld/` | seed linguística de 40 palavras usada pelo modelo-demo PCFG |
| `data/morfessor_roots.txt` | 1.074 raízes extras usadas no treino e no prompt |

### 15.8 Ordem de leitura sugerida

1. Este README, seções 1 a 10.
2. `docs/ARQUITETURA.md`, para localizar cada peça no código.
3. `docs/DESCOBERTAS.md`, para os números e o que já falhou.
4. `paper/memory_you_need_more_this.pdf`, para a posição e o protocolo.
5. O documento de fase correspondente ao ponto que se quer reproduzir.

## 16. Licença

MIT — faz o que quiser.

```text
     🦀  +  🧮  +  ☕  =  🤖  (só números, zero texto)
```

Feito com carinho como parte do ecossistema Mizu OS.
