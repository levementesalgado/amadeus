#!/usr/bin/env python3
"""Orquestrador reproduzivel da Ordem 1 do AMADEUS.

Somente biblioteca padrao. O script seleciona artigos held-out pelo
pre-registro, analisa caches de massa, roda guardas de geracao em prompts
de desenvolvimento e sondas, e confere equivalencia de texto. Ele recusa
caminhos e registros ligados ao pacote cego.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import math
import os
import random
import re
import subprocess
import sys
import time
from collections import defaultdict
from pathlib import Path
from typing import Iterable, Mapping, Sequence

RAIZ = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(RAIZ / "tools"))
from avaliacao import holm, metricas_texto, palavras  # noqa: E402

PRE_REGISTRO = RAIZ / "eval" / "ordem1_pre_registro.json"
PISO_PROB = 1e-12
PALAVRAS_VAZIAS = {
    "a", "ao", "aos", "as", "com", "da", "das", "de", "do", "dos", "e",
    "em", "na", "nas", "no", "nos", "o", "os", "para", "por", "que",
    "se", "um", "uma", "uns", "umas",
}


def carregar_pre_registro() -> dict:
    return json.loads(PRE_REGISTRO.read_text(encoding="utf-8"))


def recusar_cego(*valores: object) -> None:
    texto = " ".join(str(v).lower() for v in valores)
    proibidos = ("cego", "cega", "auditoria-aberta", "auditoria_aberta", "chave-cega")
    if any(p in texto for p in proibidos):
        raise ValueError("entrada ligada ao pacote cego recusada")


def sha256_arquivo(caminho: Path) -> str:
    h = hashlib.sha256()
    with caminho.open("rb") as arquivo:
        for bloco in iter(lambda: arquivo.read(1024 * 1024), b""):
            h.update(bloco)
    return h.hexdigest()


def nome_celula(peso: float, support: float, poda: float) -> str:
    def fmt(v: float) -> str:
        return ("%.6f" % v).rstrip("0").rstrip(".").replace(".", "p")
    return f"u{fmt(peso)}_s{fmt(support)}_p{fmt(poda)}"


def celulas_grade(pre: Mapping) -> list[dict]:
    grade = pre["grade_primaria"]
    celulas = []
    for peso in grade["peso_unigrama"]:
        for support in grade["support_minimo"]:
            for poda in grade["poda_minima"]:
                celulas.append({
                    "nome": nome_celula(float(peso), float(support), float(poda)),
                    "peso_unigrama": float(peso),
                    "support_minimo": float(support),
                    "poda_minima": float(poda),
                    "familia": "primaria",
                })
    for item in pre["celulas_diagnosticas_extremas"]:
        celulas.append({
            "nome": item["nome"],
            "peso_unigrama": float(item["peso_unigrama"]),
            "support_minimo": float(item["support_minimo"]),
            "poda_minima": float(item["poda_minima"]),
            "familia": "diagnostica_extrema",
        })
    return celulas


def celula_baseline(celulas: Sequence[dict], pre: Mapping) -> dict:
    padrao = pre["padrao"]
    for celula in celulas:
        if (
            celula["peso_unigrama"] == float(padrao["peso_unigrama"])
            and celula["support_minimo"] == float(padrao["support_minimo"])
            and celula["poda_minima"] == float(padrao["poda_minima"])
        ):
            return celula
    raise ValueError("baseline ausente da grade")


def ler_secao_split(caminho: Path, secao: str) -> list[str]:
    atual = None
    nomes = []
    for linha in caminho.read_text(encoding="utf-8").splitlines():
        texto = linha.strip()
        if texto.startswith("# secao:"):
            atual = texto.split(":", 1)[1].strip()
            continue
        if atual == secao and texto and not texto.startswith("#"):
            nomes.append(texto)
    if not nomes:
        raise ValueError(f"secao vazia ou ausente: {secao}")
    if len(nomes) != len(set(nomes)):
        raise ValueError("nomes duplicados na secao do split")
    return nomes


def selecionar_artigos(nomes: Sequence[str], quantidade: int, seed: int) -> list[dict]:
    ordenados = []
    for nome in nomes:
        digest = hashlib.sha256(f"{seed}\0{nome}".encode("utf-8")).hexdigest()
        ordenados.append({"artigo": nome, "grupo": nome, "digest_selecao": digest})
    ordenados.sort(key=lambda item: (item["digest_selecao"], item["artigo"]))
    return ordenados[:quantidade]


def caminho_artigo(corpus_dir: Path, nome: str) -> Path:
    direto = corpus_dir / nome
    if direto.is_file():
        return direto
    com_txt = corpus_dir / f"{nome}.txt"
    if com_txt.is_file():
        return com_txt
    raise FileNotFoundError(f"artigo nao encontrado: {nome}")


def comando_selecionar(args: argparse.Namespace) -> int:
    recusar_cego(args.split, args.corpus_dir, args.saida_json, args.saida_lista)
    pre = carregar_pre_registro()
    etapa = pre["etapa_a_heldout"]
    nomes = ler_secao_split(args.split, etapa["secao"])
    selecionados = selecionar_artigos(nomes, int(etapa["artigos"]), int(etapa["seed_selecao"]))
    for item in selecionados:
        caminho = caminho_artigo(args.corpus_dir, item["artigo"])
        item["arquivo"] = caminho.name
        item["bytes"] = caminho.stat().st_size
        item["sha256"] = sha256_arquivo(caminho)
        item["split"] = "heldout"
    saida = {
        "pre_registro": str(PRE_REGISTRO.relative_to(RAIZ)),
        "split": str(args.split),
        "secao": etapa["secao"],
        "total_secao": len(nomes),
        "seed_selecao": etapa["seed_selecao"],
        "artigos": selecionados,
    }
    args.saida_json.parent.mkdir(parents=True, exist_ok=True)
    args.saida_json.write_text(json.dumps(saida, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    args.saida_lista.parent.mkdir(parents=True, exist_ok=True)
    args.saida_lista.write_text("\n".join(item["artigo"] for item in selecionados) + "\n", encoding="utf-8")
    print(json.dumps({"artigos": len(selecionados), "total_secao": len(nomes)}, sort_keys=True))
    return 0


def ler_cache(caminho: Path) -> tuple[dict, list[dict], list[dict], dict]:
    recusar_cego(caminho)
    metadata = None
    artigos = []
    tokens = []
    fim = {}
    with caminho.open(encoding="utf-8") as arquivo:
        for numero, linha in enumerate(arquivo, 1):
            if not linha.strip():
                continue
            registro = json.loads(linha)
            tipo = registro.get("tipo")
            if tipo == "metadata":
                metadata = registro
            elif tipo == "artigo":
                artigos.append(registro)
            elif tipo == "token":
                tokens.append(registro)
            elif tipo == "fim":
                fim = registro
            else:
                raise ValueError(f"{caminho}:{numero}: tipo desconhecido {tipo!r}")
    if metadata is None or not artigos or not tokens:
        raise ValueError(f"cache incompleto: {caminho}")
    return metadata, artigos, tokens, fim


def mantido_por_poda(ordem: Sequence, poda: float) -> Sequence[float]:
    if poda <= 0.0:
        return ordem[5]
    if poda <= 1.0:
        return ordem[6]
    if poda <= 2.0:
        return ordem[7]
    raise ValueError(f"poda fora do cache: {poda}")


def metricas_token(metadata: Mapping, registro: Mapping, celula: Mapping) -> dict:
    peso = float(celula["peso_unigrama"])
    support_minimo = float(celula["support_minimo"])
    poda = float(celula["poda_minima"])
    total_lex = float(metadata["total_lex"])
    soma_unigrama = float(metadata["soma_unigrama"])
    faixa_ouro = int(registro["faixa_ouro"])
    numerador = peso * float(registro["unigrama_ouro"]) / total_lex if total_lex > 0 else 0.0
    denominador = peso * soma_unigrama / total_lex if total_lex > 0 else 0.0
    denominador_legado = denominador
    massa_ordem = []
    massa_podada = 0.0
    lambdas = metadata["lambdas_por_ordem_e_faixa"]
    for indice, ordem in enumerate(registro["ordens"]):
        massa = 0.0
        oportunidade, hit, soma, ouro, _candidatos = ordem[:5]
        if oportunidade and hit and float(soma) > 0:
            soma = float(soma)
            ouro = float(ouro)
            suporte = min(1.0, soma / support_minimo)
            mantido = mantido_por_poda(ordem, poda)
            total_faixas = ordem[5]
            for faixa in range(3):
                lam = float(lambdas[indice][faixa])
                massa += lam * suporte * float(mantido[faixa]) / soma
                massa_podada += lam * suporte * (float(total_faixas[faixa]) - float(mantido[faixa])) / soma
            denominador += massa
            denominador_legado += float(lambdas[indice][faixa_ouro]) * suporte
            if ouro >= poda:
                numerador += float(lambdas[indice][faixa_ouro]) * suporte * ouro / soma
        massa_ordem.append(massa)
    massa_unigrama = peso * soma_unigrama / total_lex if total_lex > 0 else 0.0
    prob = numerador / denominador if denominador > 0 else 0.0
    prob_legado = numerador / denominador_legado if denominador_legado > 0 else 0.0
    return {
        "nll": -math.log(max(prob, PISO_PROB)),
        "nll_legado": -math.log(max(prob_legado, PISO_PROB)),
        "prob_zero": 1.0 if prob <= 0 else 0.0,
        "prob_legado_zero": 1.0 if prob_legado <= 0 else 0.0,
        "fracoes_ordem": [massa / denominador if denominador > 0 else 0.0 for massa in massa_ordem],
        "fracao_unigrama": massa_unigrama / denominador if denominador > 0 else 0.0,
        "fracao_podada_relativa": massa_podada / (denominador + massa_podada) if denominador + massa_podada > 0 else 0.0,
    }


def media(valores: Iterable[float]) -> float:
    lista = list(valores)
    return sum(lista) / len(lista) if lista else 0.0


def bootstrap_delta(deltas_artigo: Sequence[float], reamostragens: int, seed: int) -> dict:
    if not deltas_artigo:
        raise ValueError("bootstrap sem artigos")
    rng = random.Random(seed)
    n = len(deltas_artigo)
    medias = []
    for _ in range(reamostragens):
        medias.append(sum(deltas_artigo[rng.randrange(n)] for _ in range(n)) / n)
    medias.sort()
    inferior = medias[max(0, int(0.025 * reamostragens))]
    superior = medias[min(reamostragens - 1, int(0.975 * reamostragens))]
    prop_menor = sum(1 for valor in medias if valor <= 0) / reamostragens
    prop_maior = sum(1 for valor in medias if valor >= 0) / reamostragens
    p_bilateral = min(1.0, 2.0 * min(prop_menor, prop_maior))
    return {
        "estimativa_media_artigo": media(deltas_artigo),
        "ic95_inferior": inferior,
        "ic95_superior": superior,
        "p_bilateral_bootstrap": p_bilateral,
        "artigos": n,
        "reamostragens": reamostragens,
    }


def analisar_cache_modelo(caminho: Path, celulas: Sequence[dict], pre: Mapping) -> dict:
    metadata, artigos, tokens, fim = ler_cache(caminho)
    ordem_max = int(metadata["ordem_clause"])
    oportunidades = [0] * ordem_max
    hits = [0] * ordem_max
    ouro_presente = [0] * ordem_max
    ouro_mantido_poda2 = [0] * ordem_max
    soma_contexto = [0.0] * ordem_max
    soma_contexto_hit = [0.0] * ordem_max
    candidatos = [0.0] * ordem_max
    for registro in tokens:
        for indice, ordem in enumerate(registro["ordens"]):
            if ordem[0]:
                oportunidades[indice] += 1
                if ordem[1]:
                    hits[indice] += 1
                    soma_contexto_hit[indice] += float(ordem[2])
                    candidatos[indice] += float(ordem[4])
                    if float(ordem[3]) > 0:
                        ouro_presente[indice] += 1
                    if float(ordem[3]) >= 2.0:
                        ouro_mantido_poda2[indice] += 1
                soma_contexto[indice] += float(ordem[2])
    mecanismo_ordem = []
    for indice in range(ordem_max):
        mecanismo_ordem.append({
            "ordem": indice + 1,
            "oportunidades": oportunidades[indice],
            "hits": hits[indice],
            "hit_rate": hits[indice] / oportunidades[indice] if oportunidades[indice] else 0.0,
            "soma_contexto_media_oportunidade": soma_contexto[indice] / oportunidades[indice] if oportunidades[indice] else 0.0,
            "soma_contexto_media_hit": soma_contexto_hit[indice] / hits[indice] if hits[indice] else 0.0,
            "candidatos_medios_hit": candidatos[indice] / hits[indice] if hits[indice] else 0.0,
            "ouro_presente_rate_oportunidade": ouro_presente[indice] / oportunidades[indice] if oportunidades[indice] else 0.0,
            "ouro_mantido_poda2_rate_oportunidade": ouro_mantido_poda2[indice] / oportunidades[indice] if oportunidades[indice] else 0.0,
        })

    resumos = []
    somas_artigo: dict[str, dict[str, dict[str, float]]] = {}
    for celula in celulas:
        por_artigo: dict[str, dict[str, float]] = defaultdict(lambda: defaultdict(float))
        total = defaultdict(float)
        fracoes = [0.0] * ordem_max
        for registro in tokens:
            metrica = metricas_token(metadata, registro, celula)
            artigo = str(registro["artigo"])
            for chave in ("nll", "nll_legado", "prob_zero", "prob_legado_zero", "fracao_unigrama", "fracao_podada_relativa"):
                por_artigo[artigo][chave] += float(metrica[chave])
                total[chave] += float(metrica[chave])
            por_artigo[artigo]["tokens"] += 1
            total["tokens"] += 1
            for indice, fracao in enumerate(metrica["fracoes_ordem"]):
                fracoes[indice] += fracao
        somas_artigo[celula["nome"]] = {artigo: dict(valores) for artigo, valores in por_artigo.items()}
        n = total["tokens"]
        resumo = dict(celula)
        resumo.update({
            "tokens": int(n),
            "nll_token": total["nll"] / n,
            "nll_legado_token": total["nll_legado"] / n,
            "nll_media_artigo": media(v["nll"] / v["tokens"] for v in por_artigo.values()),
            "nll_legado_media_artigo": media(v["nll_legado"] / v["tokens"] for v in por_artigo.values()),
            "prob_zero_rate": total["prob_zero"] / n,
            "prob_legado_zero_rate": total["prob_legado_zero"] / n,
            "fracoes_ordem": [valor / n for valor in fracoes],
            "fracao_unigrama": total["fracao_unigrama"] / n,
            "fracao_podada_relativa": total["fracao_podada_relativa"] / n,
        })
        resumo["massa_ordem_2_ou_maior"] = sum(resumo["fracoes_ordem"][1:])
        resumos.append(resumo)

    baseline = celula_baseline(celulas, pre)
    base_resumo = next(item for item in resumos if item["nome"] == baseline["nome"])
    base_artigos = somas_artigo[baseline["nome"]]
    bootstrap_cfg = pre["etapa_a_heldout"]["bootstrap"]
    p_primarios = {}
    for resumo in resumos:
        deltas = []
        deltas_legado = []
        for artigo, valores in somas_artigo[resumo["nome"]].items():
            base = base_artigos[artigo]
            deltas.append(valores["nll"] / valores["tokens"] - base["nll"] / base["tokens"])
            deltas_legado.append(valores["nll_legado"] / valores["tokens"] - base["nll_legado"] / base["tokens"])
        boot = bootstrap_delta(deltas, int(bootstrap_cfg["reamostragens"]), int(bootstrap_cfg["seed"]))
        boot_legado = bootstrap_delta(deltas_legado, int(bootstrap_cfg["reamostragens"]), int(bootstrap_cfg["seed"]))
        resumo["delta_nll_token"] = resumo["nll_token"] - base_resumo["nll_token"]
        resumo["delta_nll_legado_token"] = resumo["nll_legado_token"] - base_resumo["nll_legado_token"]
        resumo["bootstrap_delta_nll"] = boot
        resumo["bootstrap_delta_nll_legado"] = boot_legado
        if resumo["familia"] == "primaria" and resumo["nome"] != baseline["nome"]:
            p_primarios[resumo["nome"]] = boot["p_bilateral_bootstrap"]
    ajustados = holm(p_primarios) if p_primarios else {}
    for resumo in resumos:
        resumo["p_holm_primario"] = ajustados.get(resumo["nome"])
    return {
        "cache": str(caminho),
        "cache_sha256": sha256_arquivo(caminho),
        "metadata": metadata,
        "artigos": artigos,
        "fim": fim,
        "tokens_avaliados": len(tokens),
        "mecanismo_por_ordem": mecanismo_ordem,
        "celulas": resumos,
    }


def selecionar_finalistas(analise_v11: Mapping, pre: Mapping) -> list[dict]:
    celulas = [dict(item) for item in analise_v11["celulas"] if item["familia"] == "primaria"]
    baseline = celula_baseline(celulas, pre)
    base = next(item for item in celulas if item["nome"] == baseline["nome"])
    escolhidos: list[tuple[str, dict | None]] = [("baseline", base)]
    sem_base = [item for item in celulas if item["nome"] != base["nome"]]
    escolhidos.append(("melhor_nll", min(sem_base, key=lambda item: item["bootstrap_delta_nll"]["estimativa_media_artigo"])))
    faixa = [item for item in sem_base if 0.20 <= item["fracao_unigrama"] <= 0.60]
    escolhidos.append(("melhor_faixa_unigrama", min(faixa, key=lambda item: item["bootstrap_delta_nll"]["estimativa_media_artigo"]) if faixa else None))
    sem_perder = [item for item in sem_base if item["bootstrap_delta_nll"]["estimativa_media_artigo"] <= 0]
    escolhidos.append(("maior_massa_ordem_2_ou_maior", max(sem_perder, key=lambda item: item["massa_ordem_2_ou_maior"]) if sem_perder else None))
    cantos = {
        "canto_peso_unigrama": [item for item in sem_base if item["support_minimo"] == base["support_minimo"] and item["poda_minima"] == base["poda_minima"]],
        "canto_support": [item for item in sem_base if item["peso_unigrama"] == base["peso_unigrama"] and item["poda_minima"] == base["poda_minima"]],
        "canto_poda": [item for item in sem_base if item["peso_unigrama"] == base["peso_unigrama"] and item["support_minimo"] == base["support_minimo"]],
    }
    for papel, itens in cantos.items():
        escolhidos.append((papel, min(itens, key=lambda item: item["bootstrap_delta_nll"]["estimativa_media_artigo"]) if itens else None))
    finalistas = []
    por_nome = {}
    for papel, item in escolhidos:
        if item is None:
            continue
        if item["nome"] not in por_nome:
            registro = {
                "nome": item["nome"],
                "peso_unigrama": item["peso_unigrama"],
                "support_minimo": item["support_minimo"],
                "poda_minima": item["poda_minima"],
                "papeis": [],
            }
            por_nome[item["nome"]] = registro
            finalistas.append(registro)
        por_nome[item["nome"]]["papeis"].append(papel)
    return finalistas[: int(pre["etapa_b_geracao"]["max_finalistas"])]


def tabela_analise_md(analise: Mapping) -> str:
    linhas = [
        "| Modelo | Célula | Família | Delta NLL artigo | IC95 | Holm | Delta legado | Unigrama | Ordem 1 | Ordem 2+ | Poda rel. | Zero |",
        "|---|---|---|---:|---|---:|---:|---:|---:|---:|---:|---:|",
    ]
    for modelo in ("v11", "v12"):
        for celula in analise["modelos"][modelo]["celulas"]:
            boot = celula["bootstrap_delta_nll"]
            holm_txt = "NA" if celula["p_holm_primario"] is None else f"{celula['p_holm_primario']:.4g}"
            linhas.append(
                f"| {modelo} | {celula['nome']} | {celula['familia']} | "
                f"{boot['estimativa_media_artigo']:.6f} | [{boot['ic95_inferior']:.6f}, {boot['ic95_superior']:.6f}] | "
                f"{holm_txt} | {celula['bootstrap_delta_nll_legado']['estimativa_media_artigo']:.6f} | "
                f"{celula['fracao_unigrama']:.6f} | {celula['fracoes_ordem'][0]:.6f} | "
                f"{celula['massa_ordem_2_ou_maior']:.6f} | {celula['fracao_podada_relativa']:.6f} | "
                f"{celula['prob_zero_rate']:.6f} |"
            )
    return "\n".join(linhas) + "\n"


def comando_analisar_cache(args: argparse.Namespace) -> int:
    recusar_cego(args.cache_v11, args.cache_v12, args.saida_json, args.saida_md)
    pre = carregar_pre_registro()
    celulas = celulas_grade(pre)
    analise = {
        "pre_registro": str(PRE_REGISTRO.relative_to(RAIZ)),
        "piso_probabilidade": PISO_PROB,
        "modelos": {
            "v11": analisar_cache_modelo(args.cache_v11, celulas, pre),
            "v12": analisar_cache_modelo(args.cache_v12, celulas, pre),
        },
    }
    analise["finalistas"] = selecionar_finalistas(analise["modelos"]["v11"], pre)
    args.saida_json.parent.mkdir(parents=True, exist_ok=True)
    args.saida_json.write_text(json.dumps(analise, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    args.saida_md.parent.mkdir(parents=True, exist_ok=True)
    args.saida_md.write_text(tabela_analise_md(analise), encoding="utf-8")
    print(json.dumps({"finalistas": analise["finalistas"]}, ensure_ascii=False, sort_keys=True))
    return 0


def carregar_prompts(pre: Mapping) -> list[dict]:
    etapa = pre["etapa_b_geracao"]
    ids = list(etapa["prompts_desenvolvimento"]) + list(etapa["sondas"])
    registros = {}
    for nome in ("prompts_desenvolvimento.jsonl", "sondas_desenvolvimento.jsonl"):
        caminho = RAIZ / "eval" / nome
        for linha in caminho.read_text(encoding="utf-8").splitlines():
            if linha.strip():
                item = json.loads(linha)
                registros[item["id"]] = item
    prompts = []
    for identificador in ids:
        if identificador not in registros:
            raise ValueError(f"prompt ausente: {identificador}")
        item = registros[identificador]
        if item.get("separado_do_pacote_cego") is not True:
            raise ValueError(f"prompt sem separacao declarada: {identificador}")
        recusar_cego(item["id"], item["prompt"])
        prompts.append(item)
    return prompts


def continuacao_sem_prompt(prompt: str, texto: str) -> str:
    if texto.lower().startswith(prompt.lower()):
        resto = texto[len(prompt):]
        return resto.lstrip(" \t\r\n.,;:!?")
    # A superficie da semente pode truncar a ultima forma, por exemplo
    # plantas virando plant. Nesse caso, remove o mesmo numero de
    # palavras do prompt para a continuacao nao incluir a semente.
    quantidade = len(palavras(prompt))
    ocorrencias = list(re.finditer(r"[A-Za-zÀ-ÖØ-öø-ÿ]+(?:[-'][A-Za-zÀ-ÖØ-öø-ÿ]+)?|\d+(?:[.,]\d+)?", texto))
    if quantidade and len(ocorrencias) > quantidade:
        return texto[ocorrencias[quantidade - 1].end():].lstrip(" \t\r\n.,;:!?")
    return texto


def eco_prompt(prompt: str, continuacao: str) -> float:
    conteudo = [p for p in palavras(prompt) if len(p) >= 3 and p not in PALAVRAS_VAZIAS]
    if not conteudo:
        return 0.0
    alvo = set(palavras(continuacao))
    return sum(1 for palavra in set(conteudo) if palavra in alvo) / len(set(conteudo))


def metricas_geracao(prompt: str, texto: str) -> dict:
    continuacao = continuacao_sem_prompt(prompt, texto)
    metricas = metricas_texto(continuacao, prompt)
    frases = [parte.strip() for parte in re.split(r"[.!?]+", continuacao) if parte.strip()]
    metricas["continuacao"] = continuacao
    metricas["eco_prompt"] = eco_prompt(prompt, continuacao)
    metricas["frases"] = len(frases)
    metricas["palavras_por_frase"] = metricas["palavras"] / len(frases) if frases else 0.0
    return metricas


def parse_saida_gerar(stdout: str) -> dict:
    resultado: dict = {}
    texto_match = re.search(r"^\[0\] (.*)$", stdout, flags=re.MULTILINE)
    resultado["texto"] = texto_match.group(1).strip() if texto_match else ""
    carga = re.search(r"(\d+) formas \| clause: (\d+) ctx em RAM \+ (\d+) em shard \| snn: (\S+) \| ([0-9.]+)s", stdout)
    if carga:
        resultado["formas"] = int(carga.group(1))
        resultado["ctx_ram"] = int(carga.group(2))
        resultado["ctx_shard"] = int(carga.group(3))
        resultado["snn"] = carga.group(4)
        resultado["tempo_load_s"] = float(carga.group(5))
    lastro = re.search(
        r"(\d+) tokens / (\d+) palavras = ([0-9.]+) tok/palavra \| lastro: freq (\d+) \| med (\d+) \| rara (\d+) \| fora (\d+) \| cnt médio ([0-9.]+)",
        stdout,
    )
    if lastro:
        palavras_total = int(lastro.group(2))
        resultado["tokens_novos"] = int(lastro.group(1))
        resultado["palavras_geradas"] = palavras_total
        resultado["tok_por_palavra"] = float(lastro.group(3))
        resultado["lastro_freq_rate"] = int(lastro.group(4)) / palavras_total if palavras_total else 0.0
        resultado["lastro_med_rate"] = int(lastro.group(5)) / palavras_total if palavras_total else 0.0
        resultado["lastro_rara_rate"] = int(lastro.group(6)) / palavras_total if palavras_total else 0.0
        resultado["lastro_fora_rate"] = int(lastro.group(7)) / palavras_total if palavras_total else 0.0
        resultado["lastro_cnt_medio"] = float(lastro.group(8))
    tempo = re.search(r"▸ (\d+) token\(s\) em ([0-9.]+)s \(([0-9.]+) tok/s\)", stdout)
    if tempo:
        resultado["tempo_geracao_s"] = float(tempo.group(2))
        resultado["tok_por_segundo"] = float(tempo.group(3))
    superficie = re.search(r"superfície lex\+morph: acertos (\d+)/(\d+) \(([0-9.]+)%\) \| fallbacks (\d+)", stdout)
    if superficie:
        total = int(superficie.group(2))
        resultado["superficie_acertos"] = int(superficie.group(1))
        resultado["superficie_total"] = total
        resultado["superficie_acerto_rate"] = int(superficie.group(1)) / total if total else 0.0
        resultado["superficie_fallbacks"] = int(superficie.group(4))
        resultado["superficie_fallback_rate"] = int(superficie.group(4)) / total if total else 0.0
    diagnostico = re.search(r"diagnóstico mecanismo: amostras=(\d+) (.*) unigrama=([0-9.]+) graph=([0-9.]+) podada_rel=([0-9.]+) entropia_bits=([0-9.]+) suporte_medio=([0-9.]+) candidato_suporte=(\d+)/(\d+) prob_candidato_media=([0-9.]+)", stdout)
    if diagnostico:
        ordens = {}
        for ordem, valor in re.findall(r"ordem(\d+)=([0-9.]+)", diagnostico.group(2)):
            ordens[int(ordem)] = float(valor)
        resultado["diagnostico_amostras"] = int(diagnostico.group(1))
        resultado["massa_ordem"] = {str(k): ordens[k] for k in sorted(ordens)}
        resultado["massa_ordem_1"] = ordens.get(1, 0.0)
        resultado["massa_ordem_2_ou_maior"] = sum(v for k, v in ordens.items() if k >= 2)
        resultado["massa_unigrama"] = float(diagnostico.group(3))
        resultado["massa_graph"] = float(diagnostico.group(4))
        resultado["poda_relativa"] = float(diagnostico.group(5))
        resultado["entropia_bits"] = float(diagnostico.group(6))
        resultado["suporte_medio"] = float(diagnostico.group(7))
        total_candidato = int(diagnostico.group(9))
        resultado["candidato_suporte_rate"] = int(diagnostico.group(8)) / total_candidato if total_candidato else 0.0
        resultado["prob_candidato_media"] = float(diagnostico.group(10))
    parametros = re.search(r"parâmetros massa clause: peso_unigrama=([0-9.]+) support_minimo=([0-9.]+) poda_minima=([0-9.]+)", stdout)
    if parametros:
        resultado["parametros_efetivos"] = {
            "peso_unigrama": float(parametros.group(1)),
            "support_minimo": float(parametros.group(2)),
            "poda_minima": float(parametros.group(3)),
        }
    contexto = re.search(r"contexto: (\d+)/(\d+) consultas acertaram \(([0-9.]+)%\)", stdout)
    if contexto:
        resultado["contexto_hits"] = int(contexto.group(1))
        resultado["contexto_lookups"] = int(contexto.group(2))
        resultado["contexto_hit_rate"] = float(contexto.group(3)) / 100.0
    por_ordem = re.search(r"▸ por ordem: (.*)", stdout)
    if por_ordem:
        hits = {}
        for ordem, hit, lookup, taxa in re.findall(r"n=(\d+): (\d+)/(\d+) \(([0-9.]+)%\)", por_ordem.group(1)):
            hits[ordem] = {
                "hits": int(hit),
                "lookups": int(lookup),
                "hit_rate": float(taxa) / 100.0,
            }
        resultado["hit_por_ordem"] = hits
    return resultado


def ambiente_limpo() -> tuple[dict, list[str]]:
    ambiente = dict(os.environ)
    removidas = sorted(chave for chave in ambiente if chave.startswith("AMADEUS_"))
    for chave in removidas:
        ambiente.pop(chave, None)
    return ambiente, removidas


def condicoes_por_papel(finalistas: Sequence[dict], papeis: Sequence[str]) -> list[dict]:
    selecionadas = []
    vistos = set()
    for papel in papeis:
        for item in finalistas:
            if papel in item["papeis"] and item["nome"] not in vistos:
                selecionadas.append(item)
                vistos.add(item["nome"])
    return selecionadas


def chave_celula_geracao(registro: Mapping) -> tuple:
    return (
        registro["modelo"], registro["modo"], bool(registro["superficie_lex_morph"]),
        registro["condicao"], registro["prompt_id"], int(registro["seed"]),
    )


def resumir_geracao(registros: Sequence[dict]) -> dict:
    grupos: dict[tuple, list[dict]] = defaultdict(list)
    for registro in registros:
        grupos[(registro["modelo"], registro["modo"], bool(registro["superficie_lex_morph"]), registro["condicao"])].append(registro)
    chaves_metricas = [
        "tempo_parede_s", "tempo_geracao_s", "massa_unigrama", "massa_ordem_1",
        "massa_ordem_2_ou_maior", "massa_graph", "poda_relativa", "entropia_bits",
        "suporte_medio", "candidato_suporte_rate", "prob_candidato_media",
        "contexto_hit_rate", "lastro_freq_rate", "lastro_med_rate",
        "lastro_rara_rate", "lastro_fora_rate", "lastro_cnt_medio",
        "distinct_1", "distinct_2", "distinct_3", "distinct_4",
        "maior_ngrama_repetido", "taxa_loop_4", "taxa_numero", "taxa_markup",
        "taxa_codigo", "taxa_pontuacao", "eco_prompt", "frases",
        "palavras_por_frase", "superficie_fallback_rate",
    ]
    resumos = []
    for chave, itens in sorted(grupos.items()):
        resumo = {
            "modelo": chave[0],
            "modo": chave[1],
            "superficie_lex_morph": chave[2],
            "condicao": chave[3],
            "papeis": itens[0].get("papeis", []),
            "celulas": len(itens),
            "falhas": sum(1 for item in itens if not item["ok"]),
        }
        for metrica in chaves_metricas:
            valores = [float(item[metrica]) for item in itens if isinstance(item.get(metrica), (int, float))]
            if valores:
                resumo[metrica] = media(valores)
        for ordem in range(1, 10):
            valores = []
            for item in itens:
                hit = item.get("hit_por_ordem", {}).get(str(ordem))
                if hit:
                    valores.append(float(hit["hit_rate"]))
            if valores:
                resumo[f"hit_rate_ordem_{ordem}"] = media(valores)
        resumos.append(resumo)
    return {"resumos": resumos, "celulas": len(registros), "falhas": sum(1 for r in registros if not r["ok"])}


def comando_gerar(args: argparse.Namespace) -> int:
    recusar_cego(args.bin, args.modelo_v11, args.modelo_v12, args.analise_json, args.saida_jsonl)
    pre = carregar_pre_registro()
    analise = json.loads(args.analise_json.read_text(encoding="utf-8"))
    finalistas = analise["finalistas"]
    prompts = carregar_prompts(pre)
    seeds = [int(seed) for seed in pre["etapa_b_geracao"]["seeds"]]
    modelos = {
        "v11": (args.modelo_v11, args.shards_v11),
        "v12": (args.modelo_v12, args.shards_v12),
    }
    papeis_secundarios = ["baseline", "melhor_nll", "melhor_faixa_unigrama"]
    planos = [
        ("ctx_1_0", ["--ctx", "1.0"], finalistas, False),
        ("cascata", ["--sem-snn"], condicoes_por_papel(finalistas, papeis_secundarios), False),
        ("snn_pura", [], condicoes_por_papel(finalistas, ["baseline", "melhor_nll"]), False),
        ("ctx_1_0_superficie", ["--ctx", "1.0"], condicoes_por_papel(finalistas, ["baseline", "melhor_nll"]), True),
    ]
    existentes = []
    chaves_existentes = set()
    if args.retomar and args.saida_jsonl.exists():
        for linha in args.saida_jsonl.read_text(encoding="utf-8").splitlines():
            if linha.strip():
                registro = json.loads(linha)
                existentes.append(registro)
                chaves_existentes.add(chave_celula_geracao(registro))
    args.saida_jsonl.parent.mkdir(parents=True, exist_ok=True)
    modo_arquivo = "a" if args.retomar else "w"
    ambiente, removidas = ambiente_limpo()
    tarefas = []
    for modelo, (caminho_modelo, shards) in modelos.items():
        for modo, args_modo, condicoes, superficie in planos:
            for condicao in condicoes:
                for prompt in prompts:
                    for seed in seeds:
                        registro_base = {
                            "modelo": modelo,
                            "modo": modo,
                            "superficie_lex_morph": superficie,
                            "condicao": condicao["nome"],
                            "prompt_id": prompt["id"],
                            "seed": seed,
                        }
                        if chave_celula_geracao(registro_base) in chaves_existentes:
                            continue
                        comando = [
                            str(args.bin),
                            "--modelo", str(caminho_modelo),
                            "--shards", str(shards),
                            "--continuar",
                            "--n", str(pre["etapa_b_geracao"]["n"]),
                            "--seed", str(seed),
                            "--explore", str(pre["etapa_b_geracao"]["explore"]),
                            "--diagnostico-mecanismo",
                            "--reset-geracao",
                        ]
                        comando.extend(args_modo)
                        if superficie:
                            comando.append("--superficie-lex-morph")
                        comando.extend([
                            "--peso-unigrama", str(condicao["peso_unigrama"]),
                            "--support-minimo", str(condicao["support_minimo"]),
                            "--poda-minima", str(condicao["poda_minima"]),
                            prompt["prompt"],
                        ])
                        tarefas.append((registro_base, condicao, prompt, comando))
    total_planejado = len(existentes) + len(tarefas)
    feitas = len(existentes)

    def executar(tarefa):
        registro_base, condicao, prompt, comando = tarefa
        inicio = time.perf_counter()
        processo = subprocess.run(
            comando,
            cwd=RAIZ,
            env=ambiente,
            text=True,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            check=False,
        )
        tempo_parede = time.perf_counter() - inicio
        parse = parse_saida_gerar(processo.stdout)
        texto = parse.pop("texto", "")
        registro = dict(registro_base)
        registro.update({
            "papeis": condicao["papeis"],
            "parametros": {
                "peso_unigrama": condicao["peso_unigrama"],
                "support_minimo": condicao["support_minimo"],
                "poda_minima": condicao["poda_minima"],
            },
            "prompt": prompt["prompt"],
            "comando": comando,
            "ambiente_amadeus_removido": removidas,
            "trabalhadores": args.trabalhadores,
            "retorno": processo.returncode,
            "ok": processo.returncode == 0 and bool(texto),
            "tempo_parede_s": tempo_parede,
            "texto": texto,
            "texto_sha256": hashlib.sha256(texto.encode("utf-8")).hexdigest(),
            "stdout": processo.stdout,
            "stderr": processo.stderr,
        })
        registro.update(parse)
        registro.update(metricas_geracao(prompt["prompt"], texto))
        return registro

    with args.saida_jsonl.open(modo_arquivo, encoding="utf-8") as saida:
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.trabalhadores) as executor:
            for registro in executor.map(executar, tarefas):
                saida.write(json.dumps(registro, ensure_ascii=False, sort_keys=True) + "\n")
                saida.flush()
                existentes.append(registro)
                feitas += 1
                if feitas % 25 == 0 or feitas == total_planejado:
                    print(f"geracao {feitas}/{total_planejado}", flush=True)
    resumo = resumir_geracao(existentes)
    resumo["trabalhadores"] = args.trabalhadores
    args.resumo_json.parent.mkdir(parents=True, exist_ok=True)
    args.resumo_json.write_text(json.dumps(resumo, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps({"celulas": resumo["celulas"], "falhas": resumo["falhas"]}, sort_keys=True))
    return 0 if resumo["falhas"] == 0 else 1


def comando_resumir_geracao(args: argparse.Namespace) -> int:
    recusar_cego(args.entrada, args.saida_jsonl, args.resumo_json)
    registros = []
    for linha in args.entrada.read_text(encoding="utf-8").splitlines():
        if not linha.strip():
            continue
        registro = json.loads(linha)
        registro.update(metricas_geracao(registro["prompt"], registro["texto"]))
        registros.append(registro)
    args.saida_jsonl.parent.mkdir(parents=True, exist_ok=True)
    with args.saida_jsonl.open("w", encoding="utf-8") as saida:
        for registro in registros:
            saida.write(json.dumps(registro, ensure_ascii=False, sort_keys=True) + "\n")
    resumo = resumir_geracao(registros)
    resumo["trabalhadores"] = registros[0].get("trabalhadores", 1) if registros else 1
    resumo["metricas_recalculadas_do_bruto"] = True
    args.resumo_json.parent.mkdir(parents=True, exist_ok=True)
    args.resumo_json.write_text(json.dumps(resumo, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps({"celulas": resumo["celulas"], "falhas": resumo["falhas"]}, sort_keys=True))
    return 0 if resumo["falhas"] == 0 else 1


def comando_equivalencia(args: argparse.Namespace) -> int:
    recusar_cego(args.bin, args.bin_base, args.modelo, args.saida_json)
    pre = carregar_pre_registro()
    prompts = carregar_prompts(pre)[:12]
    todos_modos = [
        ("snn_pura", []),
        ("ctx_1_0", ["--ctx", "1.0"]),
        ("cascata", ["--sem-snn"]),
        ("snn_fatorado", ["--snn-fatorado"]),
        ("duas_fases", ["--sem-snn", "--dois-fases"]),
    ]
    if args.modos:
        pedidos = {item.strip() for item in args.modos.split(",") if item.strip()}
        modos = [item for item in todos_modos if item[0] in pedidos]
        if len(modos) != len(pedidos):
            raise ValueError(f"modo de equivalencia desconhecido: {args.modos}")
    else:
        modos = todos_modos
    ambiente, removidas = ambiente_limpo()
    existentes = []
    chaves_existentes = set()
    if args.retomar and args.saida_json.exists():
        anterior = json.loads(args.saida_json.read_text(encoding="utf-8"))
        for registro in anterior.get("registros", []):
            if all(saida["retorno"] == 0 and saida["texto"] for saida in registro["saidas"].values()):
                existentes.append(registro)
                chaves_existentes.add((registro["modo"], registro["prompt_id"]))
    tarefas = [
        (modo, args_modo, prompt)
        for modo, args_modo in modos
        for prompt in prompts
        if (modo, prompt["id"]) not in chaves_existentes
    ]

    def executar(tarefa):
        modo, args_modo, prompt = tarefa
        saidas = {}
        for rotulo, binario, explicito in (
            ("base", args.bin_base, False),
            ("branch_padrao", args.bin, False),
            ("branch_explicito", args.bin, True),
        ):
            comando = [
                str(binario),
                "--modelo", str(args.modelo),
                "--shards", str(args.shards),
                "--continuar", "--n", "60", "--seed", "7", "--explore", "0",
                "--reset-geracao",
            ]
            comando.extend(args_modo)
            if explicito:
                comando.extend(["--peso-unigrama", "0.1", "--support-minimo", "500", "--poda-minima", "2"])
            comando.append(prompt["prompt"])
            inicio = time.perf_counter()
            processo = subprocess.run(
                comando, cwd=RAIZ, env=ambiente, text=True,
                stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False,
            )
            parse = parse_saida_gerar(processo.stdout)
            texto = parse.get("texto", "")
            saidas[rotulo] = {
                "comando": comando,
                "retorno": processo.returncode,
                "tempo_parede_s": time.perf_counter() - inicio,
                "texto": texto,
                "texto_sha256": hashlib.sha256(texto.encode("utf-8")).hexdigest(),
                "stdout": processo.stdout,
                "stderr": processo.stderr,
            }
        return {
            "modo": modo,
            "prompt_id": prompt["id"],
            "prompt": prompt["prompt"],
            "base_igual_branch_padrao": saidas["base"]["texto_sha256"] == saidas["branch_padrao"]["texto_sha256"],
            "branch_padrao_igual_explicito": saidas["branch_padrao"]["texto_sha256"] == saidas["branch_explicito"]["texto_sha256"],
            "saidas": saidas,
        }

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.trabalhadores) as executor:
        novos = list(executor.map(executar, tarefas))
    registros_por_chave = {(r["modo"], r["prompt_id"]): r for r in existentes}
    for registro in novos:
        registros_por_chave[(registro["modo"], registro["prompt_id"])] = registro
    ordem_modos = {modo: indice for indice, (modo, _args) in enumerate(todos_modos)}
    ordem_prompts = {prompt["id"]: indice for indice, prompt in enumerate(prompts)}
    registros = sorted(
        registros_por_chave.values(),
        key=lambda r: (ordem_modos.get(r["modo"], 99), ordem_prompts.get(r["prompt_id"], 99)),
    )
    for registro in registros:
        print(f"equivalencia {registro['modo']} {registro['prompt_id']}", flush=True)
    resumo = {}
    for modo, _args_modo in todos_modos:
        itens = [item for item in registros if item["modo"] == modo]
        resumo[modo] = {
            "prompts": len(itens),
            "base_igual_branch_padrao": sum(1 for item in itens if item["base_igual_branch_padrao"]),
            "branch_padrao_igual_explicito": sum(1 for item in itens if item["branch_padrao_igual_explicito"]),
            "falhas": sum(1 for item in itens for saida in item["saidas"].values() if saida["retorno"] != 0 or not saida["texto"]),
        }
    saida = {
        "trabalhadores": args.trabalhadores,
        "ambiente_amadeus_removido": removidas,
        "resumo": resumo,
        "registros": registros,
    }
    args.saida_json.parent.mkdir(parents=True, exist_ok=True)
    args.saida_json.write_text(json.dumps(saida, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    print(json.dumps(resumo, sort_keys=True))
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="comando", required=True)

    p = sub.add_parser("selecionar")
    p.add_argument("--split", type=Path, required=True)
    p.add_argument("--corpus-dir", type=Path, required=True)
    p.add_argument("--saida-json", type=Path, required=True)
    p.add_argument("--saida-lista", type=Path, required=True)
    p.set_defaults(func=comando_selecionar)

    p = sub.add_parser("analisar-cache")
    p.add_argument("--cache-v11", type=Path, required=True)
    p.add_argument("--cache-v12", type=Path, required=True)
    p.add_argument("--saida-json", type=Path, required=True)
    p.add_argument("--saida-md", type=Path, required=True)
    p.set_defaults(func=comando_analisar_cache)

    p = sub.add_parser("gerar")
    p.add_argument("--bin", type=Path, required=True)
    p.add_argument("--modelo-v11", type=Path, required=True)
    p.add_argument("--shards-v11", type=Path, required=True)
    p.add_argument("--modelo-v12", type=Path, required=True)
    p.add_argument("--shards-v12", type=Path, required=True)
    p.add_argument("--analise-json", type=Path, required=True)
    p.add_argument("--saida-jsonl", type=Path, required=True)
    p.add_argument("--resumo-json", type=Path, required=True)
    p.add_argument("--retomar", action="store_true")
    p.add_argument("--trabalhadores", type=int, default=1)
    p.set_defaults(func=comando_gerar)

    p = sub.add_parser("resumir-geracao")
    p.add_argument("--entrada", type=Path, required=True)
    p.add_argument("--saida-jsonl", type=Path, required=True)
    p.add_argument("--resumo-json", type=Path, required=True)
    p.set_defaults(func=comando_resumir_geracao)

    p = sub.add_parser("equivalencia")
    p.add_argument("--bin", type=Path, required=True)
    p.add_argument("--bin-base", type=Path, required=True)
    p.add_argument("--modelo", type=Path, required=True)
    p.add_argument("--shards", type=Path, required=True)
    p.add_argument("--saida-json", type=Path, required=True)
    p.add_argument("--trabalhadores", type=int, default=1)
    p.add_argument("--modos", default="")
    p.add_argument("--retomar", action="store_true")
    p.set_defaults(func=comando_equivalencia)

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
