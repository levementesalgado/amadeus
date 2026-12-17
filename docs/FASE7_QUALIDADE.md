# Fase 7 — qualidade da geração (2026-11-11)

Avaliação do usuário (2026-11-08) sobre o subpalavra: tenta aumentar a
complexidade mas parece **sem lastro**; a vantagem é a **densidade**
(menos token por palavra). Ação: manter o subpalavra e buscar qualidade.

## 1. `--continuar` (mecânico, feito)

`gerar` parava no primeiro `lex == 0` (ponto). Prompts como "o Brasil é
um país grande" rendiam < 10 palavras. Agora `--continuar` retoma com o
histórico atual até completar `n` tokens novos (até 12 voltas; se o
sampler devolve 0 sem avançar, injeta um ponto e segue). O `decompilar`
respeita pontos internos: cada frase é capitalizada e termina em `.`,
em vez de truncar na primeira.

## 2. Métrica de densidade e lastro (feito)

`gerar` imprime, por geração:

```
60 tokens / 56 palavras = 1.07 tok/palavra | lastro: freq 12 | med 10 | rara 34 | fora 0 | cnt médio 4148.5
```

- **densidade** = tokens novos / palavras (token não-continuação, não
  pontuação). É a métrica que o usuário viu: subpalavra tem > 1.0
  porque partes continuam a mesma palavra.
- **lastro** = faixa de contagem unigram (`freq` ≥100, `med` 10–99,
  `rara` 1–9, `fora` = 0) das palavras geradas + contagem média.
  Objetiva o "sem lastro": hoje ~60% das palavras saem como raras.
- Exemplo (seed 7, 60 tokens): v7 subword 1.07 tok/palavra,
  cnt médio 4148; v7c 1.00, cnt médio 549. (Contagem média oscila muito
  com 60 tokens; comparar em `--reps` maior.)

## 3. Reprodutibilidade por seed (bug corrigido)

O mesmo `--seed` gerava saídas diferentes entre processos. Causa:
`HashMap` do Rust tem hasher com seed aleatória por processo, e três
pontos de amostragem varriam o mapa na ordem de iteração:

- `Lexico::do_modelo` (`gerar`): `form_to_id` com "Brasil"/"brasil" —
  duas passadas determinísticas (minúsculas primeiro, resto por id).
- `TripleGrammar::sample_lex_map` e `sample_t2_dist`: seleção de
  exploração e varredura cumulativa agora ordenadas por chave.
- `TripleGrammar::sample_cohesive`: `m.values().sum()` (ordem de soma
  em `f32`) e a lista de candidatos agora ordenadas por id.

Teste: `amadeus_m::triple_grammar::reproducibilidade_tests` (mesmas
entradas em ordens de inserção opostas → mesma amostra). Verificado
por processo: cascata, SNN, dois-fases e subpalavra todos estáveis.

## 4. Vazamento de IDs Carolina no corpus (corrigido, retreino a fazer)

O `<title>` do TEI Carolina é o **ID** (`WIK000577417dq`), não o título.
O `carolina_load.py` escrevia `# {title}` como cabeçalho e o `limpar`
não removia os IDs do corpo: **3000 em `wik`, 13456 em `uni`** — um por
arquivo, virando "palavra" de alta frequência (apareceu na geração:
`wik000819363fi`). Correção: não escreve cabeçalho quando o título é ID
e `limpar` remove `(WIK|UNI|PUB|SOC|DAT|LEG|JUD)\d{6,}[a-z]*`.
Corpora regenerados (0 IDs em `wik` e `uni`) e **v8 retreinado**
(`training/wikipedia_v8.gguf`, 1,2 GB, subword, spills `v8`).

Resíduo medido no corpus de treino (2026-11-11, depois da limpeza dos
IDs): `wikitable` 36 ocorrências, `style=` 14, `imagem=` 14, `class=` 8,
`label1=` 2 — todas em `wikipedia_resampled` (40 MB); zero em Carolina e
narrativa. É 0,0001% do corpus: não justifica regenerar. O `limpar` de
`tools/resample_dump.py` e `tools/carolina_load.py` ganhou aspas simples
e linhas de tabela (`{|`, `|}`, `|chave=`) para as próximas gerações.

### v8 verificado

- Bandas 9/9, prompt dourado 6/6 (`lex_forms` e `lexicon.all`),
  `lex_forms` 225.691, top-1000 696/1000 em `lex_forms` e 1000/1000 em
  `lexicon.all`.
- PPL no clone da Fase 0 (`--max-train-tokens 300000`): `PPL_lex`
  4963,52; `PPL_lex_IV` 608,54; `PPL_palavra(IV)` 1375,49;
  `PPL_palavra_reconstruida_IV` 2566,63 — mesmo patamar do v7.
- Geração não emite mais IDs (`wik000…`): era o vazamento, não a
  amostragem.

## 5. `--top-p` (nucleus, opt-in)

