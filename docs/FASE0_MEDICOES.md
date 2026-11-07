# Fase 0 — Medições em held-out (2026-11-07)

Binário: `src/bin/mede_fase0.rs` (novo). Suporte no núcleo:
`src/amadeus_m/hypercube.rs` — `pack8d_masked` + `dim_mask`, `lex_dist`/
`prob_lex`, `prob_lex_fast_with_sum` (O(ordens) em vez de O(vocab) por token).

Comando que produziu os números abaixo:
```bash
cargo run --release --bin mede_fase0 -- --max-train-tokens 300000 --ablate-tokens 60000
```

## 1. Split e corpus

- Split **por artigo** via hash FNV-1a do nome do arquivo (seed 42, limiar 10%),
  determinístico e imune a vazamento de frase:
  `train: 2200 artigos | heldout: 229 artigos` (de 2429 após filtro PT,
  42.474.775 chars).
- Frases: train 253.300 | heldout 25.800 (divisão por `.`, `!`, `?`).
- Superfície (vocab só no train, `split_whitespace` + `trim_matches` + lower):
  - train: **300.000 tokens | 30.665 tipos**
  - heldout: **613.538 tokens | OOV 76.143 (12,41%) | hapax 15.820 (51,59% dos tipos)**
- AMADEUS (`Compiler::new("underworld")`, `compile` por frase):
  - train: **10.338 frases | 300.043 tokens | léxico 25.209 formas**
  - heldout: **25.782 frases | 810.070 tokens | OOV_lex 68.895 (8,50%)**
  - snapshot léxico após train: 25.209 → após heldout: 57.273 (novas ids = OOV)

> `OOV_lex` = id de heldout não vista em train. `OOV` de superfície = palavra
> fora do vocab de train (mapeada para `<unk>=0`).

## 2. Perplexidade por palavra de superfície

Definição (PLANO_FASES): `P(palavra) = P(lex) × P(morph|lex)`, onde
`P(lex)` vem da distribuição do `HyperCube` (`lex_dist`, sem temperatura) e
`P(morph|lex)` é a frequência empírica no train
(`morph_counts[lex][morph] / total[lex]`).

Todas as PPLs abaixo são **no mesmo heldout**. `IV` = só alvos in-vocab
(superfície id≠0 / lex visto no train); `all` inclui OOV com piso `1e-12`
(e por isso explode — 20% de OOV já força PPL ≥ 250 mesmo com IV perfeito).
A comparação justa entre modelos é em **IV**; OOV é reportado à parte.

### Baselines de superfície (train = 300k tokens)

| Modelo | PPL (all, n) | PPL (IV, n) |
|---|---|---|
| linear ordem≤3 | 19280,06 (587.740) | **1580,65** (515.199) |
| Kneser-Ney 5-grama D=0,75 | 10005,77 (587.740) | **747,95** (515.199) |
| unigram | 18711,00 (587.740) | 1527,54 (515.199) |

Tempo: linear 1,9 s; KN 63,4 s (HashMap de contextos 5-grama).

### AMADEUS (HyperCube clause, ordem 9, todas as dimensões, train 300k)

| Métrica | PPL | n |
|---|---|---|
| PPL_lex (all) | 20011,29 | 784.288 |
| PPL_lex (IV) | **3820,62** | 717.286 |
| PPL_palavra (IV) = P(lex)×P(morph\|lex) | **6038,67** | 717.286 |

Lambdas (ordem 1..9): `0.0567 0.1606 0.1978 0.1266 0.1059 0.0954 0.0899 0.0850 0.0822`
— soma `1.000000`, **sem subnormal (<1e-6)**. Ordens 1–3 somam 41,5%;
ordens 4–9 ainda têm 58% da massa (viés residual do EM em-amostra).
Tempo: treino+eval 6,8 s (com `prob_lex_fast_with_sum`).

**Leitura:** AMADEUS perde para o KN em IV por ~5× no lex (3820 vs 747) e
~8× na palavra (6038 vs 747). O OOV sozinho não explica: mesmo em IV o
contexto conjuntivo é muito mais esparso que um 5-grama de superfície.

## 3. Ablação de dimensões de `pack8d` (ordem 9, orçamento 60k)

Treino repetido por configuração com o mesmo orçamento de 60k tokens
(`--ablate-tokens`). Base no mesmo orçamento para o delta ser justo:

- base (60k): PPL 250809,48 | **IV 60642,04**
 (compare com o base de 300k acima: mais dados melhora IV de 60642 → 3820,
  i.e. esparsidade é sensível a tamanho do corpus).

| Desligada | PPL (all) | IV | ΔIV (vs base 60642) |
|---|---|---|---|
| lex | 250809,48 | 60642,04 | +0,00 |
| morph | 250809,48 | 60642,04 | +0,00 |
| syn_bin | 216916,20 | 51740,67 | **−8901** |
| syn_func | 249889,48 | 60398,86 | −243 |
| punct | 250809,48 | 60642,04 | +0,00 |
| style | 250809,48 | 60642,04 | +0,00 |
| clause | 112662,44 | 25278,01 | **−35364** |
| orth | 248205,49 | 59953,95 | −688 |
| graph | 251216,22 | 60749,57 | +107 |
| phonetic | 250809,48 | 60642,04 | +0,00 |
| semantic | 250809,48 | 60642,04 | +0,00 |

