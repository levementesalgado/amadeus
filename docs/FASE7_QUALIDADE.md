# Fase 7 — qualidade da geração (2026-11-11)

Avaliação do usuário (2026-11-08) sobre o subpalavra: tenta aumentar a
complexidade mas parece **sem lastro**; a vantagem é a **densidade**
(menos token por palavra). Ação: manter o subpalavra e buscar qualidade.

## 1. `--continuar` (mecânico, feito)

`gerar` parava no primeiro `lex == 0` (ponto). Prompts como "o Brasil é
um país grande" rendiam < 10 palavras. Agora `--continuar` retoma com o
histórico atual até completar `n` tokens novos (até 8 voltas).

## 2. Métrica de densidade e lastro (feito)

`gerar` imprime, por geração:

```
60 tokens / 56 palavras = 1.07 tok/palavra | lastro: freq 12 | med 10 | rara 34 | fora 0 | cnt médio 4148.5
```

- **densidade** = tokens novos / palavras (token não-continuação, não
  pontuação). É a métrica que o usuário viu: subpalavra tem > 1.0
  porque partes continuam a mesma palavra.
- **lastro** = faixa de contagem unigram (`freq` ≥100, `med` 10–99,
  `rara` 1–9, `fora` = 0) das palavras geradas + contagem média.
  Objetiva o "sem lastro": hoje ~60% das palavras saem como raras.
- Exemplo (seed 7, 60 tokens): v7 subword 1.07 tok/palavra,
  cnt médio 4148; v7c 1.00, cnt médio 549. (Contagem média oscila muito
  com 60 tokens; comparar em `--reps` maior.)

## 3. Reprodutibilidade por seed (bug corrigido)

O mesmo `--seed` gerava saídas diferentes entre processos. Causa:
`HashMap` do Rust tem hasher com seed aleatória por processo, e três
pontos de amostragem varriam o mapa na ordem de iteração:

- `Lexico::do_modelo` (`gerar`): `form_to_id` com "Brasil"/"brasil" —
  duas passadas determinísticas (minúsculas primeiro, resto por id).
- `TripleGrammar::sample_lex_map` e `sample_t2_dist`: seleção de
  exploração e varredura cumulativa agora ordenadas por chave.
- `TripleGrammar::sample_cohesive`: `m.values().sum()` (ordem de soma
  em `f32`) e a lista de candidatos agora ordenadas por id.

Teste: `amadeus_m::triple_grammar::reproducibilidade_tests` (mesmas
entradas em ordens de inserção opostas → mesma amostra). Verificado
por processo: cascata, SNN, dois-fases e subpalavra todos estáveis.

## 4. Vazamento de IDs Carolina no corpus (corrigido, retreino a fazer)

O `<title>` do TEI Carolina é o **ID** (`WIK000577417dq`), não o título.
O `carolina_load.py` escrevia `# {title}` como cabeçalho e o `limpar`
não removia os IDs do corpo: **3000 em `wik`, 13456 em `uni`** — um por
arquivo, virando "palavra" de alta frequência (apareceu na geração:
`wik000819363fi`). Correção: não escreve cabeçalho quando o título é ID
e `limpar` remove `(WIK|UNI|PUB|SOC|DAT|LEG|JUD)\d{6,}[a-z]*`.
Corpora regenerados (wik em curso). Retreino v8 pendente.

Resíduo medido no corpus de treino (2026-11-11, depois da limpeza dos
IDs): `wikitable` 36 ocorrências, `style=` 14, `imagem=` 14, `class=` 8,
`label1=` 2 — todas em `wikipedia_resampled` (40 MB); zero em Carolina e
narrativa. É 0,0001% do corpus: não justifica regenerar. O `limpar` de
`tools/resample_dump.py` e `tools/carolina_load.py` ganhou aspas simples
e linhas de tabela (`{|`, `|}`, `|chave=`) para as próximas gerações.
