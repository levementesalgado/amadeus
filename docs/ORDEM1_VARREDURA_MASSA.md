# Ordem 1: varredura de massa do clause

Estado: pré-registro gravado antes da grade real e resultados executados
em 2026-12-22. Hipótese, grade, critérios e limites originais foram
preservados. Nenhum parâmetro desta ordem vira padrão.

## Pergunta e hipótese

A medição de mecanismo anterior encontrou massa clause dominada pelo
unigrama explícito e massa de ordem 2 quase nula. A Ordem 1 pergunta se
três parâmetros de contabilidade explicam esse quadro:

1. peso do unigrama explícito;
2. support mínimo que escala cada ordem por
   `min(1, soma_do_contexto / support)`;
3. poda mínima de candidato por contagem no contexto.

Hipótese mecânica: baixar o peso de unigrama escala o unigrama contra
todas as ordens por igual. Baixar support ajuda mais contextos de soma
menor e pode mudar a razão entre ordem 2 e ordem 1. Baixar a poda só
ajuda onde o candidato ouro aparece com contagem abaixo do limiar atual.
Se essas assinaturas não recuperarem ordem 2, a próxima ordem deve olhar
chave de contexto, profundidade e fallback, antes de retreino.

## Escopo do tratamento

As flags opt-in são `--peso-unigrama`, `--support-minimo` e
`--poda-minima`, em `gerar` e `chat`. Sem flag, o padrão histórico segue
peso de unigrama 0,10, support 500 e poda 2, salvo ambiente válido já
existente lido na construção do cubo.

O tratamento alcança somente o cubo clause. Sentence, paragraph, text e
visões fatoradas não recebem os parâmetros. Isso evita contaminar
cascata e fatorado e separa a pergunta de massa clause das demais
arquiteturas. Valor inválido encerra o binário com código 2.

## Pré-registro legível por máquina

O desenho congelado está em `eval/ordem1_pre_registro.json`. Ele fixa
grade, seleção held-out, prompts, seeds, finalistas, métricas, critérios
e proibições. Mudança depois de ver número precisa ser registrada como
desvio, com motivo e efeito na leitura.

## Etapa A: held-out por artigo

Fonte: seção `wiki_held_out` de
`docs/manifesto-artefatos/split-mistura-v7.txt`.

Seleção: 48 artigos com menores SHA-256 de seed 20261222, byte zero e
nome do artigo, com desempate por nome. Teto de 1.500 tokens brutos por
artigo. Frases são separadas por ponto, exclamação e interrogação, com
descarte de trecho de até 10 caracteres e filtro histórico de frase em
inglês.

Compilação: somente formas do inventário persistido no GGUF. Forma fora
do inventário não cria id novo, vira fronteira de segmento e entra na
contagem de OOV. Token avaliado é todo token conhecido a partir da
segunda posição de cada segmento. Isso inclui pontuação interna e alvo
lex zero quando eles existem no segmento.

O binário `mede_massa_heldout` grava cache JSONL por token com hit,
soma do contexto, contagem do ouro, número de candidatos e somas de
contagem por faixa de frequência para poda 0, 1 e 2. A grade inteira é
álgebra sobre esse cache, sem recarregar o modelo por célula.

Endpoint primário: delta pareado de NLL do token ouro na distribuição
clause crua sem GRAPH, contra baseline, com média por artigo como
unidade. Endpoint secundário: delta pareado de NLL legado de
`prob_lex_fast_with_sum`. Os dois estimandos são registrados porque o
denominador legado difere do total da distribuição de geração.
Divergência material entre eles bloqueia promoção e vira resultado.
Probabilidade zero entra no NLL com piso de 1e-12, como em
`seq_logprob`, e a taxa de zero é reportada separadamente.

Grade primária fatorial de 32 células:

| Fator | Valores |
|---|---|
| Peso de unigrama | 0,10; 0,03; 0,01; 0,003 |
| Support mínimo | 500; 100; 20; 5 |
| Poda mínima | 2; 1 |

Mais cinco células diagnósticas extremas fora da família primária:
sem unigrama, support 1, sem poda, contexto máximo e contexto quase
máximo, conforme o JSON de pré-registro.

