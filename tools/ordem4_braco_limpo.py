#!/usr/bin/env python3
"""Orquestrador reproduzivel da Ordem 4 do AMADEUS.

Seleciona braco limpo do dump ptwiki sem sobreposicao verificavel com o
corpus regenerado, analisa caches v3 e reusa guardas da Ordem 3.
Somente biblioteca padrao, exceto lxml opcional para streaming do dump.
"""

from __future__ import annotations

import argparse
import bz2
import html
import subprocess
import hashlib
import heapq
import json
import random
import re
import sys
import unicodedata
from collections import Counter, defaultdict
from pathlib import Path
from typing import Iterable, Mapping, Sequence

RAIZ = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(RAIZ / "tools"))
from avaliacao import holm  # noqa: E402
from ordem1_varredura import recusar_cego, sha256_arquivo  # noqa: E402
from ordem3_confirmacao import (  # noqa: E402
    equivalencia as equivalencia_ordem3,
    gerar as gerar_ordem3,
    iter_cache,
    lambdas_escaladas,
    media,
    metricas_token,
    novo_agregado,
    resumo_agregado,
    somar_agregado,
)
from resample_dump import is_low_textual, limpar  # noqa: E402

SEED_SELECAO = 20261224
SEED_BOOTSTRAP = 20261224
POOL = 3000
ALVO = 144
FINALISTA = {
    "nome": "s100_p0.9999_w0.1_l1-2-2",
    "support": 100.0,
    "poda": 0.9999,
    "peso": 0.10,
    "escala": [1.0, 2.0, 2.0],
}


def normalizar(texto: str) -> str:
    decomposto = unicodedata.normalize("NFKD", texto)
    sem_acentos = "".join(c for c in decomposto if not unicodedata.combining(c))
    palavras = re.findall(r"[a-z0-9]+", sem_acentos.lower())
    return " ".join(palavras)


def palavras_normalizadas(texto: str) -> list[str]:
    return normalizar(texto).split()


def shingles(palavras: Sequence[str], n: int = 8) -> set[int]:
    if not palavras:
        return set()
    if len(palavras) < n:
        trechos = [" ".join(palavras)]
    else:
        trechos = (" ".join(palavras[i : i + n]) for i in range(len(palavras) - n + 1))
    return {
        int.from_bytes(hashlib.blake2b(t.encode("utf-8"), digest_size=8).digest(), "little")
        for t in trechos
    }


def similaridade(a: set[int], b: set[int]) -> tuple[float, float]:
    if not a or not b:
        return 0.0, 0.0
    inter = len(a & b)
    return inter / len(a | b), inter / min(len(a), len(b))


def eh_near_duplicate(jaccard: float, contencao: float) -> bool:
    return jaccard >= 0.50 or contencao >= 0.70


