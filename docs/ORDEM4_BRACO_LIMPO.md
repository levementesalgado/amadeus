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

## Resultados executados

Seleção concluída com pool de 3.000 e 144 artigos aceitos. Dump
escaneado: 2.821.872 páginas, 800.240 fora do namespace 0, 834.559
redirects, 75.291 limpezas, 59.552 de baixo textual, 15.739 elegíveis
vistos, 2.675 títulos excluídos e 1.109.107 hashes fora do pool.
Uma rejeição na aceitação: "Arte persa", page id 928942, por
near-duplicate contra `carolina_2160_WIK000234820bf.txt`, Jaccard
0,665285304430985 e contenção 0,8739530988274706. Pior similaridade
aceita contra o corpus: Jaccard 0,06510138740661686 e contenção
0,1300639658848614. Pior entre selecionados: Jaccard
0,0017513134851138354.

Recorte avaliado: 144 artigos, 123.116 tokens brutos, 5.652 OOV e
108.292 tokens avaliados por modelo.

| Modelo | Baseline | Soma | Soma e trunca | Consolidado e trunca | Finalista |
|---|---:|---:|---:|---:|---:|
| v11 NLL | 7,023699 | 6,081535 | 5,959855 | 5,959855 | 5,822866 |
| v12 NLL | 7,040344 | 6,014793 | 5,892179 | 5,892179 | 5,723330 |

Contrastes primários, delta médio por artigo, IC95 por bootstrap
pareado com 10.000 reamostragens e seed 20261224, Holm por modelo:

| Modelo | Contraste | Delta | IC95 | Holm |
|---|---|---:|---|---:|
| v11 | Soma contra baseline | -0,938107 | [-0,991329, -0,889897] | 0,0 |
| v11 | Truncamento sob soma | -0,123014 | [-0,131382, -0,114758] | 0,0 |
| v11 | Finalista contra soma e trunca | -0,147222 | [-0,158429, -0,136357] | 0,0 |
| v12 | Soma contra baseline | -1,023678 | [-1,075502, -0,976752] | 0,0 |
| v12 | Truncamento sob soma | -0,123959 | [-0,132380, -0,115641] | 0,0 |
| v12 | Finalista contra soma e trunca | -0,179697 | [-0,192035, -0,167861] | 0,0 |

NLL legado da finalista contra soma e trunca: delta -0,212900 no v11
e -0,247986 no v12, mesma direção do primário. Equivalência do
consolidado: delta -1,9093745869268473e-07 no v11 e
-4,4428376393278333e-07 no v12, dentro da margem de 0,001.

Massa das ordens 2 a 9: baseline 0,001378 no v11 e 0,002417 no v12;
soma e trunca 0,031754 e 0,044102; finalista 0,096461 e 0,132615.

Guardas de geração: 720 células, 0 falhas, textos brutos fora do
Git. Equivalência desligado contra a main base: 60 de 60 textos
idênticos. Texto gerado continua quebrado nos exemplos pareados do
relatório local. Métrica automática não prova coerência.

## Decisão

H1, H2, H3 e finalista passaram nos dois modelos com margem larga.
Isso autoriza propor promoção completa em decisão separada: soma de
fontes, truncamento de fronteira, consolidação e parâmetros da
finalista. Não autoriza mudar padrão nesta ordem. Ainda faltam
julgamento humano do texto gerado, julgamento cego pendente ou decisão
explícita sobre ele, e desenho da promoção com migração e reversão.

## Reprodutibilidade executada

Commits: `1b4a59d` pré-registro, `fff5378` emenda do pool antes da
seleção, `d9238c5` instrumento, `355a3ea` streaming rápido,
`e4fb4ee` extração preguiçosa e `1e04bed` bzip2 paralelo opcional.
Mudanças de parser foram só de desempenho, antes de concluir a
seleção, sem mudar pool, exclusões, limiares ou finalista.

Ambiente: Linux x86_64, rustc 1.100.1, cargo 1.100.1, Python 3.12.3,
`indexed_bzip2` 2.1.0 opcional para decompressão paralela com fallback
para `bzip2 -dc`. Seeds: seleção e bootstrap 20261224, geração 7, 101
e 1009.

Hashes antes e depois iguais: GGUF v11
`ceff9e279ba04074b1504973b160d4df5e46a93f108b62e104b9efdad9763f50`,
GGUF v12
`a14c44dcd1fbb3eb0463523e7a4ce961d85296fa36528ea5a450b58232191514`,
manifesto
`2c8a576b7549079e2ff7875e7c75da87194c012f3dd0a0872303f327c0a11eb0`,
split `e9248d8e502882285e16a2c400dccaa98cf1cf56142da9607eeeafa3d3e1f9ec`
e dump `e05ee950216eca655ca47f56512f64e98159e1ab44446049ac111020c2d49bae`.

Brutos locais e SHA-256: seleção
`53d7d983d31871a523a7ff155069c718d314d8317ad6b8222bd81d2027ce4c5d`,
análise
`9a23c09b8b1ade1fd1860657d1bea6ceefd89bd0f13637e05f86acac2ee320bb`,
geração bruta
`1f2b395e52e34b5108ddbc35117360a1cc1ec77e61f67ef7b16532bbd7b43bfa`,
resumo de geração
`e45195ec037cb41b62b1397be2c88cb72b64437c3c824dbca995eee81e35001e`,
equivalência
`49897f754ac61a62bfe56a98eca091d7bafacc4039786855263e753289b3f65d`.

Custos: seleção 7 min 43 s; caches originais v11 185,60 s e v12
247,51 s internos em paralelo; caches consolidados v11 127,47 s e
v12 169,94 s internos em paralelo; análise 71,6 s; geração 720
células com 2 trabalhadores. Consolidação reusou diretórios da Ordem
3, sem sobrescrever shards originais.

Desvios: tentativas lentas de seleção foram descartadas antes de
qualquer artigo ser aceito. Primeira equivalência desligado foi
interrompida por reinício do runtime e refeita por modos com
retomada. Nenhum desvio mudou desenho, critério ou finalista.

Validação: `cargo check --all-targets --locked` passou,
`cargo clippy --all-targets --locked` passou com warnings históricos,
`cargo test --release --locked` passou com 155 testes e testes
Python de avaliação, guia cego, manifesto e Ordens 1 a 4 passaram.