Modelos v11 e v12 rodam inteiros e separados. Bootstrap pareado por
artigo usa 10.000 reamostragens e seed 20261222. Holm corrige as 31
comparações primárias contra baseline dentro de cada modelo.

Limite central: este held-out já foi usado na estimação histórica das
bandas de lambda. Ele serve para mecanismo pareado e decisão sobre a
próxima investigação. Ele não serve, sozinho, para promover parâmetro a
padrão.

## Etapa B: guardas de geração

Finalistas saem só da etapa A, pela regra congelada no JSON: baseline,
melhor NLL no v11, melhor NLL com fração média de unigrama entre 0,20 e
0,60, maior massa de ordem 2 ou maior sem perder NLL e melhores cantos
de um fator só. Deduplicação preserva a ordem da regra. Máximo de sete
condições, aplicadas aos dois modelos.

Prompts: 12 de desenvolvimento, um por estrato inicial, e seis sondas,
listados por id no JSON. Seeds pareadas 7, 101 e 1009. Cada célula usa
`n` 60, explore 0, diagnóstico de mecanismo ligado, reset ligado e
continuação ligada. Modo primário é `--ctx 1.0`.

Secundários congelados: cascata `--sem-snn` em baseline, melhor NLL e
melhor faixa de unigrama; SNN pura como controle negativo em baseline e
melhor NLL; superfície lex e morph em baseline e melhor NLL no modo
primário, para medir fallback sem confundir a grade principal.

Fatorado fica fora da grade de guardas pelo custo e porque o tratamento
tem escopo clause. Equivalência com parâmetros no padrão continua
obrigatória nos modos viáveis, incluindo fatorado e duas fases.

Métricas de geração: massa por ordem e componente, hit rate por ordem,
entropia, suporte, poda relativa, lastro, distinct de 1 a 4, loop de 4
gramas, maior n-grama repetido, taxa de número, markup, código e
pontuação, eco do prompt, frases, palavras por frase, tempo de parede,
tempo interno e fallback de superfície quando aplicável.

Métrica automática é mecanismo e guarda. Ela não prova coerência, não
substitui julgamento humano e não escolhe texto bonito como vencedor.

## Critérios de decisão

NLL material exige delta menor ou igual a menos 0,05 nats por token,
intervalo bootstrap excluindo zero após Holm e mesma direção no v12.

Massa material exige queda de pelo menos 0,35 na fração média de
unigrama, massa de ordem 2 ou maior de pelo menos 0,05 e pelo menos 10
vezes a baseline.

Loop, distinct, número, zeros do ouro, falhas e tempo limitam qualquer
leitura favorável. Nenhum parâmetro vira padrão nesta ordem. O resultado
recomenda faixa para experimento confirmatório, descarta faixa com
evidência ou declara inconclusivo.

A Ordem 2, chave de contexto, profundidade e fallback, continua
necessária se os parâmetros não explicarem ordem 2 ou se hit rate, soma
de contexto e ouro ausente apontarem para a chave. Retreino só entra
depois dessa leitura, com baseline novo e manifesto.

## Reprodutibilidade

Artefatos grandes ficam fora do Git. Hashes esperados:

| Artefato | SHA-256 |
|---|---|
| v11 GGUF | `ceff9e279ba04074b1504973b160d4df5e46a93f108b62e104b9efdad9763f50` |
| v12 GGUF | `a14c44dcd1fbb3eb0463523e7a4ce961d85296fa36528ea5a450b58232191514` |
| corpus-manifest | `2c8a576b7549079e2ff7875e7c75da87194c012f3dd0a0872303f327c0a11eb0` |

Comandos literais, ambiente, hashes antes e depois, arquivos brutos fora
do Git com SHA-256, resumos regeneráveis, falhas e desvios devem entrar
na seção de resultados. Nenhum GGUF, shard, corpus ou pacote cego entra
no PR.

## Proibições desta ordem

Não abrir chave cega. Não abrir auditoria aberta. Não usar amostras
cegas para ajuste. Não trocar padrão científico. Não apagar resultado
negativo. Não promover parâmetro a padrão.

## Resultados

