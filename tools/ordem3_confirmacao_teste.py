#!/usr/bin/env python3
"""Testes sinteticos do instrumento da Ordem 3."""

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import ordem3_confirmacao as o3


def registro():
    ordem = [True, True, 10.0, 1.0, 2, [5.0, 3.0, 2.0], [5.0, 3.0, 2.0], [4.0, 2.0, 0.0],
             True, 30.0, 3.0, 3, [10.0, 10.0, 10.0], [9.0, 8.0, 0.0],
             3, 2, 0, False, False, True, False, True, False,
             [[5.0, 3.0, 2.0], [5.0, 3.0, 2.0], [5.0, 3.0, 2.0], [4.0, 2.0, 0.0]],
             [[10.0, 10.0, 10.0], [10.0, 10.0, 10.0], [10.0, 10.0, 10.0], [9.0, 8.0, 0.0]]]
    return {
        "artigo": "a",
        "faixa_ouro": 0,
        "unigrama_ouro": 10.0,
        "distancia_fronteira": 1,
        "ordens": [ordem] + [[False] * 25 for _ in range(8)],
    }


def main():
    metadata = {
        "total_lex": 100.0,
        "soma_unigrama": 100.0,
        "lambdas_por_ordem_e_faixa": [[1.0, 1.0, 1.0]] + [[0.0, 0.0, 0.0]] * 8,
    }
    reg = registro()
    baseline = o3.metricas_token(metadata, reg, somado=False, trunca=False)
    soma = o3.metricas_token(metadata, reg, somado=True, trunca=False)
    assert soma["nll"] != baseline["nll"]
    poda0 = o3.metricas_token(metadata, reg, somado=True, trunca=False, poda=0.0)
    poda09999 = o3.metricas_token(metadata, reg, somado=True, trunca=False, poda=0.9999)
    assert poda0["nll"] == poda09999["nll"]
    celulas, contrastes = o3.celulas_parametros()
    assert len(celulas) == 14, celulas
    assert len(contrastes) == 13, contrastes
    escaladas = o3.lambdas_escaladas(metadata, (0.75, 2.0, 2.0))
    assert abs(sum(escaladas[n][0] for n in range(9)) - 1.0) < 1e-12
    print("ordem3_confirmacao_teste: ok")


if __name__ == "__main__":
    main()
