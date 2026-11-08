# Fase 5 — otimizações maiores (2026-11-08)

Pauta em `PLANO_FASES.md` ("Fase 5: aplicações reais totais"). Estado por
item com número medido ou motivo de não-fechamento.

## 1. KN modificado por visão — negativo, fechado

Ver `docs/KN_MOD.md`. IV 606→621 (e fatorado 409→435), descontos
saturando em 1.0. Opt-in apenas; default desligado.

## 2. Fallback subpalavra para OOV — mecânico parcial, aplicado

`src/bin/gerar.rs` (`Lexico::compilar`): palavra OOV agora tenta o
**prefixo conhecido mais longo (≥3 chars)** antes de cair em `<unk>` —
o token emitido é o do prefixo (ex. composição/derivação prefixal).
Medido: `antinatural nacionalidade` compila 2 tokens **sem aviso de
"fora do léxico"** e gera `Anti nacionalidade …` (o `Anti` é o decode do
prefixo), onde antes era `<unk>` + aviso.

Palavra opaca completa virando *k* tokens segue pendente (muda formato
`Token7`/GGUF — custo arquitetural, fora do mecânico). Métrica
substituta registrada: taxa de resgate de prompt OOV composto.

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
