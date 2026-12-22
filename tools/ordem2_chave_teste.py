#!/usr/bin/env python3
"""Testes sinteticos do instrumento da Ordem 2, sem modelo real."""

from __future__ import annotations

import json
import sys
import tempfile
from pathlib import Path

RAIZ = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(RAIZ / "tools"))
import ordem2_chave as o2  # noqa: E402


def ordem(oportunidade=True, hit=True, soma=10.0, ouro=0.0, somado=None):
    if somado is None:
        somado = (hit, soma, ouro, 1 if hit else 0)
    hit_s, soma_s, ouro_s, cand_s = somado
    total = [soma, 0.0, 0.0]
    mantido = [soma if soma >= 2 else 0.0, 0.0, 0.0]
    total_s = [soma_s, 0.0, 0.0]
    mantido_s = [soma_s if soma_s >= 2 else 0.0, 0.0, 0.0]
    return [
        oportunidade, hit, soma, ouro, 1 if hit else 0,
        total, mantido, mantido,
        hit_s, soma_s, ouro_s, cand_s, total_s, mantido_s,
        2 if hit_s else 0, 2 if hit_s else 0, 0 if hit_s else None,
        False, False, ouro == 0 and ouro_s > 0, False, False, False,
    ]


def registro(artigo="a", distancia=9):
    ordens = [ordem(soma=100.0, ouro=10.0)]
    ordens.append(ordem(soma=4.0, ouro=0.0, somado=(True, 12.0, 3.0, 2)))
    ordens.extend(ordem(hit=False, soma=0.0, somado=(False, 0.0, 0.0, 0)) for _ in range(7))
    return {
        "tipo": "token",
        "artigo": artigo,
        "faixa_ouro": 0,
        "unigrama_ouro": 10.0,
        "distancia_fronteira": distancia,
        "profundidade_alvo": 0,
        "classe_ouro": 0,
        "classe_anterior": 3,
        "ordens": ordens,
    }


def metadata():
    return {
        "tipo": "metadata",
        "versao_cache": 2,
        "total_lex": 1000.0,
        "soma_unigrama": 1000.0,
        "lambdas_por_ordem_e_faixa": [[0.1, 0.1, 0.1] for _ in range(9)],
    }


def main() -> int:
    meta = metadata()
    reg = registro()
    base = o2.metricas_token(meta, reg, "baseline")
    soma = o2.metricas_token(meta, reg, "soma_duplicatas")
    assert soma["nll"] < base["nll"], (base, soma)

    fronteira = registro(distancia=1)
    truncado = o2.metricas_token(meta, fronteira, "trunca_fronteira")
    assert truncado["fracoes_ordem"][1] == 0.0
    assert base["fracoes_ordem"][1] > 0.0

    tokens = [registro("a"), registro("b", distancia=1)]
    analise = o2.analisar_modelo(meta, tokens)
    assert analise["por_ordem"]["2"]["ouro_presente"] == 0.0
    assert analise["por_ordem"]["2"]["ouro_presente_somado"] == 1.0
    assert analise["por_ordem"]["2"]["ouro_so_fonte_posterior"] == 1.0
    assert analise["estratos"]["2"]["atravessa_fronteira"]["oportunidades"] == 1
    assert analise["comparacoes"]["soma_duplicatas"]["nll"]["delta"] < 0
    assert "holm" in analise["comparacoes"]["soma_duplicatas"]["nll"]

    with tempfile.TemporaryDirectory() as tmp:
        caminho = Path(tmp) / "cache.jsonl"
        linhas = [meta, {"tipo": "artigo", "artigo": "a"}, reg, {"tipo": "fim"}]
        caminho.write_text("\n".join(json.dumps(x) for x in linhas) + "\n", encoding="utf-8")
        lido_meta, _artigos, lidos, _fim = o2.ler_cache(caminho)
        assert lido_meta["versao_cache"] == 2
        assert len(lidos) == 1

    try:
        o2.recusar_cego("pacote-cego/cache.jsonl")
    except ValueError:
        pass
    else:
        raise AssertionError("entrada cega deveria ser recusada")

    print("ordem2_chave_teste: ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
