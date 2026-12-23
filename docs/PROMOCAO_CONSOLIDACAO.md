# Promoção, camada 4: consolidação como formato recomendado

Data: 2026-12-23, madrugada. Autonomia condicional de Mateus: continuar
em nova branch se as camadas anteriores estivessem de acordo, sem merge,
e não pushar se algo não desse certo. PR 10, PR 11 e PR 12 estavam com
CI verde e sem merge. Esta camada é empilhada sobre o PR 12.

## Decisão

O formato recomendado para inferência clause passa a ser o diretório
consolidado com `consolidado-clause.json`, gerado em diretório novo a
partir do legado, verificado antes do uso e pareado por SHA-256 ao GGUF.

Legado continua suportado e preservado. Nada é migrado em silêncio,
nada é sobrescrito e apagar legado continua decisão separada.

Use consolidado quando:

- o artefato é de inferência e o GGUF não muda;
- disco e tempo de consulta importam;
- o diretório pode ficar somente leitura;
- a saída precisa registrar um artefato único com manifesto.

Mantenha legado quando:

- vai treinar, fazer spill ou flush;
- precisa reproduzir leitura parcial histórica com `--legado-clause`;
- o consolidado antigo não tem marcador e ainda não foi adotado com prova;
- o GGUF mudou e o consolidado ainda não foi regenerado;
- reprodutibilidade textual exige exatamente as fontes separadas.

## Migração verificada

```bash
./target/release/consolida_shards_clause --migrar \
  --modelo GGUF \
  --shards DIR_LEGADO \
  --saida DIR_CONSOLIDADO_NOVO \
  --buckets 128 \
  --ferramenta-commit SHA
```

A ferramenta:

1. recusa entrada já consolidada com marcador;
2. recusa saída não vazia ou igual à entrada;
3. soma `pending`, shards clause canônicos e `table` por chave e lexema;
4. escreve shards novos em diretório separado;
5. escreve `consolidado-clause.json` por último, com rename atômico;
6. verifica manifesto, hash completo do GGUF, arquivos, contagens,
   candidatos e chaves duplicadas antes de anunciar sucesso;
7. imprime legado preservado e instrução de reversão.

Sem `--migrar`, o modo histórico de consolidação continua aceito como
alias do mesmo fluxo. A recomendação documental é `--migrar`, porque o
nome deixa claro que legado não é substituído.

Verificação somente leitura, sempre com hash completo do GGUF:

```bash
./target/release/consolida_shards_clause --verificar \
  --modelo GGUF --shards DIR_CONSOLIDADO
```

Consolidado antigo sem marcador só é adotado com prova contra o legado:

```bash
./target/release/consolida_shards_clause \
  --adotar-consolidado-antigo \
  --modelo GGUF \
  --shards DIR_CANDIDATO \
  --legado DIR_LEGADO \
  --amostra-chaves 10000
```

Adoção exige conjunto completo de chaves igual ao legado, candidato sem
duplicata e amostra determinística de distribuições igual à soma das
fontes dentro da requantização. Depois de escrever o marcador, a
ferramenta verifica o resultado. Se a prova falhar, nenhum marcador é
escrito.

## Cache de validação no load

Hash completo do GGUF a cada load custou cerca de 11 s adicionais no
smoke inicial desta camada e tornava o formato recomendado mais lento
que o legado em geração curta. Migração e `--verificar` continuam com
hash completo. Ao verificar, a ferramenta grava
`.consolidado-validacao-cache.json` no diretório consolidado.

O loader só pula o hash completo se caminho canônico, tamanho, mtime,
inode, dispositivo, hash esperado e hash do manifesto continuarem
iguais. Qualquer divergência volta ao hash completo e erro claro se o
GGUF for outro. `AMADEUS_CONSOLIDADO_HASH_COMPLETO=1` força hash
completo em todo load.

O cache é otimização local de desempenho, não prova criptográfica nova.
Quem altera GGUF preservando metadados e cache pode enganar o atalho;
por isso verificação formal continua sendo `--verificar`.

## Medição desta camada

