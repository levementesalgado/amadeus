# Tratado matemático do pipeline AMADEUS (2026-11-07)

> **Selo de estado (2026-12-22, C14):** tratado histórico de
> 2026-11-07. Fórmulas e números valem para o recorte medido na época.
> Implementação atual em `docs/ARQUITETURA.md`; resultados que falharam,
> incluindo KN e subword como padrão, estão fechados em
> `docs/DESCOBERTAS.md` e não devem ser reabertos sem hipótese nova.
> Propostas das seções finais são especulativas (I6 e I7) ou pesquisa
> aberta com ID próprio, como morfologia de raízes opacas (S9).

> Cobre cada área do processo — tokenização, compilador e inferência —
> com matemática do que está **no código**, literatura livre de referência
> e propostas mínimas (escalares, com base empírico-matemática). Cada
> seção termina com o que faria a PPL andar.
>
> Notação: `L` = tokens, `V` = tipos (superfície), `γ(V)` = vocabulário
> de raízes, `λₙ` = peso da ordem `n`, `PP` = perplexidade.
> Números citados são medidos no uniformizado limpo (300k, held-out por
> artigo) salvo nota contrária. Referências em `[#1]` no fim.

## 0. A espinha matemática do projeto

- **Lei de Zipf**: `r · P(r) = A` (`P(r)` ponderada por rank `r`). O
  unigram AMADEUS é `cnt/total` linear (Fase 1 corrigiu o `ln_1p`); a
  cauda longa domina o PPL_IV como `freq≥100: 104`, `rara: 400k`.
- **Lei de Heaps** `V = K·L^β` (`β≈0.4–0.6`): cada token novo traz ~1/3 de
  tipo novo (hapax 51,6% dos tipos no held-out). É por isso que o
  vocabulário superfície explode e o modelo que memoiza contexto
  (`pack8d` conjuntivo) escala mal — ver Parte 4.
- **Perplexidade por palavra**: `PP = exp(−Σ ln P(wᵢ|·)/N)`. O AMADEUS
  usa `P(palavra) = P(lex)·P(morph|lex)` (Fase 0): o `morph` está no
  `Token7` e a decomposição `(lex,morph)→forma` é determinística, logo
  a ponte para KN/linear existe sem re-tokenizar.
- **MDL** (`Rissanen`): codificar bem as palavras é parte do modelo das
  morfemas. É o fundamento do Morfessor (Parte 1) e a lente certa para
  "extrair `ROOTS` por MDL, não por intuição".

## 1. Tokenização — de `Token7` a `pack8d`

### 1.1 `Token7` como ponto de partida (20 B)

`Token7 { lex:u32, graph:u32, morph:u16, syn_off:i16, style:u16,
semantic:u16, syn_func:u8, orth:u8, punct:u8, phonetic:u8 }` (`token7.rs`).
O `lex` é **raiz**, não forma — `(lex, morph)` produz exatamente uma
forma de superfície (`compiler.rs`, invariante de descompilação; colisão
força nova raíz). A consequência estatística é direta: duas formas da
mesma raiz partilham amostragem lexical e diferem só em `morph`.

`morph` de 16 bits: `class(0–2) gender(3) number(4) tense(5–7) person(8–10)
subtype(11–14)`. A página `01-token7.svg` e o bitfield estão em
`DIAGRAMAS.md` §1.

### 1.2 Inventário, Morfessor e mdl

O inventário embutido tem **84 prefixos / 217 sufixos / 521 raízes**
(`morph_vocab.rs`, contados por literais — duplicatas separadas). Cobertura
medida: **38,7% inventário, 43,7% opaca** (corpus embutido, `mede_compiler`);
no uniformizado: **95,1% opacas** (48.487 lex com 1 forma cada) e redução
formas→lex de só **7–8%**.