Estado: grade pré-registrada executada em 2026-12-22. Nenhum parâmetro
foi promovido a padrão. A chave cega e a auditoria aberta não foram
abertas. Nenhuma amostra cega foi usada.

### Resumo da decisão

Peso de unigrama e support movem massa, mas quase toda a massa liberada
vai para ordem 1, não para ordem 2 ou maior, e o NLL held-out piora nos
dois modelos e nos dois estimandos. Nenhuma célula primária melhorou o
baseline. A poda 1 foi idêntica à poda 2, porque a contagem quantizada
de um hapax decodifica para 0,999936 e continua abaixo do limiar 1.

A célula diagnóstica sem poda, fora da família primária, melhorou o NLL
de forma material nos dois modelos. Isso recomenda um experimento
confirmatório de poda, não promoção imediata. A Ordem 2 continua
necessária: hit rate, soma de contexto e presença do ouro mostram que
ordem 2 e ordens maiores têm pouca evidência útil na chave atual.
Retreino não é o próximo passo justificado por esta rodada.

### Etapa A executada

Seleção: 48 artigos de 570 na seção held-out. Totais iguais para v11 e
v12 na compilação: 41.490 tokens brutos, 41.293 conhecidos, 197 OOV,
1.663 frases aceitas, 2 frases descartadas pelo filtro de inglês,
1.826 segmentos, 39.467 tokens avaliados e 4.783 alvos lex zero. Onze
artigos atingiram o teto de 1.500 tokens brutos.

O OOV baixo precisa de leitura cuidadosa. O inventário persistido já
contém formas vistas na estimação histórica das bandas em held-out.
Portanto há vazamento lexical conhecido, além da reutilização do
held-out para lambda. O resultado é mecanismo pareado, não prova limpa
para trocar padrão.

Baseline held-out:

| Modelo | Máscara clause | NLL geração por token | NLL legado por token | Unigrama | Ordem 1 | Ordem 2 | Ordem 2 ou maior | Poda relativa | Prob. zero |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| v11 | 0x13 | 7,693950 | 7,782638 | 0,727167 | 0,271509 | 0,000864 | 0,001323 | 0,099522 | 0,038817 |
| v12 | 0x11 | 7,688751 | 7,793930 | 0,656036 | 0,341172 | 0,002297 | 0,002792 | 0,116813 | 0,038817 |

Efeitos isolados principais, delta de NLL por média de artigo contra
baseline. Positivo é pior. Intervalo é bootstrap pareado por artigo.
Holm é da família primária de 31 comparações por modelo. Valor 0 na
tabela significa menor que a resolução de 10.000 reamostragens depois
da correção, não probabilidade literal zero.

| Modelo | Célula | Delta NLL | IC95 | Holm | Delta legado | Unigrama | Ordem 2 ou maior |
|---|---|---:|---|---:|---:|---:|---:|
| v11 | poda 1 | 0,000000 | [0,000000; 0,000000] | 1 | 0,000000 | 0,727167 | 0,001323 |
| v11 | support 100 | 0,065843 | [0,054719; 0,076717] | 0 | 0,128237 | 0,623983 | 0,004295 |
| v11 | support 20 | 0,132207 | [0,114255; 0,149691] | 0 | 0,319756 | 0,543263 | 0,011160 |
| v11 | support 5 | 0,177741 | [0,158184; 0,196356] | 0 | 0,548330 | 0,507471 | 0,019825 |
| v11 | peso unigrama 0,03 | 0,173653 | [0,161982; 0,185074] | 0 | 0,220341 | 0,613916 | 0,002591 |
| v11 | peso unigrama 0,01 | 0,419573 | [0,396739; 0,441873] | 0 | 0,531513 | 0,524488 | 0,004373 |
| v11 | peso unigrama 0,003 | 0,776120 | [0,740780; 0,810363] | 0 | 1,001919 | 0,445534 | 0,007113 |
| v12 | poda 1 | 0,000000 | [0,000000; 0,000000] | 1 | 0,000000 | 0,656036 | 0,002792 |
| v12 | support 100 | 0,073196 | [0,061833; 0,084320] | 0 | 0,139855 | 0,540902 | 0,007686 |
| v12 | support 20 | 0,144657 | [0,126140; 0,162396] | 0 | 0,332567 | 0,455337 | 0,017975 |
| v12 | support 5 | 0,191721 | [0,171359; 0,211125] | 0 | 0,550328 | 0,418807 | 0,030101 |
| v12 | peso unigrama 0,03 | 0,216240 | [0,204285; 0,227379] | 0 | 0,266771 | 0,524385 | 0,004852 |
| v12 | peso unigrama 0,01 | 0,512995 | [0,489898; 0,534568] | 0 | 0,628735 | 0,424908 | 0,007301 |
| v12 | peso unigrama 0,003 | 0,932831 | [0,896693; 0,965903] | 0 | 1,154698 | 0,340660 | 0,010636 |

