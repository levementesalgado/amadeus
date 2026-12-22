#!/usr/bin/env python3
"""Instrumento de avaliação pré-julgamento do AMADEUS.

Funções puras e CLI somente com biblioteca padrão. Este módulo não gera
texto, não altera o caminho de geração e não conhece o pacote cego.
Ele valida conjuntos versionados, verifica separação de split por artigo,
calcula métricas automáticas simples e resume diferenças pareadas.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import random
import re
import sys
from collections import Counter, defaultdict
from pathlib import Path
from typing import Iterable, Mapping, Sequence

TOKEN_RE = re.compile(r"[A-Za-zÀ-ÖØ-öø-ÿ]+(?:[-'][A-Za-zÀ-ÖØ-öø-ÿ]+)?|\d+(?:[.,]\d+)?|[^\s]")
PALAVRA_RE = re.compile(r"^[A-Za-zÀ-ÖØ-öø-ÿ]+(?:[-'][A-Za-zÀ-ÖØ-öø-ÿ]+)?$")
NUMERO_RE = re.compile(r"^\d+(?:[.,]\d+)?$")
MARKUP_RE = re.compile(r"(<[^>]+>|\{\{[^}]+\}\}|\[\[[^\]]+\]\]|&[a-z]+;)", re.I)
CODIGO_RE = re.compile(r"(\bdef\b|\bclass\b|\bimport\b|::|->|=>|\{|\}|;|\(\)|\bnull\b|\btrue\b|\bfalse\b)")


def tokenizar(texto: str) -> list[str]:
    """Tokenização lexical simples e determinística para métricas de superfície."""
    return [t.lower() for t in TOKEN_RE.findall(texto)]


def palavras(texto: str) -> list[str]:
    return [t for t in tokenizar(texto) if PALAVRA_RE.match(t)]


def ngramas(tokens: Sequence[str], n: int) -> list[tuple[str, ...]]:
    if n <= 0:
        raise ValueError("n deve ser positivo")
    return [tuple(tokens[i : i + n]) for i in range(max(0, len(tokens) - n + 1))]


def distinct_n(texto: str, n: int) -> float:
    grams = ngramas(palavras(texto), n)
    return len(set(grams)) / len(grams) if grams else 0.0


def maior_ngrama_repetido(texto: str, max_n: int = 12) -> int:
    tokens = palavras(texto)
    maior = 0
    for n in range(1, min(max_n, len(tokens)) + 1):
        contagem = Counter(ngramas(tokens, n))
        if contagem and max(contagem.values()) > 1:
            maior = n
    return maior


def taxa_loop(texto: str, n: int = 4) -> float:
    grams = ngramas(palavras(texto), n)
    if not grams:
        return 0.0
    repetidos = sum(c - 1 for c in Counter(grams).values() if c > 1)
    return repetidos / len(grams)


def cobertura_ngramas(
    texto: str,
    treino: Iterable[Sequence[str]],
    heldout: Iterable[Sequence[str]],
    n: int = 2,
) -> dict[str, float | int]:
    """Classifica n-gramas gerados em treino, só held-out ou nenhum.

    Os conjuntos de referência são sequências de tokens já normalizadas ou
    textos tokenizados por esta função quando forem strings.
    """

    def conjunto(fontes: Iterable[Sequence[str] | str]) -> set[tuple[str, ...]]:
        resultado: set[tuple[str, ...]] = set()
        for fonte in fontes:
            tokens = palavras(fonte) if isinstance(fonte, str) else [str(t).lower() for t in fonte]
            resultado.update(ngramas(tokens, n))
        return resultado

    conjunto_treino = conjunto(treino)
    conjunto_heldout = conjunto(heldout)
    gerados = ngramas(palavras(texto), n)
    total = len(gerados)
    em_treino = sum(1 for g in gerados if g in conjunto_treino)
    so_heldout = sum(1 for g in gerados if g not in conjunto_treino and g in conjunto_heldout)
    nenhum = total - em_treino - so_heldout
    denominador = total or 1
    return {
        "total": total,
        "treino": em_treino,
        "so_heldout": so_heldout,
        "nenhum": nenhum,
        "fracao_treino": em_treino / denominador,
        "fracao_so_heldout": so_heldout / denominador,
        "fracao_nenhum": nenhum / denominador,
    }


def taxas_superficie(texto: str) -> dict[str, float]:
    tokens = tokenizar(texto)
    total = len(tokens) or 1
    return {
        "taxa_numero": sum(1 for t in tokens if NUMERO_RE.match(t)) / total,
        "taxa_markup": len(MARKUP_RE.findall(texto)) / total,
        "taxa_codigo": len(CODIGO_RE.findall(texto)) / total,
        "taxa_pontuacao": sum(1 for t in tokens if not PALAVRA_RE.match(t) and not NUMERO_RE.match(t)) / total,
    }


def retencao_entidades(prompt: str, texto: str, entidades: Sequence[str] | None = None) -> float:
    """Fração de entidades declaradas, ou nomes próprios do prompt, retomadas."""
    if entidades is None:
        entidades = re.findall(r"\b[A-ZÀ-Ö][a-zà-öø-ÿ]+(?:\s+[A-ZÀ-Ö][a-zà-öø-ÿ]+)*\b", prompt)
    entidades = [e.strip().lower() for e in entidades if e.strip()]
    if not entidades:
        return 0.0
    alvo = texto.lower()
    return sum(1 for e in entidades if e in alvo) / len(entidades)


def metricas_texto(texto: str, prompt: str = "") -> dict[str, float | int]:
    resultado: dict[str, float | int] = {
        "tokens": len(tokenizar(texto)),
        "palavras": len(palavras(texto)),
        "distinct_1": distinct_n(texto, 1),
        "distinct_2": distinct_n(texto, 2),
        "distinct_3": distinct_n(texto, 3),
        "distinct_4": distinct_n(texto, 4),
        "maior_ngrama_repetido": maior_ngrama_repetido(texto),
        "taxa_loop_4": taxa_loop(texto, 4),
        "retencao_entidades_prompt": retencao_entidades(prompt, texto),
    }
    resultado.update(taxas_superficie(texto))
    return resultado


def verificar_split(documentos: Sequence[Mapping[str, object]]) -> dict[str, object]:
    """Verifica exclusão entre treino e held-out por id, hash e grupo.

    Cada documento precisa de id, sha256, grupo e split. Grupo representa
    artigo, duplicata ou quase duplicata que não pode cruzar a fronteira.
    """
    erros: list[str] = []
    por_chave: dict[str, dict[str, set[str]]] = {
        "id": defaultdict(set),
        "sha256": defaultdict(set),
        "grupo": defaultdict(set),
    }
    contagem: Counter[str] = Counter()
    vistos: set[tuple[str, str]] = set()
    for indice, documento in enumerate(documentos):
        faltando = [campo for campo in ("id", "sha256", "grupo", "split") if not documento.get(campo)]
        if faltando:
            erros.append(f"documento {indice}: campos faltando {faltando}")
            continue
        split = str(documento["split"])
        if split not in {"treino", "heldout", "desenvolvimento", "excluido"}:
            erros.append(f"documento {indice}: split inválido {split!r}")
            continue
        contagem[split] += 1
        identidade = (str(documento["id"]), str(documento["sha256"]))
        if identidade in vistos:
            erros.append(f"documento {indice}: duplicata exata de id e sha256")
        vistos.add(identidade)
        for campo in por_chave:
            por_chave[campo][str(documento[campo])].add(split)
    for campo, mapa in por_chave.items():
        for valor, splits in sorted(mapa.items()):
            if "treino" in splits and "heldout" in splits:
                erros.append(f"vazamento por {campo}: {valor} está em treino e heldout")
            if "treino" in splits and "desenvolvimento" in splits:
                erros.append(f"vazamento por {campo}: {valor} está em treino e desenvolvimento")
    return {"ok": not erros, "contagem": dict(sorted(contagem.items())), "erros": erros}


def atribuir_split_por_grupo(
    documentos: Sequence[Mapping[str, object]],
    fracao_heldout: float = 0.10,
    seed: int = 42,
) -> list[dict[str, object]]:
    """Atribui split determinístico por grupo para corpus futuro.

    A decisão usa SHA-256 de seed e grupo. Documentos do mesmo grupo recebem
    sempre o mesmo split, o que impede vazamento de duplicatas declaradas.
    """
    if not 0.0 < fracao_heldout < 1.0:
        raise ValueError("fracao_heldout deve estar entre 0 e 1")
    limiar = int(fracao_heldout * 1_000_000)
    resultado = []
    for documento in documentos:
        grupo = str(documento.get("grupo") or documento.get("id") or "")
        if not grupo:
            raise ValueError("documento sem grupo nem id")
        digest = hashlib.sha256(f"{seed}\0{grupo}".encode("utf-8")).hexdigest()
        valor = int(digest[:12], 16) % 1_000_000
        novo = dict(documento)
        novo["split"] = "heldout" if valor < limiar else "treino"
        resultado.append(novo)
    return resultado


def bootstrap_pareado_agrupado(
    diferencas_por_grupo: Mapping[str, Sequence[float]],
    reamostragens: int = 10_000,
    seed: int = 20261222,
    nivel: float = 0.95,
) -> dict[str, float | int]:
    """Bootstrap da média pareada reamostrando grupos, não observações soltas."""
    grupos = [list(map(float, valores)) for valores in diferencas_por_grupo.values() if valores]
    if not grupos:
        raise ValueError("nenhum grupo com diferenças")
    if reamostragens <= 0:
        raise ValueError("reamostragens deve ser positivo")
    medias_grupo = [sum(valores) / len(valores) for valores in grupos]
    estimativa = sum(medias_grupo) / len(medias_grupo)
    rng = random.Random(seed)
    medias = []
    for _ in range(reamostragens):
        amostra = [medias_grupo[rng.randrange(len(medias_grupo))] for _ in medias_grupo]
        medias.append(sum(amostra) / len(amostra))
    medias.sort()
    alfa = 1.0 - nivel
    inferior = medias[max(0, int((alfa / 2) * reamostragens))]
    superior = medias[min(reamostragens - 1, int((1 - alfa / 2) * reamostragens))]
    return {
        "estimativa": estimativa,
        "ic_inferior": inferior,
        "ic_superior": superior,
        "grupos": len(grupos),
        "observacoes": sum(len(g) for g in grupos),
        "reamostragens": reamostragens,
    }


def _validar_pvalores(pvalores: Mapping[str, float]) -> list[tuple[str, float]]:
    itens = sorted(pvalores.items(), key=lambda item: item[1])
    for nome, valor in itens:
        if not math.isfinite(valor) or not 0.0 <= valor <= 1.0:
            raise ValueError(f"p-valor inválido para {nome}: {valor}")
    return itens


def holm(pvalores: Mapping[str, float]) -> dict[str, float]:
    itens = _validar_pvalores(pvalores)
    m = len(itens)
    ajustados: dict[str, float] = {}
    maior = 0.0
    for indice, (nome, valor) in enumerate(itens):
        maior = max(maior, min(1.0, (m - indice) * valor))
        ajustados[nome] = maior
    return ajustados


def benjamini_hochberg(pvalores: Mapping[str, float]) -> dict[str, float]:
    itens = _validar_pvalores(pvalores)
    m = len(itens)
    ajustados: dict[str, float] = {}
    menor = 1.0
    for indice in range(m - 1, -1, -1):
        nome, valor = itens[indice]
        menor = min(menor, min(1.0, valor * m / (indice + 1)))
        ajustados[nome] = menor
    return ajustados


def carregar_jsonl(caminho: Path) -> list[dict[str, object]]:
    registros = []
    for numero, linha in enumerate(caminho.read_text(encoding="utf-8").splitlines(), 1):
        if not linha.strip():
            continue
        try:
            registro = json.loads(linha)
        except json.JSONDecodeError as erro:
            raise ValueError(f"{caminho}:{numero}: JSON inválido: {erro}") from erro
        if not isinstance(registro, dict):
            raise ValueError(f"{caminho}:{numero}: registro não é objeto")
        registros.append(registro)
    return registros


def validar_pares_minimos(registros: Sequence[Mapping[str, object]]) -> dict[str, object]:
    erros: list[str] = []
    ids: set[str] = set()
    familias: Counter[str] = Counter()
    for indice, registro in enumerate(registros, 1):
        for campo in ("id", "familia", "fenomeno", "aceitavel", "inaceitavel", "contraste"):
            if not registro.get(campo):
                erros.append(f"linha {indice}: campo faltando {campo}")
        identificador = str(registro.get("id", ""))
        if identificador in ids:
            erros.append(f"linha {indice}: id duplicado {identificador}")
        ids.add(identificador)
        if registro.get("aceitavel") == registro.get("inaceitavel"):
            erros.append(f"linha {indice}: frases idênticas")
        familias[str(registro.get("familia", ""))] += 1
    return {"ok": not erros, "total": len(registros), "familias": dict(sorted(familias.items())), "erros": erros}


def validar_prompts(registros: Sequence[Mapping[str, object]]) -> dict[str, object]:
    erros: list[str] = []
    ids: set[str] = set()
    estratos: Counter[str] = Counter()
    for indice, registro in enumerate(registros, 1):
        for campo in ("id", "conjunto", "estrato", "prompt", "objetivo"):
            if not registro.get(campo):
                erros.append(f"linha {indice}: campo faltando {campo}")
        identificador = str(registro.get("id", ""))
        if identificador in ids:
            erros.append(f"linha {indice}: id duplicado {identificador}")
        ids.add(identificador)
        estratos[str(registro.get("estrato", ""))] += 1
    return {"ok": not erros, "total": len(registros), "estratos": dict(sorted(estratos.items())), "erros": erros}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="comando", required=True)

    p_pares = sub.add_parser("validar-pares", help="valida pares mínimos JSONL")
    p_pares.add_argument("arquivo", type=Path)

    p_prompts = sub.add_parser("validar-prompts", help="valida prompts ou sondas JSONL")
    p_prompts.add_argument("arquivo", type=Path)

    p_split = sub.add_parser("verificar-split", help="verifica manifesto JSON ou JSONL de documentos")
    p_split.add_argument("arquivo", type=Path)

    p_metricas = sub.add_parser("metricas", help="calcula métricas de um texto")
    p_metricas.add_argument("texto")
    p_metricas.add_argument("--prompt", default="")

    args = parser.parse_args()
    try:
        if args.comando == "validar-pares":
            resultado = validar_pares_minimos(carregar_jsonl(args.arquivo))
        elif args.comando == "validar-prompts":
            resultado = validar_prompts(carregar_jsonl(args.arquivo))
        elif args.comando == "verificar-split":
            texto = args.arquivo.read_text(encoding="utf-8").strip()
            dados = json.loads(texto)
            documentos = dados["documentos"] if isinstance(dados, dict) else dados
            resultado = verificar_split(documentos)
        else:
            resultado = metricas_texto(args.texto, args.prompt)
    except (OSError, ValueError, KeyError, TypeError) as erro:
        print(f"erro: {erro}", file=sys.stderr)
        return 2
    print(json.dumps(resultado, ensure_ascii=False, indent=2, sort_keys=True))
    return 0 if resultado.get("ok", True) else 1


if __name__ == "__main__":
    raise SystemExit(main())