(Δ negativo = desligar *melhora* o PPL; `+107` da graph é a única que piora.)

Observações:

1. **6 de 11 dimensões são individualmente redundantes** (lex, morph, punct,
   style, phonetic, semantic): desligar uma delas não muda o PPL. Não significa
   que não servem — apenas que as restantes já identificam o token
   (ex.: morph ≈ lex; orth/phonetic são função da forma). Redundância
   individual ≠ irrelevância conjunta; remover todas de uma vez colapsaria o
   contexto (Fase 2 decide quais fundir).
2. **`clause` e `syn_bin` prejudicam**: desligar clause reduz IV em ~58%
   (60642→25278); syn_bin em ~15%. Com contexto conjuntivo de 9 tokens, esses
   campos só adicionam esparsidade sem densidade correspondente — exatamente o
   diagnóstico da lousa.
3. **`graph` é a única dimensão com custo** (desligar piora IV em +107, i.e.
   ajuda um pouco), coerente com a ideia de que similaridade de assinatura tem
   algum sinal — mesmo com limiar Hamming em 0,5 (Fase 1 deve subir para ≥0,75).
4. O padrão é o mesmo no orçamento pequeno (50k quick): clause −2707,
   syn_bin −649, demais ≈0 — replicável.

## 4. SNN — heldout top-1 vs classe majoritária

GGUF `training/wikipedia_grammar.gguf` (167.762 formas), `infer_snn` por token
de heldout (n=724.331, sem lex 0):

- **SNN top-1: 73,06%**
- **Classe majoritária: 36,42%** (dist: 6:263767, 0:215965, 4:134255,
  1:45967, 3:36921, 2:27456)

Os 93–95% reportados no treino são inflação em-amostra (a entrada codifica a
própria classe `morph&0x7`). Em heldout a SNN bate a majoritária por 2×, mas
longe dos 93%. Se a SNN fosse só a majoritária, o top-1 cairia para ~36%.

## 5. Fumaça — prompt dourado e top-1000

- Prompt `"o Brasil é um país grande"` no `lex_forms` do GGUF:
  **2 / 6** no léxico (`é, país`). Fora: `o, brasil, um, grande`.
  Confirma o bug da Fase 1: funções fechadas fora do léxico após 14M de tokens.
- Top-1000 do train (superfície, 300k): **678 / 1000** no GGUF.
  Primeiros fora (≤20): `a, e, o, do, em, que, os, um, com, as, para, como,
  se, ou, maior, brasil, pela, ser, terra, solar`.

## 6. Com / sem SNN na geração (qualitativo)

`gerar` (GGUF atual, `--n 12 --seed 7`):

```
--sem-snn: É país altar-mor ocupada tório- uruguai desembarcam “ sempre participaram ...
SNN:       É país anabólicas reações expandi-lo semiclandestina drummond fotocópia ...
```

Os dois caminhos divergem a partir do token 3 (`gerar` vs
`generate_with_snn` em `triple_grammar.rs:1215`): a SNN entra no 3º passo
(`snn_sample_recurrent` + `sample_cohesive`) e re-pondara a distribuição T3.
Na PPL de cláusula a SNN **não aparece** (a distribuição do HyperCube é
pré-SNN); o `delta SNN` na qualidade vem de T3/coesão, não do contexto — por
isso a ablação de dimensões acima é o isolamento correto do gargalo.

## 7. Regressões

- Soma de lambdas = 1, sem subnormal: verificado no HyperCube base
  (`soma 1.000000 | subnormal false`). O colapso `1e-45/0.0` do passado não
  reproduz com o fix EM+`opp`+`PRIOR`.
- Heldout por artigo: garantido pelo split (hash do arquivo, sem frase).

## 8. Limitações e o que falta para a Fase 1

- Tokenizações diferem entre baselines (superfície whitespace) e AMADEUS
  (`Compiler` por raiz). A ponte `P(palavra)` é a comparação justa pedida, mas
  um desvio de cobertura (8,5% OOV lex vs 12,4% superfície) mostra que o
  vocabulário AMADEUS cobre um pouco mais por generalizar via `guess_class`
  — e mesmo assim perde.
- `prob_lex_fast_with_sum` assume graph=None (α=0) na avaliação, i.e. a
  modulação por GRAPH não está no PPL medido. O caminho de geração com
  `graph_alpha=0.3` pode ser um pouco diferente; Fase 1 mede com α>0.
- Ablação em orçamento reduzido (60k) por tempo: o ranking (clause≫syn_bin≫…)
  é estável entre 40k/50k/60k, mas os deltas absolutos mudam com mais dados.
  Para publicar, repetir a ablação com 300k para as 3 dimensões decisivas
  (clause, syn_bin, graph) — ~2,5 s por treino em 60k vira ~15 s em 300k,
  ainda viável.
- KN é uma implementação de referência (desconto único D=0,75); KN modificado
  completo (D por bucket de contagem) só melhoraria a baseline — a conclusão
  (KN ≫ AMADEUS) não inverteria.
