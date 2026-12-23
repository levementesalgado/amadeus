# Ordem 5 do AMADEUS: diagnóstico de quebra da geração

Estado: pré-registro gravado antes de medir. Pré-registro legível por
máquina: `eval/ordem5_pre_registro.json`. Prompts:
`eval/prompts_ordem5.jsonl`. Base: `main` em
`0c31a07c5f0d06d901a2ba0b77d340d43584667d`, depois dos merges dos PRs 10
a 13. Nenhum padrão muda nesta ordem. Sem merge sem ordem de Mateus.

## Pergunta

A promoção completa entrou: soma de fontes, truncamento de fronteira e
parâmetros da finalista como padrão, consolidação como formato
recomendado. O NLL em braço limpo melhorou para 5,82 no v11 e 5,72 no
v12, mas o texto gerado continua quebrado nos exemplos. Onde quebra
agora: referência, tópico, sintaxe, superfície, número sem função,
repetição, parada ou eco de prompt? A resposta decide a próxima frente:
estado de discurso, planejador de frase, reranqueador, superfície,
corpus e diálogo ou retreino.

Corpus dos artefatos regenerados: `mistura_v7`, 6.021 documentos
(3.000 ptwiki, 3.000 Carolina `wik`, 21 Carolina `pub`), cerca de 14
milhões de tokens, 77.071 lexemas. Corpus pequeno e enciclopédico,
quase sem narrativa e sem diálogo. Isso é hipótese de fundo, não
conclusão antecipada.

## Desenho

24 prompts novos, conferidos por busca literal no repositório antes da
medição, 4 por estrato: enciclopédico, técnico, narrativo, diálogo,
explicativo causal e referencial. Cada prompt declara entidades para
retenção.

Modelos v11 e v12 regenerados, hashes no pré-registro. Três condições,
todas com `--ctx 1.0 --continuar --reset-geracao
--diagnostico-mecanismo`, `n` 60, 3 repetições com seed base 7 e seeds
efetivas 7, 8 e 9 pelo reset:

1. `padrao_novo`: padrão promovido, shards consolidados com marcador.
2. `legado`: `--legado-clause`, shards legados, contraste histórico.
3. `oraculo_superficie`: padrão novo mais `--superficie-lex-morph`,
   opt-in existente. Não vira padrão nesta ordem.

Total: 432 células em 144 processos. Textos brutos ficam fora do Git.

Oráculos de bloquear número na amostragem, forçar entidade do prompt e
reranquear candidatos não têm flag existente. Implementar sampler novo
mudaria o objeto medido. Ficam como proposta condicionada ao resultado,
com a inviabilidade registrada, não como medição disfarçada.

## Rubrica de quebra

Classificação heurística determinística em `tools/ordem5_diagnostico.py`,
escrita antes da medição. Heurística não é julgamento humano: ela
localiza candidatos a quebra e mede frequência e posição. Exemplos
literais entram no relatório para leitura humana.

- `numero_sem_funcao`: token numérico em texto cujo prompt não declara
  número nem entidade numérica. Exemplo de quebra: ano solto no meio de
  frase sobre outro assunto. Não é quebra: número pedido pelo prompt.
- `repeticao`: loop de 4-gramas acima de zero ou maior n-grama repetido
  de pelo menos 4 palavras.
- `eco_prompt`: pelo menos 60% das palavras de conteúdo do prompt
  reaparecem na primeira frase gerada sem entidade nova. Eco curto de
  abertura não conta sozinho.
- `parada`: texto sem pontuação final de frase ou frase única com mais
  de 35 palavras. `--continuar` força completar `n`, então parada mede
  segmentação, não EOS.
- `topico`: retenção de entidades declaradas igual a zero no texto
  inteiro, ou sobreposição de conteúdo da segunda metade com o prompt
  igual a zero tendo havido sobreposição na primeira metade.
- `referencia`: pronome pessoal de terceira pessoa presente com
  retenção de entidades igual a zero. Proxy fraco, declarado: pronome
  pode ter antecedente fora das entidades declaradas.
- `sintaxe`: frase com mais de 35 palavras, ou taxa de pontuação abaixo
  de 0,01 com pelo menos 40 palavras. Proxy de acúmulo de orações, não
  análise sintática.
- `superficie`: só mensurável direto na condição oráculo, pela taxa de
  fallback lex/morph do binário. Nas outras condições entra como
  desconhecido, não como zero.

Primeira quebra grave heurística: primeira frase que dispara
`numero_sem_funcao`, `repeticao`, `topico` de segunda metade,
`referencia` ou frase longa de `sintaxe`. Posição registrada em índice
de frase e palavras acumuladas antes dela. Sem disparo, posição é nula
e o texto conta como sem quebra grave detectada, não como texto bom.

## Hipóteses e decisão

H1 global: tópico e referência degradam ao longo do texto, diálogo e
referencial piores que enciclopédico. Se dominar, próxima frente é
estado de discurso com tópico e entidade acima do CUBO.

H2 superfície: fallback lex/morph material e oráculo muda as quebras.
Se dominar, conserta realização antes de arquitetura nova.

H3 número e parada: número sem função frequente e segmentação fraca.
Se dominar, portão de número em inferência e parada natural viram
hipótese própria, distinta do filtro de corpus já negativo.

H4 legado: padrão novo melhora guardas contra legado nos mesmos
prompts e seeds. Se falhar, registra regressão de geração apesar do
NLL, sem maquiagem.

Retreino maior só é recomendado se cobertura e esparsidade dominarem as
quebras medidas. Corpus de diálogo só é recomendado se o estrato
diálogo falhar de forma específica e material contra os demais.

## Resultados

A preencher depois das medições, com números por condição, modelo e
estrato, exemplos literais, custos, desvios e leitura honesta.
