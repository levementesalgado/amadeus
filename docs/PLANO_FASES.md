# Plano de fases — AMADEUS (2026-11-07)

> **Registro obrigatório.** Este arquivo é a pauta persistente do trabalho.
> Foi escrito por ordem explícita do usuário ("anota independente do que
> acontecer") para que o plano não se perca se a sessão for interrompida.
> Não remover sem ordem expressa. Atualizar o status aqui ao fim de cada
> fase; o histórico legal dos commits está no git.

**Diagnóstico em uma frase (usuário):** o problema não é memória nem
velocidade, é o contexto ser uma chave única com todas as dimensões
coladas, e ninguém estar medindo qualidade em dados não vistos.
**Consequência (pergunta 6 da lousa):** parar de mexer em `CtxTable`/`shard`
(já resolveu 3,6 GB → 1,0 GB) e ir para o gerador.

**Status: FASE 0 CONCLUÍDA (2026-11-07).** NÃO PARAR ATÉ TERMINAR A FASE 1.
Se não houver progresso verificável, parar e reportar o estado (AGENTS.md).
Resultados completos em `docs/FASE0_MEDICOES.md`.

## Fase 0: medir antes de mexer — CONCLUÍDA

- [x] Separar held-out **por artigo** (não por frase, senão vaza).
- [x] Perplexidade **por palavra de superfície**. Invariante
  `(lex, morph) → uma forma` permite `P(palavra) = P(lex) × P(morph|lex)`,
  comparação justa com n-gram.
- [x] Baselines no mesmo held-out: `controle_ngram` existente e 5-grama
  Kneser-Ney modificado, se possível. Rodar AMADEUS com/sem `--sem-snn` e
  com cada dimensão desligada (ablação).
- [x] Taxa de OOV e proporção de hapax. SNN: top-1 em held-out contra a
  classe majoritária (os 93% em treino não dizem nada).
- [x] Testes de fumaça: todo token do prompt no léxico; os 1.000 tokens
  mais frequentes do corpus também.

> Números-chave (300k treino, heldout 229 artigos, detalhados em
> `docs/FASE0_MEDICOES.md`): KN IV 747,95 < AMADEUS palavra IV 6038,67;
> OOV 12,41% (superfície) / 8,50% (lex); hapax 51,59%; SNN 73,06% vs
> majoritária 36,42%; ablação: desligar `clause` melhora IV em −35364,
> `syn_bin` −8901, 6 dimensões redundantes individualmente, `graph` +107.
> Prompt dourado 2/6 e top-1000 678/1000 no GGUF confirmam o bug de léxico.

## Fase 1: correções baratas e de alto impacto — PENDENTE

- [ ] `o`/`um` fora do léxico após 14M de tokens = bug de `lex_forms` /
  compilação do prompt (`src/bin/gerar.rs`). OOV deve virar `<unk>` com
  classe por `guess_class`, não descarte silencioso.
- [ ] `explore` 8% uniforme lança palavras raras por construção → amostrar
  do unigram ou top-k; desligar na avaliação.
- [ ] Podar candidatos raros na geração (freq. mínima); `'` como separador
  no tokenizador (`sha'are` em `compiler.rs:1000`); filtrar frases em
  inglês por stopwords PT.
- [ ] Unigram linear (vetor de tamanho do vocabulário, contagens lineares;
  log só nos candidatos de contexto).
- [ ] Spread por Hamming: 32 bits aleatórios, `>0.5` ≈ 43% dos pares
  aleatórios passam. Subir limiar para ≥0.75 (calibrar), em
  `hypercube.rs:375`.
- [ ] `LEX_HASH` 16 bits: >65.536 lex distintos (167 mil formas) garante
  colisão por pigeonhole em `pack8d` (hypercube.rs:28). Fatoração Fase 2
  resolve.
- [ ] Lambdas fora do treino online: estimar uma vez, em held-out
  (interpolação deletada, por faixa de contagem), ou Kneser-Ney
  modificado. EM na própria amostra dá `probs=1.0` em contexto único.
- [ ] Corpus: reservoir sampling ao longo de todo o dump (não o começo do
  alfabeto), filtro de pouco textuais (listas, táxons, esboços); misturar
  com narrativa (v6).

## Fase 2: revisão de arquitetura — NÃO INICIADO (aguarda Fase 0/1)

1. **Contexto fatorado** (Bilmes & Kirchhoff): várias visões interpoladas —
   Lex puro ordem 3–4; sequência classe/syn_func/morph ordens 6–9 (denso,
   espaço pequeno); visões mistas.
2. **Geração em duas fases** (modelo por classes, Brown et al.): visão de
   classe escolhe slot, T2/T3 aplicam concordância como máscara, lex por
   último.
3. **Suavização:** Kneser-Ney modificado; Jelinek-Mercer só com lambdas por
   faixa de contagem.
4. **Tokenização:** manter raiz+morph (tese), mas 43,7% raízes opacas e
   redução de só 11,8% (238→210 lex) mostram vocabulário quase de
   superfície. Induzir inventário do corpus (Morfessor, RSLP/Snowball),
   UniMorph (conferir licença/disponibilidade), fallback subpalavras para
   opacas, `<unk>` com classe.
5. **Ordem máxima útil:** lex 3–4 com este corpus; ordens altas só nas
   visões de classe.

## Fase 3: higiene — NÃO INICIADO

- [ ] Conciliar README vs relato: `underworld/`, inventário embutido
  (521 raízes) ou `underworld/lingua/raizes/*.txt`? Desatualizado afeta OOV.
- [ ] Alinhar artigo e repositório: `CollatzOscillator` semente 27, SNN 7
  saídas POS, sem `/proc`. Presente como feito só se existir no código
  medido, senão como trabalho futuro.
- [ ] Mover transformer órfão (~1,3 mil linhas) para outra branch;
  histórico git preserva.
- [ ] Regressão: held-out PPL, soma de lambdas = 1 sem subnormais
  (já visto `1e-45`/`0.0`), prompt dourado da Fase 0.

## Perguntas da lousa restantes

3. "O que mede bom": perplexidade de superfície em held-out vs n-gram +
   pares mínimos grammaticais (BLiMP-style) gerados pelo compilador.
4. EM de lambdas: held-out ou KN (Fase 1).
5. Corpus: amostragem uniforme ao longo do dump, com filtro de qualidade.
