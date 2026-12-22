# Descobertas medidas (até 2026-11-15)

> Consolidação dos achados experimentais das Fases 0–7. Cada linha aponta
> para o documento que tem a tabela completa e o comando de reprodução.
> Nada aqui é estimativa: são números medidos no código/corpus do repo.

## 1. Estrutura e custo

| # | Descoberta | Medida | Fonte |
|---|---|---|---|
| 1 | `Token7` cabe em 20 B sem padding | 10 campos, `repr(C)` | README §2, `token7.rs` |
| 2 | A chave de contexto cabe em 128 bits, mesmo com fonética/semântica | `pack8d` u128 | DIAGRAMAS §1.3 |
| 3 | `CtxTable` é ~3,6× mais compacta que o `HashMap` antigo | 50 B vs 182 B por contexto (200k) | DIAGRAMAS §2 |
| 4 | Shard em disco evita o pico de RAM | 1,167 M ctx = 13,06 MB de índice + 26,45 MB em disco | DIAGRAMAS §2.4 |
| 5 | O modelo de produção v9 ocupa 1,2 GB + 736 MB em 68 shards | spill acima de 1 M ctx | `training/` |

## 2. Modelo e qualidade

| # | Descoberta | Medida | Fonte |
|---|---|---|---|
| 6 | A SNN aprende POS de verdade em held-out | 73,06% top-1 vs 36,42% da majoritária | FASE0_MEDICOES §SNN |
| 7 | `MIN_SUPPORT=500` é o melhor ponto na métrica de produção | base IV 606,02; fatorado 408,97; rara 125k (vs 207k em 3) | GAINS_ESCALARES |
| 8 | O fatorado é melhor em PPL que a cascata | IV 408,97 vs 606,02 (clone, 300k) | GAINS_ESCALARES |
| 9 | Mas o fatorado **sem SNN degenera na geração** | repetição do mesmo atrator em 5 prompts | FASE7_QUALIDADE §8 |
| 10 | O subword aumenta densidade, mas piora PPL por palavra | 2567 vs 1433 na palavra reconstruída; densidade 1,07–1,13 | FASE5_OTIMIZACOES |
| 11 | KN modificado não compensa | IV 606→621; fatorado 409→435 | KN_MOD |
| 12 | Top-p reduz densidade, não a cauda rara | 1,11 → 1,05 (p=0,9) → 1,02 (p=0,7); rara 33–40/54 em todos | FASE7_QUALIDADE §5 |
| 13 | O "sem lastro" não é OOV | `fora` = 0 em todas as gerações; ~60–70% das palavras são raras (cnt < 10) | FASE7_QUALIDADE §6 |
| 14 | Filtro de document frequency melhora held-out e lastro | PPL IV 608,54→576,07 (−5,3%); palavra reconstruída 2566,63→2411,76 (−6,0%); rara ~64%→~43% | FASE7_QUALIDADE §7 |
| 15 | O DF paga pouco corpus por muita cauda | remove 68,8% dos tipos, só 4,3% dos tokens | FASE7_QUALIDADE §7.1 |
| 16 | v9 cobre o essencial do vocabulário | prompt 6/6; top-1000 700/1000 em `lex_forms`, 996/1000 em `lexicon.all` | FASE7_QUALIDADE §7.2 |

## 3. Bugs e higiene

| # | Descoberta | Medida | Fonte |
|---|---|---|---|
| 17 | O mesmo `--seed` não era reprodutível entre processos | 3 amostradores varriam `HashMap` (hasher aleatório) | FASE7_QUALIDADE §3 |
| 18 | IDs Carolina vazavam como palavras | 3.000 em `wik` + 13.456 em `uni` | FASE7_QUALIDADE §4 |
| 19 | Resíduo de tabela wiki é irrelevante | 36 `wikitable` + 14 `style=` + 14 `imagem=` em 40 MB (~0,0001%) | FASE7_QUALIDADE §4 |
| 20 | `--continuar` é necessário para prompts curtos | sem ele a geração para no primeiro `lex == 0` | FASE7_QUALIDADE §1 |
| 21 | O `underworld.gguf` é um demo, não produção | 230 KB, 500 sequências PCFG | `gen_underworld_gguf.rs` |

## 4. Descobertas negativas (não adotadas)

