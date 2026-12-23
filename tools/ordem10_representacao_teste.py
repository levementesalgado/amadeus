#!/usr/bin/env python3
import json
from pathlib import Path
from ordem10_representacao import CONDICOES, resumir

assert set(CONDICOES) == {"padrao_atual", "clause_inteira", "entidade_inteira",
    "fatorado_existente", "mistura_clause_fatorado", "entidade_mistura"}
pre = json.loads(Path("eval/ordem10_pre_registro.json").read_text(encoding="utf-8"))
assert set(pre["condicoes"]) == set(CONDICOES)
reg = {"conjunto": "novos", "modelo": "v11", "condicao": "padrao_atual", "retorno": 0,
       "texto": "a b", "n_quebras": 1, "retencao_entidades": 0.5, "sobreposicao_5": 0.0,
       "sobreposicao_10": 0.0, "metricas": {"distinct_1": 1.0, "distinct_2": 1.0, "taxa_loop_4": 0.0, "palavras": 2},
       "quebras": {"repeticao": False}, "tem_digito": False, "frases": 1, "palavras": 2,
       "tempo_parede_processo_s": 1.0}
assert resumir([reg])["novos/padrao_atual/todos"]["celulas"] == 1
print("ordem10 ok")
