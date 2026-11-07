# Morfessor integrado: inventário induzido (2026-11-07)

Item C da Fase 4. O que falta para cerrar o ciclo tokenização→PPL:
induzir raízes do corpus com segmentação não supervisionada e medir se
opacas/redução/PPL se movem.

## Método (reprodutível)

1. Vocabulário: tipos alfabéticos ≥4 caracteres do uniformizado
   (116.852 tipos) → `morfessor-train -s morf_all.pickle` (273 s).
2. Segmentação: `morfessor-segment` sobre os mesmos tipos (87,2%
   segmentam em >1 morfema).
3. Candidatas: miolo de splits com ≥3 partes, len≥5, recorrência ≥2,
   fora de `ROOTS/PREFIXES/SUFFIXES` → **1.074 raízes**
   (`data/morfessor_roots.txt`, commit `a3b6d53`). Amostras: `posta`,
   `ística`, `vista`, `posto`, `nacional`, `ética`… (TOP: `dora/tiva`
   etc. são afixos e foram excluídos por len/filtro).
4. Integração: `AffixVocabulary::new` carrega `AMADEUS_EXTRA_ROOTS`
   (dedup por `register_affix`; sem a var, só built-ins 490 únicos).
5. Medição no clone da Fase 0 (300k) + re-treino de produção com as
   raízes extras (`wikipedia_prod_morf.gguf`, 573 MB, bandas 9/9
   verificadas por carga).

## Números (clone Fase 0, uniformizado limpo)

| Métrica | Sem Morfessor | Com Morfessor (+1074) |
|---|---|---|
| Opacas (1 forma/lex) | 95,1% (46.270/48.643) | **94,6%** (45.610/48.201) |
| Redução formas→lex | 7,2% | **8,4%** |
| PPL_lex IV | 704,19 | **695,27** |
| Fatorado IV | 464,98 | 463,17 |
| Por faixa IV (rara) | 978 (207k) | 966 (196k estimado) |
| Prompt/top-1000 (GGUF prod) | 6/6, 857/1000 | **6/6, 844/1000**; `all` **1000/1000** nas duas |

Geração (`--seed 7`): `O brasil é um país grande rapax fêz tobago…`
(início coerente, zero `<unk>`).

## Veredito honesto

Integração **feita e medida**, ganho **real porém pequeno**: −0,5 pp
de opacas (−660 raízes), −9 IV, −2 fatorado. A expansão de `ROOTS` por
recorrência não move os 95% — cada tipo opaco ainda precisa de uma raíz
própria. Redução material de opacas pede **fallback subpalavra** (a
palavra opaca segmenta em tokens, não em "raiz memorizada") — arquitetura
diferente, listada como próximo passo se houver interesse. Como expansão
de inventário, o Morfessor fecha o item com saldo positivo marginal.
