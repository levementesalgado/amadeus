#!/usr/bin/env python3
"""Testes sintéticos do guia de atenção cego."""

from __future__ import annotations

import json
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import guia_atencao_cego as guia


class TestGuiaAtencaoCego(unittest.TestCase):
    def test_recusa_campo_que_revela_condicao(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            caminho = Path(tmp) / "amostras.jsonl"
            caminho.write_text(
                json.dumps({"id": "A1", "prompt": "tema", "texto": "texto", "modo": "x"}) + "\n",
                encoding="utf-8",
            )
            with self.assertRaises(ValueError):
                guia.carregar_amostras_cegas(caminho)

    def test_analise_geral_e_especifica_sem_ranking(self) -> None:
        amostras = [
            {
                "id": "A2",
                "prompt": "o rio azul",
                "texto": "o rio azul corre entre pedras e árvores enquanto a vila acorda devagar",
            },
            {
                "id": "A1",
                "prompt": "o rio azul",
                "texto": "rio rio rio rio {{codigo}} 123 456 789 xyz qwr",
            },
        ]
        relatorio = guia.analisar(amostras)
        self.assertEqual(relatorio["total_amostras"], 2)
        self.assertEqual([d["id"] for d in relatorio["detalhes_por_id"]], ["A1", "A2"])
        pontos_a1 = relatorio["detalhes_por_id"][0]["pontos_atencao"]
        self.assertIn("markup_visivel", pontos_a1)
        self.assertIn("muitos_numeros", pontos_a1)
        markdown = guia.renderizar_markdown(relatorio)
        self.assertIn("Análise geral observável", markdown)
        self.assertIn("Relatório específico por amostra", markdown)
        self.assertIn("não ranqueia", markdown)
        self.assertIn("não revela condição, modelo, modo ou seed", markdown)

    def test_pergunta_padrao_sem_sinal_forte(self) -> None:
        perguntas = guia.perguntas_foco([])
        self.assertEqual(len(perguntas), 1)
        self.assertIn("Sem sinal automático forte", perguntas[0])


if __name__ == "__main__":
    unittest.main()
