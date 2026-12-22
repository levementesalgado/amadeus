#!/usr/bin/env python3
"""Verifica um manifesto de artefatos do AMADEUS contra um diretorio local.

Somente biblioteca padrao. Nao escreve nada: apenas le arquivos e compara
tamanho e SHA-256 com o manifesto versionado.

Uso:
    python3 tools/verifica_manifesto.py \
        --manifesto docs/MANIFESTO_ARTEFATOS_REGENERADOS.json \
        --raiz /caminho/que/contem/training

A raiz e o diretorio que contem os caminhos logicos do manifesto, por
exemplo training/wikipedia_v11.gguf. As listas auxiliares versionadas
(hashes de shards e split) sao resolvidas a partir da raiz do repositorio,
inferida como o pai do diretorio docs do manifesto, ou com --repo.

Algoritmo do hash de diretorio, versao 1:
para cada arquivo regular do diretorio, ordenado pelo nome relativo em
ordem lexicografica de pontos de codigo Unicode, alimenta o SHA-256 com
a linha UTF-8 "nome_relativo<TAB>tamanho_bytes<TAB>sha256_hex<LF>".
Subdiretorios nao sao permitidos nesta versao: se existirem, a
verificacao falha em vez de ignorar conteudo.

Algoritmo do resumo de entradas do corpus-manifest, versao 1:
para cada entrada de files, ordenada por name, alimenta o SHA-256 com
"name<NUL>bytes<NUL>sha256<LF>" em UTF-8.

Algoritmo do resumo de uma secao do split, versao 1:
SHA-256 dos nomes da secao, na ordem da lista, um por linha, com LF
final, em UTF-8. Secao vazia resume a cadeia vazia.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path


def sha256_arquivo(caminho: Path) -> str:
    h = hashlib.sha256()
    with caminho.open("rb") as f:
        for bloco in iter(lambda: f.read(1024 * 1024), b""):
            h.update(bloco)
    return h.hexdigest()


def resumo_linhas(linhas: list[str]) -> str:
    h = hashlib.sha256()
    for linha in linhas:
        h.update(linha.encode("utf-8"))
    return h.hexdigest()


class Verificador:
    def __init__(self, manifesto: dict, raiz: Path, repo: Path) -> None:
        self.manifesto = manifesto
        self.raiz = raiz
        self.repo = repo
        self.erros: list[str] = []
        self.ok: list[str] = []

    def falha(self, mensagem: str) -> None:
        self.erros.append(mensagem)

    def confere_arquivo(self, rotulo: str, caminho: Path, tamanho: int, sha: str) -> bool:
        if not caminho.is_file():
            self.falha(f"{rotulo}: ausente em {caminho}")
            return False
        real_tamanho = caminho.stat().st_size
        if real_tamanho != tamanho:
            self.falha(f"{rotulo}: tamanho {real_tamanho} != manifesto {tamanho}")
            return False
        real_sha = sha256_arquivo(caminho)
        if real_sha != sha:
            self.falha(f"{rotulo}: sha256 {real_sha} != manifesto {sha}")
            return False
        self.ok.append(f"{rotulo}: ok ({tamanho} bytes)")
        return True

    def confere_lista_shards(self, rotulo: str, lista: dict) -> list[tuple[str, int, str]] | None:
        caminho = self.repo / lista["caminho_no_repo"]
        if not self.confere_arquivo(
            f"{rotulo} lista de hashes", caminho, lista["tamanho_bytes"], lista["sha256"]
        ):
            return None
        entradas: list[tuple[str, int, str]] = []
        for numero, linha in enumerate(caminho.read_text(encoding="utf-8").splitlines(), 1):
            if not linha.strip() or linha.startswith("#"):
                continue
            partes = linha.split("\t")
            if len(partes) != 3:
                self.falha(f"{rotulo} lista linha {numero}: esperado nome, tamanho e sha256")
                return None
            nome, tamanho, sha = partes
            entradas.append((nome, int(tamanho), sha))
        if [e[0] for e in entradas] != sorted(e[0] for e in entradas):
            self.falha(f"{rotulo} lista: nomes fora de ordem lexicografica")
            return None
        return entradas

    def confere_diretorio(self, artefato: dict) -> None:
        rotulo = artefato["id"]
        diretorio = self.raiz / artefato["caminho_logico"]
        if not diretorio.is_dir():
            self.falha(f"{rotulo}: diretorio ausente em {diretorio}")
            return
        subdirs = sorted(p.name for p in diretorio.iterdir() if p.is_dir())
        if subdirs:
            self.falha(f"{rotulo}: subdiretorios nao previstos na versao 1: {subdirs}")
            return
        reais: list[tuple[str, int, str]] = []
        for caminho in sorted(diretorio.iterdir(), key=lambda p: p.name):
            if caminho.is_file():
                reais.append((caminho.name, caminho.stat().st_size, sha256_arquivo(caminho)))
        if len(reais) != artefato["arquivos"]:
            self.falha(f"{rotulo}: {len(reais)} arquivos != manifesto {artefato['arquivos']}")
        total = sum(e[1] for e in reais)
        if total != artefato["tamanho_total_bytes"]:
            self.falha(f"{rotulo}: total {total} != manifesto {artefato['tamanho_total_bytes']}")
        resumo = resumo_linhas([f"{nome}\t{tamanho}\t{sha}\n" for nome, tamanho, sha in reais])
        if resumo != artefato["sha256_diretorio"]:
            self.falha(f"{rotulo}: sha256 de diretorio {resumo} != manifesto {artefato['sha256_diretorio']}")
        lista = artefato.get("lista_hashes")
        if lista:
            esperadas = self.confere_lista_shards(rotulo, lista)
            if esperadas is not None and esperadas != reais:
                self.falha(f"{rotulo}: conteudo difere da lista de hashes versionada")
        if not any(e.startswith(f"{rotulo}:") for e in self.erros):
            self.ok.append(f"{rotulo}: ok ({len(reais)} arquivos, {total} bytes)")

    def confere_corpus_manifest(self) -> None:
        corpus = self.manifesto.get("corpus", {})
        info = corpus.get("corpus_manifest")
        if not info:
            return
        caminho = self.raiz / info["caminho_logico"]
        if not caminho.is_file():
            self.falha(f"corpus-manifest: ausente em {caminho}")
            return
        dados = json.loads(caminho.read_text(encoding="utf-8"))
        entradas = dados.get("files", [])
        if len(entradas) != info["entradas"]:
            self.falha(f"corpus-manifest: {len(entradas)} entradas != manifesto {info['entradas']}")
        total = sum(e["bytes"] for e in entradas)
        if total != info["bytes_total"]:
            self.falha(f"corpus-manifest: bytes {total} != manifesto {info['bytes_total']}")
        resumo = resumo_linhas(
            [
                f"{e['name']}\0{e['bytes']}\0{e['sha256']}\n"
                for e in sorted(entradas, key=lambda x: x["name"])
            ]
        )
        if resumo != info["resumo_entradas_sha256"]:
            self.falha("corpus-manifest: resumo de entradas difere do manifesto")
            return
        self.ok.append(f"corpus-manifest: ok ({len(entradas)} entradas, {total} bytes)")

        # Confere o conteudo de cada documento no layout local esperado.
        # Nome de mistura fica em training/mistura_v7; narrativa, em
        # training/narrative_carolina sem o prefixo narrative/.
        layout = corpus.get("layout_local", {})
        mistura = layout.get("mistura_dir", "training/mistura_v7")
        narrativa = layout.get("narrativa_dir", "training/narrative_carolina")
        ruins = 0
        for entrada in entradas:
            nome = entrada["name"]
            if nome.startswith("narrative/"):
                caminho_doc = self.raiz / narrativa / nome[len("narrative/"):]
            else:
                caminho_doc = self.raiz / mistura / nome
            if (
                not caminho_doc.is_file()
                or caminho_doc.stat().st_size != entrada["bytes"]
                or sha256_arquivo(caminho_doc) != entrada["sha256"]
            ):
                ruins += 1
                if ruins <= 5:
                    self.falha(f"corpus documento {nome}: ausente ou difere em {caminho_doc}")
        if ruins:
            self.falha(f"corpus: {ruins} documento(s) diferem do corpus-manifest")
        else:
            self.ok.append(f"corpus documentos: ok ({len(entradas)} arquivos)")

    def confere_split(self) -> None:
        split = self.manifesto.get("corpus", {}).get("split")
        if not split:
            return
        lista = split["lista_no_repo"]
        caminho = self.repo / lista["caminho_no_repo"]
        if not self.confere_arquivo(
            "split lista", caminho, lista["tamanho_bytes"], lista["sha256"]
        ):
            return
        secoes: dict[str, list[str]] = {}
        atual: str | None = None
        for linha in caminho.read_text(encoding="utf-8").splitlines():
            if linha.startswith("# secao: "):
                atual = linha[len("# secao: "):].strip()
                secoes[atual] = []
            elif linha.strip() and not linha.startswith("#"):
                if atual is None:
                    self.falha("split lista: nome antes da primeira secao")
                    return
                secoes[atual].append(linha.strip())
        for nome, esperado in split["secoes"].items():
            nomes = secoes.get(nome)
            if nomes is None:
                self.falha(f"split secao {nome}: ausente na lista")
                continue
            if len(nomes) != esperado["arquivos"]:
                self.falha(
                    f"split secao {nome}: {len(nomes)} != manifesto {esperado['arquivos']}"
                )
            resumo = resumo_linhas([f"{n}\n" for n in nomes])
            if resumo != esperado["sha256_nomes"]:
                self.falha(f"split secao {nome}: resumo de nomes difere do manifesto")
            else:
                self.ok.append(f"split secao {nome}: ok ({len(nomes)} nomes)")

    def executar(self) -> int:
        for artefato in self.manifesto.get("artefatos", []):
            if artefato["tipo"] == "arquivo":
                self.confere_arquivo(
                    artefato["id"],
                    self.raiz / artefato["caminho_logico"],
                    artefato["tamanho_bytes"],
                    artefato["sha256"],
                )
            elif artefato["tipo"] == "diretorio":
                self.confere_diretorio(artefato)
            else:
                self.falha(f"{artefato.get('id')}: tipo desconhecido {artefato['tipo']}")
        self.confere_corpus_manifest()
        self.confere_split()
        for linha in self.ok:
            print(f"OK {linha}")
        for linha in self.erros:
            print(f"FALHA {linha}", file=sys.stderr)
        if self.erros:
            print(f"resultado: {len(self.erros)} falha(s)", file=sys.stderr)
            return 1
        print("resultado: manifesto confere")
        return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--manifesto", required=True, type=Path)
    parser.add_argument("--raiz", required=True, type=Path,
                        help="diretorio que contem os caminhos logicos, ex.: contem training/")
    parser.add_argument("--repo", type=Path, default=None,
                        help="raiz do repositorio para listas versionadas")
    args = parser.parse_args(argv)

    manifesto = json.loads(args.manifesto.read_text(encoding="utf-8"))
    if args.repo is not None:
        repo = args.repo
    elif args.manifesto.parent.name == "docs":
        repo = args.manifesto.parent.parent
    else:
        repo = args.manifesto.parent
    return Verificador(manifesto, args.raiz, repo).executar()


if __name__ == "__main__":
    raise SystemExit(main())