A grade fatorial inteira seguiu a mesma direção: combinar peso menor e
support menor aumentou o dano. A pior célula primária foi peso 0,003,
support 5 e poda 1 ou 2, com delta 1,494085 no v11 e 1,691829 no v12.
A tabela completa das 37 células por modelo fica no resumo bruto fora
do Git, com hash registrado abaixo.

Células diagnósticas extremas:

| Modelo | Célula | Delta NLL | IC95 | Delta legado | Unigrama | Ordem 2 ou maior | Prob. zero |
|---|---|---:|---|---:|---:|---:|---:|
| v11 | sem unigrama | 14,769067 | [14,446183; 15,049644] | 14,776013 | 0,000000 | 0,016999 | 0,799098 |
| v11 | support 1 | 0,190871 | [0,170710; 0,210297] | 0,807174 | 0,501207 | 0,023857 | 0,038817 |
| v11 | sem poda | -0,103060 | [-0,117417; -0,088146] | -0,208958 | 0,682482 | 0,002971 | 0,038817 |
| v11 | contexto máximo | 14,751329 | [14,423737; 15,036182] | 14,781807 | 0,000000 | 0,033017 | 0,799098 |
| v11 | contexto quase máximo | 1,976421 | [1,910447; 2,037982] | 3,675714 | 0,349326 | 0,032864 | 0,038817 |
| v12 | sem unigrama | 13,677552 | [13,347791; 13,976844] | 13,688236 | 0,000000 | 0,022084 | 0,750804 |
| v12 | support 1 | 0,206343 | [0,185121; 0,226609] | 0,803838 | 0,411852 | 0,036079 | 0,038817 |
| v12 | sem poda | -0,105715 | [-0,122381; -0,089300] | -0,230078 | 0,606028 | 0,005267 | 0,038817 |
| v12 | contexto máximo | 13,650295 | [13,313680; 13,953405] | 13,696966 | 0,000000 | 0,048162 | 0,750804 |
| v12 | contexto quase máximo | 2,238942 | [2,166168; 2,304282] | 3,777179 | 0,242110 | 0,047965 | 0,038817 |

Critérios pré-registrados:

1. NLL material primário: não atingido. Nenhuma célula primária
   melhorou. Sem poda atingiu magnitude, intervalo e direção nos dois
   modelos, mas estava fora da família primária e não recebe Holm desta
   rodada.
2. Massa material: não atingido. Nenhuma célula primária chegou a
   massa de ordem 2 ou maior de 0,05. O máximo primário foi 0,029319
   no v11 e 0,042402 no v12. Mesmo contexto máximo ficou em 0,033017
   e 0,048162.
3. Divergência de estimando: direção igual, magnitude diferente. O NLL
   legado penaliza support baixo muito mais que o NLL da distribuição
   de geração. Isso confirma que os dois denominadores não são
   intercambiáveis.
4. Discordância entre modelos: não houve na direção principal. v12 tem
   mais massa de contexto e hit rate maior, mas responde aos parâmetros
   do mesmo jeito qualitativo.

### Mecanismo por ordem

Hit é contexto exato encontrado. Ouro presente é candidato ouro na
lista do contexto. Ouro mantido é contagem do ouro maior ou igual a 2,
antes da quantização ser lida como 2,000062.

