# Reprodutibilidade do AMADEUS

Este manifesto separa o que o repositório prova sozinho do que depende de
artefatos externos. Ele não transforma resultado histórico em resultado novo:
cada número continua pertencendo ao documento e ao comando que o produziram.

## Estado auditado

- Base deste manifesto: `bbdc1d99783447f53d804eb7c8312fd922ee3c90`
  (`main` após o PR 2 de otimização fase 1). A auditoria anterior partiu
  de `ac06fb7` e corrigiu a compilação com empréstimo disjunto em
  `HyperCube::lookup_ctx_impl`, sem mudança de semântica.
- Contagem em 2026-12-22, após a fase pré-julgamento: 16 arquivos em
  `tests/`, 91 testes anotados em `tests/` e 59 testes anotados em `src/`,
  total 150, após o instrumento de mecanismo opt-in. Método: linhas com `#[test]` no início, com indentação
  opcional, em arquivos `.rs` de cada árvore; 0 `#[ignore]`. A contagem
  anterior, 113 em 2026-12-21, era 81 mais 32 e ficou defasada com os
  testes do PR 2. Contagem anotada não é execução: o resultado de suíte do
  PR 2 foi 134 testes em release, antes dos 10 testes de formato da fase
  pré-julgamento e dos 6 testes de mecanismo opt-in. A suíte desta fase
  executou 150 testes em release.
- Hashes SHA-256 conferidos nesta rodada:
  - `Cargo.lock`: `760ee026982777fc5c4ba7361e363fe51afc0509a9673e27d58d5493df47bdef`
  - `data/morfessor_roots.txt`: `52ac2e31923363362cb45f1ffd2e9ea498c3a528651e739807f2d8179df271bd`

## Verificação sem corpus nem treino

```bash
cargo check --all-targets --locked
cargo clippy --all-targets --locked
cargo test --release --locked
```

O workflow `.github/workflows/ci.yml` executa exatamente essas três etapas em
push para `main` e em pull requests. Ele não baixa corpus, não treina modelo e
não valida qualidade de geração. `cargo fmt --all -- --check` ainda não é
portão do CI porque a base histórica tem deriva ampla de formatação; aplicá-lo
de uma vez criaria um diff mecânico grande sem evidência científica: a
auditoria encontrou 869 blocos de diff de formatação. A dívida fica explícita
em vez de escondida.

## Artefatos regenerados e manifesto verificável

Os modelos, shards e corpus grandes ficam fora do Git. Os artefatos v11 e
v12 regenerados em 2026-12-22, equivalentes novos sem garantia de bytes
idênticos aos apagados, têm manifesto versionado em
`docs/MANIFESTO_ARTEFATOS_REGENERADOS.json`, com listas auxiliares em
`docs/manifesto-artefatos/`: hashes de cada shard e nomes do split.
O manifesto registra caminho lógico, tamanho, SHA-256, receita parcial,
flags e ambiente comprovados ou desconhecidos, seeds, corpus, split e
limites. Resumo:

| Artefato | Tamanho | SHA-256 |
|---|---:|---|
| `training/wikipedia_v11.gguf` | 1248102575 | `ceff9e279ba04074b1504973b160d4df5e46a93f108b62e104b9efdad9763f50` |
| `training/wikipedia_v11.bin` | 7409284 | `d8618a9306762dd971b27e6f6f53584fc508b0330802976090e43bd8c96d00ad` |
| `training/spills/v11/` | 732859010 em 127 arquivos | diretório `2c4b8f5eac167115a93d0ead37022cba3f13677deb6f9731b2732bdbc16d7640` |
| `training/wikipedia_v12.gguf` | 1250328039 | `a14c44dcd1fbb3eb0463523e7a4ce961d85296fa36528ea5a450b58232191514` |
| `training/wikipedia_v12.bin` | 7409363 | `86c81880a23f368b1adcee0862c3036c1f1c742510206090463397e9a206a395` |
| `training/spills/v12/` | 716713578 em 124 arquivos | diretório `aeabc90da22f8e339b43317e1fd6d41a3a754628dff424ffbfc01f7ad53718bc` |
| `training/corpus-manifest.json` | 1745367 | `2c8a576b7549079e2ff7875e7c75da87194c012f3dd0a0872303f327c0a11eb0` |

