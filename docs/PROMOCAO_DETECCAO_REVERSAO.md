# Promoção, camada 1: detecção de consolidado e reversão

Data: 2026-12-23.

Base: `74fe5f7b05f1456db0c091e8d4a3d7830dd780b1`, merge da proposta em
`docs/PROPOSTA_PROMOCAO.md`.

Esta camada não promove padrão científico. Soma de fontes, truncamento de
fronteira, peso de unigrama, support, poda e escalas lambda continuam nos
valores históricos quando nenhuma flag é passada. O objetivo é tornar a
promoção posterior segura: detectar artefato consolidado, impedir dupla
contagem de `pending` e `table`, e dar reversão explícita e diagnosticável.

## Formatos de diretório clause

### Legado sem marcador

Ausência de `consolidado-clause.json` significa legado. A consulta histórica
procura a primeira fonte entre `pending`, shards clause e `table`. Com
`--soma-duplicatas-contexto`, soma `pending`, todos os shards clause e
`table` da mesma chave.

Consolidado antigo sem marcador também cai nesta regra até ser adotado com
prova. Isso é deliberado: nome de diretório, quantidade de arquivos e tamanho
não provam consolidação. Nos artefatos medidos, legado e consolidado têm
quantidades de arquivos próximas, então heurística de poucos arquivos grandes
geraria aviso falso no legado e não foi implementada.

### Consolidado com marcador

`consolida_shards_clause` escreve `consolidado-clause.json` depois dos shards,
por arquivo temporário e rename no mesmo diretório. Schema v1:

```json
{
  "schema": "amadeus.consolidado-clause",
  "versao": 1,
  "inclui_pending": true,
  "inclui_table": true,
  "buckets": 128,
  "contextos": 0,
  "candidatos": 0,
  "bytes_shards": 0,
  "arquivos": [
    {"nome": "00000.cuboshard", "bytes": 0, "contextos": 0, "candidatos": 0}
  ],
  "modelo_sha256": "64 hex minúsculos",
  "ferramenta": "consolida_shards_clause@commit-ou-desconhecido",
  "criado_em": "2026-12-23T00:00:00Z"
}
```

`buckets` é `null` somente na adoção de consolidado antigo, porque o número
original de buckets não é recuperável do artefato. Campo `adocao` aparece
somente nesse caso e registra a prova.

O loader valida, quando o marcador existe:

- schema conhecido e versão suportada;
- `inclui_pending` e `inclui_table` verdadeiros;
- buckets entre 1 e 4096, quando presentes;
- contextos, candidatos e bytes contra os cabeçalhos e arquivos do diretório;
- conjunto exato de arquivos canônicos contra a lista `arquivos`, com nome,
  bytes, contextos e candidatos por arquivo;
- SHA-256 do GGUF carregado contra `modelo_sha256`;
- campos desconhecidos são recusados.

Manifesto presente mas ilegível, truncado, de schema desconhecido, de versão
futura ou divergente é erro de carga. Não há fallback silencioso para legado,
porque fallback somaria fontes já embutidas.

Sem marcador, o hash do GGUF não é calculado, para não mudar o custo do
caminho legado.

## Semântica de consulta

Com marcador, os shards são a fonte clause completa do GGUF de origem:

- `pending` e `table` do GGUF de origem não entram de novo;
- anexar consolidado com `pending` não vazio é recusado por ambiguidade;
- `pending` pós-carga é aprendizado novo: `train` e `reinforce` escrevem nele
  e ele soma por cima dos shards, sem reintroduzir `table`;
- com soma ligada, somam `pending` pós-carga e fontes shard da chave;
- com soma desligada, `pending` pós-carga soma ao primeiro shard que acerta,
  sem fallback para `table`;
- cache de massa e contrafactual somado excluem `table` e incluem somente
  `pending` pós-carga e shards;
- spill e flush são recusados, porque escrever shard novo invalidaria o
  manifesto. Consolidado em disco é somente leitura; aprendizado novo fica
  em RAM até nova consolidação a partir do legado.

Reversão fiel da leitura parcial histórica exige diretório legado.
`--legado-clause` sobre consolidado restaura parâmetros históricos, mas não
recria as fontes separadas que já foram somadas no artefato. Os binários
avisam esse caso.

Prefixos sentence, paragraph e text não leem o manifesto clause. O marcador
vale somente para o diretório clause canônico. Com marcador, `--hier-shards`
é ignorado com aviso, porque prefixados não são declarados pelo manifesto.
Consolidado com marcador no diretório padrão `<stem>_shards`, sem `--shards`
explícito, é erro: migração para spill não pode sobrescrever o artefato.

## Flags em `gerar` e `chat`

As duas interfaces compartilham `OpcoesClause` e aceitam:

