# Plano de fases — AMADEUS (2026-11-07)

> **Selo de estado (2026-12-22, C14):** documento histórico da pauta de
> 2026-11-07, com status atualizado em 2026-12-17. As fases e perguntas
> abaixo não são, por si só, pendência viva. Estado atual em
> `README.md`, `docs/ARQUITETURA.md`, `docs/DESCOBERTAS.md` e
> `docs/REPRODUTIBILIDADE.md`. Itens que seguem abertos a partir daqui:
> pares mínimos gramaticais (S4), decisão histórica do filtro DF (S10)
> e qualidade fora do tema (S5). Resultados negativos citados continuam
> fechados sem hipótese nova.

> **Registro obrigatório.** Este arquivo é a pauta persistente do trabalho.
> Foi escrito por ordem explícita do usuário ("anota independente do que
> acontecer") para que o plano não se perca se a sessão for interrompida.
> Não remover sem ordem expressa. Atualizar o status aqui ao fim de cada
> fase; o histórico legal dos commits está no git.

**Diagnóstico em uma frase (usuário):** o problema não é memória nem
velocidade, é o contexto ser uma chave única com todas as dimensões
coladas, e ninguém estar medindo qualidade em dados não vistos.
**Consequência (pergunta 6 da lousa):** parar de mexer em `CtxTable`/`shard`
(já resolveu 3,6 GB → 1,0 GB) e ir para o gerador.

**Status (atualizado em 2026-12-17): Fases 0–3 e 6 concluídas; Fase 4
concluída (B medido como negativo); Fase 5 fechada no mecânico;
Fase 7 em andamento (qualidade da geração). Os experimentos v11, v12,
casos, SNN condicionada ao contexto e KN completo estão concluídos e
documentados em `docs/`.**
NÃO PARAR ATÉ TERMINAR.
Se não houver progresso verificável, parar e reportar o estado (AGENTS.md).
Resultados da Fase 0 em `docs/FASE0_MEDICOES.md`; Fase 1 em `docs/FASE1_RESULTADOS.md`.

## Fase 0: medir antes de mexer — CONCLUÍDA

- [x] Separar held-out **por artigo** (não por frase, senão vaza).
- [x] Perplexidade **por palavra de superfície**. Invariante
  `(lex, morph) → uma forma` permite `P(palavra) = P(lex) × P(morph|lex)`,
  comparação justa com n-gram.
- [x] Baselines no mesmo held-out: `controle_ngram` existente e 5-grama
  Kneser-Ney modificado, se possível. Rodar AMADEUS com/sem `--sem-snn` e
  com cada dimensão desligada (ablação).
- [x] Taxa de OOV e proporção de hapax. SNN: top-1 em held-out contra a
  classe majoritária (os 93% em treino não dizem nada).
- [x] Testes de fumaça: todo token do prompt no léxico; os 1.000 tokens
  mais frequentes do corpus também.

> Números-chave (300k treino, heldout 229 artigos, detalhados em
> `docs/FASE0_MEDICOES.md`): KN IV 747,95 < AMADEUS palavra IV 6038,67;
> OOV 12,41% (superfície) / 8,50% (lex); hapax 51,59%; SNN 73,06% vs
> majoritária 36,42%; ablação: desligar `clause` melhora IV em −35364,
> `syn_bin` −8901, 6 dimensões redundantes individualmente, `graph` +107.
> Prompt dourado 2/6 e top-1000 678/1000 no GGUF confirmam o bug de léxico.

## Fase 1: correções baratas e de alto impacto — CONCLUÍDA (código)

- [x] `o`/`um` fora do léxico após 14M de tokens = bug de `lex_forms` /
  compilação do prompt (`src/bin/gerar.rs`). OOV deve virar `<unk>` com
  classe por `guess_class`, não descarte silencioso.
- [x] `explore` 8% uniforme lança palavras raras por construção → amostrar
  do unigram ou top-k; desligar na avaliação.
- [x] Podar candidatos raros na geração (freq. mínima); `'` como separador
  no tokenizador (`sha'are` em `compiler.rs:1000`); filtrar frases em
  inglês por stopwords PT.
- [x] Unigram linear (vetor de tamanho do vocabulário, contagens lineares;
  log só nos candidatos de contexto).
- [x] Spread por Hamming: 32 bits aleatórios, `>0.5` ≈ 43% dos pares
  aleatórios passam. Subir limiar para ≥0.75 (calibrar), em
  `hypercube.rs:375`.
- [x] `LEX_HASH` 16 bits: >65.536 lex distintos (167 mil formas) garante
  colisão por pigeonhole em `pack8d` (hypercube.rs:28). Fatoração Fase 2
  resolve.
- [x] Lambdas fora do treino online: estimar uma vez, em held-out
  (interpolação deletada, por faixa de contagem), ou Kneser-Ney
  modificado. EM na própria amostra dá `probs=1.0` em contexto único.
- [x] Corpus: reservoir sampling ao longo de todo o dump (não o começo do
  alfabeto), filtro de pouco textuais (listas, táxons, esboços); misturar
  com narrativa (v6).

**Notas de implementação (2026-11-07, início da Fase 1):**
1. OOV/`lex_forms`: investigar `save_gguf` (como `lex_forms` é montado) vs
   `Compiler::compile` (que registra formas novas via `register_form`).
   Hipótese: `lex_forms` = só `roots` do inventário, não as formas
   flexionadas do corpus — daí `o/um/a/e` fora após 14M. Correção: persistir
   todas as `lexicon.keys()` e tratar OOV como `<unk>`+`guess_class` no
   `gerar.rs` (nunca descartar em silêncio).
2. `explore`: trocar uniforme por amostragem do unigram/top-k em
   `sample_lex_modulated`; expor flag `--explore 0` para avaliação.
3. `'` em `compiler.rs:1000`: tratar como separador, não parte do token.
4. Unigram linear: trocar `ln_1p` em `hypercube.rs:262` por contagem linear;
   `total_lex` já é linear. Candidatos de contexto mantêm log-quantização.
5. Hamming: 0,5→0,75 (constante nomeada para calibrar).
6. LEX_HASH: mitigação barata = expandir para 20–24 bits com os 8 bits
   livres do `u128`; fatoração completa só na Fase 2.
7. Lambdas: flag para congelar EM + estimativa em held-out por faixa de
   contagem (deleted interpolation) ou KN; medir de volta em
   `mede_fase0`.
8. Corpus: script de reservoir sampling sobre o dump 2,6 GB + filtro
   textual + mistura narrativa; registrar seed e contagens.

## Fase 2: revisão de arquitetura — CONCLUÍDA (código; KN por visão e Morfessor pendentes)

1. **Contexto fatorado** (Bilmes & Kirchhoff): várias visões interpoladas —
   Lex puro ordem 3–4; sequência classe/syn_func/morph ordens 6–9 (denso,
   espaço pequeno); visões mistas.
2. **Geração em duas fases** (modelo por classes, Brown et al.): visão de
   classe escolhe slot, T2/T3 aplicam concordância como máscara, lex por
   último.
3. **Suavização:** Kneser-Ney modificado; Jelinek-Mercer só com lambdas por
   faixa de contagem.
4. **Tokenização:** manter raiz+morph (tese), mas 43,7% raízes opacas e
   redução de só 11,8% (238→210 lex) mostram vocabulário quase de
   superfície. Induzir inventário do corpus (Morfessor, RSLP/Snowball),
   UniMorph (conferir licença/disponibilidade), fallback subpalavras para
   opacas, `<unk>` com classe.
5. **Ordem máxima útil:** lex 3–4 com este corpus; ordens altas só nas
   visões de classe.

**Notas de implementação (2026-11-07, início da Fase 2):**
Este arquivo é a pauta persistente (não remover sem ordem expressa).
Fase 1 já entregou: `form_to_id`+`<unk>`, explore ponderado, poda `cnt<2`,
unigram linear, Hamming 0,75, lex 24 bits, lambdas held-out, reservoir
script. Fase 2 parte da pergunta 6 da lousa: a chave única conjuntiva
não resolve — é preciso fatorar o contexto.
Ordem de ataque: (1) done — `FactoredCube` lex4+cls9+mix4 medido em
held-out (IV 265,79 vs chave única 444,65, KN 747,95); (2) done — `factored`
em `TripleGrammar` (train/save/load GGUF `factored.*.blob`, `generate_two_phase`,
`gerar --dois-fases`); (3) done parcial — desconto KN absoluto
(`AMADEUS_KN_DISCOUNT`, opt-in) + JM held-out; (4) tokenização: opacas
94,7% (49732/52538, redução só 8,0%) — Morfessor/RSLP/OpenMorph pendentes;
(5) ordens por visão fixadas (lex 4, cls 9).

## Fase 3: higiene — CONCLUÍDA (2026-11-07)

- [x] Conciliar README vs relato: `underworld/`, inventário embutido
  (521 raízes) ou `underworld/lingua/raizes/*.txt`? Desatualizado afeta OOV.
- [x] Alinhar artigo e repositório: `CollatzOscillator` semente 27, SNN 7
  saídas POS, sem `/proc`. Presente como feito só se existir no código
  medido, senão como trabalho futuro.
- [x] Mover transformer órfão (~1,3 mil linhas) para outra branch;
  histórico git preserva.
- [x] Regressão: held-out PPL, soma de lambdas = 1 sem subnormais
  (já visto `1e-45`/`0.0`), prompt dourado da Fase 0.

**Notas de implementação (2026-11-07, início da Fase 3):**
Este arquivo é a pauta persistente (não remover sem ordem expressa).
Fase 3 não mede qualidade nova: fecha divergências documento↔código e
trava regressão para a Fase 2 não regredir. Ordem: (1) auditar README,
`Compiler::new("underworld")`, `underworld/lingua/raizes/*.txt` e
`RELATO_SAIDAS.md` num relatório único; (2) localizar `CollatzOscillator`,
`/proc`, SNN 7 saídas no artigo vs SNN medida (`snn.rs`/`triple_grammar.rs`);
(3) localizar o transformer órfão e mover para branch sem apagar histórico;
(4) teste de regressão automatizado (PPL, soma lambdas, prompt dourado).

## Fase 4: pesquisa + aplicação (rigor total) — CONCLUÍDA (2026-12-17)

- [x] A) Bandas em produção: split por artigo dentro do `train_wikipedia`
  (mesmo hash FNV-1a seed 42 do `mede`), estima `lambdas_by_band` sobre o
  held-out **sem inserir contagens**, persiste (blob trailing já pronto),
  re-treina no corpus já limpo e re-mede no clone da Fase 0.