Hash de diretório, versão 1: SHA-256 das linhas
`nome_relativo<TAB>tamanho_bytes<TAB>sha256_hex<LF>` de cada arquivo
regular, ordenadas pelo nome relativo. Corpus: 6000 documentos de
mistura, 3000 do dump ptwiki 20261101 com seed 42 e 3000 do Corpus
Carolina wik na revisão registrada no manifesto, mais 21 documentos de
narrativa no corpus-manifest. Split interno do treino: 5154 artigos
wiki de treino, 570 held-out, 276 excluídos pelo filtro e 20 narrativas
de treino, com nomes em `docs/manifesto-artefatos/split-mistura-v7.txt`.

Conferir uma cópia local, somente leitura:

```bash
python3 tools/verifica_manifesto.py \
  --manifesto docs/MANIFESTO_ARTEFATOS_REGENERADOS.json \
  --raiz RAIZ_QUE_CONTEM_TRAINING
python3 tools/verifica_manifesto_teste.py
```

O primeiro comando confere GGUF, bin, shards arquivo a arquivo,
corpus-manifest, cada documento do corpus no layout local esperado e as
seções do split. O segundo é o teste sintético do verificador, incluindo
adulteração que precisa falhar.

Limites que o manifesto não esconde: o commit exato que gerou os
artefatos é desconhecido, houve patch local somente de streaming no
save, e retreino não promete os mesmos bytes, porque o RNG da gramática
e do self-play não tem seed fixa no código base e a ordem de `HashMap`
pode mudar bytes de save. O `.bin` sozinho não representa artefato
completo com spill ou fatorado. Contagens históricas de shards em
documentos antigos não descrevem os artefatos regenerados.

Antes de publicar uma comparação nova, registrar quais artefatos do
manifesto foram usados e anexar a saída bruta do comando. Artefato fora
do manifesto exige entrada nova com hash, não reaproveitamento do nome.

## Comandos e seeds de referência

Geração determinística de referência do experimento SNN condicionada:

```bash
cargo run --release --bin gerar -- \
  --modelo training/wikipedia_v11.gguf \
  --shards training/spills/v11 \
  --continuar --n 60 --reps 3 --seed 7 \
  --ctx 1.0 "o Brasil e um pais grande"
```

Trocar modelo, shards e `--ctx` somente conforme o protocolo registrado.
`--seed` padrão do binário é 7. Temperatura e exploração devem ser registradas
quando diferirem do padrão do modelo; não comparar modos com parâmetros
diferentes sem declarar a diferença.

## Métricas e limites

- Bigramas do corpus medem aderência a transições vistas no treino. Não medem
  generalização, verdade factual nem qualidade subjetiva.
- PPL held-out por artigo mede predição fora da amostra no recorte declarado;
  não substitui avaliação humana de texto gerado.
- `--ctx 1.0` tem evidência objetiva forte, mas continua opt-in até a avaliação
  cega descrita em `docs/PROTOCOLO_AVALIACAO_CEGA.md`.
- SNN+fatorado é preliminar: amostra pequena, sem protocolo maior e sem
  bigramas held-out. Não promover a padrão com a evidência atual.
- Resultados negativos de KN, subword padrão, top-p, fatorado/cascata padrão,
  filtro de ruído, morfologia forçada e decodificação restrita isolada fazem
  parte do registro científico e não devem ser apagados para “zerar” TODO.

## Pendências que continuam abertas

1. Avaliação subjetiva cega de `--ctx 1.0` e SNN+fatorado.
2. Protocolo maior do SNN+fatorado, com held-out e velocidade.
3. Bigramas e coerência local em held-out por artigo, além de pares mínimos.
4. Qualidade fora do tema e rota híbrida instruct ou corpus de diálogo.
5. Arquivamento de longo prazo dos artefatos grandes e do corpus. O
   manifesto verificável dos regenerados existe; falta local durável de
   onde um terceiro baixe os bytes conferidos.
6. Dívidas menores já documentadas: regência exata, agente da passiva com
   grafia, mesóclise completa, raízes opacas, spill antes do pico de RAM,
   UniMorph e custo do filtro DF em corpus maior.
