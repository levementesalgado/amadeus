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
