# Reprodutibilidade do AMADEUS

Este manifesto separa o que o repositório prova sozinho do que depende de
artefatos externos. Ele não transforma resultado histórico em resultado novo:
cada número continua pertencendo ao documento e ao comando que o produziram.

## Estado auditado

- Base auditada: `ac06fb7` (`main`, GUI de catálogo/chat e ajustes no gerador).
- Correção de compilação nesta rodada: empréstimo disjunto em
  `HyperCube::lookup_ctx_impl`, sem mudança de semântica.
- Contagem em 2026-12-21: 15 arquivos em `tests/`, 81 testes de integração
  anotados e 32 testes anotados em `src/`. Execução local em release:
  113 aprovados, 0 falhos e 0 ignorados.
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

## Artefatos externos esperados

Os modelos e shards grandes ficam fora do Git. Para reproduzir os números de
geração é preciso registrar, para cada experimento, caminho, tamanho e
SHA-256 de cada artefato efetivamente usado. Nesta auditoria os artefatos não
estavam no clone, portanto os hashes abaixo estão **não disponíveis**, não
estimados:

| Artefato esperado | Papel | SHA-256 |
|---|---|---|
| `training/wikipedia_v11.gguf` | modelo medido pós-v11 | não disponível nesta auditoria |
| `training/spills/v11/` | shards canônicos e `sentence_` do v11 | não disponível nesta auditoria |
| `training/wikipedia_v12.gguf` | artefato experimental sem MORPH na chave | não disponível nesta auditoria |
| `training/spills/v12/` | shards do v12 | não disponível nesta auditoria |
| corpus de treino e split held-out | origem das métricas de PPL e bigramas | não disponível nesta auditoria |

Antes de publicar uma comparação nova, preencher uma cópia desta tabela com os
hashes reais e anexar a saída bruta do comando. Sem isso, o resultado é
reprodutível apenas na máquina que guarda os artefatos.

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
5. Publicação ou arquivamento verificável dos artefatos grandes e do split.
6. Dívidas menores já documentadas: regência exata, agente da passiva com
   grafia, mesóclise completa, raízes opacas, spill antes do pico de RAM,
   UniMorph e custo do filtro DF em corpus maior.
