# Promoção da superfície corrigida

Estado: promoção autorizada por Mateus em 2026-12-23, depois da
Ordem 6. Base empilhada no PR 15, branch `lynnq/ordem6-superficie`,
head remoto `ae843fe7d244922bfebb4f1103e035733f86149c`.

## Mudança

Em `gerar` e `chat`, a emissão padrão passa a ser realização
lex/morph corrigida: forma do par exato `(lex, morph)` quando existe;
quando o par amostrado está fora do suporte do inventário, reparo
determinístico para o morph existente do mesmo lexema com menor
distância de Hamming, desempate determinístico. É o mesmo mecanismo
medido como opt-in `--superficie-lex-morph-corrigida` na Ordem 6.
Biblioteca, treino e medição não mudam de padrão: só os binários de
emissão `gerar` e `chat`, via `OpcoesSuperficie`.

## Reversão e ordem das flags

Flags de superfície são aplicadas na ordem da linha de comando; a
última vence:

| Flag | Emissão |
|---|---|
| nenhuma | superfície corrigida, padrão novo |
| `--superficie-lex-morph-corrigida` | superfície corrigida explícita |
| `--superficie-lex-morph` | superfície atual da Ordem 6, par exato ou fallback para `lex_forms[lex]` |
| `--sem-superficie-corrigida` | emissão histórica, `lex_forms[lex]` |
| `--emissao-historica` | alias da reversão histórica |

O diagnóstico de mecanismo imprime valores e origem da superfície.

## Evidência da Ordem 6

24 prompts, v11 e v12, 432 células, 0 falhas. Fallback de 0,155
para 0,000 nos dois modelos, reparo de 0,155, quebras médias de
3,229 para 3,208 contra a superfície atual, distinct-1 de 0,864
para 0,862, tempo mediano sem aumento material e equivalência
desligado exata. Ressalvas registradas sem maquiagem: distinct-1
0,002 menor, critério estrito limítrofe, e reparo por Hamming pode
escolher flexão semanticamente errada. Texto continua
semanticamente quebrado; superfície corrigida remove forma
truncada, não cria coerência. Restringir amostragem de lexema ao
suporte do morph continua rota futura.

## Validação da promoção

Equivalência com artefatos reais v11 e v12, 24 prompts da Ordem 5,
`--ctx 1.0 --continuar --reset-geracao --diagnostico-mecanismo`,
n 60, seed 7, shards consolidados: novo padrão contra opt-in
corrigido da Ordem 6, reversão `--sem-superficie-corrigida` contra
emissão histórica da Ordem 6 e `--superficie-lex-morph` contra
superfície atual da Ordem 6. Resultado: 48/48 textos idênticos em cada par, novo padrão contra
opt-in corrigido, reversão contra histórico e superfície atual
contra Ordem 6. Resumo fora do Git com SHA-256
`fa3cf80d5a08bb638c0330006bb2cb5e3dda894fc4dcf0470912e574bb387509`. Testes unitários de `OpcoesSuperficie` cobrem padrão,
reversões e ordem das flags. Sem retreino, sem artefato pesado
versionado, sem apagar resultado negativo.
