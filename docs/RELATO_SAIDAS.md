# Relato completo de saídas — pipeline de geração texto→texto (2026-11-07)

Escopo: tudo que foi medido nesta sessão com `train_wikipedia → GGUF → gerar`,
saídas verbatim, características observáveis e **causa no código**.
Finalidade: servir de pauta para redesenho da arquitetura.

## 1. Corpus e experimentos

| Experimento | Corpus em `training/wikipedia` | Treino | GGUF | Formas no léxico |
|---|---|---|---|---|
| E1 — baseline | 25 arquivos, 1,36 MB | `--max-tokens 50000` | 33 MB | 19,696 |
| E2 — dump sujo | 3,032 arquivos, 71,8 MB | `--max-tokens 14000000 --spill-dir` | 52 MB | 295,609 |
| E3 — reclean | 2,464 arquivos, 40 MB (568 descartados) | `--max-tokens 14000000 --spill-dir` | — | 167,762 |

Reclean: `html.unescape`, remove `<ref>`, `<gallery>`, `<!--`, `==` headings,
listas, URLs, templates, `[[links]]`, e `'''`/`''` de negrito/itálico.
Resultado: `grep "''"` = 0 nos `.txt`. Antes: 2,972/3,032 arquivos com `''`,
2,855 com `&quot;`, 2,960 com `==` ou `{{`.

Viés alfabético: a extração do dump `ptwiki-latest-pages-articles.xml.bz2`
(2,6 GB, 2026-11-01) pegou as primeiras páginas do dump = início do alfabeto
(`Astronomia`, `América Latina`, `Albino Forjaz…`). É por isso que as saídas
contêm nomes científicos/taxa (`gnathostomulida`, `dualib`, `socceroos`).

## 2. Saídas verbatim (`src/bin/gerar.rs`)

Comando-padrão: `gerar "o Brasil é um país grande" --n 20 --seed 7`

- **E1 (50k, lambda pré-fix):**
  ```
  [0] É um país produtividade benefício recomendou cromossomo expoente densidade ...
  ```
- **E2 (14M dump sujo):**
  ```
  [0] É país filosofal'' arameu braquiando gnathostomulida envolvido espousal ...
  ```
- **E3 (14M reclean):**
  ```
  [0] É país webcasts pré-sinápticas nations sten boeing quiniou ln apenas ...
  [0] É país subsequente habitada fiscalize faliram luísa egypto sha'are ...
  [0] Astronomia gasset ótima projectismo ígneo mahjub olimpinho ...
  ```
  Mesmo com `''` removido e léxico 295k → 167k, saídas continuam salada:
  nomes próprios, taxa, termos raros, inglês, truncamentos (`sha'are`).

Determinismo: `--seed 7` duas vezes = mesma saída; seeds 8/9/42 divergem
na posição 4 em diante. Prompt sempre gera `É país` nos primeiros tokens.

OOV: aviso recorrente `o, Brasil, um, grande` fora do léxico. Causa: o
léxico é construído por `Compiler::new("underworld")` a partir de
`underworld/lingua/raizes/*.txt` — formas de enraizamento, não formas de
superfície. `tokenize` em `compiler.rs:1000` mantém `'` dentro do token
(`is_alphabetic || '\''`), então `sha'are` vira léxico próprio e nunca é
corrigido para `share`.

## 3. Lambdas (pesos de interpolação)

Antes do fix (treino 50k):
```
ordem 1: 1.0000  ordens 2-9: 0.0000
```
Probe sintético (10 tokens ×200, pré-fix), nhanh: `inicial
[0.5010 … 0.0020]` → `após 10 [0.8946 …]` → `final [1.0, 1.8e-11,
2e-23, 3.9e-37, 1e-45, 0.0…]` (subnormal/até zero em ordens 6-9).
Causa em `hypercube.rs:262` (pré-fix): `gamma_sum[n] += lambda[n]*probs[n] /
numerador` sem normalizar por oportunidade. Ordem `n` só contribui quando
`i>n` em `max_n = min(order,i)`; ordem 1 tem `(L-1)` oportunidades, ordem 9
tem 1. A atribuição é proporcional ao lambda antigo — cada passo fragmentado
por cláusula multiplica ordens altas por fração <1, decaimento geométrico
até o canto `[1,0,…]`.

Fix em `hypercube.rs:242`: normaliza por `opp[n]` + piso Dirichlet
`PRIOR = 0.02`. Mesmo probe pós-fix estabiliza em
`[0.4411 0.1288 0.0895 0.0728 0.0633 0.0570 0.0524 0.0489 0.0462]`.

Lambdas finais em treino real E3:
```
ordem 1: 0.1852  ordem 2: 0.3296  ordem 3: 0.2554  ordem 4: 0.0392
ordem 5: 0.0419  ordem 6: 0.0421  ordem 7: 0.0380  ordem 8: 0.0395  ordem 9: 0.0290
```
`gamma` nunca foi registrado — só o lambda final. No fix pré-correto,
`lambda_new ∝ gamma_sum`, então os histogramas colapsados acima são os
histogramas de gamma normalizados.

