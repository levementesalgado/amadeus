# Experimento: geração SNN condicionada ao contexto

Status: concluído em 2026-11-15. Resultado positivo no critério objetivo
(aderência ao corpus e lastro). O padrão **não** foi trocado: falta a
avaliação subjetiva, que é do usuário.

## Motivação

O experimento de casos (`docs/EXPERIMENTO_CASOS.md`) mediu que
`generate_with_snn` descarta a previsão do CUBO em 98% dos tokens: o
lexema final vem de `sample_cohesive`, que pontua por coesão de tópico,
bônus de sufixo e frequência, sem o contexto de palavras. Isso explica por
que só 0,3% a 1,1% dos bigramas gerados existem no corpus.

Hipótese: se o score coeso for combinado com a distribuição do CUBO para o
contexto, a saída volta a reproduzir transições do corpus sem perder o
filtro morfológico que o modo SNN oferece.

Segunda hipótese, testada no mesmo experimento: promover a cascata
(`--sem-snn`) a padrão. Ela já usa o contexto, mas foi medida junto para
comparação direta.

## Implementação

O CUBO `clause` produz `P_ctx(w)` para o histórico (a mesma distribuição
que `sample_lex_modulated` usa, com GRAPH quando configurado). O passo
coeso produz `P_coeso(w)` sobre o suporte compatível com
`(morph, syn_func, style)` / classe. As duas são combinadas por produto de
especialistas:

```text
P(w) ∝ P_ctx(w)^w · P_coeso(w)^(1-w),  w ∈ [0, 1]
```

e a temperatura é aplicada uma vez, no final. Com `w = 0` o `gerar` usa o
caminho antigo (`sample_cohesive`), então o padrão não muda; com `w = 1` o
contexto ordena os candidatos e o suporte coeso continua filtrando
morfologia e classe.

Código:

| Peça | Onde |
|---|---|
| `cohesive_scored` (extraído de `sample_cohesive`) | `src/amadeus_m/triple_grammar.rs` |
| `sample_cohesive_ctx` (produto de especialistas) | idem |
| `TripleGrammar::snn_ctx_weight` | idem |
| `gerar --ctx W` e `AMADEUS_SNN_CTX=W` | `src/bin/gerar.rs` |
| 4 testes de comportamento | `tests/snn_contexto.rs` |

## Protocolo

- Modelos: `training/wikipedia_v11.gguf` + `spills/v11` e
  `training/wikipedia_v12.gguf` + `spills/v12`.
- 3 prompts × 3 repetições, `--n 60 --seed 7 --continuar`.
- Prompts: `o Brasil e um pais grande`, `a historia do Brasil colonial`,
  `rio de janeiro e uma cidade`.
- Métrica principal: fração de bigramas de lexema gerados que existem no
  corpus (300 arquivos, 155.392 pares, mesmo tokenizador; controle de
  100,0%).
- Métricas secundárias: taxa de consulta ao CUBO (por ordem), lastro
  (palavras freq/med/rara) e velocidade.

Comando de uma célula:

```bash
AMADEUS_DIAG=1 AMADEUS_DIAG_ARQUIVOS=300 \
AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt AMADEUS_SUBWORD=1 \
./target/release/gerar --modelo training/wikipedia_v12.gguf \
  --shards training/spills/v12 --continuar --n 60 --reps 3 --seed 7 \
  --ctx 1.0 "o Brasil e um pais grande"
```

## Resultados

Agregado das 9 sequências por configuração (≈ 530 bigramas por célula).

| Config | v11 bigramas | v12 bigramas | v11 consulta | v12 consulta |
|---|---:|---:|---:|---:|
| SNN puro | 0,4% | 2,0% | 11,2% | 12,0% |
| `--ctx 0.3` | 4,0% | 2,5% | 11,7% | 12,5% |
| `--ctx 0.5` | 5,3% | 8,5% | 12,2% | 13,6% |
| `--ctx 0.7` | 16,6% | 19,2% | 13,5% | 15,5% |
| **`--ctx 1.0`** | **38,2%** | **45,6%** | 15,8% | 20,7% |
| cascata (`--sem-snn`) | 21,7% | 18,1% | 3,8% | 26,2% |
| duas fases | 22,8% | 22,6% | não consulta | não consulta |

