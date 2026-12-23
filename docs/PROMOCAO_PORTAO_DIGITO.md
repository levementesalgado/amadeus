# Promoção do portão de dígito com exceção

Estado: promovido a padrão em `gerar` e `chat` por decisão de Mateus
em 2026-12-23, depois da Ordem 8. A biblioteca e o treino não mudam;
somente os binários de geração passam a ligar o portão por padrão.

## Padrão e reversões

Flags são aplicadas na ordem da linha de comando; a última flag de
portão vence. O diagnóstico de mecanismo mostra valores e origem.

| Flags | Comportamento |
|---|---|
| nenhuma | portão ampliado com exceção, padrão novo |
| `--coerencia-portao-digito-excecao` | portão com exceção explícito |
| `--coerencia-portao-digito` | bloqueio total opt-in, sem exceção |
| `--sem-coerencia-portao-digito`, `--sem-portao-digito` | sem portão, padrão anterior |

A exceção desarma o bloqueio quando o prompt contém dígito ou pedido
numérico do léxico fechado pré-registrado na Ordem 8. Bloqueio total
continua disponível para medição, mas não é padrão porque apaga número
legítimo.

## Evidência

Na Ordem 8, desenvolvimento: quebras médias de 3,208 para 2,542,
textos com dígito de 0,903 para 0,007, distinct-1 de 0,862 para
0,841 e loop zero. Em número legítimo, a exceção preservou presença
de dígito igual ao padrão anterior, 0,944 contra 0,944.

Equivalência da promoção, v11 e v12 reais, `--ctx 1.0`, n 60,
reps 3, seed 7: novo padrão idêntico ao opt-in exceção em 72/72
células de número legítimo e ao bloqueio total em 48/48 de
desenvolvimento, onde exceção e total coincidem por construção;
reversão sem portão idêntica ao padrão anterior em 120/120 células.
Total 240/240 textos idênticos aos brutos da Ordem 8.

## Limites

Portão limpa sintoma mensurável, não cria coerência. Texto continua
semanticamente quebrado sem dígito. Exceção depende de léxico fechado,
pode falhar em pedido numérico fora dele ou desarmar em prompt com
`ano` ou `data` sem intenção numérica. Sobrescritos e outros dígitos
Unicode fora do ASCII não são bloqueados.
