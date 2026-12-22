# Arquitetura do AMADEUS-M (mapa completo, 2026-11-12)

> Este é o mapa de leitura do código. Números são medidos e apontam para o
> documento de origem; quando um valor é histórico, está marcado. O README
> continua sendo a visão geral narrativa; `docs/DIAGRAMAS.md` tem os
> diagramas; `docs/DESCOBERTAS.md` consolida os achados experimentais.

## 1. Em uma frase

AMADEUS-M é um motor de linguagem **CPU-only, em Rust**, que troca a rede
neural densa por **tabelas de contexto esparsas** (`HyperCube`), um
**compilador morfológico** determinístico (`Token7`) e uma **camada de
amostragem** com concordância (T2/T3) e uma rede spiking (SNN). Não há
retropropagação no caminho principal; o treino é contagem + interpolação +
EM + STDP local.

Dois artefatos representam o estado atual:

| Artefato | Tamanho | Como nasce | Papel |
|---|---:|---|---|
| `underworld.gguf` | 230 KB | `gen_underworld_gguf` (500 sequências PCFG) | modelo-demo mínimo, smoke test |
| `training/wikipedia_v9.gguf` + `training/spills/v9` (68 shards) | 1,2 GB + 736 MB | `train_wikipedia` com corpus limpo e `AMADEUS_MIN_DF=3` | modelo de produção da Fase 7 |
| `training/wikipedia_v10.gguf` + `training/spills/v10` (68 shards) | 1,2 GB + 758 MB | mesma receita do v9 com Fase 12 e spill por prefixo | base da descoberta de chave |
| `training/wikipedia_v11.gguf` + `training/spills/v11` (58 shards) | 1,2 GB + 662 MB | `AMADEUS_DIM_MASK=0x13` | chave reproduzível na inferência |
| `training/wikipedia_v12.gguf` + `training/spills/v12` (56 shards) | 1,2 GB + 642 MB | `AMADEUS_DIM_MASK=0x11` | experimento sem `MORPH`; sem ganho na geração |

A tabela acima descreve os artefatos originais medidos. Os v11 e v12
regenerados em 2026-12-22 têm outros tamanhos e contagens de shards,
registrados com hashes em `docs/MANIFESTO_ARTEFATOS_REGENERADOS.json`.

## 2. Camadas

```mermaid
flowchart TD
    subgraph C["1. Corpus"]
        C1["textos .txt<br/>wikipedia, Carolina, narrativa"]
        C2["limpeza + idioma + split por artigo<br/>90/10, hash FNV-1a"]
        C3["filtro de document frequency<br/>AMADEUS_MIN_DF (opt-in)"]
        C1 --> C2 --> C3
    end
    subgraph T["2. Texto → Token7"]
        T1["Compiler::tokenize<br/>palavras, hífen, dígitos, pontuação"]
        T2["raiz + morfologia + colisão<br/>lex = raiz, morph = flexão"]
        T3["subword opt-in<br/>AMADEUS_SUBWORD=1"]
        T4["assign_dependencies<br/>syn_off/syn_func + clause depth"]
        T1 --> T2 --> T3 --> T4
    end
    subgraph M["3. Modelo"]
        M1["HierarchicalCubo<br/>clause 9 · sentence 4 · paragraph 64 · text 4"]
        M2["HyperCube<br/>contexto u128 → distribuição de lex"]
        M3["T2/T3<br/>concordância e seleção lexical"]
        M4["FactoredCube<br/>3 visões: lex, cls, mix"]
        M5["GRAPH<br/>random indexing + SVD"]
        M6["SNN<br/>7 classes POS + STDP"]
    end
    subgraph G["4. Geração"]
        G1["seed compilado pelo léxico do GGUF"]
        G2["amostragem + refinamento + coesão"]
        G3["decompile com frases encadeadas"]
        G1 --> G2 --> G3
    end
    subgraph P["5. Persistência"]
        P1["GGUF v3<br/>format_version 6, lê v5"]
        P2["CUBO blob v2"]
        P3["shard .cuboshard v3 (lê v2)"]
        P1 --- P2 --- P3
    end
    C3 --> T1
    T4 --> M1
    M1 --> M2
    M2 --> M3
    M2 --> M4
    M5 --> M6
    M1 --> G1
    M6 --> G2
    G3 --> P1
```

