# Ordem 12, coerência sem aumentar corpus

Medição v12, 36 prompts, 16 candidatos por condição. Temp 0,7 com
explore 0 e seleção frase entre 16: dev quebras 1,000, retenção 0,122,
distinct 0,807; novos quebras 1,333, retenção 0,083, distinct 0,832.
Temp baixa encurta texto, então não é prova isolada de coerência.

Implementação opt-in `--coerencia-sequencia-frase` em `gerar`: preset
temp 0,7, explore 0 e 16 candidatos, seleção por retenção de conteúdo
do prompt, distinct, número de frases e proporção de palavras funcionais.
Flags posteriores podem sobrescrever temp, explore e reps. Padrão antigo
inalterado. Sem promoção de padrão nesta ordem.


## Afinação ctx + temp

Varredura posterior nos mesmos 36 prompts, 16 candidatos e seleção
frase: ctx 0,5 + temp 0,7 deu dev quebras 1,125/retenção 0,069 e
novos 1,083/0,111. ctx 0,75 + temp 0,7 deu dev 0,875/0,118 e novos
0,917/0,083, melhor que ctx 1,0 + temp 0,7 (dev 1,000/0,122, novos
1,333/0,083) em quebras sem perder retenção de forma relevante.
Preset `--coerencia-sequencia-frase` passa a incluir ctx 0,75;
`--ctx` posterior sobrescreve.