| Tentativa | Resultado | Decisão | Fonte |
|---|---|---|---|
| Subword como default | PPL por palavra reconstruída 2567 vs 1433 | opt-in `AMADEUS_SUBWORD=1` | FASE5_OTIMIZACOES |
| KN modificado | piora IV (606→621) e fatorado (409→435) | opt-in, default off | KN_MOD |
| Top-p como solução do lastro | não move a fração rara | knob opt-in, não resolve sozinho | FASE7_QUALIDADE §5 |
| Fatorado como default | geração sem SNN degenera | mantido opt-in | FASE7_QUALIDADE §8 |
| KN completo (MOD+CONT por visão) | IV 596 vs 576; fatorado 419 vs 409 | opt-in, default off | KN_MOD |
| Filtro de ruído numérico/markup | IV 609 vs 576 no clone | opt-in, default off | FASE7_QUALIDADE §7.3 |

## 5. Como reproduzir

```bash
# PPL held-out no clone controlado (v9 com DF; sem a variável = v8)
AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt AMADEUS_SUBWORD=1 \
AMADEUS_MIN_DF=3 ./target/release/mede_fase0 \
  --max-train-tokens 300000 --ablate-tokens 60000 \
  --wiki-dir training/wikipedia_resampled \
  --gguf training/wikipedia_v9.gguf

# geração + densidade/lastro
AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt AMADEUS_SUBWORD=1 \
./target/release/gerar --modelo training/wikipedia_v9.gguf \
  --shards training/spills/v9 --continuar --n 60 --reps 5 --seed 7 \
  "o Brasil é um país grande"

# determinismo (mesmo hash nas duas execuções)
for i in 1 2; do AMADEUS_SUBWORD=1 ./target/release/gerar \
  --modelo training/wikipedia_v9.gguf --shards training/spills/v9 \
  --continuar --n 40 --reps 2 --seed 7 "o Brasil é um país grande" \
  2>&1 | grep '^\[' | md5sum; done
```

## 6. O que ainda não foi medido

- Qualidade subjetiva do v9 (julgamento do usuário; AGENTS.md).
- Filtro de números/códigos/ISBN no corpus → v10.
- Modo SNN+fatorado além do teste preliminar (1 prompt × 2 repetições):
  falta avaliar o texto e medir bigramas do corpus.
- Custo do DF em corpus maior (o v9 usou 6.024 documentos).

## 7. A chave do CUBO precisa ser reproduzível na inferência (2026-11-15)

**Sintoma.** O v10 tem 34.006.477 contextos `clause` e carrega com todos os
shards, mas a geração parece não usar memória: `contexto: 3/2893 consultas
acertaram (0,10%)`.

**Causa.** A chave do `pack8d` inclui dimensões que o treino preenche e a
geração não reproduzia:

- `assign_dependencies` vê a frase inteira, inclusive o futuro;
- o `Compiler` preenche `graph`, `orth`, `phonetic`, `semantic` e `style`;
- a geração usava `Token7::new`, com essas dimensões zeradas, e recalculava
  a sintaxe só sobre o histórico.

**Mitigações implementadas.**

1. `compiler::completar_features` reconstrói as dimensões a partir da forma;
   `TripleGrammar::id_morph_form` + `completar_token` + `enriquecer_seed`
   aplicam isso a prompt e tokens gerados. Em n-gramas do corpus: 0,2% →
   2,8%.
2. `AMADEUS_DIM_MASK` treina com uma chave só de dimensões reproduzíveis e
   a persiste em `amadeus.dim_mask`. `0x13` = LEX|MORPH|PUNCT. O v11 foi
   treinado assim.
3. `gerar` conta `lookups`/`hits` e imprime a taxa.

**Números.** Com `0x13`, n-gramas do corpus de treino acertam 81,3%
(n=1 97,4%, n=2 83,7%, n=3 61,5%; em amostra). Na geração real do v11, a
taxa é 11,15% (199/1.785), contra 0,10% do v10. O ganho é de duas ordens de
magnitude, mas a maior parte ainda cai no unigram.

**Hipótese descartada.** O treino precede cada oração com um token de
resumo, e a geração plana da SNN não reproduzia essa unidade. Testou-se
gerar com `[resumo, tokens da oração]`, fechando na mesma pontuação do
treino: **10,89%** (189/1.735), sem ganho sobre 11,15%. O resumo não
explica a lacuna.

**Morfologia também não é o lever.** Duas medições independentes:

- morfologia canônica do lexema em vez da amostrada pelo T2: **11,57%**
  (203/1.755), dentro do ruído de 11,15%;
