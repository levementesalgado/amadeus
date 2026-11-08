# Fase 5 — otimizações maiores (2026-11-08)

Pauta em `PLANO_FASES.md` ("Fase 5: aplicações reais totais"). Estado por
item com número medido ou motivo de não-fechamento.

## 1. KN modificado por visão — negativo, fechado

Ver `docs/KN_MOD.md`. IV 606→621 (e fatorado 409→435), descontos
saturando em 1.0. Opt-in apenas; default desligado.

## 2. Fallback subpalavra para OOV — ✅ FECHADO (2026-11-08)

Palavra opaca com decomposição prefixo+raiz+sufixo vira **k tokens** (um
por parte), com continuação = bit 15 do `morph` (`token7::SUB_MORPH_CONT`,
bit livre: 0–10 + subtipo 11–14 já ocupados). Opt-in `AMADEUS_SUBWORD=1`
(default desligado, para PPL seguir comparável).

- `Compiler::compile`: cada parte vira sua própria raiz registrada
  (`register_root` + `register_form`), então o cubo aprende contextos
  de sublemas frequentes em vez de hapax opacos. `decompile` e
  `decompile_tokens` colam as continuações sem espaço.
- `gerar`: com `AMADEUS_SUBWORD=1`, o prompt divide a palavra OOV nos
  mesmos sublemas — as partes já estão no GGUF se o treino usou a flag.
- Teste: `compiler::subword_tests` (compile→k tokens→decompile regruda;
  sem flag, 1 token opaco) verde.
- Medida (clone da Fase 0, 300k treino): **opacas 94,6%→85,1%**,
  redução por raiz 8,4%→20,0%. (`formas` sobe 52,6k→58,0k porque os
  sublemas registrados contam como formas — a métrica válida é a taxa
  de opacas.) PPL por token não é comparável entre tokenizações
  (sequências de outro comprimento); a comparação justa seria por
  palavra reconstruída — próximo passo se o modo virar default.

## 3. Temp/explore por faixa — temp aplicado, explore segue global

`sample_lex_modulated` (`hypercube.rs`): opt-in via `AMADEUS_TEMP_BAND=1`,
temperatura por candidato pela contagem unigram — freq(≥100) ×0,7,
med ×1,0, rara ×1,3 sobre a temperatura base. Só afeta geração
(verificação: smoke `gerar --seed 7`, 30 tok/s, sem erro).

`explore` não virou "por faixa": é uma taxa de desvio da amostra inteira,
não por candidato — modular por faixa não tem sentido matemático. Efeito
visual/subjetivo da temperatura por faixa é do usuário (AGENTS.md);
comparar com: `gerar --seed 7 "o Brasil é um país grande"` vs
`AMADEUS_TEMP_BAND=1 gerar --seed 7 "o Brasil é um país grande"`.

## 4. Carolina `wik`/`uni` como wiki adicional — ✅ FECHADO (2026-11-08)

- `tools/carolina_load.py` aceita `--taxonomy uni|wik` (antes só `pub`).
- `uni`: **26.409 docs → 13.456 elegíveis, 82 MB** em
  `training/wikipedia_carolina_uni/` (o filtro textual descarta metade;
  muitos `uni` são curtos/dissertativos fracionados).
- `wik`: **957.501 docs escaneados → 261.914 elegíveis → reservatório
  de 3000 (26 MB)** em `training/wikipedia_carolina_wik/`, via streaming
  por arquivo com amostragem por reservatório (seed 42). 695.587
  descartados pelo filtro textual/literatura.
- Uso como wiki adicional no treino: `--wiki-dir training/wikipedia_carolina_wik`
  (ou `--wiki-dir training/wikipedia_carolina_uni`). É domínio
  enciclopédico/acadêmico — avaliar coesão com o `wikipedia_resampled`
  antes de produção. Licença: citar Carolina (Crespo et al.,
  arXiv:2303.16098); textos com licenças múltiplas devem ser observadas.

## Pendente arquitetural

Palavra opaca → *k* tokens: **feito** (acima, opt-in). Resta só, se o
modo subpalavra virar default, a PPL por palavra reconstruída e um
re-treino de produção com `AMADEUS_SUBWORD=1` para o GGUF persistir os
sublemas. Nenhum muda produção sem número held-out positivo.

## Fase 6 (2026-11-08)

1. **Re-treino v7 com mistura maior + subpalavra persistida** ✅
   (`training/wikipedia_v7.gguf`, 1,3 GB): mistura `mistura_v7`
   (resampled + Carolina wik 3000, symlinks) + narrativa pub,
   `AMADEUS_SUBWORD=1`, spills `training/spills/v7`. Verificado:
   bandas 9/9 somando 1,0; prompt 6/6; `lexicon.all` 1000/1000;
   `form_to_id` 282k / `lex_forms` 229k; geração (`--seed 7`) mostra
   sublemas regrudados (`Alta internacionalizado`, `democrata-republicano`).
   Tokens compilados maiores que o narr (held_ps 28.047 vs 13.114 frases).
2. **PPL por palavra reconstruída** ✅ (`a87e139`): subpalavra por token
   IV 609 (≈ base 606), por **palavra reconstruída 2567 vs 1433 da base**
   — cada parte multiplica outro fator ≤1. Mantém opt-in até calibração.
3. **Controle sem subpalavra** ✅ (mesma mistura v7, sem `AMADEUS_SUBWORD`)
   → `training/wikipedia_v7c.gguf` (1,2 GB). Comparação (fumaça no `mede`,
   `gerar --seed 7`):

   | | v7 (subword) | v7c (controle) |
   |---|---|---|
   | `lex_forms` | 228.752 | 218.192 |
   | prompt 6/6 | 6/6 | 6/6 |
   | top-1000 em `lex_forms` | 696 | **836** |
   | top-1000 em `lexicon.all` | 1000/1000 | 1000/1000 |
   | GGUF | 1,3 GB | 1,2 GB |
   | `.bin` | 15 MB | 16 MB |
   | geração (`--seed 7`) | "…aptaspl bazhan girar um ldfing lsiantes" (partes coladas) | "…patetice disparado ¯ iniciação sanitarium…" |

   **Leitura:** o subpalavra troca formas inteiras por partes — no
   `lex_forms`, o controle tem mais palavras-razão (836 vs 696), e no
   `lexicon.all` os dois cobrem 1000/1000 porque as partes contam como
   cobertura. Qualidade visual da geração é do usuário (AGENTS.md);
   mantido opt-in, default segue sem subpalavra.

   **Avaliação do usuário (2026-11-08):** a geração com subpalavra tenta
   aumentar um pouco a complexidade mas parece sem lastro; vantagem é a
   densidade (molde que consumiu menos token por palavra). **Ação:**
   manter o subpalavra (código opt-in + GGUFs) e buscar melhorar a
   qualidade — fila da Fase 7.
