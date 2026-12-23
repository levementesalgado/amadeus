#!/usr/bin/env python3
"""Orquestrador reproduzivel da Ordem 3 do AMADEUS.

Seleciona recorte novo para as ordens, analisa caches v3, roda guardas de
geracao e equivalencia desligado. Recusa entradas ligadas ao pacote cego.
Somente biblioteca padrao.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import math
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
from ordem1_varredura import (  # noqa: E402
    ambiente_limpo,
    caminho_artigo,
    carregar_prompts,
    ler_secao_split,
    parse_saida_gerar,
    recusar_cego,
    selecionar_artigos,
    sha256_arquivo,
)
from ordem2_chave import resumir_geracao  # noqa: E402

PRE = RAIZ / "eval" / "ordem3_pre_registro.json"
PISO = 1e-12
LIMIARES = [0.0, 0.5, 0.9999, 2.0]


def media(valores: Iterable[float]) -> float:
    lista = list(valores)
    return sum(lista) / len(lista) if lista else 0.0


def selecionar(args: argparse.Namespace) -> int:
    recusar_cego(args.split, args.corpus_dir, args.excluir_lista, args.saida_dir)
    excluir = {
        linha.strip()
        for linha in args.excluir_lista.read_text(encoding="utf-8").splitlines()
        if linha.strip()
    }
    resultado = {}
    for nome, secao, quantidade in [
        ("primario", "wiki_held_out", 96),
        ("estresse", "wiki_excluidos_filtro", 48),
    ]:
        nomes = [n for n in ler_secao_split(args.split, secao) if n not in excluir]
        selecionados = selecionar_artigos(nomes, quantidade, 20261223)
        for item in selecionados:
            caminho = caminho_artigo(args.corpus_dir, item["artigo"])
            item.update(
                arquivo=caminho.name,
                bytes=caminho.stat().st_size,
                sha256=sha256_arquivo(caminho),
                split=secao,
            )
        args.saida_dir.mkdir(parents=True, exist_ok=True)
        (args.saida_dir / f"artigos-{nome}.txt").write_text(
            "\n".join(item["artigo"] for item in selecionados) + "\n", encoding="utf-8"
        )
        resultado[nome] = {
            "secao": secao,
            "disponiveis_apos_exclusao": len(nomes),
            "artigos": selecionados,
        }
    saida = {
        "seed_selecao": 20261223,
        "excluidos_ordens_anteriores": len(excluir),
        "recortes": resultado,
    }
    (args.saida_dir / "selecao.json").write_text(
        json.dumps(saida, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(json.dumps({k: len(v["artigos"]) for k, v in resultado.items()}, sort_keys=True))
    return 0


def ler_cache(caminho: Path) -> tuple[dict, list[dict], list[dict], dict]:
    recusar_cego(caminho)
    metadata = None
    artigos, tokens, fim = [], [], {}
    with caminho.open(encoding="utf-8") as arquivo:
        for linha in arquivo:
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
                raise ValueError(f"tipo desconhecido {tipo!r}")
    if metadata is None or not artigos or not tokens:
        raise ValueError(f"cache incompleto: {caminho}")
    if int(metadata.get("versao_cache", 0)) < 3:
        raise ValueError(f"cache sem campos v3: {caminho}")
    return metadata, artigos, tokens, fim


def lambdas_escaladas(metadata: Mapping, escala: Sequence[float]) -> list[list[float]]:
    originais = metadata["lambdas_por_ordem_e_faixa"]
    resultado = [[0.0, 0.0, 0.0] for _ in originais]
    for faixa in range(3):
        valores = []
        for n, ordem in enumerate(originais):
            g = escala[0] if n == 0 else escala[1] if n == 1 else escala[2]
            valores.append(float(ordem[faixa]) * g)
        soma = sum(valores)
        for n, valor in enumerate(valores):
            resultado[n][faixa] = valor / soma if soma > 0 else 0.0
    return resultado


def metricas_token(
    metadata: Mapping,
    registro: Mapping,
    *,
    somado: bool,
    trunca: bool,
    peso: float = 0.10,
    support: float = 500.0,
    poda: float = 2.0,
    escala: Sequence[float] = (1.0, 1.0, 1.0),
) -> dict:
    if poda not in LIMIARES:
        raise ValueError(f"poda fora do cache: {poda}")
    indice_limiar = LIMIARES.index(poda)
    total_lex = float(metadata["total_lex"])
    soma_unigrama = float(metadata["soma_unigrama"])
    faixa_ouro = int(registro["faixa_ouro"])
    distancia = int(registro.get("distancia_fronteira", 999))
    lambdas = lambdas_escaladas(metadata, escala)
    numerador = peso * float(registro["unigrama_ouro"]) / total_lex if total_lex else 0.0
    denominador = peso * soma_unigrama / total_lex if total_lex else 0.0
    denominador_legado = denominador
    massa_ordem = []
    massa_podada = 0.0
    for indice, ordem in enumerate(registro["ordens"]):
        numero = indice + 1
        massa = 0.0
        if ordem[0] and not (trunca and numero > distancia):
            if somado:
                hit, soma, ouro = bool(ordem[8]), float(ordem[9]), float(ordem[10])
                total_faixas = ordem[12]
                mantido = ordem[24][indice_limiar]
            else:
                hit, soma, ouro = bool(ordem[1]), float(ordem[2]), float(ordem[3])
                total_faixas = ordem[5]
                mantido = ordem[23][indice_limiar]
            if hit and soma > 0:
                suporte = min(1.0, soma / support)
                for faixa in range(3):
                    lam = lambdas[indice][faixa]
                    massa += lam * suporte * float(mantido[faixa]) / soma
                    massa_podada += (
                        lam
                        * suporte
                        * (float(total_faixas[faixa]) - float(mantido[faixa]))
                        / soma
                    )
                denominador += massa
                denominador_legado += lambdas[indice][faixa_ouro] * suporte
                if ouro > 0 and ouro >= poda:
                    numerador += lambdas[indice][faixa_ouro] * suporte * ouro / soma
        massa_ordem.append(massa)
    prob = numerador / denominador if denominador > 0 else 0.0
    prob_legado = numerador / denominador_legado if denominador_legado > 0 else 0.0
    return {
        "nll": -math.log(max(prob, PISO)),
        "nll_legado": -math.log(max(prob_legado, PISO)),
        "prob_zero": 1.0 if prob <= 0 else 0.0,
        "fracao_unigrama": (peso * soma_unigrama / total_lex / denominador)
        if denominador > 0 and total_lex
        else 0.0,
        "fracoes_ordem": [m / denominador if denominador > 0 else 0.0 for m in massa_ordem],
        "fracao_podada_relativa": massa_podada / (denominador + massa_podada)
        if denominador + massa_podada > 0
        else 0.0,
    }


def bootstrap(deltas: Sequence[float], seed: int = 20261223) -> dict:
    rng = random.Random(seed)
    n = len(deltas)
    medias = sorted(
        sum(deltas[rng.randrange(n)] for _ in range(n)) / n for _ in range(10000)
    )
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


def celulas_parametros() -> tuple[list[dict], list[tuple[str, str]]]:
    celulas: dict[str, dict] = {}

    def nome(support, poda, peso=0.10, escala=(1.0, 1.0, 1.0), rotulo=""):
        base = f"s{support:g}_p{poda:g}_w{peso:g}"
        if escala != (1.0, 1.0, 1.0):
            base += "_l" + "-".join(f"{x:g}" for x in escala)
        return base + (f"_{rotulo}" if rotulo else "")

    def adicionar(support, poda, peso=0.10, escala=(1.0, 1.0, 1.0)):
        chave = nome(support, poda, peso, escala)
        celulas[chave] = {
            "nome": chave,
            "support": float(support),
            "poda": float(poda),
            "peso": float(peso),
            "escala": list(escala),
        }
        return chave

    referencias = {}
    for support in [25, 100, 500]:
        for poda in [0.9999, 2.0]:
            referencias[(support, poda)] = adicionar(support, poda)
    r = referencias[(500, 2.0)]
    c = referencias[(100, 0.9999)]
    contrastes: list[tuple[str, str]] = []
    for chave in referencias.values():
        if chave != r:
            contrastes.append((chave, r))
    for centro in [r, c]:
        centro_celula = celulas[centro]
        for peso in [0.03, 0.20]:
            chave = adicionar(centro_celula["support"], centro_celula["poda"], peso)
            contrastes.append((chave, centro))
        for escala in [(0.75, 1.0, 1.0), (1.0, 2.0, 2.0)]:
            chave = adicionar(
                centro_celula["support"], centro_celula["poda"], 0.10, escala
            )
            contrastes.append((chave, centro))
    return list(celulas.values()), contrastes


def analisar_modelo(
    metadata: dict,
    tokens: list[dict],
    metadata_cons: dict | None,
    tokens_cons: list[dict] | None,
) -> dict:
    condicoes: dict[str, list[dict]] = {}
    definicoes = {
        "baseline": (metadata, tokens, False, False),
        "soma": (metadata, tokens, True, False),
        "soma_e_trunca": (metadata, tokens, True, True),
        "trunca": (metadata, tokens, False, True),
    }
    if metadata_cons is not None and tokens_cons is not None:
        if len(tokens_cons) != len(tokens):
            raise ValueError("cache consolidado com tokens divergentes")
        definicoes["consolidado"] = (metadata_cons, tokens_cons, False, False)
        definicoes["consolidado_e_trunca"] = (metadata_cons, tokens_cons, False, True)
        definicoes["consolidado_soma_cache"] = (metadata_cons, tokens_cons, True, False)
    for nome, (meta, registros, somado, trunca) in definicoes.items():
        condicoes[nome] = [
            metricas_token(meta, registro, somado=somado, trunca=trunca)
            for registro in registros
        ]

    artigos = [registro["artigo"] for registro in tokens]

    def comparacao(atual: str, referencia: str) -> dict:
        por_artigo: dict[str, dict[str, list[float]]] = defaultdict(
            lambda: defaultdict(list)
        )
        legado: dict[str, dict[str, list[float]]] = defaultdict(lambda: defaultdict(list))
        for artigo, a, b in zip(artigos, condicoes[atual], condicoes[referencia]):
            por_artigo[artigo][atual].append(a["nll"])
            por_artigo[artigo][referencia].append(b["nll"])
            legado[artigo][atual].append(a["nll_legado"])
            legado[artigo][referencia].append(b["nll_legado"])
        nomes = sorted(por_artigo)
        deltas = [
            media(por_artigo[a][atual]) - media(por_artigo[a][referencia]) for a in nomes
        ]
        deltas_legado = [
            media(legado[a][atual]) - media(legado[a][referencia]) for a in nomes
        ]
        return {"nll": bootstrap(deltas), "nll_legado": bootstrap(deltas_legado)}

    primarias = {
        "soma_contra_baseline": comparacao("soma", "baseline"),
        "soma_trunca_contra_soma": comparacao("soma_e_trunca", "soma"),
    }
    ajustados = holm({k: v["nll"]["p_bootstrap"] for k, v in primarias.items()})
    for nome, valor in ajustados.items():
        primarias[nome]["nll"]["holm"] = valor
    equivalencias = {}
    if "consolidado" in condicoes:
        equivalencias["consolidado_contra_soma"] = comparacao("consolidado", "soma")
        equivalencias["consolidado_trunca_contra_soma_trunca"] = comparacao(
            "consolidado_e_trunca", "soma_e_trunca"
        )
        equivalencias["consolidado_soma_cache_contra_consolidado"] = comparacao(
            "consolidado_soma_cache", "consolidado"
        )

    resumo = {}
    for nome, metricas in condicoes.items():
        resumo[nome] = {
            "nll_token": media(m["nll"] for m in metricas),
            "nll_legado_token": media(m["nll_legado"] for m in metricas),
            "prob_zero": media(m["prob_zero"] for m in metricas),
            "fracao_unigrama": media(m["fracao_unigrama"] for m in metricas),
            "fracoes_ordem": [
                media(m["fracoes_ordem"][i] for m in metricas) for i in range(9)
            ],
            "fracao_podada_relativa": media(
                m["fracao_podada_relativa"] for m in metricas
            ),
        }

    celulas, contrastes = celulas_parametros()
    metricas_celulas: dict[str, list[dict]] = {}
    for celula in celulas:
        metricas_celulas[celula["nome"]] = [
            metricas_token(
                metadata,
                registro,
                somado=True,
                trunca=True,
                peso=celula["peso"],
                support=celula["support"],
                poda=celula["poda"],
                escala=celula["escala"],
            )
            for registro in tokens
        ]
    # Diagnosticas de identidade e direcao, fora da familia.
    diagnosticas = {}
    for nome_diag, kwargs in {
        "poda_0_R": {"poda": 0.0},
        "poda_0p5_R": {"poda": 0.5},
        "support_5": {"support": 5.0, "poda": 0.9999},
        "support_1000": {"support": 1000.0},
        "ordem1_maior_R": {"escala": (1.25, 1.0, 1.0)},
        "altas_menor_R": {"escala": (1.0, 0.5, 0.5)},
    }.items():
        valores = [
            metricas_token(metadata, registro, somado=True, trunca=True, **kwargs)
            for registro in tokens
        ]
        diagnosticas[nome_diag] = {
            "nll_token": media(m["nll"] for m in valores),
            "delta_token_contra_R": media(m["nll"] for m in valores)
            - media(m["nll"] for m in metricas_celulas["s500_p2_w0.1"]),
        }

    def comparacao_celulas(atual: str, referencia: str) -> dict:
        por_artigo: dict[str, dict[str, list[float]]] = defaultdict(
            lambda: defaultdict(list)
        )
        legado: dict[str, dict[str, list[float]]] = defaultdict(lambda: defaultdict(list))
        for artigo, a, b in zip(
            artigos, metricas_celulas[atual], metricas_celulas[referencia]
        ):
            por_artigo[artigo][atual].append(a["nll"])
            por_artigo[artigo][referencia].append(b["nll"])
            legado[artigo][atual].append(a["nll_legado"])
            legado[artigo][referencia].append(b["nll_legado"])
        nomes = sorted(por_artigo)
        return {
            "nll": bootstrap(
                [media(por_artigo[a][atual]) - media(por_artigo[a][referencia]) for a in nomes]
            ),
            "nll_legado": bootstrap(
                [media(legado[a][atual]) - media(legado[a][referencia]) for a in nomes]
            ),
        }

    resultados_contrastes = []
    p_valores = {}
    for indice, (atual, referencia) in enumerate(contrastes):
        resultado = comparacao_celulas(atual, referencia)
        chave = f"{atual}__contra__{referencia}"
        p_valores[chave] = resultado["nll"]["p_bootstrap"]
        resultados_contrastes.append(
            {"celula": atual, "referencia": referencia, **resultado}
        )
    ajustados = holm(p_valores)
    for resultado in resultados_contrastes:
        chave = f"{resultado['celula']}__contra__{resultado['referencia']}"
        resultado["nll"]["holm"] = ajustados[chave]

    return {
        "artigos": len(set(artigos)),
        "tokens": len(tokens),
        "resumo_condicoes": resumo,
        "primarias": primarias,
        "equivalencias": equivalencias,
        "celulas_parametros": [
            {
                **celula,
                "nll_token": media(m["nll"] for m in metricas_celulas[celula["nome"]]),
                "nll_legado_token": media(
                    m["nll_legado"] for m in metricas_celulas[celula["nome"]]
                ),
                "fracao_unigrama": media(
                    m["fracao_unigrama"] for m in metricas_celulas[celula["nome"]]
                ),
            }
            for celula in celulas
        ],
        "contrastes_parametros": resultados_contrastes,
        "diagnosticas_parametros": diagnosticas,
    }


def analisar(args: argparse.Namespace) -> int:
    caches = {}
    for modelo in ["v11", "v12"]:
        meta, _, tokens, fim = ler_cache(getattr(args, f"cache_{modelo}"))
        meta_cons = tokens_cons = None
        caminho_cons = getattr(args, f"cache_consolidado_{modelo}")
        if caminho_cons:
            meta_cons, _, tokens_cons, _ = ler_cache(caminho_cons)
        caches[modelo] = analisar_modelo(meta, tokens, meta_cons, tokens_cons)
        caches[modelo]["fim_cache"] = fim
        caches[modelo]["metadata_resumo"] = {
            chave: meta.get(chave)
            for chave in [
                "versao_cache",
                "ordem_clause",
                "dim_mask_clause",
                "shards_clause",
                "contextos_shard_clause",
                "contextos_table_clause",
                "contextos_pending_clause",
            ]
        }
    estresse = None
    if args.cache_estresse_v11 and args.cache_estresse_v12:
        estresse = {}
        for modelo in ["v11", "v12"]:
            meta, _, tokens, fim = ler_cache(getattr(args, f"cache_estresse_{modelo}"))
            estresse[modelo] = analisar_modelo(meta, tokens, None, None)
            estresse[modelo]["fim_cache"] = fim
    saida = {"primario": caches, "estresse": estresse}
    args.saida_json.parent.mkdir(parents=True, exist_ok=True)
    args.saida_json.write_text(
        json.dumps(saida, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    linhas = ["# Analise Ordem 3", ""]
    for modelo, dados in caches.items():
        linhas.append(f"## {modelo} primario")
        for nome, resumo in dados["resumo_condicoes"].items():
            linhas.append(f"- {nome}: NLL token {resumo['nll_token']:.6f}")
        for nome, comp in dados["primarias"].items():
            linhas.append(
                f"- {nome}: delta {comp['nll']['delta']:.6f}, IC95 {comp['nll']['ic95']}, Holm {comp['nll'].get('holm')}"
            )
        for nome, comp in dados["equivalencias"].items():
            linhas.append(
                f"- {nome}: delta {comp['nll']['delta']:.6f}, IC95 {comp['nll']['ic95']}"
            )
    args.saida_md.write_text("\n".join(linhas) + "\n", encoding="utf-8")
    print(json.dumps({"modelos": list(caches), "estresse": bool(estresse)}, sort_keys=True))
    return 0


def prompts() -> list[dict]:
    pre1 = json.loads((RAIZ / "eval" / "ordem1_pre_registro.json").read_text(encoding="utf-8"))
    return carregar_prompts(pre1)


def gerar(args: argparse.Namespace) -> int:
    recusar_cego(args.bin, args.saida_jsonl)
    finalista = json.loads(args.finalista_json.read_text(encoding="utf-8"))
    modelos = {
        "v11": (args.modelo_v11, args.shards_v11, args.consolidado_v11),
        "v12": (args.modelo_v12, args.shards_v12, args.consolidado_v12),
    }
    condicoes = {
        "baseline": ("original", []),
        "soma": ("original", ["--soma-duplicatas-contexto"]),
        "consolidado": ("consolidado", []),
        "soma_e_trunca": (
            "original",
            ["--soma-duplicatas-contexto", "--trunca-fronteira-clausula"],
        ),
        "consolidado_e_trunca": ("consolidado", ["--trunca-fronteira-clausula"]),
        "finalista": (
            "original",
            [
                "--soma-duplicatas-contexto",
                "--trunca-fronteira-clausula",
                "--peso-unigrama",
                str(finalista["peso"]),
                "--support-minimo",
                str(finalista["support"]),
                "--poda-minima",
                str(finalista["poda"]),
                "--escala-lambda-ordem1",
                str(finalista["escala"][0]),
                "--escala-lambda-ordem2",
                str(finalista["escala"][1]),
                "--escala-lambda-ordens3a9",
                str(finalista["escala"][2]),
            ],
        ),
    }
    existentes, chaves = [], set()
    if args.retomar and args.saida_jsonl.exists():
        for linha in args.saida_jsonl.read_text(encoding="utf-8").splitlines():
            if linha.strip():
                registro = json.loads(linha)
                if registro.get("retorno") == 0 and registro.get("texto"):
                    existentes.append(registro)
                    chaves.add(
                        (
                            registro["modelo"],
                            registro["modo"],
                            registro["condicao"],
                            registro["prompt_id"],
                            int(registro["seed"]),
                        )
                    )
    ambiente, removidas = ambiente_limpo()
    tarefas = []
    for modelo, (caminho_modelo, shards, consolidado) in modelos.items():
        planos = [("ctx_1_0", ["--ctx", "1.0"], list(condicoes), [7, 101, 1009])]
        planos.append(("snn_pura", [], ["baseline", "soma"], [7]))
        for modo, args_modo, nomes_condicoes, seeds in planos:
            for condicao in nomes_condicoes:
                fonte, flags = condicoes[condicao]
                dir_shards = consolidado if fonte == "consolidado" else shards
                for prompt in prompts():
                    for seed in seeds:
                        base = {
                            "modelo": modelo,
                            "modo": modo,
                            "condicao": condicao,
                            "prompt_id": prompt["id"],
                            "seed": seed,
                        }
                        chave = (
                            modelo,
                            modo,
                            condicao,
                            prompt["id"],
                            seed,
                        )
                        if chave in chaves:
                            continue
                        comando = [
                            str(args.bin),
                            "--modelo",
                            str(caminho_modelo),
                            "--shards",
                            str(dir_shards),
                            "--continuar",
                            "--n",
                            "60",
                            "--seed",
                            str(seed),
                            "--explore",
                            "0",
                            "--diagnostico-mecanismo",
                            "--reset-geracao",
                        ]
                        comando.extend(args_modo)
                        comando.extend(flags)
                        comando.append(prompt["prompt"])
                        tarefas.append((base, prompt, comando))

    def executar(tarefa):
        base, prompt, comando = tarefa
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
        parse = parse_saida_gerar(processo.stdout)
        texto = parse.get("texto", "")
        return {
            **base,
            "prompt": prompt["prompt"],
            "comando": comando,
            "retorno": processo.returncode,
            "tempo_parede_s": time.perf_counter() - inicio,
            "texto": texto,
            "texto_sha256": hashlib.sha256(texto.encode("utf-8")).hexdigest(),
            "stdout": processo.stdout,
            "stderr": processo.stderr,
            "parse": parse,
            "metricas": metricas_texto(texto, prompt["prompt"]) if texto else {},
        }

    args.saida_jsonl.parent.mkdir(parents=True, exist_ok=True)
    novos = []
    with args.saida_jsonl.open("a" if args.retomar else "w", encoding="utf-8") as saida:
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.trabalhadores) as executor:
            for registro in executor.map(executar, tarefas):
                novos.append(registro)
                saida.write(json.dumps(registro, ensure_ascii=False, sort_keys=True) + "\n")
                saida.flush()
    todos = existentes + novos
    resumo = resumir_geracao(todos)
    # Identidade de textos pareados consolidado contra soma e finalista.
    indice = {
        (r["modelo"], r["modo"], r["condicao"], r["prompt_id"], int(r["seed"])): r
        for r in todos
    }
    pares = {}
    for a, b in [
        ("consolidado", "soma"),
        ("consolidado_e_trunca", "soma_e_trunca"),
        ("finalista", "soma_e_trunca"),
        ("soma", "baseline"),
    ]:
        iguais = total = 0
        for chave, registro in indice.items():
            if chave[2] != a:
                continue
            outro = indice.get((chave[0], chave[1], b, chave[3], chave[4]))
            if outro:
                total += 1
                iguais += registro["texto_sha256"] == outro["texto_sha256"]
        pares[f"{a}_contra_{b}"] = {"iguais": iguais, "total": total}
    resumo["textos_pareados"] = pares
    resumo["finalista"] = finalista
    resumo["ambiente_removido"] = removidas
    resumo["celulas_planejadas"] = len(todos)
    args.resumo_json.write_text(
        json.dumps(resumo, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    print(json.dumps({"celulas": len(todos), "falhas": resumo["falhas"]}, sort_keys=True))
    return 0 if resumo["falhas"] == 0 else 1


def equivalencia(args: argparse.Namespace) -> int:
    # Reusa o desenho da Ordem 2 chamando o modulo como biblioteca nao e
    # possivel sem Namespace compativel; implementacao curta e explicita.
    recusar_cego(args.bin, args.bin_base, args.modelo, args.saida_json)
    ambiente, removidas = ambiente_limpo()
    modos = [
        ("snn_pura", []),
        ("ctx_1_0", ["--ctx", "1.0"]),
        ("cascata", ["--sem-snn"]),
        ("snn_fatorado", ["--snn-fatorado"]),
        ("duas_fases", ["--sem-snn", "--dois-fases"]),
    ]
    if args.modos:
        pedidos = {x.strip() for x in args.modos.split(",") if x.strip()}
        modos = [m for m in modos if m[0] in pedidos]
    existentes, chaves = [], set()
    if args.retomar and args.saida_json.exists():
        anterior = json.loads(args.saida_json.read_text(encoding="utf-8"))
        for registro in anterior.get("registros", []):
            if all(s["retorno"] == 0 and s["texto"] for s in registro["saidas"].values()):
                existentes.append(registro)
                chaves.add((registro["modo"], registro["prompt_id"]))
    tarefas = [
        (modo, args_modo, prompt)
        for modo, args_modo in modos
        for prompt in prompts()[:12]
        if (modo, prompt["id"]) not in chaves
    ]

    def executar(tarefa):
        modo, args_modo, prompt = tarefa
        saidas = {}
        for rotulo, binario in [("base", args.bin_base), ("branch_desligado", args.bin)]:
            comando = [
                str(binario),
                "--modelo",
                str(args.modelo),
                "--shards",
                str(args.shards),
                "--continuar",
                "--n",
                "60",
                "--seed",
                "7",
                "--explore",
                "0",
                "--reset-geracao",
            ]
            comando.extend(args_modo)
            comando.append(prompt["prompt"])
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
            texto = parse_saida_gerar(processo.stdout).get("texto", "")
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
            "base_igual_branch_desligado": saidas["base"]["texto_sha256"]
            == saidas["branch_desligado"]["texto_sha256"],
            "saidas": saidas,
        }

    with concurrent.futures.ThreadPoolExecutor(max_workers=args.trabalhadores) as executor:
        novos = list(executor.map(executar, tarefas))
    por_chave = {(r["modo"], r["prompt_id"]): r for r in existentes + novos}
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

    p = sub.add_parser("selecionar")
    p.add_argument("--split", type=Path, required=True)
    p.add_argument("--corpus-dir", type=Path, required=True)
    p.add_argument("--excluir-lista", type=Path, required=True)
    p.add_argument("--saida-dir", type=Path, required=True)
    p.set_defaults(func=selecionar)

    p = sub.add_parser("analisar-cache")
    for modelo in ["v11", "v12"]:
        p.add_argument(f"--cache-{modelo}", type=Path, required=True)
        p.add_argument(f"--cache-consolidado-{modelo}", type=Path)
        p.add_argument(f"--cache-estresse-{modelo}", type=Path)
    p.add_argument("--saida-json", type=Path, required=True)
    p.add_argument("--saida-md", type=Path, required=True)
    p.set_defaults(func=analisar)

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
    p.set_defaults(func=gerar)

    p = sub.add_parser("equivalencia")
    p.add_argument("--bin", type=Path, required=True)
    p.add_argument("--bin-base", type=Path, required=True)
    p.add_argument("--modelo", type=Path, required=True)
    p.add_argument("--shards", type=Path, required=True)
    p.add_argument("--saida-json", type=Path, required=True)
    p.add_argument("--trabalhadores", type=int, default=1)
    p.add_argument("--modos", default="")
    p.add_argument("--retomar", action="store_true")
    p.set_defaults(func=equivalencia)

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
