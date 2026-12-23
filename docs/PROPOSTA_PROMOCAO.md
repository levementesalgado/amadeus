# Proposta de promoção do AMADEUS: soma, truncamento, consolidação e finalista

Estado: proposta para decisão de Mateus. Nenhum padrão muda neste documento. Nenhum código de promoção entra nesta rodada. Chave cega não foi aberta e nenhuma amostra cega foi usada.

Base: `main` em `5f262c4f437aca9c5efb076a8dec76ff6d9dbd75`, depois do merge do PR 8 da Ordem 4.

## Resumo da decisão proposta

A evidência das Ordens 2, 3 e 4 autoriza propor a promoção completa, em camadas separáveis e em PRs pequenos:

1. Soma de fontes da mesma chave clause como comportamento padrão em shards legados.
2. Truncamento de contexto que atravessa fronteira de cláusula como comportamento padrão.
3. Consolidação offline como formato de distribuição recomendado dos shards clause, com manifesto próprio e detecção explícita na carga.
4. Parâmetros da finalista como padrão: support mínimo 100, poda mínima 0,9999, peso de unigrama 0,10 e escala lambda ordem 1 igual a 1, ordem 2 igual a 2 e ordens 3 a 9 igual a 2, renormalizada por faixa.

A recomendação da Lynnq-tan é promover as quatro camadas, mas não num PR único e não antes dos critérios de aceite da seção 6. A ordem segura é: primeiro detecção de consolidado e flags de reversão com padrões ainda antigos, depois soma e truncamento, depois parâmetros, por fim consolidação como caminho recomendado de migração. Cada etapa com documentação de reprodutibilidade, equivalência e reversão testada.

Alternativa conservadora: promover só soma e truncamento, manter parâmetros históricos e deixar consolidação e finalista como opt-in. Isso captura a maior parte do ganho com menos risco de overfit de parâmetros, mas deixa na mesa um ganho limpo e pré-declarado da finalista.

Alternativa completa: as quatro camadas acima. É a recomendada se o julgamento humano não mostrar regressão percebida e se Mateus decidir explicitamente o destino do julgamento cego pendente.

O que esta proposta não afirma: texto coerente. O texto gerado continua quebrado nos exemplos pareados. NLL limpo prova previsão local e mecanismo contextual, não gramática, coerência global, diálogo ou lastro factual.

## 1. Evidência por camada

### 1.1 Soma de fontes

Problema encontrado na Ordem 2: o mesmo contexto clause aparece em muitas janelas de spill, mas a consulta histórica devolvia só a primeira fonte que acertava entre `pending`, shards clause e `table`. Hit significava que o contexto ocorreu em algum shard. Ouro presente exigia a continuação certa justamente na primeira janela. A leitura parcial contaminava massa, support, poda e lambdas lidos antes.

Evidência:

| Recorte | v11 delta NLL | v12 delta NLL | Leitura |
|---|---:|---:|---|
| Ordem 2, held-out reutilizado | -0,764094 | -0,832940 | mecanismo descoberto |
| Ordem 3, 96 artigos novos para as ordens | -0,794318 | -0,876061 | replicação, sem limpeza completa |
| Ordem 4, 144 artigos novos do dump | -0,938107 | -1,023678 | braço limpo, Holm 0,0, IC95 sem cruzar zero |

Na Ordem 4, massa de ordens 2 a 9 subiu de 0,001378 e 0,002417 no baseline para 0,031754 e 0,044242 sob soma. É a camada com maior ganho e menor dúvida científica. O risco principal não é estatístico, é de implementação: somar sobre diretório já consolidado com o GGUF original conta `pending` e `table` de novo, porque a consolidação já os embutiu. A seção 4 trata isso como requisito, não como detalhe.

Custo medido: na Ordem 2, tempo mediano de geração no modo primário subiu cerca de 11% no v11 e 13% no v12 com soma em consulta. Consolidação remove boa parte desse custo.

### 1.2 Truncamento de fronteira de cláusula

Contexto que atravessa fronteira de cláusula quase não tem hit útil e, no início de cláusula, a ordem 1 consulta a pontuação anterior com ouro presente baixo. Truncar ordens que atravessam a fronteira remove massa mal condicionada.