- `--soma-duplicatas-contexto` e `--sem-soma-duplicatas-contexto`;
- `--trunca-fronteira-clausula` e `--sem-trunca-fronteira-clausula`;
- `--legado-clause`;
- `--peso-unigrama`, `--support-minimo` e `--poda-minima`;
- `--escala-lambda-ordem1`, `--escala-lambda-ordem2` e
  `--escala-lambda-ordens3a9`.

Flags valem na ordem da linha de comando. Flag explícita posterior vence
`--legado-clause`. `--legado-clause` posterior restaura soma desligada,
truncamento desligado, peso de unigrama 0,10, support 500, poda 2 e escalas
lambda 1, 1 e 1.

O diagnóstico imprime valores efetivos, origem de cada valor e fonte clause:
legado sem marcador ou consolidado com marcador. Origens possíveis: `padrao`,
`padrao_ou_ambiente`, `flag_explicita`, `flag_reversao` e `preset_legado`.
Peso, support e poda ainda podem vir de ambiente; a origem registra isso sem
fingir que foi flag.

## Migração

### Consolidar legado

```bash
./target/release/consolida_shards_clause \
  --modelo GGUF \
  --shards DIR_LEGADO \
  --saida DIR_NOVO \
  --buckets 128 \
  --ferramenta-commit SHA_DO_COMMIT
```

A ferramenta recusa entrada já consolidada com marcador, saída não vazia e
saída igual à entrada. `--ferramenta-commit` é opcional; sem ele, usa
`AMADEUS_COMMIT` do ambiente ou registra `commit-desconhecido`. Commit nunca
é inventado.

### Verificar consolidado

```bash
./target/release/consolida_shards_clause \
  --verificar \
  --modelo GGUF \
  --shards DIR_CONSOLIDADO
```

Verificação somente leitura: manifesto, hash do GGUF, contagens, bytes,
registros, candidatos e chaves duplicadas. Diretório sem marcador falha na
verificação, porque ausência significa legado.

### Adotar consolidado antigo sem marcador

```bash
./target/release/consolida_shards_clause \
  --adotar-consolidado-antigo \
  --modelo GGUF \
  --shards DIR_CANDIDATO \
  --legado DIR_LEGADO \
  --amostra-chaves 10000 \
  --ferramenta-commit SHA_DO_COMMIT
```

Adoção exige prova explícita contra o legado:

1. candidato e legado são diretórios diferentes e nenhum tem marcador;
2. candidato não tem chave duplicada;
3. conjunto completo de chaves do candidato é igual ao conjunto único de
   `pending`, shards legados e `table`;
4. amostra determinística de chaves, por passo fixo na ordem de varredura,
   tem mesma lista de lexemas e contagens iguais à soma
   `pending + shards legados + table`, dentro da requantização logarítmica
   dos candidatos;
5. manifesto registra contextos únicos do legado, tamanho da amostra,
   candidatos conferidos e descrição da prova.

Se qualquer prova falhar, nenhum marcador é escrito. Não adotar por nome,
tamanho ou contagem de arquivos.

## Compatibilidade e limites

- Binário antigo ignora `consolidado-clause.json`. Com padrões antigos, ele
  lê consolidado como primeira fonte shard, que é a leitura medida como
  consolidado nas Ordens 3 e 4. Ligar soma em binário antigo sobre
  consolidado continua contando `pending` e `table` de novo; por isso a
  promoção de soma como padrão depende desta camada.
- Manifesto v1 registra lista exata de arquivos com bytes, contextos e
  candidatos, mas não hash individual de cada shard. Isso detecta arquivo
  extra, ausente ou truncado, não adulteração com mesmo tamanho e mesmas
  contagens. Hash por shard fica para camada posterior se necessário.
- Adoção prova conjunto completo de chaves e amostra de distribuições, não
  igualdade de todas as distribuições. A amostra padrão é 10.000 chaves.
- Hash do GGUF protege contra parear consolidado com outro modelo, mas custa
  ler o GGUF inteiro quando há marcador.
- Esta camada não decide julgamento cego, não julga texto e não promove
  soma, truncamento ou parâmetros da finalista.

## Validação desta camada

Critérios registrados no relatório local da rodada:

- fixture de dupla contagem com `pending`, shard e `table` conhecidos;
- manifesto inválido como erro, nunca legado;
- SHA-256 com vetores conhecidos;
- ordem entre `--legado-clause` e flag posterior;
- regressão de fronteira em token gerado já existente;
- equivalência legado 60 de 60, binário base contra branch com
  `--legado-clause`, v11, 12 prompts, seed 7, n 60, cinco modos;
- check, clippy, testes em release e CI.

Merge e promoção de padrão continuam decisões separadas.
