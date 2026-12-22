# Formato e persistência: C1, C2 e C4

Este documento registra o contrato real de gravação e leitura depois da
correção de formato v6. Ele existe para que nenhuma mudança de shape,
shard ou duplicata entre silenciosamente no modelo carregado.

Testes que fixam este contrato:
`tests/formato_persistencia_c1_c2_c4.rs`.

## C1: shapes de `lexicon.forms`, `lexicon.roots` e `t2.class.data`

O leitor principal dimensiona cada tensor pelo shape:
`bytes = numel(shape) * 4`. Quando shape e bytes gravados divergem, o
shape manda na leitura. Era esse o defeito da v5.

| Seção | v5 gravado | v5 shape | Efeito na leitura v5 | v6 |
|---|---|---|---|---|
| `lexicon.forms` | registro de 30 bytes: id u32, morph u16 no byte 4, classe u32 no byte 6, estilo u32 no byte 10, 16 bytes zero | `[n, 8]`, promete 32 bytes por registro | O leitor principal ignora o tensor e usa os KV de formas. O `dual_loader` lia com stride 32 e desalinhava os registros, com classe e estilo zerados e nomes sintéticos `form_i` | Registro de 32 bytes: id, morph, classe e estilo como u32, mais quatro u32 reservados. Shape `[n, 8]` verdadeiro |
| `lexicon.roots` | um u32 por raiz, inclusive raiz vazia como id 0 | `[não vazias]` | Nenhum leitor do repositório lê o tensor. Quem lesse pelo shape recebia só um prefixo truncado, com zeros das vazias no meio | Shape `[todas]` |
| `t2.class.data` | registro de 16 bytes: classe, morph, estilo e valor, quatro campos de 4 bytes | 5 colunas sobre `numel = bytes / 4` | A leitura pelo shape perde exatamente o último registro gravado quando a contagem de registros não é múltipla de 5. Com contagem múltipla de 5, não perde nada | 4 colunas, shape `[registros, 4]` |

As outras seções flat já tinham colunas iguais aos campos do registro.
Os blobs de CUBO e fatorado têm tamanho sempre múltiplo de 4 e shape
`[bytes / 4]`.

### Compatibilidade e migração

- Binário novo grava v6 em `amadeus.format_version` e lê v5, legado sem
  o KV e v6. Versão maior que 6 é erro claro, sem leitura silenciosa.
- Arquivo v5 carrega por padrão com a semântica histórica exata,
  inclusive a truncagem do último registro de `t2.class.data`. Artefato
  já avaliado continua carregando o mesmo modelo.
- `TripleGrammar::recuperar_t2_class_legado`, desligado por padrão,
  lê a faixa física da seção legada até o próximo tensor e recupera o
  registro final. Ligar muda a distribuição de concordância carregada,
  por isso é opt-in explícito e não padrão.
- Re-salvar um v5 carregado por padrão grava v6 sem o registro final de
  `t2.class.data`, porque ele nunca entrou em memória. Para migrar sem
  perda, ligue a recuperação antes do load e só então salve.
- `lexicon.forms` e `lexicon.roots` não são lidos pelo leitor principal
  em nenhuma versão. Re-salvar depende do léxico e das raízes que o
  chamador passa ao `save_gguf`, como sempre foi.
- Binário antigo lê GGUF v6 no caminho principal: ele ignora a versão,
  o shape novo de `t2.class.data` dimensiona a seção inteira e os
  tensores de léxico continuam ignorados. O `dual_loader` antigo também
  acerta os campos numéricos da v6 por acidente de layout, mas segue
  com nomes sintéticos.
- O `dual_loader` novo lê os dois strides pela versão e monta o léxico
  com as formas reais do KV `amadeus.lexicon.all`, com fallback para o
  KV `amadeus.lexicon.forms` por id. Sem nenhum KV, restam chaves
  sintéticas, mas com campos numéricos corretos.
- A versão do `.bin` compacto continua 5. O layout dele não mudou e a
  constante foi separada da versão do GGUF para a correção do GGUF não
  quebrar `.bin` existente.

Decisão que continua aberta: promover a recuperação do registro legado
a padrão. Isso muda o modelo carregado dos artefatos v5 existentes e
só deve acontecer com registro explícito, nunca como efeito colateral
de uma correção de shape.