- [x] E) Re-treino pós-limpeza (feito dentro de A; corpus já re-limpo,
  blob u32 corrigido, GGUF final com bandas 9/9 verificadas).
- [x] B) KN por continuação por visão (lex4/cls9/mix4): pesquisa feita
  em `docs/PESQUISA_MORFOLOGIA_KN.md` (Kneser & Ney 1995; Chen & Goodman
  1998); absoluto descartado em `docs/KN_NEGATIVO.md`. Forma completa
  (MOD+CONT) medida em 2026-12-17 e **negativa** (IV 596 vs 576 na
  cláusula, 419 vs 409 no fatorado; `docs/KN_MOD.md`). Descontos
  persistidos no GGUF e testes em `tests/kn_descontos.rs`; default
  desligado.
- [x] C) Morfologia induzida: pesquisa feita (Morfessor BSD-2 2.0.6,
  RSLP Orengo & Huyck, Snowball-PT, UniMorph pendente de licença);
  Morfessor treinado (116k tipos, 273 s) e inventário de **1.074 raízes**
  integrado via `AMADEUS_EXTRA_ROOTS` (`data/morfessor_roots.txt`),
  re-treino de produção e re-medição em `docs/MORFESSOR.md`
  (opacas 95,1%→94,6%, IV 704→695; fallback subpalavra fica como
  próximo passo arquitetural).
