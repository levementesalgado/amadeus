# Ordem 13, corpus maior

Amostra ptwiki12000 seed 123: 12.000 artigos de 2.821.872 páginas
escaneadas, 236.211 elegíveis. Treino v15 máscara 0x11, narrativa
Carolina, split 10.393 treino e 1.074 held-out, 14.615.110 tokens.
GGUF 2,2 GB fora do Git, SHA-256
c3b84cb9bb35840e0c888f071df2838d5c88e1052fab1de8c7acc0d70b081bcd.
Consolidado 47.586.534 contextos, 1,1 GB, verificação aprovada.

Fase 7.5 de lambdas por faixa não terminou em duas tentativas com corpus
maior. Opt-in AMADEUS_SKIP_LAMBDA_BANDS=1 pula só essa estimação.
Limite: bandas lambda não estimadas no v15.

Geração 36 prompts com reranqueio frase: dev quebras 1,083, retenção
0,000, distinct 0,842, 27,8 palavras; novos quebras 1,167, retenção
0,028, distinct 0,844, 31,8 palavras. Tempo mediano por processo
cerca de 38 s pelo artefato maior.

Contra v12 temp 0,7 seleção frase, dev quebras 1,000 retenção 0,122 e
novos quebras 1,333 retenção 0,083, corpus maior não trouxe ganho de
retenção e custou artefato e tempo muito maiores. Negativo registrado,
nenhum padrão promovido.

## Ablação das bandas no v12

Flag opt-in `--sem-bandas-lambda` limpa bandas do clause e fatorado.
v12 sem bandas, mesmos 36 prompts e reranqueio frase: dev quebras
1,333, retenção 0,035, distinct 0,825; novos quebras 1,333, retenção
0,000, distinct 0,800. Contra v12 com bandas, dev 1,000/0,122 e novos
1,333/0,083, bandas importam para retenção. Contra v15 sem bandas,
dev 1,083/0,000 e novos 1,167/0,028, corpus maior melhora quebras sem
bandas, mas não prova ganho de retenção. Conclusão isolada: bandas são
confundidor real; corpus sozinho ainda não resolve tópico.

## Contra Transformer pequeno

GPT 12,6M parâmetros, vocabulário palavra 16.002, contexto 256, mesmo
ptwiki12000, split por arquivo a cada 10, 300 passos CPU, batch 32,
held-out 8,377. Geração 36 prompts, temp 0,7, 16 candidatos e seleção
frase: dev quebras 2,750, retenção 0,000, distinct 0,728; novos
quebras 3,000, retenção 0,000, distinct 0,772.

Contra v12 com bandas dev 1,000/0,122 e v15 sem bandas dev
1,083/0,000, Transformer subtreinado perde nos dois. Limite central:
300 passos em CPU não é Transformer bem treinado; resultado prova custo
e pipeline, não teto da arquitetura.

## Memória enxuta

GGUF e shards já usam mmap. RSS v12 com reranqueio frase medido em
cerca de 1.040 MB. Flag opt-in `--memoria-enxuta` descarta fatorado
pendente não usado e shards recebem `madvise(Random)`. Saída idêntica
no smoke pareado; RSS caiu para 860 a 979 MB em duas rodadas, tempo
variável por page cache. Limpar form_to_id foi rejeitado porque muda
superfície e saída. Coerência continua vindo de bandas, temp 0,7 e
reranqueio, sem aumentar modelo.