## 3. Mapa de módulos

### 3.1 Núcleo do modelo (caminho de produção)

| Módulo | Responsabilidade | Entra no GGUF? |
|---|---|---|
| `token7.rs` | `Token7` de 20 B, bitfield `morph`, constantes de classe/função | não (formato) |
| `compiler.rs` | texto → `Vec<Token7>`; raiz, flexão, colisão, subword, grafos | léxico + raízes |
| `morph_vocab.rs` | inventário embutido (84 prefixos, 217 sufixos, 521 raízes) + raízes extra | não |
| `syntax.rs` | `assign_dependencies`: head, sujeito/OD/OI, agente da passiva, clíticos | não |
| `hierarchical.rs` | 4 CUBOs (oração/sentença/parágrafo/texto), resumos e geração top-down | sim |
| `hypercube.rs` | `HyperCube`, `pack8d` (128 bits), interpolação, top-p, KN | sim |
| `ctx_table.rs` | índice quente + arena de `Candidate` (6 B) | via CUBO blob |
| `shard.rs` | `.cuboshard` v3/v2, mmap, spill | arquivos à parte |
| `factored.rs` | 3 visões fatoradas (lex, cls, mix) e amostragem em duas fases | sim (se treinado) |
| `triple_grammar.rs` | orquestra CUBO + T2 + T3 + SNN + GRAPH + save/load GGUF | sim |
| `snn.rs` | rede spiking (LIF), `MorphEncoding`, STDP, inferência | sim |
| `semantics.rs` / `phonetics.rs` | assinatura semântica (u32) e classe fonética (u8) do token | indireto (bits) |
| `document_freq.rs` | contagem/filtro de DF por documento | não (corpus) |

### 3.2 Persistência e avaliação

| Módulo/binário | Papel |
|---|---|
| `quant/gguf.rs` | leitor/escritor GGUF (header v3, tensores F32) |
| `compact.rs` | tipos compactos históricos da tabela |
| `dual_loader.rs`, `embedding_compressor.rs` | importar embeddings de GGUF externo para GRAPH |
| `train_wikipedia` | pipeline de treino completo (Fases 1–12) |
| `gerar` | geração, métricas de densidade/lastro, `--continuar`, `--top-p` |
| `chat` | conversa interativa (histórico em memória, só inferência; nunca treina/salva) |
| `mede_fase0` | PPL held-out no clone controlado, ablações, fumaça |
| `mede_contexto` | acerto de contexto do CUBO `clause` por ordem, em n-gramas do corpus |
| `gerar` (com `AMADEUS_DIAG=1`) | taxa por ordem, bigramas gerados vs corpus, controle e aderência do modo SNN |
| `gen_underworld_gguf` | modelo-demo PCFG (`underworld.gguf`) |
| `tests/` | GGUF roundtrip/characterization, shard parity/generation, chave canônica, DF, persistência pós-treino |

### 3.3 Camada experimental / pedagógica

`affect`, `intent`, `habit`, `recall`, `synthesis`, `sediment`, `model`,
`teacher`, `pedagogy`, `consciousness`, `agnes`, `underworld`, `multicode`,
`collatz`, `constitution`, `friction`, `pcfg`, `hmm`, `rhetoric`,
`self_play`, `hako`. **Não participam da PPL do CUBO** (README §10). `pcfg`
é usado para gerar o corpus sintético do `underworld.gguf`; `self_play`
alimenta a Fase 11 do treino; a Fase 12 re-salva o artefato com o estado
final. `hako` emite a DSL Hako (que transpila para Rust) a partir do IR de
kernels; a saída é validada pelo compilador Hako.

## 4. Corpus e compilação

### 4.1 Entrada e split

`train_wikipedia` lê `--wiki-dir` e `--narrative-dir`, limpa Gutenberg,
filtra português e separa **por artigo** (FNV-1a seed 42, 10% held-out).
O held-out **nunca** entra em `grammar.train`; ele só estima as lambdas por
faixa (Fase 7.5) e serve de referência no `mede_fase0`. O teto
`--max-tokens` vale para a compilação, para a GRAPH e para o laço de
treino da Fase 4.

### 4.2 Filtro de document frequency (Fase 7)

