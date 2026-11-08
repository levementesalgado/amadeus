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

## 4. Carolina `wik`/`uni` como wiki adicional — `uni` disponível

- `tools/carolina_load.py` agora aceita `--taxonomy uni` (antes só `pub`).
- Baixado: **26.409 docs → 13.456 elegíveis, 82 MB** em
  `training/wikipedia_carolina_uni/` (o filtro textual descarta metade;
  muitos `uni` são curtos/dissertativos fracionados).
- Uso como wiki adicional no treino: `--wiki-dir training/wikipedia_carolina_uni`
  (ou misturar com o `wikipedia_resampled`). É domínio acadêmico —
  avaliar coesão com a enciclopédia antes de produção.
- `wik` (5,3 GB, ~957k docs) continua pendente: exige streaming
  (o script carrega tudo em memória) — próximo passo se o `uni` voltar
  positivo.

## Pendente arquitetural

Palavra opaca → *k* tokens (vocabulário subpalavra no `Compiler`, com
`lex` composto), e streaming para `wik`. Ambos com custo alto e
retorno incerto; nenhum muda produção sem número held-out positivo.