Lambdas atuais não são uniformes: ordem 2 e 3 concentram 58,5% da massa,
ordens 4-9 somam 24,9%. Ainda há viés de oportunidade residual (atribuição
continua ∝ lambda antigo).

## 4. Treino e métricas

- SNN (fases 9-11 de `train_wikipedia`): Top-1 93–95% / Top-3 98–99% em
  todos os experimentos. Métrica alta e a geração ruim coexistem porque a
  SNN é avaliada nos mesmos tokens frequentes do treino, não em held-out.
- Self-play: 12–26% aprovado, score médio 0.65–0.72. Filtro local aceita
  majoritariamente saídas curtas.
- `hierarchical.rs:39`: `clause.train` é chamado por cláusula (milhares de
  vezes por treino) — é o que multiplicava o passo EM fragmentado.
- `hypercube.rs:215`: unigrama acumula `ln_1p` iterado (log-log), mas
  `total_lex` cresce linear. `pu = unigram/total_lex` não é frequência
  linear — ruído secundário no denominador do EM e no fallback.

## 5. Geração — características que o código impõe

1. **Sparsidade estrutural de ordens altas.** `pack8d` (hypercube.rs:28) empacota
   cada token em 128 bits com lex_hash, morph, syn, punct, style, clause,
   orth, graph, phonetic, semantic. Contexto de 9 tokens = 1152 bits →
   colisão prática zero. Nenhum contexto de ordem 9 repete: `sum=1`
   sempre.
2. **`MIN_SUPPORT = 3.0` (hypercube.rs:338):** `support = sum/3`. Contexto
   com `sum=1` entra com peso ×0,33; massa não usada "desce" para ordem
   menor. Na prática, geração só enxerga ordem 1–2 + unigram.
3. **`unigram_weight` default 0.10 (hypercube.rs:89):** mistura unigram
   global proporcional `uw*cnt/total_lex` em toda amostra — espalha massa
   para palavras frequentes sem contexto.
4. **`graph` spread com `alpha = 0.3`:** espalha massa entre top-20 tokens
   com similaridade Hamming >0.5 sobre assinatura de 32 bits. Com léxico
   sujo, similaridade é ruído.
5. **Temperatura + explore:** `temp` baixo (0.3) não resolve, porque os
   pesos já vêm achatados por (1)+(2); `explore` aleatório ignora a
   distribuição inteira em 8% das chamadas (hypercube.rs:402).
6. **T2/T3 da TripleGrammar não participam do caminho quente de cláusula:**
   `hierarchical.rs` amostra direto de `HyperCube`; gramática T2/T3/SNN só
   modulam marginalmente.
7. **OOV do prompt:** a frase de teste contém palavras fora do léxico
   enraizado (`o`, `Brasil`, `um`, `grande`). O gerador começa a partir do
   primeiro token reconhecível e mascara o problema: `É país …` é o que
   resta da instrução.

## 6. Arquivos do pipeline

- `src/bin/train_wikipedia.rs`: coleta, `Compiler::compile`, treino por
  frase, SVD GRAPH, SNN, self-play, save. `--spill-dir` habilitado em
  `grammar.hier.*`.
- `src/bin/gerar.rs`: carrega GGUF via `load_gguf`, usa `lex_forms` para
  compilar prompt, `--seed`, `--temp`, `--sem-snn`, `--comparar`.
- `src/amadeus_m/hypercube.rs`: `HyperCube{order, table, unigram, lambda,
  shards, spill_enabled}`, `pack8d`, `train`, `em_train_lambdas`,
  `sample_lex_modulated`.
- `src/amadeus_m/ctx_table.rs`: `CtxTable` + `Candidate` 6 B
  `repr(C,packed)` com `cnt:u16` log-quantizado; 50 B/entrada (vs 182 B
  HashMap+Vec).
- `src/amadeus_m/shard.rs`: shard v3 `AMDSHRD3` com candidatos 6 B;
  v2 legível via buffer `scratch`.
- `src/amadeus_m/compiler.rs`: `Compiler` (tokenize:1000, compile:844),
  `Token7` 20 B, `lex_forms`.

## 7. Para a lousa — perguntas de redesenho

1. Tokenização: raiz morfológica ou formas de superfície? O OOV atual mostra
   que o léxico de enraizamento não cobre o prompt. BPE/wordpiece em vez de
   token por forma?
2. Contexto: `pack8d` de 128 bits/token garante unicidade, mas também
   garante `sum=1` em ordem 9. Ordem máxima útil com este corpus?
3. O que mede "bom"? Hoje: Top-1 da SNN em treino (93%) + self-play
   (12%) — nenhum em held-out. Perplexidade em narrativa não-vista?
4. EM de lambdas: em-amostra (conta inserida antes) → `probs=1.0` para
   contexto único. Held-out ou suavização para distinguir ordens?
5. Corpus: wikitexto limpo ≠ texto enciclopédico. Amostragem uniforme
   através do alfabeto/tema, sem viés alfabético?
6. Ordem de investimento: otimizar `CtxTable`/shard (memória) ou o gargalo
   gerador (`MIN_SUPPORT`, `unigram_weight`, `graph spread`)?