`document_freq.rs` conta em quantos **documentos** cada palavra aparece
(repetição no mesmo documento conta 1) e remove as que ficam abaixo de
`AMADEUS_MIN_DF` antes do Morfessor. Só documentos de treino são filtrados.

Medido no corpus (6.024 documentos, 206.380 tipos): `df < 3` remove 68,8%
dos tipos pagando 4,3% dos tokens. O v9 usa `df ≥ 3`.

### 4.3 `Compiler::compile`

1. `tokenize`: letras/números formam palavras; hífen interno mantém a
   palavra unida (`guarda-chuva`); `'` separa; pontuação vira token.
2. Se a forma já está no léxico, reutiliza `(id, morph, class, style)`.
3. Se não, decompõe em prefixo + raiz + sufixo **só se a raiz for
   conhecida**; senão registra a palavra inteira como raiz opaca.
4. **Invariante de descompilação**: `(id, morph)` → uma única forma. Em
   colisão, a palavra vira a própria raiz (separa `o`/`e`, `do`/`de`).
5. `AMADEUS_SUBWORD=1`: palavra opaca decomponível vira k tokens; as
   partes seguintes recebem `SUB_MORPH_CONT` (bit 15) e são coladas na
   descompilação.
6. Preenche `graph` (random indexing), `orth`, `phonetic`, `semantic` e
   `style` (figuras de linguagem; antítese em janela de 6).

O prompt do `gerar` **não** usa esse `Compiler`: como o inventário não é
persistido, ele monta um `Lexico` a partir de `form_to_id`/`lex_forms` do
GGUF (e usa o mesmo fallback subword/prefixal). OOV vira `<unk>` com
classe estimada.

## 5. Modelo

### 5.1 `pack8d` e a chave canônica

Cada token do histórico vira 128 bits:

```text
LEX_HASH(16) | MORPH(16) | SYN_BIN(4) | SYN_FUNC(4) | PUNCT(4) |
STYLE(8) | CLAUSE(4) | ORTH(8) || GRAPH(32) | PHONETIC(8) |
SEMANTIC(16) | LIVRE(8)
```

`chave()` reduz para `u64` canônico. A chave não mudou de tamanho quando
`phonetic`/`semantic` entraram: usaram bits livres.

**A chave precisa ser reproduzível na inferência.** No treino,
`assign_dependencies` vê a frase inteira (inclusive o futuro) e o
`Compiler` preenche graph/orth/phonetic/semantic/style. Na geração
histórica, `Token7::new` deixava essas dimensões zeradas e a sintaxe era
recalculada só sobre o histórico. Resultado medido no v10: **0,10%** das
consultas de geração acertavam contexto (3/2.893); o resto caía no
unigram. Mitigações:

- `compiler::completar_features` + `TripleGrammar::id_morph_form` /
  `completar_token` / `enriquecer_seed` reconstroem as dimensões a partir
  da forma e do GRAPH. Em n-gramas do corpus, 0,2% → 2,8%.
- `AMADEUS_DIM_MASK` treina com uma chave restrita ao que a inferência
  reproduz; a máscara vai no GGUF em `amadeus.dim_mask`. `0x13` =
  LEX|MORPH|PUNCT. O v11 usa essa máscara.
- `gerar` imprime `contexto: hits/lookups`. Sem isso, memória inacessível
  e ausência de memória produzem o mesmo texto.
- V11 medido: n-gramas do corpus 81,3% (n=1 97,4%, n=2 83,7%, n=3 61,5%;
  em amostra) e geração real **11,15%**. Reproduzir a unidade de contexto
  do treino (`[resumo, tokens da oração]`) deu **10,89%**, sem ganho.
- V12 (`0x11`, sem `MORPH`): n-gramas 84,8% (n=1 99,3%, n=2 87,9%,
  n=3 65,9%) e geração **11,37%**. A morfologia não explica a lacuna.
  Resta a divergência da sequência gerada. Ver `docs/EXPERIMENTO_V12.md`.

### 5.2 `HyperCube`

`contexto → distribuição do próximo lex`. Componentes:

- `CtxTable` em RAM (índice `u32` + `Slot` 20 B + `Candidate` 6 B;
  ~50 B/contexto medido) ou `ShardStore` em disco via mmap.
- `unigram`, `lambda` por ordem, `unigram_weight`; interpolação
  Jelinek–Mercer.