Artefatos regenerados locais, sem versionar shard:

| Modelo | Bytes legado | Bytes consolidado | Contextos | Candidatos | Migração | RSS máximo filho |
|---|---:|---:|---:|---:|---:|---:|
| v11 | 732.859.010 | 590.015.332 | 25.313.427 | 30.832.990 | 42,97 s | 1.278.152 KB |
| v12 | 716.713.578 | 577.071.394 | 24.716.997 | 30.266.147 | 38,94 s | 1.395.604 KB |

Disco de shards caiu 19,5% nos dois modelos. RSS é máximo acumulado de
filhos do processo medidor, guarda de ordem de grandeza, não isolamento
perfeito por condição.

Hash SHA-256 do diretório só de `.cuboshard`, algoritmo
`hash_diretorio_v1` do manifesto de artefatos:

- v11 consolidado: `593a21808432d775db8bb876d2c2712135d7735138814b39807080ef962ae458`
- v12 consolidado: `f22795a164b569f7e2039a216b3eb177d7dc014ed86ef427c84ae9fb4e9217a1`

O manifesto JSON não entra nesse hash porque carrega data de criação e
identificação da ferramenta. Contagens e bytes acima são a identidade
estrutural; hash de shards é a identidade dos registros.

Smoke v11 e v12, legado, consolidado e reversão `--legado-clause` no
legado, 2 prompts, seed 7, n 60, `--ctx 1.0`: 12 de 12 execuções com
retorno 0. Antes do cache, consolidado levou 10,3 a 12,3 s por célula.
Depois de `--verificar` gravar cache, load reportado caiu para 0,68 s
no v11 e 0,69 s no v12, parede total 1,86 s e 1,84 s no prompt
enciclopédico. Legado no mesmo prompt levou parede de 3,63 s no v11
na medição pareada de diagnóstico.

Adoção de consolidado antigo v11 das Ordens 3 e 4, copiado por
hardlink para diretório de teste: prova passou com 10.000 chaves
amostradas e 11.950 candidatos conferidos, verificação pós-adoção
verde. O diretório antigo original não foi alterado.

Equivalência científica consolidado contra soma já foi medida nas
Ordens 3 e 4, delta de NLL abaixo de 0,000001 no braço limpo. Esta
camada não reabre experimento confirmatório.

## Requantização e texto

Consolidado não promete mesmo texto amostrado que legado somado.
Contagens passam por requantização logarítmica; NLL equivalente pode
divergir na amostragem. Nas Ordens 3 e 4, textos pareados foram
idênticos em só 11 de 108 células ctx. Registrar artefato usado,
legado ou consolidado, com hash, faz parte da reprodutibilidade.

Texto continua quebrado. Consolidação melhora formato, disco e tempo;
não cria coerência, gramática ou diálogo.

## Reversão

Reversão fiel é apontar `--shards` para o diretório legado preservado.
`--legado-clause` sobre consolidado restaura parâmetros históricos,
mas não recria fontes separadas já somadas no artefato.

Binário antigo ignora o marcador e o cache. Não usar binário anterior
à camada 1 com soma ligada sobre consolidado, porque ele conta
`pending` e `table` de novo.

Merge continua decisão separada, na ordem PR 10, PR 11, PR 12 e esta
camada 4.

## Validação desta camada

- Equivalência legado: binário novo com `--legado-clause` contra textos
  base históricos, v11, 12 prompts, seed 7, n 60, cinco modos:
  60 de 60 textos idênticos, zero falhas.
- Smoke v11 e v12 legado, consolidado e reversão: 12 de 12 retornos 0.
- Migração e verificação v11 e v12: verdes, com verificação automática
  pós-migração.
- Adoção de consolidado antigo v11 com prova: verde.
- Teste novo de cache de validação exigindo metadados e manifesto iguais.
- `cargo check --all-targets --locked`: código 0.
- `cargo clippy --all-targets --locked`: código 0, warnings históricos.
- `cargo test --release --locked`: 162 testes, 0 falhas.
- Testes Python de avaliação, guia cego, manifesto e Ordens 1 a 4: verdes.