Knob de geração (`g.hier.clause.top_p`, default `0.0` = desligado);
corta a cauda de candidatos improváveis antes de amostrar. Não afeta PPL
nem o treino. Medido no v8 (seed 7, `--continuar --n 60`, 3 reps):

| top-p | densidade (tok/palavra) | freq | med | rara | cnt médio |
|------:|--------------------------|-----:|----:|-----:|----------:|
| 0 (off) | 1,07–1,11 | 8–9 | 6–15 | 33–40 | 2.210–8.193 |
| 0,9 | 1,05–1,09 | 4–13 | 6–19 | 32–38 | 653–15.349 |
| 0,7 | 1,02–1,05 | 4–11 | 12–14 | 36–39 | 3.961–6.266 |

Efeito: **reduz a densidade** (menos tokens de continuação por palavra,
ou seja, palavras mais "inteiras"), mas **não reduz a fração de palavras
raras**. Continua determinístico por seed (`--top-p 0.9` verificado).

## 6. Onde está o "sem lastro" (diagnóstico)

`fora` é sempre 0 — todas as palavras geradas existem no unigram. O que
o usuário chama de "sem lastro" é a **cauda rara** (contagem < 10):
~60–70% das palavras geradas. O top-p não move esse número, então a
origem não é só a cauda de amostragem. As saídas trazem
estrangeirismos/topônimos/termos de tabela que o próprio corpus contém
(`usmc`, `watz`, `oligochaeta`, `zonghengj`): o modelo aprendeu a
distribuição do corpus, que é uma Wikipédia com nomes próprios e
resíduos. Atacar isso é **mexer no corpus** (filtro por document
frequency), não no sampler.

## 7. Próximo passo proposto (mecânico)

Filtro de **document frequency** no corpus: manter token só se aparece
em ≥ N artigos (ex.: N = 3 ou 5). Nomes próprios de um único artigo e
resíduos caem; vocabulário comum fica. Retreinar v9 e medir `rara` e
`cnt médio` antes→depois com o mesmo prompt/seeds. É a alavanca objetiva
para o "sem lastro" — o top-p já mostrou que sampler sozinho não resolve.

### 7.1 Implementação e medição do DF (v9)

`train_wikipedia` ganhou `AMADEUS_MIN_DF=N` (default 0/1 = desligado):

- `contar_df`: conta em quantos **documentos** (artigo wiki ou romance)
  cada palavra minúscula aparece — repetição no mesmo documento conta 1.
- `filtrar_df`: troca por espaço só as palavras com `df < N`, antes do
  Morfessor; números, hífens e pontuação ficam.
- Só documentos de treino entram na contagem e no filtro; o held-out
  permanece intocado.
- Testes: `cargo test --release --bin train_wikipedia df_tests` (3/3).

Distribuição medida no corpus de treino (6.024 documentos, 206.380
tipos, 6,24M tokens):

| corte | tipos removidos | tokens removidos |
|---|---:|---:|
| df < 2 | 56,3% | 2,97% |
| df < 3 | 68,8% | 4,32% |
| df < 5 | 78,5% | 6,11% |
| df < 10 | 86,8% | 9,09% |

Escolha: **df ≥ 3** — remove a maior parte do vocabulário de cauda
pagando 4,3% dos tokens.

### 7.2 Resultado v9 (held-out e geração)

PPL no clone controlado da Fase 0 (`mede_fase0`, 300k tokens; o held-out
é o mesmo e **não** é filtrado — só o treino):

| métrica | v8 (sem filtro) | v9 (df≥3) | Δ |
|---|---:|---:|---:|
| `PPL_lex` | 4963,52 | 4805,51 | −3,2% |
| `PPL_lex_IV` | 608,54 | 576,07 | −5,3% |
| `PPL_palavra(IV)` | 1375,49 | 1270,67 | −7,6% |
| `PPL_palavra_reconstruida_IV` | 2566,63 | 2411,76 | −6,0% |

`n` muda um pouco (364.270 → 364.682 tokens) porque o vocabulário de
treino define a tokenização do held-out; a comparação é no mesmo split.
**Ganho held-out positivo**, então o filtro é adotado no treino (opt-in
`AMADEUS_MIN_DF`, default desligado para reprodutibilidade dos GGUFs
antigos).

Geração (`--continuar --n 60 --reps 5 --seed 7`, subword):

| | densidade | freq | med | rara | cnt médio |
|---|---|---:|---:|---:|---:|
| v8 | 1,07–1,13 | 6–9 | 6–15 | **32–40** (~36) | 1.228–8.193 |
| v9 | 1,00–1,11 | 7–12 | **20–26** | **20–30** (~24) | 302–12.214 |

A cauda rara caiu de ~64% para ~43% das palavras geradas, e a faixa
média subiu — é o "lastro" aparecendo. A densidade ficou no mesmo
patamar. Determinismo por seed confirmado no v9; `cargo test --release
--lib` 16/16.