- **Poda de treino**: `MIN_SUPPORT=500` reduz o peso de ordens de
  contexto único; `MIN_CAND=2.0` remove candidatos hapax. Ambos são
  configuráveis por ambiente (ver §9).
- Opções de pesquisa: `kn_discount` / `kn_discounts`, `lambdas_by_band`,
  `dim_mask`, `freeze_lambda`, `top_p`.
- **Contadores de consulta**: `lookups`/`hits` e, por ordem de contexto,
  `lookups_ordem`/`hits_ordem` (índice = `ctx.len()`, ordem fora do vetor
  soma só no total). `registrar_hit` mantém a invariante, testada em
  `tests/contadores_ordem.rs`.

### 5.3 Hierarquia de 4 níveis

`HierarchicalCubo` treina quatro cubos independentes e liga os resumos:

| Nível | Ordem | Prevê | Resumo |
|---|---:|---|---|
| `text` | 4 | resumo do parágrafo | — |
| `paragraph` | 64 | resumo da sentença | sobe para `text` |
| `sentence` | 4 | resumo da oração | sobe para `paragraph` |
| `clause` | 9 | próximo token | sobe para `sentence` |

Cada oração é treinada como `[resumo, tokens...]`; a geração desce
`text → paragraph → sentence → clause` e sobe os resumos quando a
pontuação fecha a unidade. Isso dá coerência de longo alcance sem um
contexto de 128 bits gigante.

### 5.4 T2 / T3

- **T2** (concordância): `(head.morph, head.style, curr_class)` →
  `(morph, style)`; T2+ interpola avô (0,4) e head (0,6).
- **T3** (seleção lexical): cascata de 5 níveis
  `(morph, syn_func, style)` → `(cls, syn_func, style)` → `(cls, syn_func)`
  → `(cls, style)` → `cls`; fallback final é o candidato do CUBO.
- A amostragem coesa (`sample_cohesive`) combina coesão de tópico e
  frequência; a SNN repondera a classe.

### 5.5 Fatorado (Fase 2)

`FactoredCube` mantém 3 `HyperCube` com máscaras de dimensão:

| Visão | Ordem | Máscara | Papel |
|---|---:|---|---|
| `lex` | 4 | `DIM_LEX` | forma pura |
| `cls` | 4 | `DIM_MORPH` | classe/morfologia |
| `mix` | 4 | `DIM_LEX \| DIM_MORPH` | mistura |

Pesos são treinados em held-out (`em_train_weights_heldout`) e usados na
geração em duas fases (`generate_two_phase`). O fatorado é treinado
automaticamente dentro de `TripleGrammar::train` e persistido como três
blobs GGUF.

### 5.6 SNN e GRAPH

- **GRAPH**: co-ocorrência → SVD → assinatura de 32 bits por lexema;
  similaridade por Hamming (`HAMMING_THRESHOLD=0.75`).
- **SNN**: LIF com 7 saídas (classes POS), `MorphEncoding` em spikes,
  treino STDP iterativo; `build_snn` a partir das tabelas T2/T3.
  Medido em held-out por artigo: **73,06% top-1 vs 36,42%** da classe
  majoritária (Fase 0). A SNN **não entra na PPL**; ela só influencia a
  geração (`generate_with_snn`).
- **A SNN reamostra o lexema.** Em `generate_with_snn` o CUBO prevê
  `cubo_lex`, `refine_token` deriva features e `sample_cohesive` escolhe o
  lexema final por features + tópico + sufixo + frequência, **sem o
  contexto de palavras**. Medido: o lexema final coincide com o previsto
  pelo CUBO em **1,4%** (v11) e **1,7%** (v12) dos tokens. Ver
  `docs/EXPERIMENTO_CASOS.md`.
- **Condicionamento opcional ao contexto.** `sample_cohesive_ctx` faz
  produto de especialistas `P(w) ∝ P_ctx(w)^w · P_coeso(w)^(1-w)`.
  `w = 0` reproduz o comportamento antigo; `w = 1` deixa o contexto
  ordenar dentro do suporte coeso. Medido com `--ctx 1.0`: bigramas de
  corpus sobem de 0,4% para 38,2% (v11) e de 2,0% para 45,6% (v12). Ver
  `docs/EXPERIMENTO_SNN_CTX.md`.

## 6. Geração

`gerar` tem três caminhos, escolhidos nesta ordem:

```mermaid
flowchart TD
    A["prompt"] --> B["Lexico::do_modelo<br/>form_to_id → ids do GGUF"]
    B --> C{"SNN no GGUF e !--sem-snn?"}
    C -- sim --> D["generate_with_snn"]
    C -- não --> E{"--dois-fases?"}
    E -- sim --> F["generate_two_phase"]
    E -- não --> G["generate (cascata)"]
    D --> H["--continuar? retoma no ponto<br/>até n tokens / 12 voltas"]
    F --> H
    G --> H
    H --> I["decompile: frases encadeadas<br/>subword cola só forma existente"]
```

- **default** = SNN + coesão. A saída tem **0,4% a 2,0%** de bigramas
  presentes no corpus e o CUBO é consultado, mas a previsão é descartada
  em 98% dos tokens (ver §5.6). Com `--ctx W` (ou `AMADEUS_SNN_CTX=W`) o
  contexto entra no produto de especialistas; `W = 1,0` é o melhor valor
  medido (38,2% a 45,6% de bigramas), mas o padrão continua `W = 0` até
  haver avaliação subjetiva.
- **`--snn-fatorado`** (`AMADEUS_SNN_FATORADO=1`): no modo SNN usa o cubo
  fatorado como contexto do produto de especialistas (peso 1). Medido no
  v11 (1 prompt × 2 repetições): ordem 2 de 6,8% para **50,6%** e cauda
  rara de ~20 para 0–1 por sequência. Positivo no critério objetivo, mas
  ainda não é padrão (avaliação subjetiva pendente).
- **cascata (`--sem-snn`)** = `hier.generate`; é o único modo em que o
  lexema vem do CUBO. Sobe para **16% a 20%** de bigramas do corpus; no
  v12 o acerto de contexto chega a 26,2% (contra 3,8% do v11).
- **`--dois-fases`** = fatorado; só é alcançado com `--sem-snn` (sozinho é
  ignorado). Não consulta o CUBO `clause` e tem a maior aderência ao
  corpus (**22,2%** de bigramas), mas a geração sem SNN degenera em
  repetição em outros prompts (Fase 7 §8); fica opt-in.
- **`--continuar`**: a geração para no primeiro `lex == 0`; o flag retoma
  com o histórico atual, injetando um ponto se o sampler não avançar.
- **`--top-p P`** (nucleus): corta a cauda de candidatos; reduz a
  densidade de 1,11 → 1,05 (p=0,9) → 1,02 (p=0,7), mas **não** reduz a
  fração de palavras raras. Opt-in, default 0.
- **Subword**: `AMADEUS_SUBWORD=1` no treino e na geração; partes de
  continuação só colam se a forma concatenada existir no GGUF.
- **Determinismo**: mesmo `--seed` → mesma saída entre processos. Para
  isso, três pontos que varriam `HashMap` foram ordenados (ver
  `reproducibilidade_tests`).

## 7. Treino (`train_wikipedia`)

```mermaid
flowchart LR
    F1["1 Coleta + split"] --> F3["3 Compila tokens"]
    F3 --> F4["4 TripleGrammar::train<br/>CUBO 4 níveis + T2/T3 + fatorado"]
    F4 --> F5["5 GRAPH SVD"]
    F5 --> F7["7 Geração de amostra + build SNN"]
    F7 --> F75["7.5 Lambdas por faixa em held-out"]
    F75 --> F8["8 Salva .bin + .gguf"]
    F8 --> F9["9–10 SNN STDP (não re-salva)"]
    F9 --> F11["11 Self-play (não re-salva)"]
```

Parâmetros de ambiente relevantes: `AMADEUS_MIN_DF`, `AMADEUS_SUBWORD`,
`AMADEUS_EXTRA_ROOTS`, `AMADEUS_SPILL_THRESHOLD` (default 2.000.000
contextos por flush), `AMADEUS_MIN_SUPPORT` (500), `AMADEUS_MIN_CAND`
(2,0). O `load_gguf` migra o CUBO `clause` para shards quando há
≥ 1.000.000 contextos (`SPILL_MIN_CTX`).

> **Nota honesta (corrigida):** as fases 9–11 retreinam SNN/gramática
> depois do `save_gguf`. A Fase 12 re-salva `.bin` e `.gguf` com o estado
> pós-self-play. GGUFs de produção anteriores (v9 e anteriores) foram
> gerados antes da correção e não contêm o self-play final.

