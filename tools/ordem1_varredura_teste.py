#!/usr/bin/env python3
"""Testes sinteticos do orquestrador da Ordem 1."""

from __future__ import annotations

import math
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ordem1_varredura as ordem1


def teste_grade_e_selecao() -> None:
    pre = ordem1.carregar_pre_registro()
    celulas = ordem1.celulas_grade(pre)
    assert len(celulas) == 37
    assert sum(1 for item in celulas if item["familia"] == "primaria") == 32
    baseline = ordem1.celula_baseline(celulas, pre)
    assert baseline["nome"] == "u0p1_s500_p2"
    nomes = [f"artigo-{i}" for i in range(20)]
    a = ordem1.selecionar_artigos(nomes, 5, 20261222)
    b = ordem1.selecionar_artigos(list(reversed(nomes)), 5, 20261222)
    assert a == b
    assert len({item["artigo"] for item in a}) == 5


def teste_formula_cache() -> None:
    metadata = {
        "total_lex": 100.0,
        "soma_unigrama": 100.0,
        "lambdas_por_ordem_e_faixa": [[0.6, 0.5, 0.4], [0.4, 0.5, 0.6]],
    }
    registro = {
        "artigo": "a",
        "faixa_ouro": 0,
        "unigrama_ouro": 10.0,
        "ordens": [
            [True, True, 10.0, 2.0, 3, [6.0, 3.0, 1.0], [6.0, 3.0, 1.0], [6.0, 2.0, 0.0]],
            [True, True, 4.0, 1.0, 2, [1.0, 2.0, 1.0], [1.0, 2.0, 1.0], [0.0, 2.0, 0.0]],
        ],
    }
    celula = {"peso_unigrama": 0.1, "support_minimo": 5.0, "poda_minima": 2.0}
    metrica = ordem1.metricas_token(metadata, registro, celula)
    numerador = 0.1 * 10.0 / 100.0 + 0.6 * 1.0 * 2.0 / 10.0
    massa_ordem_1 = (0.6 * 6.0 + 0.5 * 2.0 + 0.4 * 0.0) / 10.0
    massa_ordem_2 = 0.8 * (0.4 * 0.0 + 0.5 * 2.0 + 0.6 * 0.0) / 4.0
    denominador = 0.1 + massa_ordem_1 + massa_ordem_2
    assert math.isclose(metrica["nll"], -math.log(numerador / denominador), rel_tol=1e-12)
    denominador_legado = 0.1 + 0.6 + 0.4 * 0.8
    assert math.isclose(metrica["nll_legado"], -math.log(numerador / denominador_legado), rel_tol=1e-12)
    assert math.isclose(sum(metrica["fracoes_ordem"]) + metrica["fracao_unigrama"], 1.0, rel_tol=1e-12)
    assert metrica["fracao_podada_relativa"] > 0


def teste_parse_e_metricas() -> None:
    stdout = """▸ carregando modelo
  100 formas | clause: 10 ctx em RAM + 20 em shard | snn: sim | 0.50s

[0] o rio Amazonas atravessa a floresta e chega ao mar em 2026.
      12 tokens / 10 palavras = 1.20 tok/palavra | lastro: freq 5 | med 3 | rara 2 | fora 0 | cnt médio 42.0

▸ 60 token(s) em 0.30s (200.0 tok/s)
▸ superfície lex+morph: acertos 9/10 (90.0%) | fallbacks 1
▸ diagnóstico mecanismo: amostras=60 ordem1=0.200000 ordem2=0.010000 unigrama=0.790000 graph=0.000000 podada_rel=0.030000 entropia_bits=9.5000 suporte_medio=100.0 candidato_suporte=50/60 prob_candidato_media=0.020000
▸ parâmetros massa clause: peso_unigrama=0.010000 support_minimo=20.000000 poda_minima=1.000000
▸ contexto: 90/100 consultas acertaram (90.00%); o resto caiu no unigram
▸ por ordem: n=1: 50/50 (100.0%) | n=2: 40/50 (80.0%)
"""
    parse = ordem1.parse_saida_gerar(stdout)
    assert parse["texto"].startswith("o rio Amazonas")
    assert parse["massa_unigrama"] == 0.79
    assert parse["massa_ordem_2_ou_maior"] == 0.01
    assert parse["hit_por_ordem"]["2"]["hit_rate"] == 0.8
    assert parse["superficie_fallback_rate"] == 0.1
    metricas = ordem1.metricas_geracao("o rio Amazonas atravessa a floresta", parse["texto"])
    assert metricas["continuacao"].startswith("e chega")
    assert metricas["taxa_numero"] > 0
    assert metricas["frases"] == 1
    truncado = ordem1.metricas_geracao(
        "a fotossíntese nas plantas",
        "A fotossíntese nas plant chega ao mar.",
    )
    assert truncado["continuacao"].startswith("chega")
    assert truncado["eco_prompt"] == 0.0


def teste_recusa_cego_e_prompts() -> None:
    pre = ordem1.carregar_pre_registro()
    prompts = ordem1.carregar_prompts(pre)
    assert len(prompts) == 18
    try:
        ordem1.recusar_cego("pacote-cego.jsonl")
    except ValueError:
        pass
    else:
        raise AssertionError("caminho cego deveria ser recusado")


def main() -> int:
    teste_grade_e_selecao()
    teste_formula_cache()
    teste_parse_e_metricas()
    teste_recusa_cego_e_prompts()
    print("ordem1_varredura_teste: ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
