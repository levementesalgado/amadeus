# Ordem 11, retreino de visão

Pré-registro em `eval/ordem11_pre_registro.json`, gravado antes de treinar
ou medir. Pergunta: retreinar a visão clause com chave relaxada ou de
classes, mesmo corpus e split, ataca a memória efetiva de ordem 1 e a
ausência de tópico das Ordens 8 a 10.

Variantes: v11 atual `0x13` LEX|MORPH|PUNCT, v12 atual `0x11`
LEX|PUNCT, v13_lex retreinado `0x01` LEX puro e v14_cls retreinado
`0x12` MORPH|PUNCT sem LEX e sem dimensões sintáticas dependentes de
futuro. Receita comum declarada no pré-registro, artefatos pesados fora
do Git.

Resultados preenchidos após treino e coleta, sem apagar negativos.

## Resultados

Treino serial concluído nos dois artefatos, mesmo split reproduzido:
5.154 treino, 570 held-out, 7.349.446 tokens compilados. v13_lex
`0x01`: 460,8 s, RSS máximo 3.563.880 KB, GGUF 1.250.054.091 bytes,
SHA-256 `d458a968650dbed5c0f118a093c44b5175025f6b41f2f9fbd077901d79075d6b`,
spills 653 MB, consolidado 537 MB em 34,2 s. v14_cls `0x12`:
1.670,7 s, RSS máximo 3.087.108 KB, GGUF 1.255.915.343 bytes,
SHA-256 `eaa9f3d35995a1ce1f1645fe10c45f85a757e89db36574dfee55f9b97e0240a7`,
spills 371 MB, consolidado 262 MB em 20,6 s. Artefatos fora do Git em
`amadeus-regen/ordem11`.

NLL finalista nos 144 artigos limpos da Ordem 4, 108.292 tokens
avaliados por artefato. Frações são massa média unigrama e ordens 1 a 3:

| Artefato | Máscara | NLL | Unigrama | Ordem 1 | Ordem 2 | Ordem 3 |
|---|---|---:|---:|---:|---:|---:|
| v11 | `0x13` | 5,823 | 0,351 | 0,552 | 0,085 | 0,009 |
| v12 | `0x11` | 5,723 | 0,280 | 0,587 | 0,116 | 0,013 |
| v13_lex | `0x01` | 5,729 | 0,268 | 0,602 | 0,115 | 0,013 |
| v14_cls | `0x12` | 6,525 | 0,197 | 0,395 | 0,293 | 0,071 |

Geração: 144 células, 0 falhas, 24 prompts de desenvolvimento e 12
novos, 1 saída por célula, semente separada do gerado. Quebras médias,
retenção de entidades, distinct-1 e hit de contexto:

| Conjunto | Artefato | Quebras | Retenção | Distinct-1 | Hit | Tempo mediano s |
|---|---|---:|---:|---:|---:|---:|
| dev | v11 | 2,417 | 0,063 | 0,836 | 0,175 | 3,06 |
| dev | v12 | 2,625 | 0,000 | 0,844 | 0,249 | 3,00 |
| dev | v13_lex | 2,417 | 0,028 | 0,869 | 0,250 | 2,91 |
| dev | v14_cls | 2,875 | 0,000 | 0,841 | 0,535 | 2,82 |
| novos | v11 | 2,583 | 0,028 | 0,840 | 0,183 | 2,98 |
| novos | v12 | 2,417 | 0,028 | 0,851 | 0,249 | 2,98 |
| novos | v13_lex | 2,417 | 0,028 | 0,858 | 0,248 | 3,06 |
| novos | v14_cls | 2,750 | 0,028 | 0,836 | 0,549 | 2,75 |

Loop-4 e repetição zero em todas. Textos com dígito 0,042 no
desenvolvimento e 0 nos novos, iguais entre artefatos. Sobreposição nas
primeiras 5 palavras foi 0,010 no v11 desenvolvimento e 0 nas demais
células agregadas.

Exemplo sem semente, prompt `a gravidade mantém os planetas em órbita`:

- v13_lex: "da cruz. Melhorada é largos dos como governadoria do lapa
  da providência de outros reformados tricomas pelo morte palavra.
  Ligar perfeito disparo mudou tornou-se back letras utilizo a donzela
  coma está fica nos anos depois de março ficariam denominadas
  socialmente do acreditava-se."
- v14_cls: "interna de gêmeos de de prevalência mencionados quatro
  poria de dos dos incluindo a correm a na fundação de nasa época
  dizemos comparações nessa de vida disney jeremy ser o o de nasa
  grande trabalhoso nos casos estaríamos."

## Leitura

Nenhuma variante passa o critério pré-registrado. LEX puro empata com o
melhor atual em NLL, 5,729 contra 5,723 do v12, e em quebras, sem ganho
de retenção. Relaxar PUNCT além do v12 não cria tópico.

Classes sem LEX densificam de verdade: hit de contexto sobe para cerca
de 0,54 e massa de ordens 2 e 3 sobe muito, mas NLL piora 0,802 contra
v12 e quebras sobem. É negativo registrado: contexto de classe casa,
mas não sabe qual lexema de conteúdo escolher. Treino e cache NLL da
v14 também custaram muito mais, 1.671 s e 416 s, apesar de geração
rápida e consolidado menor.

Limites: retreino completo muda componentes com RNG sem seed, então não
isola só a máscara. Artigos limpos e prompts já são desenvolvimento das
ordens anteriores. Rubrica heurística não substitui julgamento humano.

## Recomendação

Nenhuma variante vira padrão e nenhum artefato novo substitui v11/v12.
A causa restante não é só esparsidade de chave: LEX puro não ganha e
classe pura perde conteúdo. Próxima frente causal precisa condicionar
conteúdo e classe juntos sem truncar, ou mudar corpus/representação
semântica, em decisão separada. Reranqueio de sequências da Ordem 9
continua o único sinal limpo de geração, caro.

Brutos fora do Git: `amadeus-regen/ordem11/geracao-bruta.jsonl`,
SHA-256 `9fee49d80266473e61ba689cfe5c1e39939ca1c31f024d0dab42946c18491e15`.
