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

## Resultados executados

432 células, 0 falhas, 144 processos, coleta em 612,7 s com
paralelismo 3. Tempo de parede mediano por processo de 12,3 s, dominado
por carga do modelo. Textos brutos fora do Git, SHA-256
`cdb1342a171f93f58f1512bb615cb47aada1ee2e7e97681d136a77ea6f91498e`.
Resumo fora do Git, SHA-256
`2a790d804248c5249b89df31d811319a0d5e5f5961dd51b611da4ce4a2e0888a`.
Binário `gerar` SHA-256
`1f0f4e443a7ee07ba194890bfd1e214407eaabf6685af7675dba1598b8c30e14`,
rustc 1.100.1, Python 3.12.3.

| Condição | Quebras médias | Número | Parada/Sintaxe | Tópico | Referência | Retenção entidades | Entropia | Unigrama | Ordem 2 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Padrão novo | 3,35 | 0,903 | 0,660 | 0,993 | 0,139 | 0,006 | 7,736 | 0,281 | 0,081 |
| Legado | 3,74 | 0,979 | 0,812 | 0,986 | 0,153 | 0,009 | 9,292 | 0,734 | 0,004 |
| Oráculo superfície | 3,23 | 0,903 | 0,660 | 0,979 | 0,028 | 0,012 | 7,736 | 0,281 | 0,081 |

Repetição por loop de 4-gramas: 0,000 nas três condições. Eco de
prompt pela rubrica: 0,000. Só 2,8% dos textos do padrão novo não
disparam quebra grave heurística, contra 0,7% no legado. Posição
mediana da primeira quebra grave: palavra 0 nas três condições. A
quebra não é degradação tardia, ela já está na primeira frase.

Retenção de entidades do padrão novo: 0,003 na primeira metade e
0,002 na segunda. Não há queda material ao longo do texto porque já
começa no piso. H1 como degradação global fica refutada nesta forma:
o problema é anterior, local e imediato, não perda gradual de tópico.

Por estrato no padrão novo, quebras médias: enciclopédico 3,67,
técnico 3,46, narrativo 3,42, explicativo causal 3,29, referencial
3,29 e diálogo 3,00. Diálogo não é o pior estrato. Corpus de diálogo
não é a primeira frente sustentada por esta medição. Número sem
função aparece em 83% a 92% dos textos de todos os estratos, taxa de
número entre 0,043 e 0,061. Frases médias entre 1,79 e 2,29 por texto
de 60 tokens, maior frase média entre 40,4 e 46,2 palavras.

H2 superfície é material e maior que o estimado antes: fallback
lex/morph de 15,5% no oráculo, 16,5% no v11 e 14,6% no v12. O oráculo
eleva distinct-1 de 0,815 para 0,864 e reduz a quebra de referência
heurística de 0,139 para 0,028, sem mudar entropia nem massa, como
esperado de realização. Exemplos pareados mostram forma truncada
virando palavra: `soviét` para `soviética`, `limit` para `limitar`,
`torn` para `torn`, `ficult` para `dificultou`, `oportuni` para
`oportunidades`. Mesmo assim o texto continua semanticamente quebrado.
Superfície é necessária, não suficiente.

H3 confirma: número sem função em 90,3% dos textos do padrão novo e
parada/sintaxe em 66,0%. H4 confirma nas guardas: contra o legado,
entropia cai de 9,292 para 7,736 bits, massa de unigrama cai de 0,734
para 0,281, massa de ordem 2 sobe de 0,004 para 0,081, hit de contexto
sobe de 0,174 para 0,209 e quebras médias caem de 3,74 para 3,35.
Promoção melhorou o mecanismo e as guardas. Não produziu texto
coerente.

Leitura honesta: NLL bom em teacher forcing convive com geração livre
quebrada desde a primeira frase. Entropia de 7,7 bits, suporte de
77.071, unigrama ainda com 28,1% da massa e hit de contexto de 20,9%
significam amostragem frequentemente fora de qualquer continuação
local forte. Estado de discurso acima disso organizaria tópico de um
texto que já nasce incoerente localmente. Retreino maior sem mudar
decodificação e realização tende a escalar o mesmo defeito.

Checagem pós-hoc declarada, fora do desenho: três prompts com
`--explore 0` continuaram quebrados desde a primeira frase. Explore
padrão de 0,08 não explica sozinho o quadro. Não entra nas taxas.

## Decisão recomendada

Ordem de ataque, sem trocar padrão nesta ordem:

1. Realização de superfície como candidata a padrão em decisão
   separada, com redução do fallback de 15,5%. É o defeito mais
   visível e o oráculo já existe.
2. Decodificação com reranqueio ou busca pontuada pela própria
   distribuição clause, mais portão de número em inferência. Hipótese:
   o modelo sabe pontuar continuação melhor do que amostrar dela.
   Medir com os mesmos prompts e seeds antes de qualquer retreino.
3. Só depois, estado de discurso com tópico e entidade, se a geração
   local ficar legível e a quebra passar a ser global.
4. Corpus de diálogo e retreino maior ficam depois: diálogo não foi o
   pior estrato e cobertura não foi a quebra dominante medida.

Nenhum padrão muda nesta ordem. Sem merge sem ordem de Mateus.
