# Experimento de casos: onde a geração perde o contexto

Status: concluído em 2026-11-15. Resultado misto: um artefato de medição
novo, um achado que corrige a leitura do número de 11% e nenhum ganho de
qualidade.

## Motivação

O v11 e o v12 acertam cerca de 11% das consultas de contexto na geração,
enquanto n-gramas do mesmo corpus acertam 81,3% e 84,8% (em amostra).
Quatro hipóteses já tinham sido descartadas: chave incompatível, resumo da
oração, morfologia canônica e presença de `MORPH` na chave
(`docs/DESCOBERTAS.md` §7).

Este experimento muda a pergunta. Em vez de "a chave está certa?", mede:

1. **por ordem**: a falha está na ordem 1 ou nas ordens maiores?
2. **por posição**: a geração perde o contexto já na primeira transição
   fora do prompt ou acumula erro?
3. **por modo**: SNN (padrão), cascata (`--sem-snn`) e duas fases
   (`--sem-snn --dois-fases`) usam o contexto do mesmo jeito?
4. **por caso de entrada**: prompt de uma palavra, pontuação final, palavra
   fora do léxico mudam o quadro?
5. **os bigramas gerados existem no corpus?** Esta é a pergunta que separa
   "chave errada" de "sequência divergente" sem depender da tabela.

## Instrumentação

Tudo fica em código versionado; não houve experimento temporário.

| Peça | O que faz |
|---|---|
| `HyperCube::lookups_ordem` / `hits_ordem` | contadores por `ctx.len()`; `registrar_hit` mantém a invariante com `lookups`/`hits` |
| `gerar` | imprime `▸ por ordem: n=1 … n=9` |
| `gerar --AMADEUS_DIAG=1` | diagnóstico de bigramas contra o corpus, com controle |
| `TripleGrammar::snn_passos` / `snn_mantidos` | quantos tokens do modo SNN mantiveram o lexema previsto pelo CUBO |
| `tests/contadores_ordem.rs` | 2 testes: a soma por ordem fecha com o total e consultas malformadas não panicam |

O diagnóstico de bigramas (`fn diagnostico_bigramas` em
`src/bin/gerar.rs`) compila o corpus com o **mesmo tokenizador da geração**
(inclusive fallback de subpalavra) e monta o conjunto de pares de lexemas.
O controle recompila 300 linhas do corpus e mede os pares dessas linhas
contra o conjunto: deu **10.857/10.857 (100,0%)**, isto é, o instrumento
não perde pares.

## Comando base

```bash
AMADEUS_DIAG=1 AMADEUS_DIAG_ARQUIVOS=300 \
AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt AMADEUS_SUBWORD=1 \
./target/release/gerar --modelo training/wikipedia_v11.gguf \
  --shards training/spills/v11 --continuar --n 60 --reps 5 --seed 7 \
  "o Brasil e um pais grande"
```

(`v12` idem, com `wikipedia_v12.gguf` e `spills/v12`.)

## Resultado 1: a falha está na ordem 2

Consulta por consulta, o CUBO testa todas as ordens de 1 até a ordem máxima;
cada ordem é um balde independente. Na geração padrão (SNN, 5 repetições):

| Ordem | v11 (`0x13`) | v12 (`0x11`) |
|---|---:|---:|
| n=1 | 317/333 (95,2%) | 322/324 (99,4%) |
| n=2 | 10/333 (3,0%) | 6/324 (1,9%) |
| n=3 | 0/333 | 0/324 |
| n=4 a n=9 | 0 | 0 |
| total | 327/2959 (11,05%) | 328/2886 (11,37%) |

O total de ~11% é a média de uma ordem 1 quase perfeita com uma ordem 2
que praticamente nunca acerta. Em n-gramas do corpus as mesmas ordens dão
97,4% / 83,7% / 61,5% (v11) e 99,3% / 87,9% / 65,9% (v12). A ordem 2 do
corpus é 83,7%; na geração é 3,0%. Não é um problema de cauda rara: é a
transição imediata.

## Resultado 2: a falha começa na posição 1

Buckets de posição do token gerado (1 = primeira transição depois do
prompt). Padrão SNN, 5 repetições:

| Posição | v11 | v12 |
|---|---:|---:|
| 1 | 0/5 (0,0%) | 0/5 (0,0%) |
| 2 | 0/5 (0,0%) | 0/5 (0,0%) |
| 3 | 0/5 (0,0%) | 0/5 (0,0%) |
| 4 a 10 | 0/35 (0,0%) | 0/35 (0,0%) |
| 11+ | 1/240 (0,4%) | 2/250 (0,8%) |

A primeira transição fora do prompt já não está no corpus. Não há acúmulo
de erro a partir de um começo bom: o começo também é ruim. A varredura de
`--n 1..12` que estava prevista foi substituída por este diagnóstico, que
dá a mesma informação sem depender de estabilidade de prefixo entre
execuções.

## Resultado 3: os bigramas gerados quase não existem no corpus

Conjunto de pares do corpus: 300 arquivos, **155.392 pares**. Controle:
100,0%.

| Modelo | Bigramas gerados presentes no corpus |
|---|---:|
| v11 | 1/290 (0,3%) |
| v12 | 2/300 (0,7%) |

Exemplos de v11: `grande observar`, `observar indevidas`, `indevidas 6753`,
`6753 classific`, `classific pós-romana`, `pós-romana celso`.

Isso fecha a questão da chave. Se o par de lexemas nem aparece no corpus,
nenhuma máscara de contexto o encontraria. A causa da taxa de 11% é a
sequência gerada, não a composição da chave. As quatro hipóteses anteriores
ficam consistentes com este resultado: todas mexiam na chave de uma tabela
que quase nunca é consultada com um par válido.

## Resultado 4: no modo SNN o contexto previsto é descartado

O achado que reorganiza a leitura do número. Em `generate_with_snn`, o
lexema final **não** é o que o CUBO previu:

1. o CUBO prediz `cubo_lex` a partir do contexto;
2. `refine_token` deriva morfologia, sintaxe e estilo desse lexema;
3. a SNN prevê uma classe;
4. `sample_cohesive` **reamostra o lexema** a partir de
   `lexicon[(morph, syn_func, style)]`, ponderado por coesão de tópico,
   bônus de sufixo e frequência;
5. `token_completo` aplica as features ao lexema reamostrado.

Medido com `snn_passos` / `snn_mantidos`:

| Modelo | Lexema final igual ao previsto pelo CUBO |
|---|---:|
| v11 | 4/294 (1,4%) |
| v12 | 5/300 (1,7%) |

Ou seja: em cerca de 98% dos tokens o resultado do CUBO é jogado fora. A
taxa de 11% mede a consulta de uma previsão que a própria geração
descarta. Ela não é uma medida direta da qualidade do texto, e o ganho de
0,10% para 11,15% entre v10 e v11 não poderia ter mudado a saída por esse
caminho.

## Resultado 5: os modos usam o contexto de formas diferentes

3 repetições, mesmo prompt e semente:

| Modo | Modelo | Acerto nas consultas | Bigramas no corpus | Mantém previsão do CUBO |
|---|---|---:|---:|---:|
| SNN (padrão) | v11 | 11,15% | 0,6% | 2,3% |
| SNN (padrão) | v12 | 11,35% | 1,1% | 1,7% |
| cascata (`--sem-snn`) | v11 | 3,76% | 20,2% | n/a |
| cascata (`--sem-snn`) | v12 | 26,20% | 15,9% | n/a |
| duas fases | v11 | sem consulta ao CUBO | 22,2% | n/a |
| duas fases | v12 | sem consulta ao CUBO | 22,2% | n/a |

O v11 mantém a previsão do CUBO em 4/294 (1,4%) na execução de 5
repetições e em 4/176 (2,3%) na de 3; a diferença é ruído de amostra
pequena, e os dois números dizem a mesma coisa: quase sempre o lexema é
reamostrado.

Três leituras:

- **A cascata usa o contexto de verdade.** O texto gerado tem 16 a 20 vezes
  mais bigramas de corpus que o modo SNN. A ordem 1 no v12 chega a 100% e a
  ordem 2 a 63,9%.
- **O v12 só mostra ganho onde a previsão é usada.** Na cascata, o v12 sem
  `MORPH` acerta 26,20% contra 3,76% do v11. A chave sem `MORPH` é
  materialmente melhor quando o lexema previsto sobrevive; no modo padrão a
  diferença some porque o lexema é reamostrado.