## 8. Persistência

### 8.1 GGUF

Header GGUF v3; metadata `general.architecture = "amadeus"` e
`amadeus.format_version = 6` nos arquivos novos. Arquivos v5 continuam
lidos com a semântica histórica. Tensores em F32; cada seção é alinhada
a 4 bytes. Contrato completo, migração e limites em
`docs/FORMATO_PERSISTENCIA.md`.

| Seção | Conteúdo |
|---|---|
| `lexicon.forms` | registros numéricos id, morph, classe e estilo. As formas textuais vão nos KV `amadeus.lexicon.forms`, canônica por id, e `amadeus.lexicon.all` |
| `amadeus.lexicon.all` (KV) | todas as formas `forma\tid\tmorph`, ordenadas |
| `lexicon.roots`, `graph.data`, `lex_to_class.data` | raízes, GRAPH, classe |
| `t2.head/gparent/class` | tabelas de concordância |
| `t3.exact/css/cs/cst/class` | cascata lexical |
| `cubo.{clause,sentence,paragraph,text}.blob` | CUBOs hierárquicos |
| `factored.{lex,cls,mix}.blob` | visões fatoradas (opcional) |
| `snn.{synapses_ih,synapses_ho,output_labels}` | SNN (opcional) |

### 8.2 CUBO blob e shard

- **CUBO blob v2**: versão, tabela de contextos `(ctx u64, sum f32,
  candidatos (lex, cnt))`, unigram, lambdas e, opcionalmente, as bandas.
- **Shard v3**: `AMDSHRD3`, candidatos `(lex u32, cnt u16)`; **v2** ainda
  é lido e convertido para `scratch` na primeira consulta.
- **v9**: 68 shards (736 MB) + GGUF 1,2 GB; `SPILL_MIN_CTX = 1.000.000`.
- **v10**: 68 shards canônicos, 34.006.477 contextos clause; geração acerta
  0,10% das consultas (chave do treino não reproduzida).
- **v11**: 58 shards, 29.003.769 contextos; `dim_mask=0x13`; geração acerta
  11,15%. Menos shards porque a máscara funde contextos que diferiam em
  dimensões descartadas.
- **v12**: 56 shards, 28.002.830 contextos; `dim_mask=0x11` (sem `MORPH`);
  geração acerta 11,37%. Experimento concluído, sem ganho material.
- **Prefixos**: só `clause` grava `NNNNN.cuboshard`; sentence,
  paragraph e text gravam `sentence_NNNNN.cuboshard` etc. Assim dois
  níveis não truncam o mmap um do outro (SIGBUS). O load padrão religa
  só o clause. Os prefixados só religam por opt-in
  (`hier_shards_opt_in` ou `attach_hier_shards`), porque reativar esses
  contextos muda a geração em cascata.
- **`pending` no save**: o blob grava `table + pending`; sem isso os
  contextos ainda não descarregados se perdiam. Chave presente nos dois
  grava só o registro do pending, que é o que o leitor manteria.

## 9. Variáveis de ambiente