- [x] D) Narrativa v6: resolvida via Carolina `pub` (21 textos de
  domínio público, `tools/carolina_load.py`, `docs/NARRATIVA_CAROLINA.md`;
  treino com mistura em `wikipedia_narr.gguf`, 676 MB, bandas 9/9).

**Notas (2026-11-07, início da Fase 4):** Este arquivo é a pauta persistente
(não remover sem ordem expressa). Ordem de execução: A (mecânico, pré-requisito
de qualquer número de produção) → B (médio) → C (pesquisa) → D (externo).
Cada item só fecha com: commit de código + teste direcionado +
`cargo check --all-targets` + número medido em held-out + doc.

## Fase 5: aplicações reais totais — FECHADA NO MECÂNICO (2026-11-08)

Fila de otimizações maiores (ordem de retorno/custo):

1. **Modified KN completo por visão** (`d₁,d₂,d₃₊` de Chen & Goodman
   estimados dos histogramas por cubo; opt-in, sem mudar default).
2. **Fallback subpalavra** — palavra opaca vira k tokens (`Compiler` além
   de `resolve_root` opaco). Ataca os 94,6% de opacas de verdade.
3. **Temp/`explore` por faixa na geração** — hoje globais; `T(freq)<T(rara)`.
4. **`wik`/`uni` Carolina** como wiki adicional (`carolina_load.py` já
   aceita a taxonomia).