Evidência sob soma:

| Recorte | v11 delta NLL | v12 delta NLL |
|---|---:|---:|
| Ordem 2, contrafactual | cerca de -0,125 sob soma, total soma e trunca -0,889518 contra baseline | cerca de -0,127 sob soma, total -0,959471 |
| Ordem 3, 96 artigos | -0,119103 | -0,120223 |
| Ordem 4, braço limpo | -0,123014 | -0,123959 |

Holm 0,0 e IC95 sem cruzar zero na Ordem 4. Risco: a fronteira depende de pontuação e de lexema de pontuação em token gerado. A Ordem 3 já encontrou e corrigiu um caso em que morph amostrado incompatível zerava a pontuação e a fronteira não era enxergada. Promoção precisa de teste de regressão específico para token gerado, não só para prompt compilado.

### 1.3 Consolidação offline

A ferramenta `consolida_shards_clause` soma `pending`, shards clause e `table`, particiona por hash da chave em 128 buckets, agrega em fluxo ordenado e escreve shards v3 novos, sem sobrescrever originais e recusando saída não vazia ou igual à entrada.

Evidência:

- Equivalência de NLL contra soma em consulta: delta absoluto abaixo de 0,000001 nos dois modelos na Ordem 4, dentro da margem pré-registrada de 0,001. Na Ordem 3, cerca de -0,0000002 e -0,0000004.
- Disco de shards caiu 19,5% nos dois modelos. V11 de 732.859.010 para 590.015.332 bytes. V12 de 716.713.578 para 577.071.394 bytes.
- Consolidação levou 17,0 s no v11 e 25,5 s no v12, com RSS máximo perto de 1,25 GB.
- Cache primário caiu de 84,4 s para 33,7 s no v11 e de 112,6 s para 50,2 s no v12.
- Geração ctx mediana na Ordem 3: consolidado 3,389 s contra soma 4,021 s no v11 e 3,446 s contra 3,994 s no v12, com dois trabalhadores e load repetido.

Risco central: requantização. NLL quase igual não garante mesmo texto amostrado. Textos consolidado contra soma foram idênticos em só 11 de 108 células ctx nas Ordens 3 e 4. Quem espera reprodutibilidade textual bit a bit entre shard legado somado e shard consolidado vai se surpreender. A proposta trata consolidado como artefato novo versionado, com manifesto e hash, nunca como substituição silenciosa do diretório original.

Risco de formato: hoje o diretório consolidado não carrega manifesto próprio e é indistinguível de um diretório legado só pelos arquivos `.cuboshard` v3. Sem marcador, o loader não sabe se deve somar `pending` e `table` ou se eles já estão embutidos. Promover soma como padrão sem resolver isso cria dupla contagem silenciosa. Por isso a detecção vem antes da virada de padrão.

### 1.4 Parâmetros da finalista

Finalista única pré-declarada na Ordem 4, sem nova busca naquele recorte: soma e truncamento, support 100, poda 0,9999, peso de unigrama 0,10, escala lambda ordem 1 igual a 1, ordem 2 igual a 2 e ordens 3 a 9 igual a 2, renormalizada por faixa.

Evidência no braço limpo, contra soma e truncamento com parâmetros históricos:

- Delta NLL primário: -0,147222 no v11 e -0,179697 no v12, Holm 0,0, IC95 sem cruzar zero.
- NLL legado na mesma direção: -0,212900 e -0,247986.
- NLL token finalista: 5,822866 no v11 e 5,723330 no v12, contra baseline histórico 7,023699 e 7,040344.
- Massa de ordens 2 a 9 na finalista: 0,096461 e 0,132615.

Contexto das ordens anteriores: na Ordem 1, sob soma parcial, baixar peso de unigrama ou support piorou NLL e nenhuma célula primária venceu o baseline. Na Ordem 3, sob soma e truncamento, a grade secundária escolheu a finalista. Na Ordem 4 ela foi hipótese única e replicou limpa. Isso reduz, mas não elimina, risco de overfit: support, poda e escala lambda foram selecionados numa grade sobre held-out que estimou bandas, e a confirmação limpa testou só a vencedora, não a vizinhança inteira. Support 5 apareceu forte como diagnóstico fora da família na Ordem 3 e continua sem grade própria. Promover a finalista não encerra a pergunta de parâmetros, só fixa um padrão melhor que o histórico com evidência limpa.