| Modelo | Ordem | Hit rate | Soma média no hit | Candidatos médios no hit | Ouro presente | Ouro mantido poda 2 |
|---|---:|---:|---:|---:|---:|---:|
| v11 | 1 | 0,890364 | 273,706 | 129,086 | 0,293790 | 0,195024 |
| v11 | 2 | 0,519648 | 4,088 | 3,310 | 0,097419 | 0,036482 |
| v11 | 3 | 0,189932 | 1,951 | 1,355 | 0,045351 | 0,013491 |
| v11 | 4 | 0,053542 | 2,069 | 1,675 | 0,020221 | 0,002051 |
| v11 | 5 | 0,020143 | 1,329 | 1,118 | 0,004411 | 0,000895 |
| v11 | 6 a 9 | 0,010147 a 0,012256 | 33,337 a 41,290 | 1,759 a 1,941 | 0,009748 a 0,010533 | 0,008875 a 0,009546 |
| v12 | 1 | 0,962374 | 536,859 | 227,692 | 0,345605 | 0,241696 |
| v12 | 2 | 0,657135 | 10,926 | 6,870 | 0,126069 | 0,054538 |
| v12 | 3 | 0,303211 | 2,456 | 1,674 | 0,068570 | 0,012181 |
| v12 | 4 | 0,108695 | 2,166 | 1,380 | 0,037716 | 0,006770 |
| v12 | 5 | 0,044789 | 2,565 | 1,380 | 0,013727 | 0,003887 |
| v12 | 6 a 9 | 0,011578 a 0,022789 | 19,233 a 36,997 | 1,753 a 1,904 | 0,010236 a 0,015800 | 0,009640 a 0,011248 |

Leitura: ordem 2 acerta contexto em cerca de metade do v11 e dois
terços do v12, mas o ouro está presente em só 9,7% e 12,6% das
oportunidades. A soma média do contexto de ordem 2 é 4,088 e 10,926,
muito abaixo do support 500. Baixar support libera essa ordem, mas
também libera ordem 1 e contextos fracos. O ganho de massa não vira
ganho preditivo.

Ordens 6 a 9 têm hit rate perto de 1% ou 2%, com soma média alta quando
acertam. Isso é compatível com trechos repetidos e boilerplate, não com
contexto longo geral. A massa média continua pequena porque o hit é
raro.

### Finalistas da etapa B

A regra congelada escolheu cinco condições depois da deduplicação:

| Condição | Papéis |
|---|---|
| peso 0,10, support 500, poda 2 | baseline |
| peso 0,10, support 500, poda 1 | melhor NLL, maior massa de ordem 2 ou maior sem perder NLL, canto poda |
| peso 0,10, support 20, poda 2 | melhor faixa de unigrama |
| peso 0,03, support 500, poda 2 | canto peso de unigrama |
| peso 0,10, support 100, poda 2 | canto support |

Melhor NLL e maior massa sem perder NLL caíram na poda 1 porque ela é
numericamente idêntica ao baseline. Isso não é empate amostral. É
identidade de distribuição pela quantização da contagem.

### Etapa B executada

Grade de geração: 1.296 células, zero falhas. Modo primário `--ctx 1.0`
teve 540 células. Cascata teve 324. SNN pura teve 216. Superfície lex e
morph teve 216. Cada condição primária teve 54 células por modelo, com
18 prompts e 3 seeds pareadas.

Modo primário `--ctx 1.0`:

