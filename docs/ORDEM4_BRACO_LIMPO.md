# Ordem 4 do AMADEUS: braço limpo confirmatório

Estado: pré-registro gravado antes de selecionar ou medir artigos novos.
Pré-registro legível por máquina: `eval/ordem4_pre_registro.json`.
Base: `main` em `500eebda378c51684d396dcf2a655cd49ecc26e9`, depois do
merge do PR 7. Nenhum padrão científico muda nesta ordem. Chave cega e
auditoria aberta não foram abertas. Nenhuma amostra cega foi usada.

## Pergunta

A Ordem 3 replicou soma de fontes e truncamento em 96 artigos held-out
novos para as ordens, mas esses artigos estimaram lambdas por faixa e
formas held-out podem estar no inventário persistido. A Ordem 4 pergunta
se soma, truncamento, consolidação e a finalista única da Ordem 3
replicam em 144 artigos ptwiki novos, nunca treinados, nunca usados em
bandas e sem sobreposição verificável com o corpus regenerado.

Finalista única pré-declarada: soma de fontes e truncamento de
fronteira, support 100, poda 0,9999, peso de unigrama 0,10 e escala
lambda ordem 1 igual a 1, ordem 2 igual a 2 e ordens 3 a 9 igual a 2,
renormalizada por faixa. Não haverá nova busca de parâmetros nesta
ordem.

## Recorte limpo

Fonte: dump local `ptwiki-20261101-pages-articles.xml.bz2`, mesmo dump
da amostragem regenerada, SHA-256
`e05ee950216eca655ca47f56512f64e98159e1ab44446049ac111020c2d49bae`.

Elegíveis: namespace 0, sem redirect, limpeza e filtro textual
`is_low_textual` de `tools/resample_dump.py`. Candidatos são ordenados
por SHA-256 de seed `20261224`, page id e título normalizado. O pool
examinado tem até 3.000 candidatos elegíveis e sem título excluído
nessa ordem, emenda clarificada antes da seleção. Aceitação em
ordem até 144 artigos, excluindo título normalizado presente no corpus
regenerado, hash exato de texto limpo normalizado presente no corpus e
near-duplicate contra qualquer um dos 6.021 documentos do manifesto ou
contra artigo já selecionado. Near-duplicate é Jaccard de shingles de
8 palavras maior ou igual a 0,50 ou contenção do menor conjunto maior
ou igual a 0,70.

Limite de limpeza: formas lexicais comuns podem estar no inventário por
outros documentos. A limpeza reivindicada é do artigo e de sua
sobreposição verificável, não de cada forma. Shingles não provam
ausência de paráfrase, tradução, trecho curto ou mesma entidade. Se 144
artigos não passarem, o recorte será o maior defensável, sem relaxar
limiar depois de ver resultado.

Teto de 1.500 tokens brutos por artigo. Compilação somente com
inventário persistido; OOV vira fronteira de segmento e não cria id.

## Condições, endpoint e decisão

Condições: baseline histórico, soma de fontes, soma com truncamento,
consolidado com truncamento e finalista.

Endpoint primário: delta pareado de NLL do token ouro na distribuição
clause crua sem GRAPH, média igual por artigo, bootstrap pareado por
artigo com 10.000 reamostragens e seed `20261224`. Holm corrige por
modelo os três contrastes primários: soma contra baseline, soma com
truncamento contra soma e finalista contra soma com truncamento.
Consolidado com truncamento contra soma com truncamento é equivalência
por margem absoluta de 0,001.

Critérios materiais: soma melhora pelo menos 0,05 nats por token,
truncamento pelo menos 0,01 e finalista pelo menos 0,01, nos dois
modelos, com Holm abaixo de 0,05. Finalista também exige NLL legado na
mesma direção.

Se tudo passar, esta ordem autoriza propor promoção completa em decisão
separada, ainda condicionada a julgamento humano e ao julgamento cego
pendente. Se a finalista falhar e o mecanismo passar, autoriza propor
soma, truncamento e consolidação sem os parâmetros da finalista. Se
soma ou truncamento falhar materialmente, nenhum padrão novo é proposto
com base nesta ordem. Nenhum padrão muda nesta ordem.

## Guardas

Geração com 12 prompts de desenvolvimento e 6 sondas, seeds 7, 101 e
1009, `n` 60, explore 0, modo primário `--ctx 1.0`, condições baseline,
soma, consolidado, soma com truncamento, consolidado com truncamento e
finalista. SNN pura baseline e soma com seed 7 é controle negativo.
Métrica automática não prova coerência.

Equivalência desligado contra binário da main base, v11, 12 prompts,
seed 7, modos SNN pura, ctx, cascata, fatorado e duas fases.

## Resultados

A preencher depois das medições, com números, custos, exemplos,
desvios, hashes e leitura honesta. Resultado negativo entra sem edição
de critério.