Peso de unigrama não muda: 0,10 já é o padrão histórico e a finalista o mantém. A virada de parâmetros é support 500 para 100, poda 2 para 0,9999 e escalas lambda 1, 1, 1 para 1, 2, 2.

## 2. Decisão em camadas separáveis

| Camada | Promover junto? | Pode ficar opt-in? | Risco se promover | Risco se não promover |
|---|---|---|---|---|
| Soma de fontes | Sim, com detecção de consolidado antes | Não faz sentido como opt-in permanente, é correção de leitura | Dupla contagem em consolidado sem marcador, custo de consulta sem consolidação | Continuar lendo distribuição parcial como se fosse o modelo |
| Truncamento | Sim, junto com soma | Sim, se Mateus quiser isolar efeito em texto | Fronteira mal detectada em token gerado, mudança de comportamento no início de cláusula | Deixar ganho limpo de cerca de 0,12 nats na mesa |
| Consolidação | Como caminho recomendado e formato com manifesto, não como exigência para rodar | Sim, ferramenta continua opcional para quem tem shard legado | Requantização muda textos, migração mal feita mistura artefatos | Pagar custo de soma em consulta e disco maior para sempre |
| Parâmetros finalista | Sim, em PR separado depois de soma e truncamento | Sim, é a camada mais fácil de adiar | Overfit residual de grade, massa alta em ordens altas sem texto coerente | Manter parâmetros sabidamente subótimos sob soma corrigida |

Agrupamento recomendado:

- Junto, na mesma decisão científica: soma e truncamento. O truncamento foi medido sob soma e o ganho é estável nos três recortes.
- Separado, na mesma decisão de produto: parâmetros da finalista. Evidência limpa existe, mas é a camada com mais cara de ajuste.
- Separado, como formato e operação: consolidação. Ela não muda a distribuição de forma material, muda custo, disco e identidade do artefato.

## 3. Alternativas

### 3.1 Conservadora

Promover soma e truncamento como padrão, com detecção de consolidado e flags de reversão. Manter support 500, poda 2 e escalas lambda históricas. Finalista e consolidação continuam opt-in documentados.

Captura delta limpo combinado de cerca de -1,06 no v11 e -1,15 no v12 contra baseline, somando os contrastes da Ordem 4. Evita a discussão de overfit de parâmetros. Custo: padrão continua com parâmetros que a Ordem 3 mostrou subótimos sob soma, e cada usuário futuro precisa descobrir a finalista sozinho.

### 3.2 Completa, recomendada

Promover soma, truncamento e parâmetros da finalista como padrão, em PRs separados, e consolidação como formato recomendado com manifesto. Shard legado continua carregando, com soma em consulta. Shard consolidado novo carrega marcador e não soma `pending` e `table` de novo.

Captura também o delta limpo da finalista, -0,147 e -0,180 sobre soma e truncamento. Risco adicional é pequeno perto do ganho já confirmado, desde que reversão por flag exista e seja testada.

### 3.3 Não promover

Manter tudo opt-in. Só se justifica se o julgamento humano mostrar que o texto novo é percebido como pior de um jeito que NLL não captura, ou se Mateus quiser fechar o julgamento cego antes de qualquer mudança de padrão. Cientificamente, manter leitura parcial como padrão depois da Ordem 4 é difícil de defender: o padrão atual não é uma hipótese rival, é um defeito de leitura medido.

## 4. Desenho de implementação futura

Nada desta seção é executado nesta rodada. É o desenho para os PRs de promoção, se Mateus aprovar.

### 4.1 Flags atuais e novos padrões

Flags opt-in atuais em `gerar` e `chat`, escopo clause:

- `--soma-duplicatas-contexto`, padrão atual desligado.
- `--trunca-fronteira-clausula`, padrão atual desligado.
- `--peso-unigrama`, padrão histórico efetivo 0,10.
- `--support-minimo`, padrão histórico efetivo 500.
- `--poda-minima`, padrão histórico efetivo 2.
- `--escala-lambda-ordem1`, `--escala-lambda-ordem2` e `--escala-lambda-ordens3a9`, padrão atual 1, 1 e 1.