class IndiceCorpus:
    def __init__(self, manifesto: Path):
        dados = json.loads(manifesto.read_text(encoding="utf-8"))
        self.documentos: list[dict] = []
        self.titulos: set[str] = set()
        self.hashes_texto: set[str] = set()
        self.tamanhos: list[int] = []
        # shingle -> doc+1; colisoes entre documentos vao para overflow.
        self.primeiro: dict[int, int] = {}
        self.overflow: dict[int, list[int]] = {}
        for indice, item in enumerate(dados["files"]):
            caminho = Path(item["source"])
            texto = caminho.read_text(encoding="utf-8", errors="ignore")
            linhas = texto.splitlines()
            if linhas and linhas[0].startswith("# "):
                titulo = linhas[0][2:].strip()
                self.titulos.add(normalizar(titulo))
                texto_sem_titulo = "\n".join(linhas[1:])
            else:
                texto_sem_titulo = texto
            if item["name"].startswith("ptwiki_"):
                bruto = re.sub(r"^ptwiki_\d+_", "", Path(item["name"]).stem)
                self.titulos.add(normalizar(bruto.replace("_", " ")))
            palavras = palavras_normalizadas(texto_sem_titulo)
            self.hashes_texto.add(
                hashlib.sha256(" ".join(palavras).encode("utf-8")).hexdigest()
            )
            conjunto = shingles(palavras)
            self.tamanhos.append(len(conjunto))
            self.documentos.append(
                {"nome": item["name"], "sha256": item["sha256"], "shingles": len(conjunto)}
            )
            for shingle in conjunto:
                anterior = self.primeiro.get(shingle)
                if anterior is None:
                    self.primeiro[shingle] = indice + 1
                elif anterior != indice + 1:
                    lista = self.overflow.setdefault(shingle, [anterior - 1])
                    if indice not in lista:
                        lista.append(indice)

    def pior_similaridade(self, conjunto: set[int]) -> dict:
        contagens: Counter[int] = Counter()
        for shingle in conjunto:
            primeiro = self.primeiro.get(shingle)
            if primeiro is not None:
                contagens[primeiro - 1] += 1
            for indice in self.overflow.get(shingle, ()):  # inclui o primeiro
                if indice != (primeiro - 1 if primeiro is not None else -1):
                    contagens[indice] += 1
        pior = {"jaccard": 0.0, "contencao": 0.0, "documento": None}
        for indice, inter in contagens.items():
            tamanho = self.tamanhos[indice]
            jaccard = inter / (len(conjunto) + tamanho - inter) if conjunto and tamanho else 0.0
            contencao = inter / min(len(conjunto), tamanho) if conjunto and tamanho else 0.0
            if (jaccard, contencao) > (pior["jaccard"], pior["contencao"]):
                pior = {
                    "jaccard": jaccard,
                    "contencao": contencao,
                    "documento": self.documentos[indice]["nome"],
                }
        return pior


def hash_selecao(page_id: str, titulo_normalizado: str) -> str:
    return hashlib.sha256(
        f"{SEED_SELECAO}\0{page_id}\0{titulo_normalizado}".encode("utf-8")
    ).hexdigest()


def iter_paginas(dump: Path):
    """Streaming rapido por bytes; campos conferidos contra XML nos testes.

    O dump MediaWiki tem um elemento page por artigo, sem page aninhado.
    Texto so e decodificado e desescapado para candidatos que passam
    namespace, redirect, titulo e hash do pool.
    """
    processo = None
    fluxo = None
    try:
        import indexed_bzip2

        fluxo = indexed_bzip2.open(str(dump), parallelization=4)
    except ImportError:
        processo = subprocess.Popen(
            ["bzip2", "-dc", str(dump)], stdout=subprocess.PIPE, stderr=subprocess.PIPE
        )
        assert processo.stdout is not None
        fluxo = processo.stdout
    resto = b""
    padrao_titulo = re.compile(rb"<title>(.*?)</title>", re.S)
    padrao_ns = re.compile(rb"<ns>(.*?)</ns>")
    padrao_id = re.compile(rb"<id>(\d+)</id>")
    padrao_texto = re.compile(rb"<text[^>]*>(.*?)</text>", re.S)
    try:
        while True:
            bloco = fluxo.read(1 << 22)
            if not bloco:
                break
            dados = resto + bloco
            partes = dados.split(b"</page>")
            resto = partes.pop()
            for parte in partes:
                inicio = parte.rfind(b"<page>")
                if inicio < 0:
                    continue
                pagina = parte[inicio:]
                cabecalho = pagina.split(b"<revision>", 1)[0]
                titulo_m = padrao_titulo.search(cabecalho)
                ns_m = padrao_ns.search(cabecalho)
                ids_cabecalho = padrao_id.findall(cabecalho)
                revisao = pagina[len(cabecalho):]
                ids_revisao = padrao_id.findall(revisao[:500])
                ids = ids_cabecalho + ids_revisao
                yield {
                    "titulo": html.unescape(titulo_m.group(1).decode("utf-8", "ignore")) if titulo_m else "",
                    "ns": ns_m.group(1).decode("ascii", "ignore") if ns_m else "",
                    "page_id": ids[0].decode("ascii") if ids else "",
                    "revision_id": ids[1].decode("ascii") if len(ids) > 1 else "",
                    "redirect": b"<redirect" in cabecalho,
                    "pagina_bytes": pagina,
                }
    finally:
        fluxo.close()
        if processo is not None:
            processo.wait()
            if processo.returncode not in (0, -13):
                erro = processo.stderr.read().decode("utf-8", "ignore") if processo.stderr else ""
                raise OSError(f"bzip2 falhou: {processo.returncode} {erro[:500]}")


