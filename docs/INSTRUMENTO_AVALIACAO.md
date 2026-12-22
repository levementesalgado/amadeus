# Instrumento de avaliação pré-julgamento

Estado: criado antes do julgamento cego de Mateus. Este instrumento não abre
a chave cega, não usa prompts do pacote cego, não ajusta hiperparâmetro e
não troca o padrão científico. Ele congela como medir depois.

## Arquivos

| Arquivo | Papel |
|---|---|
| `eval/pre_registro.json` | desenho confirmatório legível por máquina |
| `eval/prompts_desenvolvimento.jsonl` | 24 prompts de desenvolvimento em 12 estratos |
| `eval/sondas_desenvolvimento.jsonl` | 12 sondas de referência, tópico, factualidade, fora do tema, repetição, número e superfície |
| `eval/pares_minimos.jsonl` | 144 pares mínimos, 12 famílias com 12 pares cada |
| `tools/gerar_pares_minimos.py` | gerador determinístico dos pares versionados |
| `tools/avaliacao.py` | métricas, split, bootstrap agrupado, Holm e Benjamini-Hochberg |
| `tools/avaliacao_teste.py` | testes sintéticos do instrumento |
| `tools/verifica_determinismo.py` | mesmo comando em processos separados com hash de saída |
| `tools/guia_atencao_cego.py` | guia de atenção antes das notas, só com id, prompt e texto |
| `tools/guia_atencao_cego_teste.py` | testes sintéticos do guia cego |

Prompts de desenvolvimento são para depurar instrumento e determinismo.
Eles não são o conjunto confirmatório de teste e não devem ser usados para
escolher condição vencedora.

## Pré-registro confirmatório

Referência: SNN pura, padrão atual.
Candidatas primárias: SNN com `--ctx 1.0` e SNN+fatorado.
Condição secundária histórica: cascata `--sem-snn`.
Modelos v11 e v12 regenerados são analisados separadamente, com efeito
conjunto e interação. Discordância material gera decisão por modelo.

Comparações primárias: `--ctx 1.0` contra SNN pura e SNN+fatorado contra
SNN pura. Comparação entre candidatas só decide se ambas passarem contra a
referência.

Desenho automático proposto: 96 prompts novos de teste, 6 seeds por prompt,
60 tokens, mais 48 prompts longos com 4 seeds e 240 tokens. Desenho humano
confirmatório após o piloto cego: 48 blocos por modelo, cada bloco com SNN
pura, `--ctx 1.0` e SNN+fatorado, total de 288 textos.

Seed mestre: 20261222. Seed efetiva de cada célula deve ser derivada por
SHA-256 de seed mestre, conjunto, id do prompt e repetição, truncada para
`u64`, e registrada junto da saída bruta. Falha de geração, texto vazio,
truncado ou só markup permanece no denominador. Seed ruim não é substituída.

## Held-out por artigo

Held-out válido precisa de prova de exclusão do treino por id, hash de
conteúdo e grupo de artigo, duplicata ou quase duplicata. O verificador é:

```bash
python3 tools/avaliacao.py verificar-split manifesto-de-documentos.json
```

Formato aceito: lista de documentos ou objeto com campo `documentos`. Cada
documento precisa de `id`, `sha256`, `grupo` e `split`, com split em
`treino`, `heldout`, `desenvolvimento` ou `excluido`. O verificador falha
se id, hash ou grupo aparecer em treino e held-out, ou em treino e
desenvolvimento.

Para corpus futuro, `atribuir_split_por_grupo` em `tools/avaliacao.py`
atribui split por SHA-256 de seed e grupo. Documentos do mesmo grupo caem
sempre do mesmo lado. Isso não prova sozinho que o split histórico dos
artefatos regenerados foi respeitado. Essa prova depende do manifesto de
artefatos e da lista de documentos do split. Sem essa ligação, recorte novo
do mesmo corpus não deve ser chamado de held-out.

## Pares mínimos

O conjunto inicial tem 144 pares em 12 famílias: gênero do artigo, número
sujeito e verbo, pessoa do verbo, concordância do adjetivo, regência,
crase, clítico, passiva e agente, mesóclise, possessivo, demonstrativo e
quantificador. Cada registro traz frase aceitável, frase inaceitável,
fenômeno e contraste.

Meta confirmatória do plano: 120 pares por família, total de 1.440. A
expansão deve manter revisão linguística por família e baseline de
frequência. Resultado por família com 12 pares é diagnóstico de instrumento,
não prova de qualidade gramatical.

Validação:

```bash
python3 tools/gerar_pares_minimos.py
python3 tools/avaliacao.py validar-pares eval/pares_minimos.jsonl
python3 tools/avaliacao.py validar-prompts eval/prompts_desenvolvimento.jsonl
python3 tools/avaliacao.py validar-prompts eval/sondas_desenvolvimento.jsonl
python3 tools/avaliacao_teste.py
```