Padrões propostos depois da promoção completa:

- Soma ligada em shard legado. Em shard consolidado com marcador, soma interna é desnecessária e `pending` e `table` do GGUF não entram de novo.
- Truncamento ligado.
- Peso de unigrama 0,10, sem mudança.
- Support mínimo 100.
- Poda mínima 0,9999.
- Escalas lambda 1, 2 e 2.

Flags de reversão a criar antes da virada, porque hoje as booleanas só ligam:

- `--sem-soma-duplicatas-contexto`
- `--sem-trunca-fronteira-clausula`
- `--legado-clause`, preset que desliga soma e truncamento e restaura support 500, poda 2, peso 0,10 e escalas 1, 1 e 1. Flags explícitas posteriores vencem o preset, com ordem documentada e testada.

Parâmetros numéricos já revertem por valor explícito: `--support-minimo 500 --poda-minima 2 --peso-unigrama 0.10 --escala-lambda-ordem1 1 --escala-lambda-ordem2 1 --escala-lambda-ordens3a9 1`.

O diagnóstico de mecanismo deve imprimir os valores efetivos e a origem de cada um: padrão, preset legado, flag explícita ou marcador de consolidado. Sem isso, reproduzir uma saída antiga vira arqueologia.

### 4.2 Compatibilidade de GGUF e shards antigos

- GGUF não muda de formato nesta promoção. O formato v6 e a migração segura de v5 e legado, fechados no PR 3, continuam valendo. Nenhum KV novo é exigido para soma, truncamento ou parâmetros.
- Shard legado v3 continua válido. Com padrão novo, ele é lido com soma em consulta. Com `--legado-clause`, ele reproduz o comportamento histórico.
- Shard consolidado atual, sem marcador, é o caso ambíguo. Regra proposta: sem marcador, tratar como legado. Isso significa que consolidado antigo carregado com padrão novo somaria `pending` e `table` de novo. Para não cair nisso em silêncio, a migração deve gerar marcador para consolidados existentes depois de verificar contagens, ou o usuário roda com `--sem-soma-duplicatas-contexto` até migrar. A documentação de promoção precisa dizer isso em destaque, e o loader deve avisar quando o diretório tem poucos arquivos grandes e nenhum marcador, sem bloquear shard legado legítimo.
- Nenhum artefato original é sobrescrito em migração. Consolidação escreve diretório novo, como hoje, e recusa saída não vazia ou igual à entrada.

### 4.3 Manifesto de consolidado e detecção

Arquivo sidecar proposto no diretório consolidado: `consolidado-clause.json`, schema versionado. Campos mínimos:

- `schema`: `amadeus.consolidado-clause`
- `versao`: 1
- `inclui_pending`: true
- `inclui_table`: true
- `buckets`: número usado na consolidação
- `contextos` e `candidatos`: contagens consolidadas
- `bytes_shards`: soma dos bytes dos `.cuboshard`
- `modelo_sha256`: hash do GGUF de origem
- `ferramenta`: nome e commit da ferramenta de consolidação
- `criado_em`: data ISO 8601

Semântica do loader:

1. Marcador presente e schema conhecido: diretório é fonte clause completa. Não somar `pending` e `table` do GGUF. Soma interna entre shards continua permitida como defesa, mas chaves devem ser únicas. Se duplicata interna aparecer, somar e avisar, porque isso indica consolidação parcial ou mistura de diretórios.
2. Marcador presente e `modelo_sha256` diferente do GGUF carregado: erro claro, sem fallback silencioso. A table embutida veio de outro modelo e a distribuição seria de outro artefato. Reversão é apontar para o diretório legado ou reconsolidar do GGUF certo.
3. Marcador com versão futura desconhecida: erro claro pedindo binário novo ou diretório legado. Não adivinhar semântica.
4. Marcador ausente: legado. Soma conforme padrão e flags.
5. Marcador presente mas ilegível ou incompleto: erro claro. Não tratar como legado em silêncio, porque é justamente o caso de dupla contagem.

