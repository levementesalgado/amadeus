# Re-treino 14M v5 + re-medição (2026-11-07)

Escopo: fechar o item *"re-treino 14M com `save_gguf` novo para `prompt 6/6`
e `top-1000 1000/1000` persistidos; re-medir PPL no clone do Fase 0 com
lambdas held-out por faixa de contagem"* (`FASE1_RESULTADOS.md` § "O que
falta"). Comando:

```bash
./target/release/train_wikipedia --max-tokens 14000000 \
  --spill-dir /tmp/opencode/amadeus_spill_v5
```

Dois treinos foram necessários (ângulos honestos abaixo); o modelo final é
o **v5b** (`training/wikipedia_grammar.gguf`, 1.2 GB, 2026-11-07 14:13).

## O que mudou no código (commit `40439e3`)

| Fix | Arquivo | Efeito medido |
|---|---|---|
| `lex_forms` canônico (forma mais curta por id) + fumaça dupla (`lex_forms` e `lexicon.all`) | `triple_grammar.rs`, `mede_fase0.rs` | `lex_forms` deixa de ser "última-escreve-vence" (HashMap) |
| `load_roots` ignora os ids do arquivo (ids sequenciais únicos) | `compiler.rs` | **40 sementes com ids únicos** (antes: 8 arquivos reusando 1–5) |
| `tokenize` agrupa dígitos (`is_alphanumeric`) | `compiler.rs` | "2010" é um token (antes: 4 tokens, nunca no léxico) |
| IV por faixa (freq ≥100 / med 10–99 / rara 1–9) com lambdas em held-out | `mede_fase0.rs` | reporting, não pesos por faixa |

## Dois treinos (por que)

1. **v5a (com colisão)** — só com `lex_forms` canônico, ids ainda colidindo.
   Exit 0, 8.522M tokens, GGUF 1.2 GB (`*.colisao14m-v5a.gguf`, obsoleto,
   guardado como evidência). Prompt 4/6 no `lex_forms`, **6/6 no
   `lexicon.all`**; top-1000 791/963. Diagnóstico (`tests/diag_lexforms`,
   removido após uso): **id 1 fundia `ser`/`casa`/`o`/`de`/`e`** e **id 2
   fundia `mão`/`ter`/`ou`/`grande`** — os 8 arquivos do `underworld/`
   reusam ids 1–5, então o canônico do id 1 é "e" e o do id 2 é "a".
   A PPL da época (444/704) era artificialmente boa por esse amontoado.
2. **v5b (ids únicos, final)** — exit 0, **7.929M tokens**, GGUF 1.2 GB.
   SNN early-stopping época 4 (Top-1 94,2% em treino — **não comparável**
   com held-out). Lambdas finais (EM em-amostra):
   `0.1853 0.3666 0.2106 0.0393 …` (ordens 1–9).

## Re-medição — clone da Fase 0 (300k treino, mesmo split, `mede_fase0`)

| Métrica | v5a (colisão) | **v5b (ids únicos)** | Fase 1 (ref.) |
|---|---|---|---|
| PPL_lex IV | 444,65 | **761,55** | 444,65 |
| PPL_palavra IV | 703,69 | **1018,27** | 703,69 |
| Fatorado IV (lex4+cls9+mix4) | 265,79 | **451,54** | 265,79 (444,65→265) |
| KN5 IV (controle) | 747,95 | **747,95** | 747,95 |
| OOV_lex heldout | 8,48% | **9,39%** | 8,50% |
| SNN top-1 heldout (GGUF novo) | 79,10% | **76,61%** vs maj. 31,94% | 73,06% (Fase 0) |
| **Prompt dourado** | 4/6 (`lex_forms`) / **6/6** (`all`) | **6/6 / 6/6** | 2/6 (Fase 0) |
| **Top-1000** | 791 / 963 | **852 / 1000** | 678 (Fase 0) |

