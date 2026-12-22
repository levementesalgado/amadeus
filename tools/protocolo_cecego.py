#!/usr/bin/env python3
"""Cega amostras JSONL para avaliação subjetiva do AMADEUS.

Entrada: uma amostra por linha com prompt, modelo, modo, seed e texto.
Saídas: pacote sem metadados do modo e chave separada para abertura posterior.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
import sys
from pathlib import Path

CAMPOS_OBRIGATORIOS = {"prompt", "modelo", "modo", "seed", "texto"}


def carregar(caminho: Path) -> list[dict]:
    amostras = []
    for numero, linha in enumerate(caminho.read_text(encoding="utf-8").splitlines(), 1):
        if not linha.strip():
            continue
        try:
            amostra = json.loads(linha)
        except json.JSONDecodeError as erro:
            raise ValueError(f"linha {numero}: JSON inválido: {erro}") from erro
        faltando = CAMPOS_OBRIGATORIOS - amostra.keys()
        if faltando:
            raise ValueError(f"linha {numero}: campos faltando: {sorted(faltando)}")
        amostras.append(amostra)
    if not amostras:
        raise ValueError("nenhuma amostra encontrada")
    return amostras


def cegar(amostras: list[dict], seed: int) -> tuple[list[dict], dict]:
    ordem = list(range(len(amostras)))
    random.Random(seed).shuffle(ordem)
    pacote = []
    chave = {}
    for posicao, indice in enumerate(ordem, 1):
        amostra = amostras[indice]
        identificador = f"A{posicao:04d}"
        pacote.append(
            {
                "id": identificador,
                "prompt": amostra["prompt"],
                "texto": amostra["texto"],
            }
        )
        chave[identificador] = {
            "modelo": amostra["modelo"],
            "modo": amostra["modo"],
            "seed": amostra["seed"],
            "sha256_texto": hashlib.sha256(
                str(amostra["texto"]).encode("utf-8")
            ).hexdigest(),
        }
    return pacote, chave


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("entrada", type=Path)
    parser.add_argument("--seed", type=int, required=True)
    parser.add_argument("--pacote", type=Path, required=True)
    parser.add_argument("--chave", type=Path, required=True)
    args = parser.parse_args()

    try:
        amostras = carregar(args.entrada)
    except (OSError, ValueError) as erro:
        print(f"erro: {erro}", file=sys.stderr)
        return 2

    pacote, chave = cegar(amostras, args.seed)
    args.pacote.write_text(
        "".join(json.dumps(item, ensure_ascii=False) + "\n" for item in pacote),
        encoding="utf-8",
    )
    args.chave.write_text(
        json.dumps(
            {"seed_embaralhamento": args.seed, "amostras": chave},
            ensure_ascii=False,
            indent=2,
        )
        + "\n",
        encoding="utf-8",
    )
    print(f"{len(pacote)} amostras cegadas")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