Versionamento de formato de shard não é necessário se o sidecar carregar a semântica e os `.cuboshard` continuarem v3. Se um dia a requantização for eliminada ou a contagem passar a guardar precisão maior, aí sim formato novo de shard, com leitor duplo e migração própria. Não misturar essa mudança com a promoção.

### 4.4 Migração de shards consolidados

Comando futuro, a partir da ferramenta existente:

```bash
./target/release/consolida_shards_clause --modelo GGUF --shards DIR_LEGADO --saida DIR_CONSOLIDADO --buckets 128
```

Mudanças propostas na ferramenta, em PR próprio:

- Escrever `consolidado-clause.json` ao final, depois dos shards, com escrita atômica por arquivo temporário e rename. Diretório sem manifesto é migração incompleta e não deve ser anunciado como pronto.
- Imprimir resumo com contagens, bytes, hash do GGUF e caminho do manifesto.
- Modo de verificação somente leitura: conferir marcador, contagens declaradas contra arquivos, hash do GGUF e ausência de duplicata interna de chave em amostra ou varredura completa, conforme custo.
- Modo de adoção de consolidado antigo sem marcador: só gerar marcador depois de verificar que o diretório reproduz a soma do legado em NLL de fumaça ou em contagens esperadas. Nunca gerar marcador por palpite.

Plano de migração para v11 e v12 regenerados: consolidar em diretório novo ao lado do legado, verificar, rodar smoke pareado, registrar hashes no manifesto de artefatos e manter o legado intacto. Apagar legado é decisão separada, fora da promoção.

### 4.5 Fallback e reversão

Reversão por flag, sem recompilar:

- Comportamento histórico completo em shard legado: `--legado-clause`.
- Só desligar soma: `--sem-soma-duplicatas-contexto`.
- Só desligar truncamento: `--sem-trunca-fronteira-clausula`.
- Parâmetros históricos: valores explícitos da seção 4.1 ou `--legado-clause`.
- Em shard consolidado com marcador, `--legado-clause` não recria a leitura parcial histórica, porque as fontes já foram somadas no artefato. Reversão fiel exige voltar ao diretório legado. O loader deve avisar isso quando preset legado for pedido sobre consolidado.

Reversão por commit: cada PR de promoção é pequeno e revertível sozinho. Reverter o PR de parâmetros não desfaz soma. Reverter o PR de soma e truncamento restaura padrões antigos mantendo detecção de consolidado, que é inofensiva com soma desligada desde que o marcador continue impedindo dupla contagem quando soma for ligada por flag. Reverter detecção depois de existirem consolidados com marcador é a reversão perigosa e deve ser proibida sem plano: binário antigo ignora o sidecar e pode somar de novo. A documentação deve registrar a versão mínima de binário para diretório consolidado com marcador.

### 4.6 Testes de equivalência e regressão

Antes de qualquer virada de padrão:

- Equivalência legado explícito: binário novo com `--legado-clause` contra binário da main atual sem flags, v11, 12 prompts, seed 7, n 60, modos SNN pura, ctx, cascata, fatorado e duas fases. Critério: 60 de 60 textos idênticos, como nas Ordens 3 e 4.
- Equivalência novo padrão contra opt-in: binário novo sem flags contra binário atual com `--soma-duplicatas-contexto --trunca-fronteira-clausula` e parâmetros da finalista explícitos, em shard legado. Critério: textos idênticos nas mesmas células, porque é a mesma distribuição e o mesmo RNG.
- Consolidado contra soma: NLL em recorte de fumaça dentro de 0,001 e massa por faixa dentro de tolerância declarada. Texto idêntico não é critério, por requantização.
- Dupla contagem: fixture pequena com `pending`, shard e `table` conhecidos, provando que consolidado com marcador não soma table de novo e que legado soma todas as fontes.
- Marcador: schema desconhecido, hash de GGUF divergente, manifesto truncado e duplicata interna geram erro ou aviso conforme a seção 4.3.
- Fronteira em token gerado: regressão do caso da Ordem 3, morph incompatível e pontuação zerada, com fronteira detectada por lexema de pontuação.
- Paridade `gerar` e `chat`: mesmos padrões, mesmas flags de reversão, mesmo diagnóstico de valores efetivos.
- Testes existentes: check, clippy sem warning novo, testes Rust em release e testes Python do instrumento. Números de testes registrados no PR, sem prometer contagem futura.

