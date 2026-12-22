#!/usr/bin/env python3
"""Verifica determinismo de um comando em processos separados.

Uso típico com prompt de desenvolvimento e seed fixa:

    python3 tools/verifica_determinismo.py --repeticoes 3 -- \
      cargo run --release --bin gerar -- --seed 7 --n 60 "a fotossíntese"

O comando é executado sem shell. O relatório guarda código de saída,
SHA-256 de stdout e stderr e tamanho de cada saída. Divergência entre
processos é defeito de reprodutibilidade, não variância amostral.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import subprocess
import sys
from typing import Sequence


def executar_repetido(comando: Sequence[str], repeticoes: int = 3, timeout: float | None = None) -> dict[str, object]:
    if not comando:
        raise ValueError("comando vazio")
    if repeticoes < 2:
        raise ValueError("repeticoes deve ser pelo menos 2")
    execucoes = []
    for indice in range(repeticoes):
        processo = subprocess.run(
            list(comando),
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            timeout=timeout,
            check=False,
        )
        execucoes.append(
            {
                "indice": indice,
                "codigo_saida": processo.returncode,
                "stdout_bytes": len(processo.stdout),
                "stderr_bytes": len(processo.stderr),
                "stdout_sha256": hashlib.sha256(processo.stdout).hexdigest(),
                "stderr_sha256": hashlib.sha256(processo.stderr).hexdigest(),
            }
        )
    assinaturas = {
        (e["codigo_saida"], e["stdout_sha256"], e["stderr_sha256"]) for e in execucoes
    }
    return {
        "ok": len(assinaturas) == 1 and execucoes[0]["codigo_saida"] == 0,
        "deterministico": len(assinaturas) == 1,
        "comando": list(comando),
        "execucoes": execucoes,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repeticoes", type=int, default=3)
    parser.add_argument("--timeout", type=float, default=None)
    parser.add_argument("comando", nargs=argparse.REMAINDER)
    args = parser.parse_args()
    comando = args.comando[1:] if args.comando[:1] == ["--"] else args.comando
    try:
        resultado = executar_repetido(comando, args.repeticoes, args.timeout)
    except (OSError, ValueError, subprocess.TimeoutExpired) as erro:
        print(f"erro: {erro}", file=sys.stderr)
        return 2
    print(json.dumps(resultado, ensure_ascii=False, indent=2, sort_keys=True))
    return 0 if resultado["ok"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