def selecionar(args: argparse.Namespace) -> int:
    recusar_cego(args.dump, args.manifesto, args.saida_dir)
    indice = IndiceCorpus(args.manifesto)
    contadores = Counter()
    # Heap maximo por hash usando inteiro negativo.
    pool: list[tuple[int, str, dict]] = []
    limiar: int | None = None
    for pagina in iter_paginas(args.dump):
        contadores["escaneadas"] += 1
        if pagina["ns"] != "0":
            contadores["fora_namespace0"] += 1
            continue
        if pagina["redirect"]:
            contadores["redirect"] += 1
            continue
        titulo_norm = normalizar(pagina["titulo"])
        if titulo_norm in indice.titulos:
            contadores["titulo_excluido"] += 1
            continue
        chave = hash_selecao(pagina["page_id"], titulo_norm)
        valor = int(chave, 16)
        if limiar is not None and valor >= limiar:
            contadores["hash_fora_pool"] += 1
            continue
        contadores["limpadas"] += 1
        texto_m = re.search(rb"<text[^>]*>(.*?)</text>", pagina["pagina_bytes"], re.S)
        bruto = texto_m.group(1) if texto_m else b""
        limpo = limpar(html.unescape(bruto.decode("utf-8", "ignore")))
        if is_low_textual(limpo):
            contadores["baixo_textual"] += 1
            continue
        contadores["elegiveis_vistos"] += 1
        candidato = {
            "titulo": pagina["titulo"],
            "titulo_normalizado": titulo_norm,
            "page_id": pagina["page_id"],
            "revision_id": pagina["revision_id"],
            "hash_selecao": chave,
            "texto_limpo": limpo,
        }
        if len(pool) < POOL:
            heapq.heappush(pool, (-valor, chave, candidato))
        else:
            heapq.heapreplace(pool, (-valor, chave, candidato))
        if len(pool) == POOL:
            limiar = -pool[0][0]
        if contadores["escaneadas"] % 500000 == 0:
            print(
                json.dumps(
                    {"escaneadas": contadores["escaneadas"], "pool": len(pool)},
                    sort_keys=True,
                ),
                flush=True,
            )

    candidatos = sorted((item[2] for item in pool), key=lambda c: c["hash_selecao"])
    selecionados: list[dict] = []
    conjuntos_selecionados: list[set[int]] = []
    rejeicoes: list[dict] = []
    for candidato in candidatos:
        if len(selecionados) >= ALVO:
            break
        palavras = palavras_normalizadas(candidato["texto_limpo"])
        hash_texto = hashlib.sha256(" ".join(palavras).encode("utf-8")).hexdigest()
        base = {
            "titulo": candidato["titulo"],
            "page_id": candidato["page_id"],
            "revision_id": candidato["revision_id"],
            "hash_selecao": candidato["hash_selecao"],
            "hash_texto_normalizado": hash_texto,
        }
        if hash_texto in indice.hashes_texto:
            rejeicoes.append({**base, "motivo": "hash_exato_corpus"})
            continue
        conjunto = shingles(palavras)
        pior_corpus = indice.pior_similaridade(conjunto)
        if eh_near_duplicate(pior_corpus["jaccard"], pior_corpus["contencao"]):
            rejeicoes.append(
                {**base, "motivo": "near_duplicate_corpus", "similaridade": pior_corpus}
            )
            continue
        pior_selecionado = {"jaccard": 0.0, "contencao": 0.0, "documento": None}
        for outro, conjunto_outro in zip(selecionados, conjuntos_selecionados):
            jaccard, contencao = similaridade(conjunto, conjunto_outro)
            if (jaccard, contencao) > (
                pior_selecionado["jaccard"],
                pior_selecionado["contencao"],
            ):
                pior_selecionado = {
                    "jaccard": jaccard,
                    "contencao": contencao,
                    "documento": outro["titulo"],
                }
        if eh_near_duplicate(pior_selecionado["jaccard"], pior_selecionado["contencao"]):
            rejeicoes.append(
                {
                    **base,
                    "motivo": "near_duplicate_selecionado",
                    "similaridade": pior_selecionado,
                }
            )
            continue
        ordem = len(selecionados)
        nome = f"ordem4_{ordem:04d}_{candidato['page_id']}"
        conteudo = f"# {candidato['titulo']}\n\n{candidato['texto_limpo']}\n"
        selecionados.append(
            {
                **base,
                "arquivo": f"{nome}.txt",
                "bytes": len(conteudo.encode("utf-8")),
                "sha256_arquivo": hashlib.sha256(conteudo.encode("utf-8")).hexdigest(),
                "palavras_limpo": len(palavras),
                "shingles": len(conjunto),
                "pior_similaridade_corpus": pior_corpus,
                "pior_similaridade_selecionado": pior_selecionado,
                "_conteudo": conteudo,
            }
        )
        conjuntos_selecionados.append(conjunto)

    args.saida_dir.mkdir(parents=True, exist_ok=True)
    dir_artigos = args.saida_dir / "artigos"
    dir_artigos.mkdir(exist_ok=True)
    for item in selecionados:
        (dir_artigos / item["arquivo"]).write_text(item.pop("_conteudo"), encoding="utf-8")
    (args.saida_dir / "artigos.txt").write_text(
        "\n".join(Path(item["arquivo"]).stem for item in selecionados) + "\n",
        encoding="utf-8",
    )
    saida = {
        "seed_selecao": SEED_SELECAO,
        "pool_alvo": POOL,
        "pool_obtido": len(candidatos),
        "artigos_alvo": ALVO,
        "artigos_selecionados": len(selecionados),
        "contadores_dump": dict(contadores),
        "corpus_documentos": len(indice.documentos),
        "corpus_titulos_normalizados": len(indice.titulos),
        "dump_sha256": sha256_arquivo(args.dump),
        "manifesto_sha256": sha256_arquivo(args.manifesto),
        "rejeicoes_aceitacao": rejeicoes,
        "artigos": selecionados,
    }
    (args.saida_dir / "selecao.json").write_text(
        json.dumps(saida, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    (args.saida_dir / "finalista.json").write_text(
        json.dumps(FINALISTA, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(
        json.dumps(
            {
                "selecionados": len(selecionados),
                "rejeicoes": len(rejeicoes),
                "contadores": dict(contadores),
            },
            sort_keys=True,
        )
    )
    return 0 if len(selecionados) == ALVO else 3


def bootstrap(deltas: Sequence[float]) -> dict:
    rng = random.Random(SEED_BOOTSTRAP)
    n = len(deltas)
    medias = sorted(sum(deltas[rng.randrange(n)] for _ in range(n)) / n for _ in range(10000))
    observado = media(deltas)
    if observado <= 0:
        p = sum(1 for m in medias if m >= 0) / len(medias)
    else:
        p = sum(1 for m in medias if m <= 0) / len(medias)
    return {
        "delta": observado,
        "ic95": [medias[int(0.025 * len(medias))], medias[int(0.975 * len(medias))]],
        "p_bootstrap": p,
        "artigos": n,
    }


def comparacao(atual: Mapping, referencia: Mapping) -> dict:
    nomes = sorted(set(atual["por_artigo"]) & set(referencia["por_artigo"]))
    deltas, deltas_legado = [], []
    for nome in nomes:
        a, b = atual["por_artigo"][nome], referencia["por_artigo"][nome]
        deltas.append(a[0] / a[2] - b[0] / b[2])
        deltas_legado.append(a[1] / a[2] - b[1] / b[2])
    return {"nll": bootstrap(deltas), "nll_legado": bootstrap(deltas_legado)}


def analisar_modelo(caminho: Path, caminho_cons: Path) -> dict:
    iter_original = iter_cache(caminho)
    tipo, metadata = next(iter_original)
    iter_cons = iter_cache(caminho_cons)
    tipo_cons, metadata_cons = next(iter_cons)
    if tipo != "metadata" or tipo_cons != "metadata":
        raise ValueError("cache sem metadata inicial")
    agregados = {
        nome: novo_agregado()
        for nome in ["baseline", "soma", "soma_e_trunca", "consolidado_e_trunca", "finalista"]
    }
    lambdas = lambdas_escaladas(metadata, (1.0, 1.0, 1.0))
    lambdas_cons = lambdas_escaladas(metadata_cons, (1.0, 1.0, 1.0))
    lambdas_finalista = lambdas_escaladas(metadata, FINALISTA["escala"])
    tokens = 0
    fim, artigos = {}, []
    while True:
        item = next(iter_original, None)
        if item is None:
            break
        if item[0] == "fim":
            fim, artigos = item[1], item[2]
            break
        registro = item[1]
        item_cons = next(iter_cons, None)
        if item_cons is None or item_cons[0] != "token":
            raise ValueError("cache consolidado desalinhado")
        registro_cons = item_cons[1]
        if registro_cons["artigo"] != registro["artigo"]:
            raise ValueError("cache consolidado com artigo divergente")
        tokens += 1
        artigo = registro["artigo"]
        definicoes = {
            "baseline": (metadata, registro, False, False, {}),
            "soma": (metadata, registro, True, False, {}),
            "soma_e_trunca": (metadata, registro, True, True, {}),
            "consolidado_e_trunca": (metadata_cons, registro_cons, False, True, {}),
            "finalista": (
                metadata,
                registro,
                True,
                True,
                {
                    "peso": FINALISTA["peso"],
                    "support": FINALISTA["support"],
                    "poda": FINALISTA["poda"],
                    "lambdas": lambdas_finalista,
                },
            ),
        }
        for nome, (meta, reg, somado, trunca, kwargs) in definicoes.items():
            if "lambdas" not in kwargs:
                kwargs = {**kwargs, "lambdas": lambdas_cons if meta is metadata_cons else lambdas}
            somar_agregado(
                agregados[nome],
                artigo,
                metricas_token(meta, reg, somado=somado, trunca=trunca, **kwargs),
            )
    primarias = {
        "soma_contra_baseline": comparacao(agregados["soma"], agregados["baseline"]),
        "soma_trunca_contra_soma": comparacao(agregados["soma_e_trunca"], agregados["soma"]),
        "finalista_contra_soma_trunca": comparacao(
            agregados["finalista"], agregados["soma_e_trunca"]
        ),
    }
    ajustados = holm({k: v["nll"]["p_bootstrap"] for k, v in primarias.items()})
    for nome, valor in ajustados.items():
        primarias[nome]["nll"]["holm"] = valor
    return {
        "artigos": len(artigos),
        "tokens": tokens,
        "fim_cache": fim,
        "resumo_condicoes": {n: resumo_agregado(a) for n, a in agregados.items()},
        "primarias": primarias,
        "equivalencia_consolidado": comparacao(
            agregados["consolidado_e_trunca"], agregados["soma_e_trunca"]
        ),
        "finalista": FINALISTA,
    }


def analisar(args: argparse.Namespace) -> int:
    saida = {
        modelo: analisar_modelo(
            getattr(args, f"cache_{modelo}"), getattr(args, f"cache_consolidado_{modelo}")
        )
        for modelo in ["v11", "v12"]
    }
    args.saida_json.parent.mkdir(parents=True, exist_ok=True)
    args.saida_json.write_text(
        json.dumps(saida, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    linhas = ["# Analise Ordem 4", ""]
    for modelo, dados in saida.items():
        linhas.append(f"## {modelo}")
        for nome, resumo in dados["resumo_condicoes"].items():
            linhas.append(f"- {nome}: NLL token {resumo['nll_token']:.6f}")
        for nome, comp in dados["primarias"].items():
            linhas.append(
                f"- {nome}: delta {comp['nll']['delta']:.6f}, IC95 {comp['nll']['ic95']}, Holm {comp['nll']['holm']}"
            )
        comp = dados["equivalencia_consolidado"]
        linhas.append(f"- consolidado_e_trunca contra soma_e_trunca: delta {comp['nll']['delta']:.6f}")
    args.saida_md.write_text("\n".join(linhas) + "\n", encoding="utf-8")
    print(json.dumps({"modelos": list(saida)}, sort_keys=True))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="comando", required=True)
    p = sub.add_parser("selecionar")
    p.add_argument("--dump", type=Path, required=True)
    p.add_argument("--manifesto", type=Path, required=True)
    p.add_argument("--saida-dir", type=Path, required=True)
    p.set_defaults(func=selecionar)
    p = sub.add_parser("analisar-cache")
    for modelo in ["v11", "v12"]:
        p.add_argument(f"--cache-{modelo}", type=Path, required=True)
        p.add_argument(f"--cache-consolidado-{modelo}", type=Path, required=True)
    p.add_argument("--saida-json", type=Path, required=True)
    p.add_argument("--saida-md", type=Path, required=True)
    p.set_defaults(func=analisar)
    # Guardas identicas as da Ordem 3, com finalista pre-declarada.
    p = sub.add_parser("gerar")
    p.add_argument("--bin", type=Path, required=True)
    for modelo in ["v11", "v12"]:
        p.add_argument(f"--modelo-{modelo}", type=Path, required=True)
        p.add_argument(f"--shards-{modelo}", type=Path, required=True)
        p.add_argument(f"--consolidado-{modelo}", type=Path, required=True)
    p.add_argument("--finalista-json", type=Path, required=True)
    p.add_argument("--saida-jsonl", type=Path, required=True)
    p.add_argument("--resumo-json", type=Path, required=True)
    p.add_argument("--retomar", action="store_true")
    p.add_argument("--trabalhadores", type=int, default=1)
    p.set_defaults(func=gerar_ordem3)
    p = sub.add_parser("equivalencia")
    p.add_argument("--bin", type=Path, required=True)
    p.add_argument("--bin-base", type=Path, required=True)
    p.add_argument("--modelo", type=Path, required=True)
    p.add_argument("--shards", type=Path, required=True)
    p.add_argument("--saida-json", type=Path, required=True)
    p.add_argument("--trabalhadores", type=int, default=1)
    p.add_argument("--modos", default="")
    p.add_argument("--flag-branch", action="append", default=[])
    p.add_argument("--retomar", action="store_true")
    p.set_defaults(func=equivalencia_ordem3)
    args = parser.parse_args()
    if getattr(args, "trabalhadores", 1) < 1:
        parser.error("--trabalhadores deve ser positivo")
    try:
        return int(args.func(args))
    except (OSError, ValueError, KeyError, json.JSONDecodeError) as erro:
        print(f"erro: {erro}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    raise SystemExit(main())