## C2: shards de sentence, paragraph e text

Nomes no diretório de spill compartilhado:

| Nível | Arquivos | Treino | Save GGUF | Load padrão |
|---|---|---|---|---|
| clause | `00000.cuboshard`, `00001.cuboshard`, ... | spill canônico | blob com table e pending, sem os contextos já descarregados | religa os shards canônicos quando `shard_dir` é passado |
| sentence | `sentence_00000.cuboshard`, ... | spill prefixado | idem | não religa |
| paragraph | `paragraph_00000.cuboshard`, ... | spill prefixado | idem | não religa |
| text | `text_00000.cuboshard`, ... | spill prefixado | idem | não religa |

Consequência do padrão histórico: contexto de sentence, paragraph ou
text que foi descarregado para shard durante o treino não volta na
inferência. Só o que ficou no blob, table mais pending no momento do
save, é consultado nesses níveis. O clause sempre religou.

Religar é possível por opt-in, desligado por padrão:

- `TripleGrammar::hier_shards_opt_in = true` antes do `load_gguf`, com
  `shard_dir` apontando para o diretório de spill.
- `TripleGrammar::attach_hier_shards(dir)` depois do load, devolvendo
  os contextos anexados dos quatro níveis.
- `HyperCube::attach_shards_prefixado(dir, prefixo)` e
  `ShardStore::open_dir_prefixado(dir, prefixo)` são as peças de baixo
  nível.

O padrão não mudou de propósito. Reativar contextos descarregados de
sentence, paragraph e text muda a geração em cascata, que é o caminho
que consulta os quatro níveis. Promover a religação a padrão exige
medição própria, com held-out e geração comparada, e decisão
científica registrada. Religar também não cria fronteira de documento:
o treino continua por frase e a hierarquia de parágrafo e texto segue
degenerada nesse regime, como o plano de coerência já registra.

Limite relacionado, fora do escopo desta correção: GGUF gravado depois
de spill não é artefato completo sem o diretório de shards, e o `.bin`
guarda só a table de cada nível, sem pending, sem shards e sem
fatorado.

## C4: duplicata de contexto por fonte

Semântica atual, caracterizada em teste. Nenhuma linha desta tabela
foi mudada, exceto a escrita do blob, que deixou de gravar registro já
sombreado.

| Fontes com a mesma chave | Semântica atual |
|---|---|
| Dentro de `table` ou dentro de `pending` | Soma. `CtxTable::add` acumula candidato e total |
| `pending` mais `table`, sem store de shards | Soma os dois no lookup |
| `pending` mais shards | Soma `pending` com o primeiro shard que acerta. `table` fica fora da soma enquanto há store, mesmo tendo a chave |
| Sem `pending`, shards mais `table` | O primeiro shard que acerta vence inteiro. `table` só entra em miss de todos os shards |
| Entre shards | Primeiro acerto vence, sem soma entre shards |
| Chave duplicada dentro de um shard | Um dos registros é devolvido, sem fusão. A escrita normal nunca produz isso, porque a tabela em RAM tem chave única |
| Duplicata dentro do blob do CUBO | Último registro vence inteiro, sem soma. Na escrita nova, chave presente em table e pending grava só o registro do pending, que é o que o leitor manteria. A tabela carregada é idêntica à de antes |
| Registros flat duplicados de T2 e T3 | Soma valor e total no load |
| `graph.data` e `lex_to_class.data` duplicados | Último vence |
| Unigrama duplicado dentro do blob | Último vence |
| Forma duplicada em `amadeus.lexicon.all` | Primeira ocorrência vence em `form_to_id` |

A semântica única que faria sentido como modelo é somar todas as
fontes de contexto, porque contagem de treino é aditiva e a divisão
entre pending, table e shards é acidente de memória, não desenho
estatístico. Mas adotar essa soma muda a distribuição carregada dos
artefatos existentes, em especial onde shard antigo hoje sombreia o
blob e onde o segundo shard em diante é ignorado. Isso é mudança de
modelo e exige experimento com held-out e geração antes de virar
padrão. Até lá, o comportamento histórico fica fixado em teste para
ninguém mudá-lo sem perceber.