- retreino v12 com chave sem `MORPH` (`0x11` = LEX|PUNCT): **11,37%**
  (328/2.886). Em n-gramas do corpus a taxa sobe de 81,3% para 84,8%
  (n=1 99,3%, n=2 87,9%, n=3 65,9%), mas a geração real não se move.
  O v12 tem 56 shards canônicos, 28.002.830 contextos em shard e 439.502
  no blob. Detalhes em `docs/EXPERIMENTO_V12.md`.

**Lacuna restante.** A sequência gerada diverge dos n-gramas vistos. Nem o
resumo da oração, nem a morfologia, nem a composição da chave explicam a
taxa de 11%. O próximo passo com chance real é atacar a qualidade da
geração: amostragem, cascata T3/SNN e coerência local. A seção 8 mede onde
essa perda acontece.

## 8. Onde a geração perde o contexto (2026-11-15)

Experimento completo em `docs/EXPERIMENTO_CASOS.md`. Cinco medições novas,
todas com instrumentação versionada.

**Por ordem.** O total de 11% é uma ordem 1 quase perfeita somada a uma
ordem 2 que não acerta. Padrão SNN, 5 repetições, prompt
"o Brasil e um pais grande":

| Ordem | v11 | v12 | Corpus (v11, em amostra) |
|---|---:|---:|---:|
| n=1 | 95,2% | 99,4% | 97,4% |
| n=2 | 3,0% | 1,9% | 83,7% |
| n=3 | 0,0% | 0,0% | 61,5% |

**Por posição.** A primeira transição depois do prompt já falha (0/5 no
v11 e no v12); não há acúmulo de erro a partir de um começo bom.

**Os bigramas gerados não existem no corpus.** Com 300 arquivos e 155.392
pares de lexemas (controle de 100,0%), só **1/290 (0,3%)** dos bigramas do
v11 e **2/300 (0,7%)** do v12 aparecem no corpus. Isso encerra a linha de
investigação da chave: nenhuma máscara encontraria um par que não existe.

**O modo SNN descarta o contexto previsto.** Em `generate_with_snn`, o
lexema final vem de `sample_cohesive` (features + tópico + sufixo +
frequência), não do `cubo_lex`. Medido com `snn_passos`/`snn_mantidos`:
**4/294 (1,4%)** no v11 e **5/300 (1,7%)** no v12. A taxa de 11% mede a
consulta de uma previsão que a geração descarta em 98% dos tokens.

**Os modos diferem.** 3 repetições:

| Modo | Modelo | Consulta ao CUBO | Bigramas no corpus |
|---|---|---:|---:|
| SNN | v11 | 11,15% | 0,6% |
| SNN | v12 | 11,35% | 1,1% |
| cascata | v11 | 3,76% | 20,2% |
| cascata | v12 | 26,20% | 15,9% |
| duas fases | v11 | não consulta o CUBO `clause` | 22,2% |
| duas fases | v12 | não consulta o CUBO `clause` | 22,2% |

A cascata é o único modo em que o contexto governa o lexema, e é onde o
v12 mostra ganho real (26,20% contra 3,76%). A geração em duas fases usa o
cubo fatorado e nem consulta o `clause`. `--dois-fases` sozinho é
ignorado: precisa de `--sem-snn`.

**Artefatos.** `training/wikipedia_v10.gguf` + `training/spills/v10`
(68 shards, 758 MB); `training/wikipedia_v11.gguf` + `training/spills/v11`
(58 shards, 662 MB, `0x13`, modelo medido); `training/wikipedia_v12.gguf`
+ `training/spills/v12` (56 shards canônicos, 642 MB, `0x11`,
experimento).

## 9. Condicionar a SNN ao contexto (2026-11-15)

Experimento completo em `docs/EXPERIMENTO_SNN_CTX.md`. O modo SNN
descartava a previsão do CUBO em 98% dos tokens. `sample_cohesive_ctx`
combina a distribuição do contexto com o score coeso por produto de
especialistas, `P(w) ∝ P_ctx(w)^w · P_coeso(w)^(1-w)`, atrás de
`--ctx W` / `AMADEUS_SNN_CTX`.

Agregado de 3 prompts × 3 repetições, bigramas gerados presentes no
corpus:

| Config | v11 | v12 |
|---|---:|---:|
| SNN puro | 0,4% | 2,0% |
| `--ctx 0.7` | 16,6% | 19,2% |
| `--ctx 1.0` | **38,2%** | **45,6%** |
| cascata | 21,7% | 18,1% |
| duas fases | 22,8% | 22,6% |