## Métricas automáticas

`tools/avaliacao.py` calcula distinct de 1 a 4, maior n-grama repetido,
taxa de loop de 4 gramas, cobertura de bigramas ou trigramas em treino, só
held-out e nenhum dos dois, taxas de número, markup, código e pontuação, e
retenção simples de entidades do prompt.

Métrica de treino mede aderência e memorização. Ela não promove padrão.
Aceite exige métrica primária, guarda contra repetição e lastro, held-out
ou pares mínimos, e inspeção humana quando a decisão for de padrão.

## Estatística

Unidade de inferência: artigo no held-out, prompt na geração automática,
bloco de prompt e seed no julgamento humano, item e família nos pares
mínimos. Tokens e seeds repetidas não são independentes.

Reportar estimativa, intervalo de confiança de 95%, tamanho de efeito,
número de blocos, prompts, seeds, falhas, resultado por modelo e estrato.
Bootstrap pareado agrupado por prompt ou artigo, com pelo menos 10.000
reamostragens no confirmatório. Holm na família primária.
Benjamini-Hochberg só para exploração ampla rotulada.

## Regra para trocar padrão

Trocar padrão exige portão conjunto: melhora humana de pelo menos 0,30
ponto em escala de 1 a 5 no endpoint primário, intervalo excluindo zero
após correção, direção positiva em v11 e v12, não dano maior que 0,15
ponto em gramática, coerência global e repetição, generalização em
held-out, pares mínimos ou prompts novos, e operação dentro de orçamento
de determinismo, latência e memória.

Empate, intervalo amplo ou discordância entre modelos mantém o padrão ou
gera decisão por modelo. Resultado negativo é registrado, não apagado.

## Determinismo

Verificar a mesma célula em pelo menos três processos separados, com prompt
de desenvolvimento e seed fixa, para SNN pura, `--ctx 1.0`, SNN+fatorado e
cascata, em v11 e v12, antes de comparar condições. Exemplo de forma, sem
executar modelo nesta fase:

```bash
python3 tools/verifica_determinismo.py --repeticoes 3 -- \
  cargo run --release --bin gerar -- \
  --modelo training/wikipedia_v11.gguf \
  --shards training/spills/v11 \
  --continuar --n 60 --seed 7 --explore 0 \
  "a fotossíntese nas plantas"
```

Divergência de stdout, stderr ou código de saída entre processos é defeito
de reprodutibilidade. Não tratar como variância amostral.

## Guia de atenção cego antes das notas

Quando Mateus for julgar, o guia de atenção deve ser gerado somente do
pacote cego com `id`, `prompt` e `texto`. A ferramenta recusa campos de
condição, modelo, modo, seed ou tratamento. Ela não abre a chave, não
ranqueia amostras, não sugere nota e não compara condições.

```bash
python3 tools/guia_atencao_cego.py pacote-cego.jsonl \
  --saida-md guia-atencao-cego.md \
  --saida-json guia-atencao-cego.json
```

O relatório tem três partes. Análise geral observável resume distribuições
de tamanho, distinct, loop, número, markup, código, eco do prompt,
fragmentos sem vogal e palavras funcionais. Padrões observáveis contam
sinais como repetição, markup, muitos números, fragmentos, eco forte do
prompt, ausência de eco, frase única longa e coocorrência entre sinais.
Relatório específico por amostra lista cada id em ordem de id, com métricas
observáveis, pontos de atenção e perguntas de foco.

Uso para reduzir exaustão e aumentar precisão: ler a análise geral antes da
primeira nota, julgar em blocos curtos com pausa, olhar o texto inteiro
antes dos pontos de atenção do id, registrar incerteza e marcações de
quebra grave, referência ambígua, palavra inventada, despejo de corpus,
loop e factualidade suspeita, e fazer segunda passagem só nas amostras
incertas ou com quebra grave, ainda sem abrir a chave.

Sinais automáticos são foco de atenção, não evidência de condição. Análise
completa por condição, modelo, modo e seed só depois das notas congeladas
com hash registrado.

## Limites desta fase

Este instrumento não mede ainda o modelo. Ele congela conjuntos, métricas e
regras. Pares mínimos estão em tamanho inicial. Sondas são de
desenvolvimento. Held-out confirmatório depende de manifesto e lista de
documentos ligando treino, desenvolvimento e held-out aos artefatos
medidos. Nenhuma decisão de padrão sai desta fase.

## Mecanismo opt-in

Diagnóstico de massa, realização por lex e morph, explore por etapa,
parâmetros por etapa, mistura T2 multi-hop, reset de geração e shards
hierárquicos opt-in estão documentados em `docs/MECANISMO_OPTIN.md`.
Nenhuma dessas flags muda o padrão científico nem usa o pacote cego para
ajuste.
