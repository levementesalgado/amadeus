# Ganhos escalares: varredura e matriz de geração (2026-11-07)

Pergunta pedida: aplicar e avaliar os ganhos do tratado (`TRATADO_MATEMATICO.md` §6).
Tudo abaixo é medido no uniformizado limpo (`mede_fase0`, 300k, held-out
por artigo; `AMADEUS_EXTRA_ROOTS=data/morfessor_roots.txt` salvo nota).

## `MIN_SUPPORT` — a curva inteira (é o ganho principal)

| `MIN_SUPPORT` | Base IV | Fatorado IV | Por faixa IV | Rara |
|---|---|---|---|---|
| 1,5 | 725,58 | 481,44 | 1016 | 214k |
| **3,0 (antigo)** | 695,27 | 461,21 | 966 | 207k |
| 5 | 672,47 | 444,09 | 923 | 200k |
| 8 | 653,89 | 429,08 | 883 | — |
| 12 | 640,37 | 417,53 | 850 | — |
| 15 | 633,98 | 411,87 | 834 | — |
| 20 | 626,84 | 405,42 | 813 | — |
| 30 | 618,65 | 398,12 | 787 | — |
| 50 | 611,10 | 392,13 | 756 | — |
| 100 | 604,31 | 389,86 | 717 | 156k |
| 200 | 601,62 | 394,06 | 679 | — |
| 350 | 603,19 | — | 650 | 132k |
| **500 (novo default)** | **606,02** | **408,97** | **634** | **125k** |

**Pico de base em 200 (601)**, mas na métrica de produção (por faixa,
que é o `P` do `gerar --dois-fases`) **500 é melhor em tudo o que importa**:
rara 207k→**125k** (−82k, −40%), mediana 15k→11k, IV 966→**634** (−34%).
Base e fatorado ficam no ruído entre 100 (604/389) e 500 (606/408).
**Adotado default 500** (commit `a182991`). `MIN_CAND`: 1,0 == 2,0
(sem efeito); 3,0 piora muito (IV 827) — mantido 2,0.

## Geração — matriz de escores (prompt dourado, seed 7, n=30, prod morf)

Pesos explícitos: mediana de frequência no corpus 0,4; média 0,3;
comprimento (EOS tardio) 0,15; TTR 0,15. Escores 0–1 por normalização
na linha. **Mediana alta = palavras comuns = mais coerente** (rara =
derivou para nomes próprios/números).

| Config | Med. | Média | n | Cont. (0,4·med+…) |
|---|---|---|---|---|
| `--sem-snn` (sup500) | **199.372** | 100k | 4 (EOS cedo) | **1,00** |
| `explore 0,12` (sup500) | **25** | 6,3k | 7 | 0,61 |
| baseline sup3 `explore 0,08` | 1 | 22k | 9 | 0,55 |
| default sup500 `explore 0,08` | 1 | 2,5 | 11 | 0,50 |
| `--sem-snn` (sup3) | 26k | 57k | 4 | 0,78 |

**Leitura:** `--sem-snn` é o mais coerente do ponto de vista de
frequência, mas para em 4 tokens (baixo conteúdo). Default com SNN
deriva para nomes próprios raros; `explore` maior não piora a mediana
em sup500. Avaliação de "bom" literário segue subjetiva; por
frequência, **SNN curto > SNN longo**. Quem quiser texto longo e
comum: `explore 0,12 + sem-snn` (a medir na próxima rodada de geração).
