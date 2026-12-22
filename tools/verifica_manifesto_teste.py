#!/usr/bin/env python3
"""Teste sintetico de tools/verifica_manifesto.py, somente biblioteca padrao.

Cria uma fixture pequena em diretorio temporario com um arquivo, um
diretorio de shards, um corpus-manifest minimo e uma lista de split,
roda o verificador como subprocesso e confere tres coisas: fixture
integra passa, arquivo adulterado falha e shard extra falha.

Uso: python3 tools/verifica_manifesto_teste.py
"""

from __future__ import annotations

import hashlib
import json
import subprocess
import sys
import tempfile
from pathlib import Path


def sha(dados: bytes) -> str:
    return hashlib.sha256(dados).hexdigest()


def escrever(caminho: Path, dados: bytes) -> None:
    caminho.parent.mkdir(parents=True, exist_ok=True)
    caminho.write_bytes(dados)


def montar_fixture(base: Path) -> Path:
    repo = base / "repo"
    raiz = base / "raiz"

    gguf = b"gguf sintetico\n"
    escrever(raiz / "training" / "modelo.gguf", gguf)

    shards = {"00000.cuboshard": b"shard zero\n", "sentence_00000.cuboshard": b"frase\n"}
    entradas = []
    for nome in sorted(shards):
        escrever(raiz / "training" / "spills" / "vX" / nome, shards[nome])
        entradas.append((nome, len(shards[nome]), sha(shards[nome])))
    lista_shards = "# fixture\n" + "".join(
        f"{nome}\t{tamanho}\t{digest}\n" for nome, tamanho, digest in entradas
    )
    escrever(repo / "docs" / "manifesto-artefatos" / "shards-vX.tsv",
             lista_shards.encode("utf-8"))
    hash_dir = sha("".join(
        f"{nome}\t{tamanho}\t{digest}\n" for nome, tamanho, digest in entradas
    ).encode("utf-8"))

    docs = {"ptwiki_0000_a.txt": b"texto wiki\n", "narrative/0000_b.txt": b"texto narrativo\n"}
    escrever(raiz / "training" / "mistura_v7" / "ptwiki_0000_a.txt", docs["ptwiki_0000_a.txt"])
    escrever(raiz / "training" / "narrative_carolina" / "0000_b.txt", docs["narrative/0000_b.txt"])
    corpus_manifest = {
        "files": [
            {"name": nome, "source": "/origem/qualquer/" + nome,
             "bytes": len(dados), "sha256": sha(dados)}
            for nome, dados in docs.items()
        ]
    }
    corpus_bytes = (json.dumps(corpus_manifest) + "\n").encode("utf-8")
    escrever(raiz / "training" / "corpus-manifest.json", corpus_bytes)
    resumo_corpus = sha("".join(
        f"{e['name']}\0{e['bytes']}\0{e['sha256']}\n"
        for e in sorted(corpus_manifest["files"], key=lambda x: x["name"])
    ).encode("utf-8"))

    secoes = {"wiki_treino": ["ptwiki_0000_a"], "wiki_held_out": []}
    split_texto = "# fixture\n" + "".join(
        f"# secao: {nome}\n" + "".join(f"{n}\n" for n in nomes)
        for nome, nomes in secoes.items()
    )
    escrever(repo / "docs" / "manifesto-artefatos" / "split.txt",
             split_texto.encode("utf-8"))

    manifesto = {
        "schema_version": 1,
        "artefatos": [
            {"id": "modelo_gguf", "tipo": "arquivo",
             "caminho_logico": "training/modelo.gguf",
             "tamanho_bytes": len(gguf), "sha256": sha(gguf)},
            {"id": "modelo_shards", "tipo": "diretorio",
             "caminho_logico": "training/spills/vX",
             "arquivos": len(entradas),
             "tamanho_total_bytes": sum(e[1] for e in entradas),
             "sha256_diretorio": hash_dir,
             "lista_hashes": {
                 "caminho_no_repo": "docs/manifesto-artefatos/shards-vX.tsv",
                 "tamanho_bytes": len(lista_shards.encode("utf-8")),
                 "sha256": sha(lista_shards.encode("utf-8")),
             }},
            {"id": "corpus_manifest", "tipo": "arquivo",
             "caminho_logico": "training/corpus-manifest.json",
             "tamanho_bytes": len(corpus_bytes), "sha256": sha(corpus_bytes)},
        ],
        "corpus": {
            "layout_local": {"mistura_dir": "training/mistura_v7",
                             "narrativa_dir": "training/narrative_carolina"},
            "corpus_manifest": {
                "caminho_logico": "training/corpus-manifest.json",
                "entradas": len(docs),
                "bytes_total": sum(len(d) for d in docs.values()),
                "resumo_entradas_sha256": resumo_corpus,
            },
            "split": {
                "secoes": {
                    nome: {"arquivos": len(nomes),
                           "sha256_nomes": sha("".join(f"{n}\n" for n in nomes).encode("utf-8"))}
                    for nome, nomes in secoes.items()
                },
                "lista_no_repo": {
                    "caminho_no_repo": "docs/manifesto-artefatos/split.txt",
                    "tamanho_bytes": len(split_texto.encode("utf-8")),
                    "sha256": sha(split_texto.encode("utf-8")),
                },
            },
        },
    }
    caminho_manifesto = repo / "docs" / "MANIFESTO.json"
    escrever(caminho_manifesto, (json.dumps(manifesto) + "\n").encode("utf-8"))
    return caminho_manifesto


def rodar(manifesto: Path, raiz: Path) -> subprocess.CompletedProcess[str]:
    verificador = Path(__file__).with_name("verifica_manifesto.py")
    return subprocess.run(
        [sys.executable, str(verificador),
         "--manifesto", str(manifesto), "--raiz", str(raiz)],
        capture_output=True, text=True,
    )


def main() -> int:
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        manifesto = montar_fixture(base)
        raiz = base / "raiz"

        integro = rodar(manifesto, raiz)
        assert integro.returncode == 0, integro.stdout + integro.stderr
        print("fixture integra: ok")

        alvo = raiz / "training" / "modelo.gguf"
        original = alvo.read_bytes()
        alvo.write_bytes(b"gguf adulterado\n")
        adulterado = rodar(manifesto, raiz)
        assert adulterado.returncode != 0, "adulteracao deveria falhar"
        assert "modelo_gguf" in adulterado.stderr, adulterado.stderr
        alvo.write_bytes(original)
        print("arquivo adulterado: falha detectada")

        extra = raiz / "training" / "spills" / "vX" / "99999.cuboshard"
        extra.write_bytes(b"extra\n")
        com_extra = rodar(manifesto, raiz)
        assert com_extra.returncode != 0, "shard extra deveria falhar"
        assert "modelo_shards" in com_extra.stderr, com_extra.stderr
        extra.unlink()
        print("shard extra: falha detectada")

        documento = raiz / "training" / "mistura_v7" / "ptwiki_0000_a.txt"
        documento.write_bytes(b"outro texto\n")
        corpus_ruim = rodar(manifesto, raiz)
        assert corpus_ruim.returncode != 0, "documento de corpus adulterado deveria falhar"
        print("documento de corpus adulterado: falha detectada")

    print("teste sintetico do verificador: ok")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