**Leituras honestas:**

- **PPL regrediu 1,7×** (444→761). É o preço de desembarcar ids:
  esperar dados com menos tipos (52.538→56.358 lex, 95,0% opacas) deixa
  os contextos mais esparsos. O número anterior era inflado pela
  conflação de lemas distintos no mesmo balde. O GAP relativo preserva:
  fatorado (451) continua **0,59×** da chave única (761), bem abaixo do
  KN (747) na palavra (1018 vs 747 — aqui AMADEUS **perde** para o KN,
  ao contrário da Fase 1 onde ganhou 704 vs 747).
- **Lambdas held-out** (congelado→held-out, 300k): IV 1172,55→1208,54,
  i.e. **piorou 3%** (no quick 50k da Fase 1 tinha melhorado 466→457).
  EM em held-out não é ganho garantido; pesos por faixa de contagem
  continuam pendentes como **pesos** (ver abaixo).
- **IV por faixa (com lambdas held-out), v5b:**
  - freq (≥100, n=418k): **104,48**
  - med (10–99, n=148k): **26351**
  - rara (1–9, n=97k): **400751**

  O modelo é bom em palavra frequente e desastroso em rara — é onde mora
  a PPL. Bloco de in-vocab raro = ~400k de PPL; a PPL agregada 761 esconde
  esse racha. **Faixa, não ordem, é a próxima frente** (pesos por faixa,
  KN moderado por faixa, Morfessor para reduzir opacas 95%).
- **SNN held-out subiu de 73→76,6%** com o treino em 7,93M tokens
  (majoritária 31,94%). Ainda não aparece na PPL (pré-SNN, §3 da
  `FASE3_HIGIENE.md`).
- **`lex_forms` segue 852/1000**, não 1000. É estrutural: `lex_forms` é
  **1 forma por id** (guerra de canônicos entre variantes que dividem o
  id: `do/de`, `como/com`, `se`, `ao`, …). O léxico persistido de verdade
  é o `lexicon.all` — **1000/1000**, zero faltas. `lex_forms` serve a
  decodificação 1→1; `gerar` usa `form_to_id` para o prompt.
- **Números:** `lexicon.all` 1000/1000 resolve os 37 números que faltavam
  (2010 etc. agora são um token registrado). Token total caiu
  8,52M→7,93M (menos fragmentação de dígitos).

## Sanidade do gerador

```
$ gerar --n 12 --seed 7 "o Brasil é um país grande"
O brasil é um país grande rúgio eram áedán 24c000
```

Zero aviso "fora do léxico" (v5a no GGUF velho: 4 palavras em `<unk>`).
Coerência morfológica no início, deriva temática depois — esperado para
n-gram sem memória de assunto.

## Arquivos

| | |
|---|---|
| Modelo final | `training/wikipedia_grammar.gguf` (1.2 GB) + `.bin` (14 MB) |
| Obsoleto | `*.colisao14m-v5a.gguf` (1.2 GB), `*.pre-retreino14m-v5.gguf` (32 MB, v4) |
| Spill | `/tmp/opencode/amadeus_spill_v5` (781 MB — o GGUF já carrega em blob, shards não necessários para `gerar`) |

Nota: `underworld/` é **git-ignored** (`.gitignore:17`) — as 40 sementes
existem só no disco local. Reproduzir o treino em outro clone exige
recriar as sementes (ou versionar as linhas 1–40 por arquivo com ids
sequenciais). Arquivado como lacuna em `FASE3_HIGIENE.md` §1.

## Pendências (não são deste passo)

- Pesos de lambda **por faixa de contagem** (só medi agora a estratificação).
- `resample_dump.py --k 3000` + mistura narrativa v6 (o corpus atual é o
  começo do alfabeto do dump, ver `RELATO_SAIDAS.md`).
- Morfessor/RSLP/UniMorph para as 95% opacas; KN moderado por visão.
