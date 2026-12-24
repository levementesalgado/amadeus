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