| Variável | Default | Efeito |
|---|---:|---|
| `AMADEUS_SUBWORD` | desligado | subword opt-in no treino e no prompt |
| `AMADEUS_MIN_DF` | 0 | filtra palavras com DF < N no corpus de treino |
| `AMADEUS_MIN_SUPPORT` | 500 | peso cheio só para contexto com suporte ≥ N |
| `AMADEUS_MIN_CAND` | 2,0 | poda candidatos com contagem < N |
| `AMADEUS_SPILL_THRESHOLD` | 2.000.000 | contextos por flush no modo spill |
| `AMADEUS_DIM_MASK` | todas | dimensões da chave do `clause`; `0x13` = LEX\|MORPH\|PUNCT |
| `AMADEUS_KN_DISCOUNT` | 0,0 | desconto KN absoluto (0 = Jelinek–Mercer) |
| `AMADEUS_KN_MOD` | desligado | KN modificado (medido pior; ver KN_MOD.md) |
| `AMADEUS_KN_CONT` | desligado | usa contagens de continuação no KN |
| `AMADEUS_FREEZE_LAMBDA` | desligado | não estima lambdas no treino online |
| `AMADEUS_UNIGRAM_WEIGHT` | conforme o modelo | peso do unigram na interpolação |
| `AMADEUS_TEMP_BAND` | desligado | temperatura por faixa de contagem |
| `AMADEUS_EXTRA_ROOTS` | — | arquivo de raízes extra para o inventário |
| `AMADEUS_DIAG` | desligado | liga o diagnóstico de bigramas no `gerar` (corpus, posição, controle, modo SNN) |
| `AMADEUS_DIAG_CORPUS` | `training/wikipedia_resampled` | corpus do diagnóstico de bigramas |
| `AMADEUS_DIAG_ARQUIVOS` | 300 | arquivos lidos pelo diagnóstico de bigramas |
| `AMADEUS_SNN_CTX` | 0 | peso do contexto no modo SNN (0 a 1); equivalente a `gerar --ctx W` |
| `AMADEUS_SNN_FATORADO` | desligado | usa o cubo fatorado como contexto no modo SNN; equivalente a `gerar --snn-fatorado` |
| `AMADEUS_MORPH_CANONICO` | desligado | usa a morfologia canônica da forma em vez da amostrada pelo T2 (medido: não melhora o contexto) |
| `AMADEUS_RESTRITO` | desligado | decodificação restrita: só aceita transições do contexto de ordem 2 (`gerar --restrito`) |
| `AMADEUS_INSTRUCT` | desligado | modelo instruct do Ollama no `chat` (liga o modo híbrido) |
| `AMADEUS_FILTRO_RUIDO` | desligado | descarta sentenças dominadas por números/código/markup no treino (`corpus.rs`) |

## 10. Lacunas e dívida técnica

| Lacuna | Impacto | Onde |
|---|---|---|
| Produção anterior à Fase 12 | v9 e anteriores não contêm o self-play final | rodar treino com a Fase 12 |
| Números/códigos na geração | `q\d+`, ISBN, horas poluem a saída; filtro de corpus opt-in medido e **negativo** (IV 576→609), default desligado | corpus / amostragem |
| Markup residual | descartado na descompilação (`gerar`); ainda existe no corpus | `gerar.rs` / corpus |
| Subword não é default | PPL por palavra reconstruída pior (2567 vs 1433) | `compiler.rs` |
| Fatorado sem SNN degenera | `--dois-fases` puro não é utilizável; `--snn-fatorado` é o caminho combinado (preliminar) | `triple_grammar.rs` |
| `underworld/` é seed | 40 palavras + colisão de ids 1–5 | `underworld/` |
| Prompt OOV vira prefixo | `música` → `mús`, `brasileira` → `brasil`; agora o resgate é avisado no stderr | `gerar.rs` |
| SNN descarta a previsão do CUBO | no modo padrão o contexto não escolhe o lexema; `--ctx W` e `--snn-fatorado` contornam (opt-in) | `triple_grammar.rs`, `docs/EXPERIMENTO_CASOS.md` |
| Sem critério de qualidade da saída | a taxa de consulta ao CUBO não acompanha o texto | `docs/EXPERIMENTO_CASOS.md` §Veredito |
| `--ctx 1.0` é candidato, não padrão | melhor aderência ao corpus, mas falta avaliação subjetiva | `docs/EXPERIMENTO_SNN_CTX.md` |

## 11. Onde ler mais

| Assunto | Documento |
|---|---|
| Visão geral e Token7 | `README.md` |
| Diagramas SVG/PNG + Mermaid | `docs/DIAGRAMAS.md` |
| Achados medidos | `docs/DESCOBERTAS.md` |
| Casos: onde a geração perde o contexto | `docs/EXPERIMENTO_CASOS.md` |
| SNN condicionada ao contexto | `docs/EXPERIMENTO_SNN_CTX.md` |
| Experimento v12 (chave sem MORPH) | `docs/EXPERIMENTO_V12.md` |
| Fase 7 (qualidade, DF, top-p) | `docs/FASE7_QUALIDADE.md` |
| Plano de fases | `docs/PLANO_FASES.md` |
| Otimizações e subword | `docs/FASE5_OTIMIZACOES.md` |
| KN modificado (negativo) | `docs/KN_MOD.md` |
| Matriz de ganhos escalares | `docs/GAINS_ESCALARES.md` |
| Corpus Carolina | `docs/NARRATIVA_CAROLINA.md` |
