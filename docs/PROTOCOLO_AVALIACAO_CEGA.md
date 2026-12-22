# Protocolo de avaliação cega: `--ctx 1.0` e SNN+fatorado

Objetivo: decidir, sem trocar o padrão antes do julgamento, se `--ctx 1.0` ou
`--snn-fatorado` produzem texto subjetivamente melhor que SNN pura e cascata.
A métrica objetiva já existe; este protocolo mede julgamento humano cego.

## Desenho

- Modos: SNN pura, `--ctx 1.0`, cascata (`--sem-snn`) e `--snn-fatorado`.
- Modelos: v11 e v12, analisados separadamente. Não misturar modelos na mesma
  média sem declarar o estrato.
- Prompts fixos, no mínimo: `o Brasil e um pais grande`,
  `a historia do Brasil`, `a musica brasileira`, `bom dia` e um prompt fora do
  tema escolhido antes de gerar.
- Repetições: pelo menos 5 seeds por prompt e modo, com seeds registrados.
- Parâmetros iguais entre modos: mesmo `--n`, `--seed`, temperatura,
  exploração, modelo e shards. A única diferença permitida é o modo.
- Ordem de apresentação embaralhada com seed de embaralhamento registrada.
  Quem julga não vê modo, modelo, métrica nem comando.

## Geração das amostras

Exemplo para um estrato; repetir trocando somente o modo:

```bash
cargo run --release --bin gerar -- \
  --modelo training/wikipedia_v11.gguf \
  --shards training/spills/v11 \
  --continuar --n 60 --reps 5 --seed 7 \
  --ctx 1.0 "o Brasil e um pais grande"
```

Salvar cada saída em JSON Lines com campos `prompt`, `modelo`, `modo`, `seed`
e `texto`. Não editar texto, não descartar saída ruim e não escolher a melhor
repetição. Falha de geração também é dado e deve ser registrada.

## Cegamento

```bash
python3 tools/protocolo_cecego.py amostras.jsonl \
  --seed 20261221 \
  --pacote pacote-cego.jsonl \
  --chave chave-cega.json
```

O pacote contém somente `id`, `prompt` e `texto`. A chave liga `id` a modelo,
modo e seed e só deve ser aberta depois do julgamento. Guardar SHA-256 dos
dois arquivos no relatório.

## Guia de atenção antes das notas

Antes de pontuar, gerar o guia de atenção somente do pacote cego:

```bash
python3 tools/guia_atencao_cego.py pacote-cego.jsonl \
  --saida-md guia-atencao-cego.md \
  --saida-json guia-atencao-cego.json
```

O guia traz análise geral de características observáveis, padrões e
coocorrências, e relatório específico por id com pontos de atenção e
perguntas de foco. Ele usa somente `id`, `prompt` e `texto`, recusa campos
que revelem condição, não ranqueia amostras e não sugere nota. A ordem do
relatório específico é por id, não por qualidade.

Uso recomendado: ler a análise geral para calibrar o olhar, julgar em
blocos curtos com pausa, olhar cada texto inteiro antes dos pontos de
atenção do id, registrar incerteza e marcações de quebra grave, referência
ambígua, palavra inventada, despejo de corpus, loop e factualidade
suspeita, e fazer segunda passagem só nas amostras incertas ou com quebra
grave, ainda sem abrir a chave.

Análise completa por condição, modelo, modo e seed só depois das notas
congeladas com hash registrado.

## Julgamento

Para cada amostra, pontuar de 1 a 5, sem consultar a chave:

| Critério | Pergunta |
|---|---|
| Coerência local | As transições fazem sentido palavra a palavra? |
| Coerência global | O texto mantém tema e referência? |
| Gramática | Concordância, regência e pontuação são aceitáveis? |
| Naturalidade | Parece português escrito por pessoa? |
| Repetição | Há loops, fragmentos ou despejo de corpus? Pontuar inverso: 5 é sem repetição problemática. |

Também registrar preferência pareada quando o mesmo prompt e seed tiverem os
quatro modos: melhor, pior e empate permitido. Comentário livre é opcional e
não substitui a nota.

## Análise e critério de decisão

- Reportar média, mediana, desvio e intervalo de confiança bootstrap por modo,
  modelo e critério. Não reportar só a média geral.
- Reportar vitórias pareadas e empates por prompt.
- Critério sugerido para promover um modo: vencer SNN pura em coerência local
  e naturalidade nos dois modelos, sem perder gramática de forma material e
  sem aumento de repetição problemática.
- Se v11 e v12 discordarem, a decisão é por modelo, não global.
- Resultado negativo ou empate mantém o padrão atual. Isso fecha a pendência
  de avaliação; não é fracasso do protocolo.

## Limites

Um único avaliador mede preferência desse avaliador, não qualidade universal.
Amostras de Wikipédia não provam diálogo. Bigramas em amostra continuam sendo
métrica de aderência ao treino, não substituto deste julgamento nem de
held-out.