**Resolução (2026-11-08):** 1 ✅ (negativo, `docs/KN_MOD.md`); 2 ✅ (k
tokens, opt-in `AMADEUS_SUBWORD=1`, opacas 94,6%→85,1%); 3 ✅ (temp por
faixa; `explore` segue global — ver `docs/FASE5_OTIMIZACOES.md`); 4
`uni` ✅ (13.456 textos, 82 MB); `wik` ✅ streaming por reservatório
(`--taxonomy wik`), download em curso. Fase 5 fechada no mecânico.

## Fase 6: mistura maior + subpalavra — CONCLUÍDA (2026-11-08)

- v7 (`wikipedia_v7.gguf`, 1,3 GB): mistura + subpalavra persistida.
- Controle v7c (mesma mistura, sem subpalavra).
- Métrica de PPL por palavra reconstruída (`a87e139`).

## Fase 7: melhorar a qualidade da geração — EM ANDAMENTO (2026-11-08)

Avaliação do usuário sobre a geração com subpalavra: tenta aumentar a
complexidade mas parece sem lastro; vantagem é a densidade (menos token
por palavra). **Ação:** manter o subpalavra (opt-in + GGUFs) e buscar
melhorar a qualidade. Fila:

1. **Geração em dois-fases (fatorado) como default** — IV medido melhor
   (409 vs 606) que a cascata simples; hoje só com `--dois-fases`.
   Comparar (usuário julga). **Pendente de decisão.** Se ligado por
   default, vira baseline das medições seguintes.
2. **Curto-circuito do "sem lastro"** — `--top-p` (nucleus) feito e
   medido: reduz densidade mas não a cauda rara (ver
   `docs/FASE7_QUALIDADE.md` §5). Métrica objetiva (densidade + faixas
   de contagem unigram) já está no `gerar`. **Filtro de document
   frequency feito** (`AMADEUS_MIN_DF=3`, v9): PPL IV −5,3% e cauda
   rara na geração de ~64% → ~43% (§7). Próximo candidato: filtrar
   números/códigos (`q\d+`, ISBN, horas) que ainda aparecem na saída.
3. **Mistura narrativa no v7** — checar coesão com a narrativa pub na
   geração. Ainda não avaliado (é julgamento do usuário).

Feito na Fase 7 (mecânico, `docs/FASE7_QUALIDADE.md`): `--continuar`,
métrica densidade/lastro, reprodutibilidade por seed, remoção de IDs
Carolina, v8 retreinado e verificado, `--top-p`.

**Notas (2026-11-07, início da Fase 5):** Cada escalar fecha com: código
+ teste + número held-out + doc. Produção (`wikipedia_narr.gguf`) só muda
quando o ganho no clone da Fase 0 for positivo.

## Perguntas da lousa restantes

3. "O que mede bom": perplexidade de superfície em held-out vs n-gram +
   pares mínimos grammaticais (BLiMP-style) gerados pelo compilador.
4. EM de lambdas: held-out ou KN (Fase 1).
5. Corpus: amostragem uniforme ao longo do dump, com filtro de qualidade.
