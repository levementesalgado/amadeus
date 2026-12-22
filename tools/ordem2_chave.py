#!/usr/bin/env python3
"""Orquestrador reproduzivel da Ordem 2 do AMADEUS.

Somente biblioteca padrao. Analisa cache held-out v2 com baseline historico
e contrafactual somando fontes, roda guardas de geracao baseline contra
--soma-duplicatas-contexto e confere equivalencia desligado. Recusa entradas
ligadas ao pacote cego.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import math
import os
import random
import statistics
import subprocess
import sys
import time
from collections import defaultdict
from pathlib import Path
from typing import Iterable, Mapping, Sequence

RAIZ = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(RAIZ / "tools"))
from avaliacao import holm, metricas_texto  # noqa: E402
from ordem1_varredura import ambiente_limpo, carregar_prompts, parse_saida_gerar, recusar_cego  # noqa: E402

PRE_REGISTRO = RAIZ / "eval" / "ordem2_pre_registro.json"
PISO_PROB = 1e-12
CONDICOES = [
    "baseline",
    "soma_duplicatas",
    "trunca_fronteira",
    "soma_e_trunca",
    "sem_ordem_2",
    "sem_ordens_3_a_9",
    "somente_ordens_1_e_2",
    "sem_poda_com_soma",
]
PRIMARIAS = ["soma_duplicatas", "trunca_fronteira", "soma_e_trunca"]


def carregar_pre() -> dict:
    return json.loads(PRE_REGISTRO.read_text(encoding="utf-8"))


def media(valores: Iterable[float]) -> float:
    lista = list(valores)
    return sum(lista) / len(lista) if lista else 0.0


def quantil(valores: Sequence[float], q: float) -> float:
    if not valores:
        return 0.0
    ordenados = sorted(valores)
    pos = (len(ordenados) - 1) * q
    baixo = math.floor(pos)
    alto = math.ceil(pos)
    if baixo == alto:
        return ordenados[int(pos)]
    return ordenados[baixo] * (alto - pos) + ordenados[alto] * (pos - baixo)


def resumo_distribuicao(valores: Sequence[float]) -> dict:
    return {
        "media": media(valores),
        "mediana": quantil(valores, 0.5),
        "p75": quantil(valores, 0.75),
        "p90": quantil(valores, 0.9),
        "p99": quantil(valores, 0.99),
        "maximo": max(valores) if valores else 0.0,
    }


def ler_cache(caminho: Path) -> tuple[dict, list[dict], list[dict], dict]:
    recusar_cego(caminho)
    metadata = None
    artigos: list[dict] = []
    tokens: list[dict] = []
    fim: dict = {}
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
    if int(metadata.get("versao_cache", 0)) < 2:
        raise ValueError(f"cache sem campos da Ordem 2: {caminho}")
    return metadata, artigos, tokens, fim


def ordem_usada(condicao: str, ordem: int, distancia_fronteira: int) -> bool:
    if condicao in {"trunca_fronteira", "soma_e_trunca"} and ordem > distancia_fronteira:
        return False
    if condicao == "sem_ordem_2" and ordem == 2:
        return False
    if condicao == "sem_ordens_3_a_9" and ordem >= 3:
        return False
    if condicao == "somente_ordens_1_e_2" and ordem > 2:
        return False
    return True


def usa_soma(condicao: str) -> bool:
    return condicao in {"soma_duplicatas", "soma_e_trunca", "sem_poda_com_soma"}


def metricas_token(metadata: Mapping, registro: Mapping, condicao: str) -> dict:
    """NLL e massa clause crua sem GRAPH para uma condicao contrafactual."""
    total_lex = float(metadata["total_lex"])
    soma_unigrama = float(metadata["soma_unigrama"])
    peso = 0.10
    support_minimo = 500.0
    poda = 0.0 if condicao == "sem_poda_com_soma" else 2.0
    faixa_ouro = int(registro["faixa_ouro"])
    distancia = int(registro.get("distancia_fronteira", 999))
    numerador = peso * float(registro["unigrama_ouro"]) / total_lex if total_lex > 0 else 0.0
    denominador = peso * soma_unigrama / total_lex if total_lex > 0 else 0.0
    denominador_legado = denominador
    massa_ordem: list[float] = []
    massa_podada = 0.0
    lambdas = metadata["lambdas_por_ordem_e_faixa"]
    somado = usa_soma(condicao)
    for indice, ordem in enumerate(registro["ordens"]):
        numero = indice + 1
        massa = 0.0
        oportunidade = bool(ordem[0])
        if oportunidade and ordem_usada(condicao, numero, distancia):
            if somado:
                hit = bool(ordem[8])
                soma = float(ordem[9])
                ouro = float(ordem[10])
                total_faixas = ordem[12]
                mantido = total_faixas if poda <= 0 else ordem[13]
            else:
                hit = bool(ordem[1])
                soma = float(ordem[2])
                ouro = float(ordem[3])
                total_faixas = ordem[5]
                mantido = ordem[7]
            if hit and soma > 0:
                suporte = min(1.0, soma / support_minimo)
                for faixa in range(3):
                    lam = float(lambdas[indice][faixa])
                    massa += lam * suporte * float(mantido[faixa]) / soma
                    massa_podada += (
                        lam * suporte * (float(total_faixas[faixa]) - float(mantido[faixa])) / soma
                    )
                denominador += massa
                denominador_legado += float(lambdas[indice][faixa_ouro]) * suporte
                if ouro > 0 and ouro >= poda:
                    numerador += (
                        float(lambdas[indice][faixa_ouro]) * suporte * ouro / soma
                    )
        massa_ordem.append(massa)
    massa_unigrama = peso * soma_unigrama / total_lex if total_lex > 0 else 0.0
    prob = numerador / denominador if denominador > 0 else 0.0
    prob_legado = numerador / denominador_legado if denominador_legado > 0 else 0.0
    fracoes = [m / denominador if denominador > 0 else 0.0 for m in massa_ordem]
    return {
        "nll": -math.log(max(prob, PISO_PROB)),
        "nll_legado": -math.log(max(prob_legado, PISO_PROB)),
        "prob_zero": 1.0 if prob <= 0 else 0.0,
        "fracoes_ordem": fracoes,
        "fracao_unigrama": massa_unigrama / denominador if denominador > 0 else 0.0,
        "fracao_podada_relativa": massa_podada / (denominador + massa_podada)
        if denominador + massa_podada > 0
        else 0.0,
        "maior_ordem_massa_001": max(
            [i + 1 for i, f in enumerate(fracoes) if f >= 0.001], default=0
        ),
        "maior_ordem_massa_01": max(
            [i + 1 for i, f in enumerate(fracoes) if f >= 0.01], default=0
        ),
    }


def bootstrap_delta(deltas: Sequence[float], reamostragens: int, seed: int) -> dict:
    if not deltas:
        raise ValueError("bootstrap sem artigos")
    rng = random.Random(seed)
    n = len(deltas)
    medias = []
    for _ in range(reamostragens):
        medias.append(sum(deltas[rng.randrange(n)] for _ in range(n)) / n)
    medias.sort()
    observado = media(deltas)
    if observado <= 0:
        p = sum(1 for m in medias if m >= 0) / len(medias)
    else:
        p = sum(1 for m in medias if m <= 0) / len(medias)
    return {
        "delta": observado,
        "ic95": [medias[int(0.025 * len(medias))], medias[min(len(medias) - 1, int(0.975 * len(medias)))]],
        "p_bootstrap": p,
        "artigos": n,
    }


def faixa_soma(soma: float) -> str:
    if soma <= 0:
        return "0"
    if soma < 2:
        return "1"
    if soma < 5:
        return "2_a_4"
    if soma < 20:
        return "5_a_19"
    if soma < 100:
        return "20_a_99"
    if soma < 500:
        return "100_a_499"
    return "500_ou_mais"


def posicao_faixa(distancia: int) -> str:
    if distancia <= 4:
        return str(distancia)
    if distancia <= 9:
        return "5_a_9"
    return "10_ou_mais"


def analisar_modelo(metadata: dict, tokens: list[dict]) -> dict:
    por_artigo_condicao: dict[str, dict[str, list[dict]]] = defaultdict(lambda: defaultdict(list))
    metricas: dict[str, list[dict]] = {c: [] for c in CONDICOES}
    for registro in tokens:
        for condicao in CONDICOES:
            m = metricas_token(metadata, registro, condicao)
            metricas[condicao].append(m)
            por_artigo_condicao[registro["artigo"]][condicao].append(m)

    artigos = sorted(por_artigo_condicao)
    comparacoes: dict[str, dict] = {}
    p_primarias: dict[str, float] = {}
    for condicao in CONDICOES:
        if condicao == "baseline":
            continue
        deltas = []
        deltas_legado = []
        for artigo in artigos:
            base = por_artigo_condicao[artigo]["baseline"]
            atual = por_artigo_condicao[artigo][condicao]
            deltas.append(media(m["nll"] for m in atual) - media(m["nll"] for m in base))
            deltas_legado.append(
                media(m["nll_legado"] for m in atual)
                - media(m["nll_legado"] for m in base)
            )
        boot = bootstrap_delta(deltas, 10000, 20261222)
        boot_legado = bootstrap_delta(deltas_legado, 10000, 20261222)
        comparacoes[condicao] = {
            "nll": boot,
            "nll_legado": boot_legado,
            "familia": "primaria" if condicao in PRIMARIAS else "diagnostica",
        }
        if condicao in PRIMARIAS:
            p_primarias[condicao] = boot["p_bootstrap"]
    ajustados = holm(p_primarias)
    for condicao in PRIMARIAS:
        comparacoes[condicao]["nll"]["holm"] = ajustados[condicao]

    resumo_condicoes = {}
    for condicao in CONDICOES:
        ms = metricas[condicao]
        resumo_condicoes[condicao] = {
            "nll_token": media(m["nll"] for m in ms),
            "nll_legado_token": media(m["nll_legado"] for m in ms),
            "prob_zero": media(m["prob_zero"] for m in ms),
            "fracao_unigrama": media(m["fracao_unigrama"] for m in ms),
            "fracoes_ordem": [
                media(m["fracoes_ordem"][i] for m in ms) for i in range(9)
            ],
            "fracao_podada_relativa": media(m["fracao_podada_relativa"] for m in ms),
            "fallback_maior_ordem_massa_001": media(
                m["maior_ordem_massa_001"] for m in ms
            ),
            "fallback_maior_ordem_massa_01": media(
                m["maior_ordem_massa_01"] for m in ms
            ),
        }

    # Contribuicao leave-one-order-out a partir das condicoes diagnosticas
    # e de variantes calculadas sob demanda para cada ordem.
    contribuicao: dict[str, dict] = {}
    base_nll_artigo = {
        artigo: media(m["nll"] for m in por_artigo_condicao[artigo]["baseline"])
        for artigo in artigos
    }
    for ordem_numero in range(1, 10):
        deltas = []
        for artigo in artigos:
            registros = [r for r in tokens if r["artigo"] == artigo]
            valores = []
            for registro in registros:
                copia = dict(registro)
                ordens = [list(o) for o in registro["ordens"]]
                ordens[ordem_numero - 1][0] = False
                copia["ordens"] = ordens
                valores.append(metricas_token(metadata, copia, "baseline")["nll"])
            deltas.append(media(valores) - base_nll_artigo[artigo])
        contribuicao[str(ordem_numero)] = bootstrap_delta(deltas, 10000, 20261222)

    por_ordem: dict[str, dict] = {}
    estratos: dict[str, dict] = {}
    for indice in range(9):
        numero = indice + 1
        oportunidades = [r for r in tokens if bool(r["ordens"][indice][0])]
        n = len(oportunidades)

        def taxa(pred) -> float:
            return sum(1 for r in oportunidades if pred(r["ordens"][indice])) / n if n else 0.0

        hits = [r for r in oportunidades if bool(r["ordens"][indice][1])]
        hits_somados = [r for r in oportunidades if bool(r["ordens"][indice][8])]
        por_ordem[str(numero)] = {
            "oportunidades": n,
            "hit": taxa(lambda o: bool(o[1])),
            "hit_somado": taxa(lambda o: bool(o[8])),
            "ouro_presente": taxa(lambda o: float(o[3]) > 0),
            "ouro_presente_somado": taxa(lambda o: float(o[10]) > 0),
            "ouro_presente_dado_hit": (
                sum(1 for r in hits if float(r["ordens"][indice][3]) > 0) / len(hits)
                if hits
                else 0.0
            ),
            "ouro_presente_dado_hit_somado": (
                sum(1 for r in hits_somados if float(r["ordens"][indice][10]) > 0)
                / len(hits_somados)
                if hits_somados
                else 0.0
            ),
            "ouro_mantido_poda2": taxa(lambda o: float(o[3]) >= 2.0),
            "ouro_mantido_poda2_somado": taxa(lambda o: float(o[10]) >= 2.0),
            "ouro_so_fonte_posterior": taxa(lambda o: bool(o[19])),
            "ouro_so_table": taxa(lambda o: bool(o[20])),
            "fontes_media": media(float(r["ordens"][indice][14]) for r in oportunidades),
            "fontes_shard_media": media(
                float(r["ordens"][indice][15]) for r in oportunidades
            ),
            "multiplas_fontes": taxa(lambda o: int(o[14]) > 1),
            "multiplos_shards": taxa(lambda o: int(o[15]) > 1),
            "table_tem_chave": taxa(lambda o: bool(o[21])),
            "soma_hit": resumo_distribuicao(
                [float(r["ordens"][indice][2]) for r in hits]
            ),
            "soma_somada_hit": resumo_distribuicao(
                [float(r["ordens"][indice][9]) for r in hits_somados]
            ),
            "candidatos_hit": resumo_distribuicao(
                [float(r["ordens"][indice][4]) for r in hits]
            ),
            "candidatos_somado_hit": resumo_distribuicao(
                [float(r["ordens"][indice][11]) for r in hits_somados]
            ),
            "contagem_ouro_presente": resumo_distribuicao(
                [float(r["ordens"][indice][3]) for r in oportunidades if float(r["ordens"][indice][3]) > 0]
            ),
            "massa_media_baseline": resumo_condicoes["baseline"]["fracoes_ordem"][indice],
            "massa_media_soma": resumo_condicoes["soma_duplicatas"]["fracoes_ordem"][indice],
            "contribuicao_leave_one_out": contribuicao[str(numero)],
        }

        grupos: dict[str, list[dict]] = defaultdict(list)
        for r in oportunidades:
            distancia = int(r.get("distancia_fronteira", 999))
            grupos["interno" if numero <= distancia else "atravessa_fronteira"].append(r)
            grupos[f"posicao_{posicao_faixa(distancia)}"].append(r)
            profundidade = int(r.get("profundidade_alvo", 0))
            grupos[f"profundidade_{min(profundidade, 2)}"].append(r)
            grupos[f"faixa_ouro_{int(r['faixa_ouro'])}"].append(r)
            grupos[f"classe_ouro_{int(r.get('classe_ouro', 0))}"].append(r)
            grupos[f"classe_anterior_{int(r.get('classe_anterior', 0))}"].append(r)
            grupos[f"soma_{faixa_soma(float(r['ordens'][indice][2]))}"].append(r)
        estratos[str(numero)] = {}
        for nome, registros in sorted(grupos.items()):
            m = len(registros)
            estratos[str(numero)][nome] = {
                "oportunidades": m,
                "hit": sum(1 for r in registros if bool(r["ordens"][indice][1])) / m,
                "ouro_presente": sum(
                    1 for r in registros if float(r["ordens"][indice][3]) > 0
                )
                / m,
                "ouro_presente_somado": sum(
                    1 for r in registros if float(r["ordens"][indice][10]) > 0
                )
                / m,
                "ouro_mantido_poda2": sum(
                    1 for r in registros if float(r["ordens"][indice][3]) >= 2.0
                )
                / m,
                "soma_media_hit": media(
                    float(r["ordens"][indice][2])
                    for r in registros
                    if bool(r["ordens"][indice][1])
                ),
            }

    # Concentracao de ordens altas por artigo.
    concentracao = {}
    for numero in range(6, 10):
        indice = numero - 1
        por_artigo = []
        for artigo in artigos:
            registros = [r for r in tokens if r["artigo"] == artigo and bool(r["ordens"][indice][0])]
            por_artigo.append(
                {
                    "artigo": artigo,
                    "hits": sum(1 for r in registros if bool(r["ordens"][indice][1])),
                    "ouro": sum(1 for r in registros if float(r["ordens"][indice][3]) > 0),
                    "soma_hits": sum(float(r["ordens"][indice][2]) for r in registros),
                }
            )
        total_hits = sum(x["hits"] for x in por_artigo)
        total_soma = sum(x["soma_hits"] for x in por_artigo)
        ordenados = sorted(por_artigo, key=lambda x: x["soma_hits"], reverse=True)
        concentracao[str(numero)] = {
            "hits": total_hits,
            "artigos_com_hit": sum(1 for x in por_artigo if x["hits"] > 0),
            "top5_artigos_fracao_soma": (
                sum(x["soma_hits"] for x in ordenados[:5]) / total_soma if total_soma else 0.0
            ),
            "top5_artigos_fracao_hits": (
                sum(x["hits"] for x in ordenados[:5]) / total_hits if total_hits else 0.0
            ),
        }

    fallback = {}
    for nome, pred in [
        ("maior_ordem_hit", lambda o: bool(o[1])),
        ("maior_ordem_hit_somado", lambda o: bool(o[8])),
        ("maior_ordem_ouro_presente", lambda o: float(o[3]) > 0),
        ("maior_ordem_ouro_mantido", lambda o: float(o[3]) >= 2.0),
        ("maior_ordem_ouro_mantido_somado", lambda o: float(o[10]) >= 2.0),
    ]:
        valores = []
        distribuicao: dict[str, int] = defaultdict(int)
        for r in tokens:
            maior = max(
                [i + 1 for i, o in enumerate(r["ordens"]) if bool(o[0]) and pred(o)],
                default=0,
            )
            valores.append(maior)
            distribuicao[str(maior)] += 1
        fallback[nome] = {
            "media": media(valores),
            "distribuicao": dict(sorted(distribuicao.items(), key=lambda kv: int(kv[0]))),
        }

    return {
        "metadata": metadata,
        "tokens_avaliados": len(tokens),
        "artigos": len(artigos),
        "condicoes": resumo_condicoes,
        "comparacoes": comparacoes,
        "por_ordem": por_ordem,
        "estratos": estratos,
        "concentracao_ordens_altas": concentracao,
        "fallback": fallback,
    }


def comando_analisar(args: argparse.Namespace) -> int:
    recusar_cego(args.cache_v11, args.cache_v12, args.saida_json, args.saida_md)
    modelos = {}
    for nome, caminho in [("v11", args.cache_v11), ("v12", args.cache_v12)]:
        metadata, _artigos, tokens, fim = ler_cache(caminho)
        analise = analisar_modelo(metadata, tokens)
        analise["cache_fim"] = fim
        modelos[nome] = analise
    saida = {
        "pre_registro": str(PRE_REGISTRO.relative_to(RAIZ)),
        "modelos": modelos,
    }
    args.saida_json.parent.mkdir(parents=True, exist_ok=True)
    args.saida_json.write_text(
        json.dumps(saida, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    linhas = ["# Analise held-out Ordem 2", ""]
    for nome, modelo in modelos.items():
        linhas.append(f"## {nome}")
        linhas.append("")
        linhas.append("| Condicao | Delta NLL | IC95 | Holm |")
        linhas.append("|---|---:|---|---:|")
        for condicao in PRIMARIAS:
            comp = modelo["comparacoes"][condicao]["nll"]
            linhas.append(
                f"| {condicao} | {comp['delta']:.6f} | [{comp['ic95'][0]:.6f}; {comp['ic95'][1]:.6f}] | {comp.get('holm', 0):.6f} |"
            )
        linhas.append("")
        linhas.append("| Ordem | Hit | Ouro | Ouro dado hit | Ouro somado | Mantido | Mantido somado | Soma med hit | Soma med somada |")
        linhas.append("|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
        for ordem in range(1, 10):
            o = modelo["por_ordem"][str(ordem)]
            linhas.append(
                f"| {ordem} | {o['hit']:.6f} | {o['ouro_presente']:.6f} | {o['ouro_presente_dado_hit']:.6f} | {o['ouro_presente_somado']:.6f} | {o['ouro_mantido_poda2']:.6f} | {o['ouro_mantido_poda2_somado']:.6f} | {o['soma_hit']['mediana']:.3f} | {o['soma_somada_hit']['mediana']:.3f} |"
            )
        linhas.append("")
    args.saida_md.parent.mkdir(parents=True, exist_ok=True)
    args.saida_md.write_text("\n".join(linhas) + "\n", encoding="utf-8")
    print(json.dumps({"modelos": list(modelos)}, sort_keys=True))
    return 0


def prompts_ordem2() -> list[dict]:
    pre1 = json.loads((RAIZ / "eval" / "ordem1_pre_registro.json").read_text(encoding="utf-8"))
    return carregar_prompts(pre1)


def chave_celula(registro: Mapping) -> tuple:
    return (
        registro["modelo"],
        registro["modo"],
        registro["condicao"],
        registro["prompt_id"],
        int(registro["seed"]),
    )


def comando_gerar(args: argparse.Namespace) -> int:
    recusar_cego(args.bin, args.modelo_v11, args.modelo_v12, args.saida_jsonl)
    prompts = prompts_ordem2()
    seeds = [7, 101, 1009]
    modelos = {
        "v11": (args.modelo_v11, args.shards_v11),
        "v12": (args.modelo_v12, args.shards_v12),
    }
    planos = [
        ("ctx_1_0", ["--ctx", "1.0"]),
        ("cascata", ["--sem-snn"]),
        ("snn_pura", []),
    ]
    existentes: list[dict] = []
    chaves: set[tuple] = set()
    if args.retomar and args.saida_jsonl.exists():
        for linha in args.saida_jsonl.read_text(encoding="utf-8").splitlines():
            if linha.strip():
                registro = json.loads(linha)
                if registro.get("retorno") == 0 and registro.get("texto"):
                    existentes.append(registro)
                    chaves.add(chave_celula(registro))
    ambiente, removidas = ambiente_limpo()
    tarefas = []
    for modelo, (caminho_modelo, shards) in modelos.items():
        for modo, args_modo in planos:
            for condicao in ["baseline", "soma_duplicatas"]:
                for prompt in prompts:
                    for seed in seeds:
                        base = {
                            "modelo": modelo,
                            "modo": modo,
                            "condicao": condicao,
                            "prompt_id": prompt["id"],
                            "seed": seed,
                        }
                        if chave_celula(base) in chaves:
                            continue
                        comando = [
                            str(args.bin),
                            "--modelo", str(caminho_modelo),
                            "--shards", str(shards),
                            "--continuar", "--n", "60",
                            "--seed", str(seed),
                            "--explore", "0",
                            "--diagnostico-mecanismo",
                            "--reset-geracao",
                        ]
                        comando.extend(args_modo)
                        if condicao == "soma_duplicatas":
                            comando.append("--soma-duplicatas-contexto")
                        comando.append(prompt["prompt"])
                        tarefas.append((base, prompt, comando))

    def executar(tarefa):
        base, prompt, comando = tarefa
        inicio = time.perf_counter()
        processo = subprocess.run(
            comando, cwd=RAIZ, env=ambiente, text=True,
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False,
        )
        tempo = time.perf_counter() - inicio
        parse = parse_saida_gerar(processo.stdout)
        texto = parse.get("texto", "")
        registro = {
            **base,
            "prompt": prompt["prompt"],
            "comando": comando,
            "retorno": processo.returncode,
            "tempo_parede_s": tempo,
            "texto": texto,
            "texto_sha256": hashlib.sha256(texto.encode("utf-8")).hexdigest(),
            "stdout": processo.stdout,
            "stderr": processo.stderr,
            "parse": parse,
            "metricas": metricas_texto(texto, prompt["prompt"]) if texto else {},
        }
        return registro

    args.saida_jsonl.parent.mkdir(parents=True, exist_ok=True)
    modo = "a" if args.retomar else "w"
    novos: list[dict] = []
    with args.saida_jsonl.open(modo, encoding="utf-8") as saida:
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.trabalhadores) as executor:
            for registro in executor.map(executar, tarefas):
                novos.append(registro)
                saida.write(json.dumps(registro, ensure_ascii=False, sort_keys=True) + "\n")
                saida.flush()
    todos = existentes + novos
    resumo = resumir_geracao(todos)
    resumo["ambiente_removido"] = removidas
    resumo["celulas_planejadas"] = len(todos)
    args.resumo_json.parent.mkdir(parents=True, exist_ok=True)
    args.resumo_json.write_text(
        json.dumps(resumo, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(json.dumps({"celulas": len(todos), "falhas": resumo["falhas"]}, sort_keys=True))
    return 0 if resumo["falhas"] == 0 else 1


def resumir_geracao(registros: list[dict]) -> dict:
    grupos: dict[tuple, list[dict]] = defaultdict(list)
    for r in registros:
        grupos[(r["modelo"], r["modo"], r["condicao"])].append(r)
    resumo: dict[str, dict] = {}
    for chave, itens in sorted(grupos.items()):
        nome = "/".join(chave)
        metricas = [r.get("metricas", {}) for r in itens if r.get("metricas")]
        parses = [r.get("parse", {}) for r in itens if r.get("parse")]
        campos_metricas = [
            "distinct_1", "distinct_2", "distinct_3", "distinct_4",
            "maior_ngrama_repetido", "taxa_loop_4", "taxa_numero",
            "taxa_markup", "taxa_codigo", "taxa_pontuacao", "palavras",
            "retencao_entidades_prompt",
        ]
        campos_diag = [
            "tempo_geracao_s", "tok_por_segundo", "massa_unigrama",
            "massa_ordem_1", "massa_ordem_2_ou_maior", "massa_graph",
            "poda_relativa", "entropia_bits", "suporte_medio",
            "candidato_suporte_rate", "prob_candidato_media",
            "contexto_hit_rate", "lastro_freq_rate", "lastro_med_rate",
            "lastro_rara_rate", "lastro_fora_rate", "lastro_cnt_medio",
        ]
        resumo[nome] = {
            "celulas": len(itens),
            "falhas": sum(1 for r in itens if r.get("retorno") != 0 or not r.get("texto")),
            "tempo_parede_mediano_s": statistics.median(
                [float(r["tempo_parede_s"]) for r in itens]
            ) if itens else 0.0,
            "tempo_parede_medio_s": media(float(r["tempo_parede_s"]) for r in itens),
        }
        for campo in campos_metricas:
            valores = [float(m[campo]) for m in metricas if campo in m]
            if valores:
                resumo[nome][campo] = media(valores)
        for campo in campos_diag:
            valores = [float(d[campo]) for d in parses if campo in d]
            if valores:
                resumo[nome][campo] = media(valores)
        for ordem in range(1, 10):
            valores = []
            hits = []
            for d in parses:
                massa = d.get("massa_ordem", {})
                if str(ordem) in massa:
                    valores.append(float(massa[str(ordem)]))
                hit = d.get("hit_por_ordem", {}).get(str(ordem))
                if hit:
                    hits.append(float(hit["hit_rate"]))
            if valores:
                resumo[nome][f"massa_ordem_{ordem}"] = media(valores)
            if hits:
                resumo[nome][f"hit_ordem_{ordem}"] = media(hits)
    return {
        "falhas": sum(1 for r in registros if r.get("retorno") != 0 or not r.get("texto")),
        "grupos": resumo,
    }


def comando_resumir(args: argparse.Namespace) -> int:
    recusar_cego(args.entrada, args.resumo_json)
    registros = [
        json.loads(linha)
        for linha in args.entrada.read_text(encoding="utf-8").splitlines()
        if linha.strip()
    ]
    resumo = resumir_geracao(registros)
    args.resumo_json.write_text(
        json.dumps(resumo, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(json.dumps({"celulas": len(registros), "falhas": resumo["falhas"]}, sort_keys=True))
    return 0


def comando_equivalencia(args: argparse.Namespace) -> int:
    recusar_cego(args.bin, args.bin_base, args.modelo, args.saida_json)
    prompts = prompts_ordem2()[:12]
    modos_todos = [
        ("snn_pura", []),
        ("ctx_1_0", ["--ctx", "1.0"]),
        ("cascata", ["--sem-snn"]),
        ("snn_fatorado", ["--snn-fatorado"]),
        ("duas_fases", ["--sem-snn", "--dois-fases"]),
    ]
    if args.modos:
        pedidos = {x.strip() for x in args.modos.split(",") if x.strip()}
        modos = [m for m in modos_todos if m[0] in pedidos]
        if len(modos) != len(pedidos):
            raise ValueError(f"modo desconhecido: {args.modos}")
    else:
        modos = modos_todos
    ambiente, removidas = ambiente_limpo()
    existentes: list[dict] = []
    chaves: set[tuple] = set()
    if args.retomar and args.saida_json.exists():
        anterior = json.loads(args.saida_json.read_text(encoding="utf-8"))
        for registro in anterior.get("registros", []):
            if all(s["retorno"] == 0 and s["texto"] for s in registro["saidas"].values()):
                existentes.append(registro)
                chaves.add((registro["modo"], registro["prompt_id"]))
    tarefas = [
        (modo, args_modo, prompt)
        for modo, args_modo in modos
        for prompt in prompts
        if (modo, prompt["id"]) not in chaves
    ]

    def executar(tarefa):
        modo, args_modo, prompt = tarefa
        saidas = {}
        for rotulo, binario in [("base", args.bin_base), ("branch_desligado", args.bin)]:
            comando = [
                str(binario), "--modelo", str(args.modelo),
                "--shards", str(args.shards),
                "--continuar", "--n", "60", "--seed", "7", "--explore", "0",
                "--reset-geracao",
            ]
            comando.extend(args_modo)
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
            "base_igual_branch_desligado": (
                saidas["base"]["texto_sha256"]
                == saidas["branch_desligado"]["texto_sha256"]
            ),
            "saidas": saidas,
        }

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.trabalhadores) as executor:
        novos = list(executor.map(executar, tarefas))
    por_chave = {(r["modo"], r["prompt_id"]): r for r in existentes}
    for r in novos:
        por_chave[(r["modo"], r["prompt_id"])] = r
    registros = [por_chave[k] for k in sorted(por_chave)]
    saida = {
        "ambiente_removido": removidas,
        "registros": registros,
        "iguais": sum(1 for r in registros if r["base_igual_branch_desligado"]),
        "total": len(registros),
        "falhas": sum(
            1
            for r in registros
            for s in r["saidas"].values()
            if s["retorno"] != 0 or not s["texto"]
        ),
    }
    args.saida_json.parent.mkdir(parents=True, exist_ok=True)
    args.saida_json.write_text(
        json.dumps(saida, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(json.dumps({"iguais": saida["iguais"], "total": saida["total"], "falhas": saida["falhas"]}, sort_keys=True))
    return 0 if saida["iguais"] == saida["total"] and saida["falhas"] == 0 else 1


def main() -> int:
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="comando", required=True)

    p = sub.add_parser("analisar-cache")
    p.add_argument("--cache-v11", type=Path, required=True)
    p.add_argument("--cache-v12", type=Path, required=True)
    p.add_argument("--saida-json", type=Path, required=True)
    p.add_argument("--saida-md", type=Path, required=True)
    p.set_defaults(func=comando_analisar)

    p = sub.add_parser("gerar")
    p.add_argument("--bin", type=Path, required=True)
    p.add_argument("--modelo-v11", type=Path, required=True)
    p.add_argument("--shards-v11", type=Path, required=True)
    p.add_argument("--modelo-v12", type=Path, required=True)
    p.add_argument("--shards-v12", type=Path, required=True)
    p.add_argument("--saida-jsonl", type=Path, required=True)
    p.add_argument("--resumo-json", type=Path, required=True)
    p.add_argument("--retomar", action="store_true")
    p.add_argument("--trabalhadores", type=int, default=1)
    p.set_defaults(func=comando_gerar)

    p = sub.add_parser("resumir-geracao")
    p.add_argument("--entrada", type=Path, required=True)
    p.add_argument("--resumo-json", type=Path, required=True)
    p.set_defaults(func=comando_resumir)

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