| Modelo | Condição | Unigrama | Ordem 1 | Ordem 2 ou maior | Entropia | Poda rel. | Hit ordem 2 | Distinct 1 | Número | Eco | Frases | Palavras por frase |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| v11 | baseline e poda 1 | 0,776002 | 0,222572 | 0,001401 | 9,491 | 0,084057 | 0,364611 | 0,832908 | 0,058396 | 0,008818 | 1,407 | 44,583 |
| v11 | support 20 | 0,552500 | 0,432196 | 0,015273 | 7,735 | 0,269419 | 0,439815 | 0,798832 | 0,050875 | 0,000000 | 2,537 | 25,819 |
| v11 | peso 0,03 | 0,671027 | 0,324799 | 0,004142 | 8,762 | 0,139893 | 0,386796 | 0,837283 | 0,059781 | 0,003704 | 1,722 | 36,373 |
| v11 | support 100 | 0,669450 | 0,324710 | 0,005808 | 8,769 | 0,154518 | 0,396519 | 0,827113 | 0,052208 | 0,012037 | 1,741 | 38,491 |
| v12 | baseline e poda 1 | 0,669014 | 0,325259 | 0,005695 | 9,018 | 0,126360 | 0,584796 | 0,823195 | 0,049188 | 0,004630 | 1,574 | 40,787 |
| v12 | support 20 | 0,376667 | 0,591692 | 0,031611 | 6,721 | 0,298125 | 0,706333 | 0,790682 | 0,061879 | 0,004960 | 2,667 | 22,520 |
| v12 | peso 0,03 | 0,530829 | 0,461031 | 0,008119 | 8,068 | 0,190887 | 0,619759 | 0,824384 | 0,052262 | 0,011905 | 1,630 | 41,415 |
| v12 | support 100 | 0,515684 | 0,472729 | 0,011562 | 7,940 | 0,212204 | 0,651963 | 0,811863 | 0,057203 | 0,000000 | 1,833 | 37,218 |

Guardas: distinct 4 foi 1,000 e loop de 4 gramas foi 0 em todas as
condições resumidas. Isso não prova coerência. Só mostra ausência de
repetição exata longa nas continuações de 60 tokens. Distinct 1 caiu
com support 20 nos dois modelos. Taxa de número não melhorou de forma
consistente. Eco do prompt ficou perto de zero depois da correção da
continuação. Frases ficaram mais curtas com support 20, mas métrica
automática não diz se ficaram melhores.

Suporte médio do diagnóstico ficou 77.071 em todas as células, porque o
suporte da distribuição inclui o vocabulário unigrama inteiro. Ele não
discrimina as condições nesta rodada. Entropia caiu quando massa saiu
do unigrama, como esperado pela concentração em ordem 1.

Secundários:

1. Cascata baseline: unigrama clause 0,768204 no v11 e 0,746142 no v12.
   Support 20 baixou para 0,589578 e 0,518844, com ordem 2 ou maior de
   0,003219 e 0,005233. O diagnóstico clause não descreve sozinho a
   distribuição interna completa da cascata.
2. SNN pura baseline: unigrama clause 0,950396 no v11 e 0,936357 no
   v12, ordem 2 ou maior de 0,000359 e 0,001753, taxa de número de
   0,175515 e 0,174423. Poda 1 repetiu baseline exatamente. Como
   controle negativo, o parâmetro clause não deveria mandar na SNN
   pura, e não mandou.
3. Superfície lex e morph: fallback de 0,126202 no v11 e 0,115004 no
   v12, igual em baseline e poda 1. A realização muda superfície, não
   massa clause.

### Exploratório sem poda depois da etapa A

Desvio exploratório declarado: depois de ver que sem poda era a única
célula diagnóstica com melhora material de NLL, foram rodadas 108
células adicionais de geração `--ctx 1.0`, 54 por modelo, mesmos
prompts e seeds, só com poda 0. Isso não fazia parte dos finalistas
pré-registrados e não entra na decisão primária. Serve como guarda para
desenhar o confirmatório.

Resultado exploratório: unigrama 0,747520 no v11 e 0,638585 no v12,
ordem 2 ou maior de 0,002131 e 0,004983, entropia de 9,614 e 9,258
bits, distinct 1 de 0,838234 e 0,841997, loop 0, taxa de número de
0,059093 e 0,055948, frases de 1,630 e 1,537. Nenhum texto foi igual ao
baseline pareado. Não há sinal automático de colapso, mas também não há
prova de qualidade subjetiva.

### Equivalência e validação

Equivalência no v11, 12 prompts de desenvolvimento, seed 7, explore 0,
reset ligado, `n` 60: SNN pura, `--ctx 1.0`, cascata, SNN+fatorado e
duas fases tiveram 12 de 12 textos iguais entre base `9a1f98d`, branch
sem flags e branch com parâmetros explícitos no padrão. Falhas finais:
zero.

Validação executada:

```bash
cargo check --all-targets --locked
cargo clippy --all-targets --locked
cargo test --release --locked
python3 tools/ordem1_varredura_teste.py
python3 tools/avaliacao_teste.py
python3 tools/guia_atencao_cego_teste.py
python3 tools/verifica_manifesto_teste.py
python3 tools/avaliacao.py validar-pares eval/pares_minimos.jsonl
python3 tools/avaliacao.py validar-prompts eval/prompts_desenvolvimento.jsonl
python3 tools/avaliacao.py validar-prompts eval/sondas_desenvolvimento.jsonl
```

Resultado: check e clippy com código 0, warnings históricos
preexistentes e sem warning novo nos arquivos tocados depois da limpeza.
Testes Rust em release: 153 passaram, 0 falharam. Testes Python do
instrumento e validações de pares, prompts e sondas passaram.

### Comandos de medição

Defina `TREINO` como o diretório que contém `wikipedia_v11.gguf`,
`wikipedia_v12.gguf`, `spills` e `mistura_v7`. Defina `SAIDA` fora do
Git. Ambiente da rodada: Linux x86_64, Python 3.12.3, rustc 1.100.1 e
cargo 1.100.1.

```bash
cargo build --release --locked --bin gerar --bin mede_massa_heldout

python3 tools/ordem1_varredura.py selecionar \
  --split docs/manifesto-artefatos/split-mistura-v7.txt \
  --corpus-dir "$TREINO/mistura_v7" \
  --saida-json "$SAIDA/selecao-heldout.json" \
  --saida-lista "$SAIDA/artigos-heldout.txt"

./target/release/mede_massa_heldout \
  --modelo "$TREINO/wikipedia_v11.gguf" \
  --shards "$TREINO/spills/v11" \
  --corpus-dir "$TREINO/mistura_v7" \
  --artigos-lista "$SAIDA/artigos-heldout.txt" \
  --saida "$SAIDA/cache-heldout-v11.jsonl" \
  --max-tokens-artigo 1500

./target/release/mede_massa_heldout \
  --modelo "$TREINO/wikipedia_v12.gguf" \
  --shards "$TREINO/spills/v12" \
  --corpus-dir "$TREINO/mistura_v7" \
  --artigos-lista "$SAIDA/artigos-heldout.txt" \
  --saida "$SAIDA/cache-heldout-v12.jsonl" \
  --max-tokens-artigo 1500

python3 tools/ordem1_varredura.py analisar-cache \
  --cache-v11 "$SAIDA/cache-heldout-v11.jsonl" \
  --cache-v12 "$SAIDA/cache-heldout-v12.jsonl" \
  --saida-json "$SAIDA/analise-heldout.json" \
  --saida-md "$SAIDA/analise-heldout.md"

python3 tools/ordem1_varredura.py gerar \
  --bin target/release/gerar \
  --modelo-v11 "$TREINO/wikipedia_v11.gguf" \
  --shards-v11 "$TREINO/spills/v11" \
  --modelo-v12 "$TREINO/wikipedia_v12.gguf" \
  --shards-v12 "$TREINO/spills/v12" \
  --analise-json "$SAIDA/analise-heldout.json" \
  --saida-jsonl "$SAIDA/geracao-bruta.jsonl" \
  --resumo-json "$SAIDA/geracao-resumo.json" \
  --trabalhadores 3

python3 tools/ordem1_varredura.py resumir-geracao \
  --entrada "$SAIDA/geracao-bruta.jsonl" \
  --saida-jsonl "$SAIDA/geracao-derivada.jsonl" \
  --resumo-json "$SAIDA/geracao-resumo.json"
```

Equivalência usou binário da base `9a1f98d` compilado em worktree
separada e binário da branch. A primeira tentativa com três
trabalhadores sofreu OOM em fatorado e duas fases. Esses modos foram
repetidos com um trabalhador e retomada que só preserva registro sem
falha. Tempo de parede da geração e da equivalência foi medido sob
paralelismo ou retomada e não deve ser lido como latência isolada.

### Hashes dos brutos fora do Git

Hashes SHA-256 conferidos antes e depois para GGUF e manifesto do
corpus foram iguais aos da seção de reprodutibilidade. Brutos da rodada:

