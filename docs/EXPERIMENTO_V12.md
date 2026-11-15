# Experimento v12: chave sem MORPH

Status: concluído em 2026-11-15. Hipótese rejeitada.

## Hipótese

No v11 a chave do CUBO `clause` usa `AMADEUS_DIM_MASK=0x13`
(LEX|MORPH|PUNCT) e a geração acerta 11,15% das consultas de contexto. A
morfologia do token gerado é amostrada pelo T2 e pode não coincidir com a
morfologia que o `Compiler` atribuiu no corpus. Como `MORPH` entra na
chave, essa divergência derruba o acerto mesmo quando o lexema está certo.

Hipótese: remover `MORPH` da chave (`0x11` = LEX|PUNCT) faz a taxa de
acerto subir de forma material, porque o contexto passa a depender só da
sequência de lexemas e da pontuação.

## Receita

Igual à do v11, com uma única diferença: `AMADEUS_DIM_MASK=0x11`.

```bash
AMADEUS_MIN_DF=3 AMADEUS_SUBWORD=1 AMADEUS_SPILL_THRESHOLD=500000 \
AMADEUS_DIM_MASK=0x11 ./target/release/train_wikipedia \
  --max-tokens 14000000 \
  --wiki-dir training/mistura_v7 \
  --narrative-dir training/narrative_carolina --holdout-frac 0.1 \
  --spill-dir training/spills/v12 \
  --out-bin training/wikipedia_v12.bin \
  --out-gguf training/wikipedia_v12.gguf \
  > /tmp/opencode/train_v12.log 2>&1
```

## Artefatos esperados

| Item | Caminho |
|---|---|
| GGUF | `training/wikipedia_v12.gguf` |
| BIN | `training/wikipedia_v12.bin` |
| Shards | `training/spills/v12` |
| Log | `/tmp/opencode/train_v12.log` |

## Medições previstas

1. Carga: GGUF + shards, contagem de contextos e `dim_mask` lida.
2. Geração: mesmo prompt, semente 7, 60 tokens, 5 repetições, com
   `AMADEUS_EXTRA_ROOTS` e `AMADEUS_SUBWORD=1`.
3. Taxa de acerto de contexto impressa pelo `gerar`.
4. Densidade e lastro, para verificar se o texto colapsa.
5. n-gramas do corpus na chave `0x11`, em amostra, como sanidade:

```bash
./target/release/mede_contexto \
  --modelo training/wikipedia_v12.gguf \
  --shards training/spills/v12
```

O `mede_fase0` não mede o artefato: ele recompila um clone. A PPL do v12
não é comparável à do v11 por esse caminho e não será usada como critério.

## Critério de decisão

- Manter o v12 se a taxa de geração subir de forma clara sobre 11,15%, sem
  piora visível de densidade/lastro.
- Reverter para o v11 se a taxa ficar dentro do ruído ou o texto piorar.
- Registrar o resultado negativo em `docs/DESCOBERTAS.md` e no paper de
  qualquer forma.

## Resultados

| Métrica | v11 (`0x13`) | v12 (`0x11`) |
|---|---:|---:|
| Shards canônicos | 58 | 56 |
| Contextos `clause` em shard | 29.003.769 | 28.002.830 |
| Contextos no blob | 106.597 | 439.502 |
| GGUF | 1.198.756.161 B | 1.207.324.749 B |
| Acerto na geração | 11,15% (199/1.785) | 11,37% (328/2.886) |
| n=1 no corpus | 97,4% | 99,3% |
| n=2 no corpus | 83,7% | 87,9% |
| n=3 no corpus | 61,5% | 65,9% |
| Total no corpus (em amostra) | 81,3% | 84,8% |

## Veredito

A hipótese foi rejeitada. Tirar `MORPH` da chave elevou o acerto em
n-gramas do corpus de 81,3% para 84,8%, mas na geração real a taxa ficou
em 11,37%, contra 11,15% do v11. A diferença está dentro do ruído.

O v11 continua sendo o modelo medido. O v12 fica como artefato
experimental. A conclusão é que a morfologia não é o gargalo: o contexto
já é encontrado quando a sequência pertence ao corpus, e deixa de ser
encontrado quando a geração diverge. O próximo passo com chance real é
atacar a qualidade da sequência gerada, não a composição da chave.

## Comandos de medição

```bash
# acerto em n-gramas do corpus
./target/release/mede_contexto \
  --modelo training/wikipedia_v12.gguf --shards training/spills/v12

# geração e taxa de acerto
AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt AMADEUS_SUBWORD=1 \
./target/release/gerar --modelo training/wikipedia_v12.gguf \
  --shards training/spills/v12 --continuar --n 60 --reps 5 --seed 7 \
  "o Brasil e um pais grande"
```