## 5. Plano de PRs futuros

Cada PR com documentação de reprodutibilidade, hipótese ou decisão registrada, comandos, hashes quando houver artefato, limites e resultado negativo quando houver. Merge sempre por ordem separada de Mateus.

1. PR de proposta: este documento. Só documentação, sem código, sem padrão novo.
2. PR de detecção e reversão: manifesto de consolidado na ferramenta, leitura do marcador no loader, flags `--sem-soma-duplicatas-contexto`, `--sem-trunca-fronteira-clausula` e `--legado-clause`, diagnóstico de valores efetivos. Padrões continuam antigos. Equivalência desligado 60 de 60.
3. PR de soma e truncamento como padrão: virada de dois booleanos, documentação de migração e aviso para consolidado antigo sem marcador. Equivalência novo padrão contra opt-in atual e legado explícito contra main anterior.
4. PR de parâmetros da finalista como padrão: support, poda e escalas lambda. Peso de unigrama sem mudança. Smoke v11 e v12 e exemplos pareados no corpo do PR.
5. PR de consolidação recomendada: verificação somente leitura, adoção de consolidado antigo com prova, atualização de README e manifesto de artefatos com hashes dos consolidados v11 e v12 quando gerados. Sem versionar shard.
6. PR de fechamento documental: selo de estado nos documentos das Ordens 1 a 4 apontando para a decisão, sem apagar resultado negativo nem reescrever histórico.

Se Mateus escolher a alternativa conservadora, os PRs 4 e 5 viram opt-in documentado e o plano para no PR 3.

## 6. Critérios de aceite antes de promover

Promoção só depois de todos os itens abaixo, ou de Mateus dispensar um item explicitamente registrando a dispensa:

1. Julgamento humano do texto gerado nas condições novas. Mateus lê exemplos pareados baseline, soma e trunca e finalista, nos mesmos prompts e seeds das guardas, e diz se percebe regressão, melhora ou empate. Não precisa ser estudo cego novo, precisa ser decisão informada com texto na frente.
2. Decisão sobre o julgamento cego pendente. Três caminhos aceitáveis: julgar antes de promover, adiar formalmente mantendo pacote e chave fechados, ou abandonar o cegamento por decisão explícita. O que não vale é promover e depois fingir que o cego antigo mede o padrão novo. Ele mede condições históricas, com SNN pura, ctx, cascata e fatorado sob leitura parcial.
3. Smoke em v11 e v12 com binário de promoção: carregar GGUF e shards legados, carregar consolidado com marcador, gerar nos modos principais, conferir diagnóstico de valores efetivos e reversão por `--legado-clause`.
4. Tempo, RAM e disco medidos na máquina de referência disponível: load, geração ctx com n 60, RSS máximo e bytes de shards, legado somado contra consolidado. Critério: sem regressão material além do custo já medido da soma em consulta, e consolidado não mais lento que soma em consulta.
5. Exemplos textuais pareados anexados ao PR de promoção, incluindo prompt enciclopédico, técnico e de diálogo, com seed e comando. Exemplo bonito escolhido a dedo não vale como evidência, vale como ilustração rotulada.
6. Limites conhecidos escritos no README ou documento de promoção: texto ainda quebrado, OOV do inventário, near-duplicate não exclui paráfrase, requantização muda texto amostrado e consolidado antigo sem marcador exige migração ou flag.
7. Plano de reversão testado, não só descrito: flag legada reproduz textos antigos em shard legado e reversão de commit foi ensaiada em branch descartável ou demonstrada por diff pequeno e isolado.

## 7. Riscos científicos e de produto