Com `--ctx 1.0` o lastro também muda: palavras raras por sequência caem de
24 para menos de 1 e a contagem unigram média sobe de ~5 mil para ~52-62
mil. No v12 a ordem 2 do CUBO acerta 64,3% com `--ctx 1.0` (contra 5,9%
no SNN puro).

**Decisão.** O padrão segue `w = 0`: há número positivo, mas falta a
avaliação subjetiva do texto. A hipótese de promover a cascata a padrão
foi rejeitada por dominância (18% a 22% de bigramas, abaixo do `--ctx 1.0`
nos dois modelos).

## 10. A morfologia gerada diverge da canônica, mas não é o gargalo (2026-12-17)

O `gerar` ganhou um contador de **morph canônico**: para cada token gerado,
compara o `morph` do token com o `(id, morph)` que o léxico do GGUF guarda
para a forma de superfície. No v11, 22% a 44% dos tokens não batem.

Hipótese: como a chave do CUBO inclui `MORPH`, forçar a morfologia canônica
deveria recuperar contextos de ordem alta. Implementado opt-in
(`AMADEUS_MORPH_CANONICO=1`) e medido com o mesmo prompt/semente
(`bom dia`, n=30, seed 7):

| modo | morph canônico | ordem 2 | bigramas no corpus |
|---|---|---|---|
| SNN puro | 78,1% → 90,6% | 9,4% → **2,6%** | 0% → 0% |
| `--ctx 1.0` | 56,2% → 71,9% | 41,3% → **30,6%** | 20,0% → 26,7% |
| `--snn-fatorado` | 71,9% → 78,1% | 63,6% → **40,0%** | 16,7% → 16,7% |

A morfologia realmente diverge (confirma a suspeita), mas corrigi-la **não**
melhora o acerto de contexto: a ordem 3 continua em ~0% e a ordem 2 piora na
maioria dos modos. É o mesmo veredito do v12: o problema é a **sequência de
lexemas gerada**, que não é um caminho existente na tabela treinada, não a
codificação da chave. Fica opt-in e default desligado.

## 11. Decodificação restrita: uma iteração, critério não atingido (2026-12-17)

Plano da Fase 1: impedir que a geração saia do suporte treinado. Implementado
`--restrito` (`AMADEUS_RESTRITO=1`): se o candidato não existe no contexto
exato do último token, amostra um que exista (proporcional à contagem), e
prefere candidatos cujo par com o anterior também tenha contexto.

Prompt `bom dia`, v11, n=30, seed 7:

| modo | ordem 2 | ordem 3 | bigramas no corpus | rara/seq |
|---|---:|---:|---:|---:|
| SNN puro | 9,4% | 0% | 0% | 13 |
| `--restrito` | 9,1% | 0% | 4,2% | 7 |
| `--ctx 1.0` | 41,3% | 0% | 20,0% | — |
| `--restrito --ctx 1.0` | 39,6% | **23,5%** | **35,3%** | 0 |
| `--snn-fatorado` | 63,6% | 3,1% | 16,7% | 0–1 |
| `--restrito --snn-fatorado` | 19,4% | 3,3% | 12,0% | 1 |

Leitura: a restrição só recupera ordens altas quando combinada com `--ctx 1.0`
(ordem 3 sai de 0% para 23,5%, ordem 4 14,3%), porque é o único modo em que a
distribuição do CUBO governa a escolha. Mesmo assim não bate o critério de
parada do plano (ordem 2 ≥ 90%, bigramas ≥ 60%): o par (anterior, candidato)
frequentemente não existe na tabela, mesmo com o candidato dentro do contexto
do anterior. A tabela não tem o caminho para prompts arbitrários; insistir em
amostragem não resolve. Próxima rota do plano: híbrido com modelo instruct ou
corpus de diálogo.

**Variante fatorada (`--snn-fatorado`).** Usa o cubo fatorado como
distribuição de contexto no mesmo produto de especialistas. No v11, com
o mesmo prompt/semente (`n=40`, 2 repetições), o acerto de ordem 2 subiu
de 6,8% (SNN pura) para **50,6%** (contra 32,1% do `--ctx 1.0`), e a
cauda rara caiu para 0–1 palavra por sequência. Teste preliminar: falta
avaliação subjetiva e medição dos bigramas do corpus.
