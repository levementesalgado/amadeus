#!/usr/bin/env python3
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from ordem4_braco_limpo import (  # noqa: E402
    FINALISTA,
    eh_near_duplicate,
    hash_selecao,
    normalizar,
    shingles,
    similaridade,
)


def main() -> int:
    assert normalizar("São Paulo (município)") == "sao paulo municipio"
    assert hash_selecao("1", "a") == hash_selecao("1", "a")
    assert hash_selecao("1", "a") != hash_selecao("2", "a")
    palavras = [f"w{i}" for i in range(30)]
    a = shingles(palavras)
    b = shingles(palavras[:20])
    jaccard, contencao = similaridade(a, b)
    assert contencao == 1.0
    assert eh_near_duplicate(jaccard, contencao)
    assert not eh_near_duplicate(0.49, 0.69)
    assert FINALISTA["support"] == 100.0
    assert FINALISTA["poda"] == 0.9999
    assert FINALISTA["escala"] == [1.0, 2.0, 2.0]
    print("ordem4: testes ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