- Texto ainda quebrado. A promoção melhora previsão local e mecanismo, não entrega coerência. Vender a virada como qualidade de texto seria desonesto e quebraria confiança quando Mateus lesse a saída.
- Superfície e morph. Realização lex e morph opt-in teve fallback de cerca de 4% a 8% nas medições do PR 4 e palavras truncadas continuam visíveis nos exemplos. Soma e finalista não resolvem forma de superfície.
- Coerência global. Não há estado de discurso. Frase longa acumulando orações, número sem função clara e eco de prompt curto foram os gargalos observáveis do guia cego. Promoção não cria hierarquia acima da oração.
- Diálogo. Continuação enciclopédica sem turno nem parada natural continua. Prompt de diálogo nos exemplos não vira resposta de diálogo.
- Overfit de parâmetros. Finalista veio de grade na Ordem 3 e confirmou limpa como hipótese única. Vizinhança de support, poda e lambda não foi confirmada limpa. Support 5 segue como pergunta aberta.
- Requantização da consolidação. NLL equivalente e texto amostrado diferente em 97 de 108 células. Reprodutibilidade textual exige registrar qual artefato gerou cada saída, legado somado ou consolidado, com hash.
- Custo de soma sem consolidação. Cerca de 11% a 13% a mais de tempo mediano de geração na Ordem 2. Em máquina fraca, isso aparece. Consolidação mitiga, mas exige migração e disco temporário para os dois diretórios.
- Dupla contagem. É o risco operacional mais sério. Consolidado sem marcador, ou binário antigo sobre consolidado com marcador, pode somar `pending` e `table` de novo e produzir distribuição errada sem erro visível.
- Julgamento cego contaminado por narrativa. Depois de ver NLL e exemplos novos, julgar o pacote antigo sabendo qual condição deveria vencer pode enviesar notas. Se o cego ainda importa, julgar antes ou registrar o viés como limite.
- Escopo clause. Todas as camadas promovidas são do cubo clause. Sentence, paragraph, text, GRAPH, KN, fatorado e cascata não ganham promoção automática por tabela. Cada um continua com seu estado e sua evidência.

## 8. Recomendação da Lynnq-tan

Promover completo, em camadas, depois dos critérios de aceite. Soma é correção de leitura com ganho limpo perto de 1 nat por token. Truncamento é ganho limpo estável de cerca de 0,12. Finalista é ganho limpo pré-declarado de 0,15 a 0,18. Consolidação é equivalência com menos disco e menos tempo, desde que marcador e detecção entrem antes da virada.

Não promover num PR só. A parte que pode machucar em silêncio é formato e dupla contagem, não estatística. Detecção e reversão primeiro, padrões antigos ainda ligados, equivalência provada. Depois virar soma e truncamento. Depois parâmetros. Consolidação recomendada por último, com migração verificada e legado preservado.

Se Mateus quiser o caminho curto e conservador: soma e truncamento agora, finalista opt-in, consolidação quando houver tempo de migração. Eu aceito sem briga, mas registro que o padrão ficaria com parâmetros sabidamente subótimos sob a leitura corrigida.

Decisão pedida a Mateus, em ordem:

1. Julgar o cego antes, adiar formalmente ou abandonar o cegamento.
2. Ler exemplos pareados e dar o julgamento humano de regressão, empate ou melhora percebida.
3. Escolher alternativa conservadora ou completa.
4. Autorizar o PR de detecção e reversão, ainda sem virada de padrão.

Nenhuma promoção, nenhum merge e nenhuma abertura de chave cega acontecem sem ordem separada.

## Referências internas

- Ordem 1: `docs/ORDEM1_VARREDURA_MASSA.md` e relatório local `ORDEM1-VARREDURA-MASSA.md`.
- Ordem 2: `docs/ORDEM2_CHAVE_CONTEXTO.md` e relatório local `ORDEM2-CHAVE-CONTEXTO.md`.
- Ordem 3: `docs/ORDEM3_CONFIRMACAO_CONSOLIDACAO.md` e relatório local `ORDEM3-CONFIRMACAO-CONSOLIDACAO.md`.
- Ordem 4: `docs/ORDEM4_BRACO_LIMPO.md` e relatório local `ORDEM4-BRACO-LIMPO.md`.
- Protocolo cego: `docs/PROTOCOLO_AVALIACAO_CEGA.md`.
- Reprodutibilidade: `docs/REPRODUTIBILIDADE.md` e manifesto de artefatos regenerados.