- **A geração em duas fases não consulta o CUBO `clause`.** Ela usa o cubo
  fatorado (`FactoredCube::sample_two_phase`) e por isso não imprime taxa de
  contexto. É o modo com mais bigramas de corpus (22,2%) e o único em que a
  posição 1 acerta (2/3).

Detalhe de interface: `--dois-fases` sozinho é ignorado, porque
`usar_snn = !sem_snn && snn.is_some()`. Para chegar às duas fases é preciso
`--sem-snn --dois-fases`. Documentado aqui e no README.

## Resultado 6: os casos de entrada não mudam o quadro

3 repetições, 60 tokens, semente 7. `ctx` é a taxa de consulta ao CUBO;
`bigr` é a fração de bigramas gerados que existem no corpus.

| Caso | v11 ctx | v11 bigr | v12 ctx | v12 bigr |
|---|---:|---:|---:|---:|
| prompt dourado | 11,15% | 0,6% | 11,35% | 1,1% |
| uma palavra (`Brasil`) | 12,04% | 1,9% | 12,63% | 1,2% |
| prompt com ponto final | 11,15% | 0,6% | 11,35% | 1,1% |
| palavra fora do léxico | 10,92% | 0,0% | 12,08% | 0,6% |
| `--sem-snn` | 3,76% | 20,2% | 26,20% | 15,9% |
| `--dois-fases` (ignorado) | 11,15% | 0,6% | 11,35% | 1,1% |

- O ponto final no prompt não muda nada: o `Compiler` já descarta pontuação
  de borda.
- Um prompt de uma palavra dá alguns décimos a mais de acerto, mas os
  bigramas continuam abaixo de 2%.
- OOV entra como `<unk>` e reduz o acerto, sem inverter o quadro.
- Nenhum caso de entrada move a taxa para perto dos 80% do corpus.

## Veredito

1. A lacuna entre 11% na geração e 81% no corpus **não é de chave**. Os
   bigramas gerados não existem no corpus (0,3% a 1,1%).
2. A falha é imediata (posição 1) e de ordem 2, não acúmulo de erro.
3. O modo padrão (SNN) **descarta 98% das previsões do CUBO**. O número de
   11% mede a consulta, não o que sai.
4. A cascata é o único modo em que o contexto do CUBO governa o lexema. Lá
   o v12 mostra ganho real sobre o v11 (26,20% contra 3,76%) e a taxa de
   bigramas de corpus sobe para 16 a 20%.
5. Nenhuma mudança de produção foi feita: não há número positivo de
   qualidade de texto, só de aderência ao corpus.

## Próximo passo com chance real

Atacar a etapa que reamostra o lexema no modo SNN. As duas opções foram
implementadas e medidas em `docs/EXPERIMENTO_SNN_CTX.md`: condicionar
`sample_cohesive` ao contexto (`--ctx 1.0`) leva os bigramas de corpus a
38,2% (v11) e 45,6% (v12); promover a cascata a padrão foi rejeitada por
dominância.

Antes de qualquer troca de padrão, é preciso um critério de qualidade que
não seja a taxa de consulta, porque este experimento mostrou que ela não
acompanha a saída. Candidatos: fração de bigramas de corpus (usada aqui),
taxa de palavras funcionais na posição esperada e avaliação humana cega.

## Reprodução

```bash
# taxa por ordem + bigramas + controle + modo SNN
AMADEUS_DIAG=1 AMADEUS_DIAG_ARQUIVOS=300 \
AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt AMADEUS_SUBWORD=1 \
./target/release/gerar --modelo training/wikipedia_v11.gguf \
  --shards training/spills/v11 --continuar --n 60 --reps 5 --seed 7 \
  "o Brasil e um pais grande"

# cascata
AMADEUS_DIAG=1 AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt AMADEUS_SUBWORD=1 \
./target/release/gerar --modelo training/wikipedia_v12.gguf \
  --shards training/spills/v12 --continuar --n 60 --reps 3 --seed 7 \
  --sem-snn "o Brasil e um pais grande"

# duas fases (precisa das duas flags)
AMADEUS_DIAG=1 AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt AMADEUS_SUBWORD=1 \
./target/release/gerar --modelo training/wikipedia_v12.gguf \
  --shards training/spills/v12 --continuar --n 60 --reps 3 --seed 7 \
  --sem-snn --dois-fases "o Brasil e um pais grande"

# testes dos contadores
cargo test --release --test contadores_ordem
```