Fumaça v9: prompt 6/6; top-1000 700/1000 em `lex_forms` e 996/1000 em
`lexicon.all` (4 formas removidas pelo DF: `murayama`, `avalanchas`,
`blons`, `chincha`).

**O que ainda não foi atacado:** a geração continua emitindo números e
códigos (`0-8386-7796-7`, `q89011555`, `13h20min`, anos) — não entram na
métrica de lastro (não são alfabéticos), mas visualmente pesam. Candidato
mecânico: filtrar tokens dominados por dígitos/`q\d+`/ISBN no corpus e
medir de novo.

### 7.3 Filtro de ruído numérico/markup (opt-in)

Implementado em `src/amadeus_m/corpus.rs` (`is_ruido_numerico`) e ligado
no `train_wikipedia` por `AMADEUS_FILTRO_RUIDO=1` (default desligado,
nenhum GGUF antigo muda). Descarta a sentença quando:

- contém marcador forte: ISBN, URL, `wikitable`, `style=`, `align=`,
  `categoria:`, `imagem=`, `ficheiro:`, `predefinição:`;
- ou tem ≥30% de tokens numéricos/código (`1920`, `q1`, `12:30`,
  `2ª`) numa sentença de pelo menos 4 tokens.

Números comuns em prosa ("Ele tinha 3 anos e 2 meses") passam. 4 testes
unitários no módulo.

Medição (clone da Fase 0, v9, mesmo orçamento de 300k tokens; o
held-out não é filtrado):

| métrica | base | com filtro |
|---|---:|---:|
| `PPL_lex_IV` | 576,07 | **609,35** (pior) |
| `PPL_palavra(IV)` | 1270,67 | **1325,72** (pior) |
| `PPL_palavra_reconstruida_IV` | 2411,76 | **2580,24** (pior) |
| rara(1–9) PPL | 171735,70 | **175876,40** (pior) |

Foram descartadas 5.918 de 123.044 frases de treino (4,8%).

**Veredito: não adotar.** O filtro tira frases que também davam contexto
útil; com orçamento fixo o modelo vê mais do restante do corpus e ainda
assim piora em todas as métricas. Fica opt-in e desligado por padrão.

## 8. `--dois-fases` como default? Comparação feita — manter opt-in

5 prompts, v9, seed 7, `--continuar --n 30`, mesmo pipeline. O fatorado
só é alcançável com `--sem-snn` (o modo SNN tem precedência no `gerar`).
Resultado: **os dois modos sem SNN degeneram** em repetição e markup,
quase independente do prompt:

```
3 aa seu 00 pronome extra } foram nestoriano de com declarou de posey
pequena = cuba da dos de cabrera tinha os é sur diretor das.
```

O mesmo trecho aparece em prompts diferentes — atrator da cascata sem a
amostragem coesa do SNN. Com o default (SNN), a saída é variada e
coerente. Portanto o IV 409 vs 606 **não se traduz em geração
utilizável**; não ligar `--dois-fases` como default. Só faria sentido
com um modo SNN+fatorado e limpeza de markup — experimento maior, não
mecânico.

### 8.1 SNN + fatorado (`--snn-fatorado`) — implementado

`TripleGrammar::snn_context_dist` usa o cubo fatorado como distribuição
de contexto no produto de especialistas do modo SNN (`sample_cohesive_ctx`,
peso 1), em vez do CUBO `clause` do `--ctx`. Exposto por
`gerar --snn-fatorado` / `AMADEUS_SNN_FATORADO=1`; sem fatorado no GGUF
cai no comportamento de `--ctx`.

Protocolo: v11, mesmo prompt ("o Brasil é um país grande"), `--n 40
--reps 2 --seed 7 --continuar`, subword + raízes extras. Acerto de
contexto por ordem 2 e lastro:

| modo | n=2 | rara por sequência | cnt médio |
|---|---:|---:|---:|
| SNN puro | 6,8% | 13 / 20 | 5.321 / 3.262 |
| `--ctx 1.0` | 32,1% | 2 | 37.577 |
| `--snn-fatorado` | **50,6%** | 1 / 0 | 76.795 / 52.521 |

Positivo no critério objetivo (contexto e cauda rara), mas é **1 prompt
× 2 repetições**: o padrão continua `w = 0` até a avaliação subjetiva do
texto.

## 9. Estado da Fase 7

Feito e medido: `--continuar`, densidade/lastro, reprodutibilidade por
seed, IDs Carolina, v8 limpo, `--top-p`, filtro DF + v9 (PPL IV −5,3%,
cauda rara ~64% → ~43%). Feito e verificado na geração com o v11: markup
residual (`{`, `}`, `|`, `=`) é descartado no `decompilar` do `gerar`.
Feito e medido como negativo: filtro de ruído numérico/markup no treino
(`AMADEUS_FILTRO_RUIDO=1`, §7.3) — IV 576→609, então segue desligado.
Números/códigos do corpus (anos, ISBN, `q\d+`) continuam saindo. A
decisão de adotar o v9 como produção é do usuário (julgamento visual).