O Morfessor [#1] minimiza `código(morfemas) + código(corpus|morfemas)`
equiparando morphemes a uma hierarquia de Markov; treino em 116.852 tipos
(273 s) deu inventário de morfemas com **87,2% segmentam >1**. No formato
que o `Compiler` espera (`prefixo+raiz+sufixo`), filtramos miolo de
splits ≥3 com len≥5 e recorrência ≥2 → **1.074 raízes** (`data/morfessor_roots.txt`,
commit `a3b6d53`): opacas **95,1%→94,6%**, redução **7,2%→8,4%**, IV
**704→695**. Ganho marginal porque o Morfessor, mesmo treinado no corpus,
oferece poucas raízes recorrentes para o que (a cobertura pede: cada
opaca precisa de uma raiz própria. Para redução material, o caminho é
**fallback subpalavra** (BPE [#2]): a forma opaca segmenta em sub-tokens
ao invés de memoizar 1 inteiro. Não implementado (é arquitetura, não
inventário).

Alguém poderia argumentar que `RSLP`/`Snowball` [#3][#4] resolvam isso
mais barato (regra, sem treino). O documento de pesquisa
(`PESQUISA_MORFOLOGIA_KN.md`) os documenta como fallback elegível.

### 1.3 `pack8d` — a chave conjuntiva que escala mal

`pack8d(token, depth) → u128` empacota por token:
`LEX_HASH(16) | MORPH(16) | SYN_BIN(4) | SYN_FUNC(8) | PUNCT(4) | STYLE(8) |
CLAUSE(4) | ORTH(8) | GRAPH(32) | PHONETIC(8) | SEMANTIC(16)`.

Um contexto de ordem `n` é `H = (u128)^n` hachado para `u64` (`chave()`).
O episódio central do projeto foi medido: 7,67M contextos no modelo
completo, HashMap a 182 B/contexto (~2 GB), 1,19M tokens com shard → 1,0 GB.
A lição é paramétrica: o número de contextos distintos cresce entre
linear e quadrático com tokens, e cada dimensão nova fragmenta a
estatística. Seis dimensões foram medidas redundantes (ablação Fase 0:
`clause` −35364, `syn_bin` −8901 ao desligar).

### 1.4 Correções escalarmente baratas (feitas)

- `'/'` é separador no tokenizador (`sha'are→sha ' are`; Fase 1).
- `"2010"` é um token (`is_alphanumeric`, não `is_alphabetic`): 37 números
  que faltavam no top-1000 entraram e o total caiu 8,52M→7,93M tokens.
- `LARGE LEX` de 16 para **24 bits** (`SH_LEX_HI=120`) com fatoração
  superposta (Parte 3.4).
- **Hamming** para spread por grafos: threshold **0.75** (a 32 bits
  aleatórios, `>0,5` aceita 43% dos pares; `>0,75` só ~5%).

## 2. Compilador — de texto a `Token7

### 2.1 Análise em dois caminhos

`compile(text)` (`compiler.rs:845`):

1. `tokenize` Δ separadores conhecidos;
2. se `lexicon[lower]` existe → token com `(id, morph, class, style)`
   memorizados (verbos registram `verb_inf_ending`);
3. senão: `affixes.split` + `resolve_root`:
   - raiz conhecida (exata ou variante temática): id existente;
   - raiz do **inventário morfológico** (521): registra id agora;
   - sem raiz reconhecível: **palavra inteira é raiz opaca**;
4. **invariante** `(id, morph) → forma única`: colisão (outra forma com
   mesmo par) ⇒ vira raiz própria (força `o/e`, `do/de`, `ele/ela`
   a entidades distintas);
5. `style | figura_lexical`, `phonetic_cache` (`phonetics.rs`),
   `semantic_cache` (`semantics.rs`).

`classify_root` expõe a origem (`Exact | Variant | Inventory | Opaque`)
sem mutar estado — é o que alimenta a medição de cobertura.

### 2.2 O que a recompensa paga

O ganho de Morfessor mexe na ponta (3). Sem dele, a massa de opacas
(95%) cai no caminho (4): `resolve_root` devolve palavra-inteiro, e cada
opaca é 1 forma por lex — estatística de 1 amostra para sempre. É por
essa via que inventário maior reduz `OOV_lex` (mede: 9,87% no
uniformizado) mais que qualquer ajustes de λ: **vaco de cobertura é
superior a vazamento de λ**.

### 2.3 GRAPH e figura

- `graph` (u32) por `random indexing` + PPMI/SVD top-2000 no treino, XOR
  com o embedding morfológico. Termo modular (`sample_lex_modulated`
  com `graph_alpha`), mas **ausente no PPL** (a distribuição é pré-GRAPH).
- `semantic` (relações + figuras) e `phonetic` (dois fonemas + nasalidade)
  são dimensões extras do `pack8d` — as duas sem custo (bits livres).

## 3. Inferência — CUBO, hierarquia, fatoração, SNN

### 3.1 O modelo é deliberadamente Jelinek–Mercer

Cada ordem `n` contribui com `λₙ·Pₙ(lex|ctx)` + `0.10·unigram`. O EM
aprendia λ **na própria amostra**, de onde vinha o colapso investigado em
`TODO_lambda.md`: atribuição proportional ao λ antigo + oportunidades
`(L−n)` por fragmento ⇒ canto `[1,0,0,…]`. Três correções, todas
escalares e medidas:

1. **normalização por oportunidade** `opp[n]` (quem teve chance conta);
2. **piso Dirichlet** `PRIOR=0.02` aditivo em cada peso;
3. `freeze_lambda` + estimativa **em held-out** (Fase 1).

Sem (1)–3, sintéticos de 200 tokens reproduzem `[1.0, 1.8e-11, …]`
(`TODO_lambda.md`); com elas, o 300k de hoje converge para vetores
finos (ex. `0.069 0.234 0.179 …`, soma 1, sem subnormais).

### 3.2 Pesos por faixa de contagem (entregue)

Faixas `freq≥100 | med10–99 | rara1–9` (`HyperCube::band_of`). EM separado
por faixa em held-out → `freq ~0.50–0.65 ordena unigram`,
`med ~0.51 ordena contexto médio`, `rara ~0.12–0.20 distribui em ordens`
(fina, pois a rara não tem massa para ordem alta). Supera o vetor único
(806→**750**, rara 363k→**209k**). Persistência segura: flag u32
(4-bytes alinhada; 1-byte truncava o último float no GGUF — bug
diagnosticado neste ciclo e fechado com teste de ida-volta).

### 3.3 Ablação — o que paga a conta

A ablação Fase 0 isola o custo de cada dimensão do `pack8d`:

| Desligar | ΔIV (uniformizado, 60k) |
|---|---|
| `clause` | −586 (piora sem: −1.549 no sujo) |
| `syn_bin` | −27 |
| resto | ~0 (redundantes individuais) |

Leitura matemática: `P(lex|ctx)` já é uma forma de backoff adaptativo;
`clause` (profundidade de oração) é a única dimensão que muda a forma
do contexto, o resto é refinamento marginal. O fatorado (abaixo) é a
forma crápida de aproveitar isso.

### 3.4 Fatoração (Bilmes & Kirchhoff; entrega Fase 2)

O `FactoredCube` interpola **3 visões** da mesma distribuição:

```text
P(lex|hist) = w_lex·P_lex + w_cls·P_cls + w_mix·P_mix
lex: DIM_LEX, ordem 4     cls: DIM_LEX|DIM_MORPH|..., ordem 9
mix: DIM_LEX|DIM_MORPH, ordem 4
```

Cada visão é um `HyperCube` independente (λ e tabela próprios). No
held-out o fatorado **0,59× a chave única** (451 vs 761 no v5b; 322 vs 524
no uniforme). A fórmula de Bilmes & Kirchhoff [#5] define a família
inteira (backoff ‖/interpola por caminhos de backoff); o AMADEUS
instancia um ponto (pesos iguais 1/3). O próximo nível é inferir
pesos por visão (M-step sob hold-out) — escalar e já esboçado no
`factored.rs`.

### 3.5 Geração em duas fases (Brown et al.)

[`P.L. Brown et al. 1992`](#6): visão de **classe** escolhe o slot (`cls9`),
T2/T3 aplicam concordância como **máscara**, léxico fecha por último
(`lex4/mix4`). É `generate_two_phase` + `--dois-fases` no `gerar`.

A correspondência teórica é forte: como `P(lex)` é o que explode na
rara (363k), escolher primeiro a classe reduz o suporte (`|C| ≪ |V|`)
antes de escolher o lexema.

### 3.6 Kneser–Ney e Suavização (pesquisa, não implementado)

O texto de referência é Kneser & Sundel [#7]:

```text
P_KN(w) = [max(C(hw)-d,0) / C(h) + λ(h)·P_cont(w)]
P_cont(w) = |{v: C(vw)>0}| / |{(v,w'): C(vw')>0}|, λ(h) = d·|{w: C(hw)>0}|/C(h)
```

Modification (Chen & Goodman 1998): três descontos `d₁,d₂,d₃₊` por
contagem 1, 2, ≥3, estimados por leave-one-out. O que foi testado e
**descartado** aqui foi desconto absoluto puro `D=0.5` sem continuação
(`KN_NEGATIVO.md`: IV 524→**535**, fatorado 322→**337**). A continuação
exigiria contar **contextos distintos por lex** sobre
`table+pending+shards` — custo maior com spill; proposta mínima:
continuação só no cubo cláusula/fatorado em memória (medição no `mede`).

### 3.7 SNN (7 saídas POS, STDP)

`n_out = 7` (SUBST/VERBO/ADJ/ART/ADV/PREP-CONJ/PONT). Treino por
`STDP` com janela exponencial [#8]:

```text
Δw = A·exp(Δt/τ₊) se pre→post (LTP), A·exp(−Δt/τ₋) se post→pre (LTD)
```

Medido em held-out: **SNN top-1 79–84% vs 31–38%** majoritária — entre
Fase 0 (73%) e a versão de produção (84%). O vocabulário aparece **só em
T3** (`generate_with_snn`, 3º passo): a PPL de cláusula não inclui SNN,
contra o que o README sugere.

### 3.8 T2/T3 — conta explícita de concordância

`T2+` = `(avô.morph, avô.style, curr_class) → (morph, style)` com fallback
`0.4·avô + 0.6·head`; `T3` = cascata 5 níveis `(morph,syn_func,style) →
lex`. É a "ponte" que garante concordância depois do slot de classe.

## 4. Memória, sharding, precisão

A matemática aqui é o orçamento:

| Objeto | Tamanho | Medido |
|---|---|---|
| `Token7` | 20 B | `token7.rs` |
| `Slot` | 20 B (`key_lo/key_hi/sum/off/len`) | `ctx_table.rs` |
| `Candidate` | 6 B (`lex u32` + `cnt u16` log-quant `q=round(ln(1+c)·4096)`, err ~1/4096) | `ctx_table.rs` |
| `CtxTable` 200k | 50 B/entrada (182 B do HashMap antigo) | `harness_medicao` |
| Shard v3 `AMDSHRD3` | 26,4 MB disco, índice 13,1 MB RAM (Wikipédia) | `shard.rs` |

Limite de spill: 1M contextos (`SPILL_MIN_CTX`); acima disso o shard
vaza para disco e a leitura vira mmap. Falha diagnosticada neste ciclo:
o original usava `/tmp` tmpfs (2 GB) — 3 spills → tmpfs cheio e
`flush` falhava no meio do flush (exit 101 sem log). Correção: spill em
disco (`training/spills/`) + limiar configurável `AMADEUS_SPILL_THRESHOLD`.

Leitura da tabela é **irrelevante** para PPL — é um custo de sistema,
não de qualidade. Não voltar a mexer aqui sem evidência nova (diagnóstico
da lousa, pergunta 6).

## 5. Corpus, scaling, avaliação

- Lei de vocabulario: `V(L) ∝ L^β`, `β≈0.5` (Heaps [#9]). No uniformizado,
  3001 arquivos **3,42M palavras** geram 36.773 tipos no treino de 300k.
- `resample_dump.py` faz *reservoir sampling* uniforme sobre o dump 2,6 GB
  (2,82M escaneadas → 279.923 elegíveis, 9,9%: a filtro `is_low_textual`
  descarta listas/táxons). Amostra sem viés alfabético (resolves
  `Astronomia` do começo do dump).
- Held-out: split **por artigo** (hash FNV-1a do nome, seed 42). Ia por
  frase vazaria contexto. PPL `(all)` explode com OOV em 1e-12; a
  comparação justa é **IV** (in-vocab). `explore=0` na avaliação.
- OO**V** prompt: Fase 1 trocou descarte silencioso por `<unk>` com
  `guess_class`; prompt dourado `"o Brasil é um país grande"` foi
  `2/6 → 6/6` após a maturação do léxico completo.
- Top-1000 do corpus no GGUF: `678/1000 (Fase 0) → 963 (v5a) → 1000/1000`
  (`lexicon.all`) no uniformizado limpo pós-Morfessor. Medida sobre
  superfície; o `lex_forms` (1 forma/id) ainda perde variantes por desenho.

## 6. Coletânea de fórmulas — o que pode melhorar minimamente

Propostas **escalares** (1 parâmetro por vez), ordenadas por
(retorno esperado)/(custo). Cada uma fecha com: teste + número held-out.

| # | Proposta (1 escalar) | Fórmula | Esperado (medido em `mede`) |
|---|---|---|---|
| 1 | **Pesos por visão** (fatorado) | `P = Σ_k w_k·P_k`, `w` por hold-out | 0,59×→~0,5× (fatorado hoje 322) |
| 2 | **Continuação KN no cláusula** (1 belo) | `P_cont(w)` do bloco 3.6 | rara 209k→~150k (hipótese) |
| 3 | **Fallback subpalavra** p/ opaca | BPE [#2] como 2º. token | opacas 94,6%→(a medir) |
| 4 | **Reduzir `exploration_rate`** | `explore` 0.08→0.05/0.03 | menos salada, PPL em `gerar --sem-snn` |
| 5 | **Diminuir `snn_weight`** | `snn_weight` 1.0→0.15–0.3 | mais coesão sem ruído de 7 POS |
| 6 | **Bandas p/ n com mais granularidade** | 3 faixas→5/7 (k-means de contagem) | ganho marginal sobre 3 faixas |
| 7 | **Continuum `MIN_SUPPORT`** | suporte 3→1.5/5 por varredura | pragmática, vira número se mover |
| 8 | **Temp de geração por faixa** | `T(freq)<T(rare)` na amostragem | salada cai onde PPL é alta |

Ordem de ataque sugerida: **1 → 2 → 3** (cada uma ataca uma bolha de
PPL: fatorado já ganha; rara é o problema; opaca é a causa).

## 7. Referências livres

| # | Referência |
|---|---|
| [#1] | Creutz & Lagus, *Unsupervised discovery of morphemes* (ACL-02, PDF https://aclanthology.org/W02-0603) — livre |
| [#2] | Sennrich, Haddow & Birch, *Neural MT of Rare Words with Subword Units* (ACL 2016, arXiv:1508.07909) — livre |
| [#3] | Orengo & Huyck, *A Stemming Algorithm for PT* (SPIRE 2001, PDF) + `rslp` (CRAN, MIT) — livre |
| [#4] | Snowball PT stemmer (snowballstem.org, BSD) — livre |
| [#5] | Kirchhoff, Bilmes & Duh, *Factored Language Models Tutorial* (UWEE 2008, PDF) — livre |
| [#6] | Brown et al., *Class-based n-gram models* (CL 1992); e `factored` em `factored.rs` |
| [#7] | Jurafsky & Martin, *Speech and Language Processing*, Apêndice de Kneser-Ney (amostra gratuita do livro) — livre |
| [#8] | Neuromatch, *Tutorial: Spike-timing dependent plasticity (STDP)* (compneuro.neuromatch.io, licença livre) |
| [#9] | Chacoma & Zanette, *Heaps' Law and Heaps functions* (Royal Society Open Science 2020, PmCID PMC7137977) — livre |
| [#10] | Font-Clos et al., *A scaling law beyond Zipf's law* (NJP 2013, doi:10.1088/1367-2630/15/9/093033) — livre |

## 8. Pendências (o que o tratado não resolveu)

- KN por continuação em produção requer varredura de shards (custo).
  Medição mínima proposta em 6.2 acima.
- Fallback subpalavra (BPE) como tokens: mudança de arquitetura do
  `Compiler::compile` (palavra→k tokens). Sem ele, opacas ficam >90%.
- Narrativa v6: sem `training/narrative/` no disco.
- Morfessor→BPE: a integração fez 1.074 raízes; não fecha o ciclo de
  opacas. Ver `MORFESSOR.md`.
