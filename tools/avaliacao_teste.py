#!/usr/bin/env python3
"""Testes sintéticos do instrumento de avaliação."""

from __future__ import annotations

import json
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import avaliacao
import gerar_pares_minimos
import verifica_determinismo


class TestMetricas(unittest.TestCase):
    def test_distinct_e_loop(self) -> None:
        self.assertEqual(avaliacao.distinct_n("a b a b", 1), 0.5)
        self.assertGreater(avaliacao.taxa_loop("a b c d a b c d", 4), 0)
        self.assertEqual(avaliacao.maior_ngrama_repetido("a b c a b c"), 3)

    def test_cobertura_treino_heldout_nenhum(self) -> None:
        resultado = avaliacao.cobertura_ngramas(
            "o rio azul corre",
            treino=["o rio verde corre"],
            heldout=["rio azul brilha"],
            n=2,
        )
        self.assertEqual(resultado["total"], 3)
        self.assertEqual(resultado["treino"], 1)
        self.assertEqual(resultado["so_heldout"], 1)
        self.assertEqual(resultado["nenhum"], 1)

    def test_superficie_e_entidades(self) -> None:
        metricas = avaliacao.metricas_texto(
            "Maria viu 42 {{codigo}} em Lisboa e Maria sorriu",
            prompt="Maria viajou para Lisboa",
        )
        self.assertGreater(metricas["taxa_numero"], 0)
        self.assertGreater(metricas["taxa_markup"], 0)
        self.assertEqual(metricas["retencao_entidades_prompt"], 1.0)


class TestSplit(unittest.TestCase):
    def test_split_sem_vazamento(self) -> None:
        documentos = [
            {"id": "a", "sha256": "1", "grupo": "artigo-a", "split": "treino"},
            {"id": "b", "sha256": "2", "grupo": "artigo-b", "split": "heldout"},
        ]
        self.assertTrue(avaliacao.verificar_split(documentos)["ok"])

    def test_vazamento_por_grupo_e_hash(self) -> None:
        documentos = [
            {"id": "a", "sha256": "mesmo", "grupo": "grupo", "split": "treino"},
            {"id": "b", "sha256": "mesmo", "grupo": "grupo", "split": "heldout"},
        ]
        resultado = avaliacao.verificar_split(documentos)
        self.assertFalse(resultado["ok"])
        self.assertTrue(any("vazamento por grupo" in e for e in resultado["erros"]))
        self.assertTrue(any("vazamento por sha256" in e for e in resultado["erros"]))

    def test_atribuicao_por_grupo_deterministica(self) -> None:
        documentos = [
            {"id": "a1", "sha256": "1", "grupo": "a"},
            {"id": "a2", "sha256": "2", "grupo": "a"},
            {"id": "b1", "sha256": "3", "grupo": "b"},
        ]
        um = avaliacao.atribuir_split_por_grupo(documentos, 0.5, seed=7)
        dois = avaliacao.atribuir_split_por_grupo(documentos, 0.5, seed=7)
        self.assertEqual(um, dois)
        self.assertEqual(um[0]["split"], um[1]["split"])
        self.assertTrue(avaliacao.verificar_split(um)["ok"])


class TestEstatistica(unittest.TestCase):
    def test_bootstrap_agrupado(self) -> None:
        resultado = avaliacao.bootstrap_pareado_agrupado(
            {"p1": [1.0, 1.0], "p2": [2.0], "p3": [3.0, 3.0]},
            reamostragens=1000,
            seed=1,
        )
        self.assertEqual(resultado["estimativa"], 2.0)
        self.assertLessEqual(resultado["ic_inferior"], 2.0)
        self.assertGreaterEqual(resultado["ic_superior"], 2.0)
        self.assertEqual(resultado["grupos"], 3)

    def test_holm_e_bh(self) -> None:
        p = {"a": 0.01, "b": 0.04, "c": 0.03}
        self.assertAlmostEqual(avaliacao.holm(p)["a"], 0.03)
        self.assertAlmostEqual(avaliacao.holm(p)["c"], 0.06)
        self.assertAlmostEqual(avaliacao.benjamini_hochberg(p)["a"], 0.03)
        self.assertAlmostEqual(avaliacao.benjamini_hochberg(p)["b"], 0.04)


class TestConjuntos(unittest.TestCase):
    def test_pares_gerados(self) -> None:
        registros = gerar_pares_minimos.gerar()
        resultado = avaliacao.validar_pares_minimos(registros)
        self.assertTrue(resultado["ok"], resultado)
        self.assertEqual(resultado["total"], 144)
        self.assertEqual(len(resultado["familias"]), 12)
        self.assertTrue(all(total == 12 for total in resultado["familias"].values()))

    def test_arquivos_versionados(self) -> None:
        raiz = Path(__file__).resolve().parents[1]
        pares = avaliacao.carregar_jsonl(raiz / "eval" / "pares_minimos.jsonl")
        prompts = avaliacao.carregar_jsonl(raiz / "eval" / "prompts_desenvolvimento.jsonl")
        sondas = avaliacao.carregar_jsonl(raiz / "eval" / "sondas_desenvolvimento.jsonl")
        self.assertTrue(avaliacao.validar_pares_minimos(pares)["ok"])
        self.assertTrue(avaliacao.validar_prompts(prompts)["ok"])
        self.assertTrue(avaliacao.validar_prompts(sondas)["ok"])
        pre = json.loads((raiz / "eval" / "pre_registro.json").read_text(encoding="utf-8"))
        self.assertEqual(pre["referencia"], "snn_pura")
        self.assertIn("snn_ctx_1_0", pre["candidatas_primarias"])


class TestDeterminismo(unittest.TestCase):
    def test_comando_repetido(self) -> None:
        resultado = verifica_determinismo.executar_repetido(
            [sys.executable, "-c", "print('fixo')"], repeticoes=3
        )
        self.assertTrue(resultado["ok"])
        self.assertTrue(resultado["deterministico"])


if __name__ == "__main__":
    unittest.main()