| Arquivo lógico | SHA-256 |
|---|---|
| selecao-heldout.json | `a5fd8abfd348e8cfb658c6555b3a397dfb1b4a7a6bdb1af52098c22b84cc34fd` |
| artigos-heldout.txt | `036ec52e76ea02e6d1e7242fe52ce32d0a0b0dd0d52eac2213a8d7806840814e` |
| cache-piloto-v11.jsonl | `0e4672d00f53bf20089167a2b96881ebe747f0baee86524e81389aa2c8f3c352` |
| cache-heldout-v11.jsonl | `be146403588f9397d33068b53bc0398379bcf733b2fc33d51c41a8220b1a361d` |
| cache-heldout-v12.jsonl | `94dc8f8080e92aa53c6c52949e8f50ff269813aa66f5ad47130c5ee56926bb21` |
| analise-heldout.json | `8519e7e62d85a8dfdbd6d8ecc553775aee2d4de6c8b8805ef3189f5eb5305006` |
| analise-heldout.md | `5ab3f4dd69116dffa89c0cddf07a216e84743e0ae01804c2f68917dcf60e4a8e` |
| geracao-bruta.jsonl | `308af8e5a759b312e183a39d8e94cd6728b63686647348e591c78faa85b62fc5` |
| geracao-derivada.jsonl | `9d49e441c01e81c9a129187c917490350c622972519e7e2e2850a126d022841a` |
| geracao-resumo.json | `7e90643c3ac3b132e328cbeb31744837a6c2012a7b1ef855b91d1d5ac2d30ad4` |
| geracao-exploratoria-sem-poda.py | `f1df6a470b65a0f3358e41d7a0487577bfe5b82ae5aef5eac89a350ae6f41de3` |
| geracao-exploratoria-sem-poda.jsonl | `151fc03348540702b044daaa8fdddb1432451b80845654751d33f6c02236bc41` |
| geracao-exploratoria-sem-poda-resumo.json | `e495f375c3543afc71677b0055a6e284b67e3df57de63e25dea11406ee421f49` |
| equivalencia-v11.json | `caf7d80bfe0da5c75f232c5a2510acf6054aaa050b2d2fa4482fd79e6c854f1c` |

### Desvios e limites

1. Geração rodou com três trabalhadores. Células, prompts, seeds e
   parâmetros não mudaram. Tempo de parede ficou contaminado por
   paralelismo e pressão de memória.
2. Equivalência fatorado e duas fases sofreu OOM com três
   trabalhadores e foi repetida com um trabalhador. O resultado final
   usa só registros sem falha.
3. Métrica de continuação foi corrigida depois da geração bruta,
   porque superfície truncada da semente podia manter o prompt na
   continuação. Métricas foram recalculadas do bruto preservado, sem
   rodar modelo de novo.
4. Sem poda ganhou guarda exploratória de geração depois da etapa A.
   Ela não altera finalistas nem decisão primária.
5. Held-out foi reutilizado para bandas e contém vazamento lexical no
   inventário persistido. Não promove padrão.
6. Cache held-out mede distribuição clause sem GRAPH, sem temperatura,
   sem KN e sem continuação KN. Geração primária inclui o caminho real
   do `--ctx 1.0`, com diagnóstico clause e GRAPH quase zero.
7. Prompts de desenvolvimento e sondas são guardas de mecanismo, não
   conjunto confirmatório nem julgamento humano.
8. Pares mínimos continuam sem escore de sentença no binário atual.
   Nenhum placar gramatical foi inventado.

### Próximo passo recomendado

Ordem 2 continua necessária, mirando chave de contexto, profundidade e
fallback. A pergunta não é só baixar support. É por que ordem 2 acerta
contexto muitas vezes, mas o ouro está ausente na maioria das
oportunidades, e por que ordem 3 em diante quase não tem hit útil fora
de trechos repetidos.

Em paralelo, desenhar confirmatório de poda com held-out novo ou
recorte não usado para banda, comparando poda 2, poda 0 e limiar abaixo
de 0,999936, com guarda humana e de geração pré-registrada. Peso de
unigrama menor e support menor, nas faixas testadas, ficam descartados
como explicação suficiente e como candidatos a padrão.
