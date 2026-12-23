#!/usr/bin/env python3
"""Teste do instrumento da Ordem 8 com dados sintéticos."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from ordem8_portao import metricas_digito, prompt_pede_numero  # noqa: E402

assert prompt_pede_numero("quantos gramas de farinha a receita pede")
assert prompt_pede_numero("o Brasil declarou independência em 1822")
assert prompt_pede_numero("a que horas sai o trem")
assert not prompt_pede_numero("a gravidade mantém os planetas em órbita")

m = metricas_digito("a gravidade mantém os planetas", "o trem saiu às 18h27min da estação")
assert m["tem_digito"] and m["quebra_digito_sem_funcao"]
assert m["presenca_digito_legitimo"] is None

m = metricas_digito("o Brasil declarou independência em 1822", "foi em 1822 mesmo")
assert m["presenca_digito_legitimo"] and m["retencao_digito_exato"] == 1.0
assert not m["quebra_digito_sem_funcao"]

m = metricas_digito("quantos jogadores a equipe colocou", "a equipe colocou jogadores")
assert m["presenca_digito_legitimo"] is False
assert m["retencao_digito_exato"] is None

print("ordem8_portao_teste ok")