Lastro (média por sequência de ~55 palavras; "cnt médio" é a contagem
unigram média das palavras geradas):

| Config | v11 freq / med / rara | v11 cnt | v12 freq / med / rara | v12 cnt |
|---|---|---:|---|---:|
| SNN puro | 11,1 / 19,9 / 24,0 | 4.864 | 12,2 / 19,6 / 24,3 | 6.384 |
| `--ctx 0.7` | 40,7 / 10,8 / 4,4 | 22.741 | 42,2 / 10,2 / 3,8 | 26.947 |
| `--ctx 1.0` | 52,1 / 2,9 / 0,7 | 51.760 | 51,1 / 2,4 / 0,6 | 62.502 |
| cascata | 46,3 / 8,1 / 3,2 | 54.960 | 47,4 / 6,9 / 3,1 | 46.603 |
| duas fases | 45,4 / 7,2 / 2,9 | 57.310 | 46,0 / 6,8 / 2,9 | 58.667 |

Ordem de contexto no `--ctx 1.0` (v12): n=1 99,8%, n=2 64,3%, n=3 17,9%.
No v11 a ordem 2 fica em 36,8% (a chave com `MORPH` ainda limita), e a
ordem 3 em 5,9%. Velocidade: ~160-175 tok/s, contra ~200 tok/s do SNN
puro; a diferença é a segunda avaliação da distribuição.

## Leitura

1. **O contexto volta a mandar na saída.** A aderência ao corpus sai de
   0,4% para 38,2% no v11 e de 2,0% para 45,6% no v12, com `--ctx 1.0`.
2. **O lastro melhora muito.** Palavras raras caem de 24 por sequência
   para menos de 1, e a contagem unigram média sobe de ~5 mil para ~52-62
   mil. O texto deixa de ser dominado por cauda rara.
3. **A cascata não é a melhor opção.** Ela fica em 18% a 22% de bigramas,
   abaixo do `--ctx 1.0` nos dois modelos. No v11 a cascata ainda sofre com
   a chave `MORPH` (consulta 3,8%), enquanto o `--ctx 1.0` fica em 15,8%.
4. **O v12 é o melhor par.** Sem `MORPH` na chave, o `--ctx 1.0` chega a
   45,6% de bigramas e 64,3% em ordem 2.
5. **A hipótese da cascata como padrão foi rejeitada** por dominância: ela
   é pior que o `--ctx 1.0` nas duas métricas principais e não tem ganho
   de velocidade material.

## Decisão

- `--ctx W` e `AMADEUS_SNN_CTX` implementados; `w = 1,0` é o valor medido
  como melhor.
- **O padrão continua `w = 0`.** Há número positivo, mas a avaliação de
  "texto bom" é subjetiva e é do usuário. Trocar o padrão sem essa
  avaliação repetiria o erro que este conjunto de experimentos está
  tentando corrigir: escolher configuração por uma métrica que não
  acompanha a leitura.
- A cascata permanece opt-in (`--sem-snn`).
- `--dois-fases` continua exigindo `--sem-snn`.

## Limitações

- 3 prompts × 3 repetições; o efeito é grande, mas a estabilidade entre
  prompts não foi estimada.
- A aderência ao corpus é medida no corpus de treino (em amostra), não em
  held-out. Ela mede reprodução de transições, não generalização.
- **Teste fora do tema (2026-12-17):** com o prompt conversacional
  `bom dia`, os quatro modos divergem já na terceira palavra e despejam
  fragmentos do corpus (anos, ISBN, `q\d+`). Consulta ao CUBO: SNN
  12,99%, SNN+fatorado 20,15%, `--ctx 1.0` 17,62%, cascata 4,37%. A
  taxa de bigramas mede reprodução do treinamento, não resposta à
  pergunta.
- A métrica de bigramas favorece palavras funcionais frequentes; não mede
  coerência global nem factualidade.
- O `--ctx 1.0` mantém o filtro morfológico apenas pelo suporte coeso; a
  morfologia do lexema final continua vindo de `refine_token`.

## Próximo passo

Avaliação cega de texto pelo usuário com três amostras por configuração
(SNN puro, `--ctx 1.0`, cascata). Se o `--ctx 1.0` vencer, trocar o padrão,
atualizar os comandos do paper e re-medir densidade/lastro. Se não, manter
`w = 0` e registrar o resultado negativo.
