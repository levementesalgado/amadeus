#!/usr/bin/env python3
import json, sys
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from ordem11_retreino_visao import resumir

def reg(modelo):
    return {"conjunto": "desenvolvimento", "modelo": modelo, "retorno": 0, "texto": "a b",
            "n_quebras": 2, "retencao_entidades": 0.5, "sobreposicao_5": 0.25,
            "sobreposicao_10": 0.25, "metricas": {"distinct_1": 0.9, "distinct_2": 1.0,
            "taxa_loop_4": 0.0, "palavras": 2}, "quebras": {"repeticao": False}, "tem_digito": False,
            "frases": 1, "tempo_parede_processo_s": 1.0,
            "diagnostico_processo": {"entropia_bits": 7.0, "massa_unigrama": 0.3,
            "massa_ordem1": 0.6, "massa_ordem2": 0.08, "massa_ordem3": 0.01,
            "contexto_hit_rate": 0.2}}

r = resumir([reg("v11"), reg("v13_lex")])
assert r["desenvolvimento/v11"]["celulas"] == 1
assert r["desenvolvimento/v13_lex"]["massa_ordem2"] == 0.08
print("ok")
