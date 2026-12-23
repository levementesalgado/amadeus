#!/usr/bin/env python3
"""Ordem 7: geração para coerência do AMADEUS.

Coleta geração com padrão atual e variantes opt-in de coerência,
classifica quebras por heurística determinística pré-registrada em
docs/ORDEM5_DIAGNOSTICO.md e resume por condição, modelo e estrato.
Não muda padrão, não treina, não versiona artefato.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import json
import re
import statistics
import subprocess
import sys
import time
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from avaliacao import metricas_texto, palavras, retencao_entidades, tokenizar  # noqa: E402

STOP = set("a o as os um uma uns umas de do da dos das em no na nos nas por pelo pela para com sem que e ou mas se ao aos à às foi foram ser são está estão era como quando onde porque depois antes durante sobre entre até mais menos muito já não sim ele ela eles elas você eu me minha seu sua isso essa esse".split())
PRONOMES = {"ele", "ela", "eles", "elas", "dele", "dela", "deles", "delas", "lhe", "lhes"}
NUM_RE = re.compile(r"^\d+(?:[.,]\d+)?$")


def conteudo(texto: str) -> set[str]:
    return {p for p in palavras(texto) if p not in STOP and len(p) > 2}


def frases(texto: str) -> list[str]:
    partes = [p.strip() for p in re.split(r"[.!?]+", texto) if p.strip()]
    return partes or ([texto.strip()] if texto.strip() else [])


def classificar(prompt: str, texto: str, entidades: list[str]) -> dict:
    """Rubrica heurística pré-registrada. Não é julgamento humano."""
    m = metricas_texto(texto, prompt)
    toks = tokenizar(texto)
    nums = [t for t in toks if NUM_RE.match(t)]
    prompt_tem_numero = any(NUM_RE.match(t) for t in tokenizar(prompt))
    fs = frases(texto)
    tamanhos = [len(palavras(f)) for f in fs]
    ret = retencao_entidades(prompt, texto, entidades) if entidades else 0.0
    ws = palavras(texto)
    metade = len(ws) // 2
    primeira = " ".join(ws[:metade])
    segunda = " ".join(ws[metade:])
    ret1 = retencao_entidades(prompt, primeira, entidades) if entidades else 0.0
    ret2 = retencao_entidades(prompt, segunda, entidades) if entidades else 0.0
    sobre1 = len(conteudo(prompt) & conteudo(primeira))
    sobre2 = len(conteudo(prompt) & conteudo(segunda))
    conteudo_prompt = conteudo(prompt)
    eco = 0.0
    if conteudo_prompt and fs:
        eco = len(conteudo_prompt & conteudo(fs[0])) / len(conteudo_prompt)
    pronomes = sum(1 for p in ws if p in PRONOMES)
    quebras = {
        "numero_sem_funcao": bool(nums) and not prompt_tem_numero,
        "repeticao": m["taxa_loop_4"] > 0 or m["maior_ngrama_repetido"] >= 4,
        "eco_prompt": eco >= 0.6,
        "parada": (not texto.rstrip().endswith((".", "!", "?"))) or (tamanhos and max(tamanhos) > 35),
        "topico": bool(entidades) and (ret == 0.0 or (sobre1 > 0 and sobre2 == 0)),
        "referencia": pronomes > 0 and bool(entidades) and ret == 0.0,
        "sintaxe": (tamanhos and max(tamanhos) > 35)
        or (m["taxa_pontuacao"] < 0.01 and m["palavras"] >= 40),
    }
    # Primeira quebra grave: primeira frase que dispara gatilho local.
    pos_frase = None
    pos_palavras = None
    acumulado = 0
    for i, f in enumerate(fs):
        fw = palavras(f)
        gatilho = (
            (any(NUM_RE.match(t) for t in tokenizar(f)) and not prompt_tem_numero)
            or len(fw) > 35
            or (any(p in PRONOMES for p in fw) and entidades and ret == 0.0)
            or (i >= len(fs) // 2 and sobre1 > 0 and not (conteudo_prompt & conteudo(f)))
        )
        if gatilho:
            pos_frase = i
            pos_palavras = acumulado
            break
        acumulado += len(fw)
    return {
        "metricas": m,
        "quebras": quebras,
        "n_quebras": sum(quebras.values()),
        "retencao_entidades": ret,
        "retencao_primeira_metade": ret1,
        "retencao_segunda_metade": ret2,
        "sobreposicao_primeira": sobre1,
        "sobreposicao_segunda": sobre2,
        "eco_fracao": eco,
        "pronomes_terceira": pronomes,
        "frases": len(fs),
        "maior_frase_palavras": max(tamanhos) if tamanhos else 0,
        "primeira_quebra_frase": pos_frase,
        "primeira_quebra_palavras": pos_palavras,
    }


def remover_prompt(prompt: str, texto: str) -> str:
    """Saída do gerar inclui a semente decompilada; remove as palavras dela."""
    n = len(palavras(prompt))
    partes = texto.split()
    if len(partes) > n:
        return " ".join(partes[n:])
    return texto


def parse_saida(saida: str) -> dict:
    textos = {}
    for linha in saida.splitlines():
        mm = re.match(r"\[(\d+)\] (.+)$", linha.strip())
        if mm:
            textos[int(mm.group(1))] = mm.group(2).strip()
    diag = {}
    md = re.search(
        r"diagnóstico mecanismo: amostras=(\d+) ordem1=([\d.]+) ordem2=([\d.]+) ordem3=([\d.]+).*?unigrama=([\d.]+).*?entropia_bits=([\d.]+).*?prob_candidato_media=([\d.]+)",
        saida,
    )
    if md:
        diag = {
            "amostras": int(md.group(1)),
            "massa_ordem1": float(md.group(2)),
            "massa_ordem2": float(md.group(3)),
            "massa_ordem3": float(md.group(4)),
            "massa_unigrama": float(md.group(5)),
            "entropia_bits": float(md.group(6)),
            "prob_candidato_media": float(md.group(7)),
        }
    ms = re.search(r"superfície lex\+morph: acertos (\d+)/(\d+) \(([\d.]+)%\) \| fallbacks (\d+)(?: \| reparos (\d+))?", saida)
    if ms:
        diag["superficie_acertos"] = int(ms.group(1))
        diag["superficie_total"] = int(ms.group(2))
        diag["superficie_fallbacks"] = int(ms.group(4))
        diag["superficie_fallback_rate"] = (
            int(ms.group(4)) / int(ms.group(2)) if int(ms.group(2)) else 0.0
        )
        diag["superficie_reparos"] = int(ms.group(5) or 0)
        diag["superficie_reparo_rate"] = diag["superficie_reparos"] / int(ms.group(2)) if int(ms.group(2)) else 0.0
    mco = re.search(r"coerência Ordem 7: reranqueios (\d+) \| números bloqueados (\d+) \| entidades escolhidas (\d+)", saida)
    if mco:
        diag["coerencia_reranqueios"] = int(mco.group(1))
        diag["coerencia_numeros_bloqueados"] = int(mco.group(2))
        diag["coerencia_entidades_escolhidas"] = int(mco.group(3))
    mc = re.search(r"contexto: (\d+)/(\d+) consultas acertaram \(([\d.]+)%\)", saida)
    if mc:
        diag["contexto_hit_rate"] = float(mc.group(3)) / 100.0
    ml = re.search(r"lastro: freq (\d+) \| med (\d+) \| rara (\d+) \| fora (\d+)", saida)
    if ml:
        total = sum(int(ml.group(i)) for i in range(1, 5)) or 1
        diag["lastro_rara_fora_rate"] = (int(ml.group(3)) + int(ml.group(4))) / total
    return {"textos": textos, "diagnostico": diag}


def coletar(args: argparse.Namespace) -> int:
    prompts = [json.loads(l) for l in Path(args.prompts).read_text(encoding="utf-8").splitlines() if l.strip()]
    regen = Path(args.regen)
    def base(modelo, *flags):
        return ["--shards", str(regen / "promocao-consolidacao" / f"consolidado-{modelo}"), *flags]

    condicoes = {
        "padrao_atual": lambda modelo: base(modelo),
        "reranqueio": lambda modelo: base(modelo, "--coerencia-reranqueio"),
        "portao_numero": lambda modelo: base(modelo, "--coerencia-portao-numero"),
        "reranqueio_numero": lambda modelo: base(
            modelo, "--coerencia-reranqueio", "--coerencia-portao-numero"
        ),
        "reranqueio_numero_entidades": lambda modelo: base(
            modelo,
            "--coerencia-reranqueio",
            "--coerencia-portao-numero",
            "--coerencia-entidades",
        ),
        "parada_natural": lambda modelo: base(modelo, "--coerencia-parada-natural"),
    }
    tarefas = []
    for modelo in ("v11", "v12"):
        for condicao, extra in condicoes.items():
            for p in prompts:
                cmd = [
                    args.bin, "--modelo", str(regen / "training" / f"wikipedia_{modelo}.gguf"),
                    *extra(modelo), "--ctx", "1.0", "--continuar", "--reset-geracao",
                    "--diagnostico-mecanismo", "--n", "60", "--reps", "3", "--seed", "7",
                    p["prompt"],
                ]
                tarefas.append((modelo, condicao, p, cmd))

    def rodar(tarefa):
        modelo, condicao, p, cmd = tarefa
        inicio = time.time()
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=600)
        parede = time.time() - inicio
        parse = parse_saida(proc.stdout)
        registros = []
        for rep in range(3):
            bruto = parse["textos"].get(rep, "")
            texto = remover_prompt(p["prompt"], bruto)
            reg = {
                "modelo": modelo, "condicao": condicao, "prompt_id": p["id"],
                "estrato": p["estrato"], "prompt": p["prompt"],
                "entidades": p["entidades"], "rep": rep, "seed_efetiva": 7 + rep,
                "texto_bruto": bruto, "texto": texto,
                "retorno": proc.returncode, "tempo_parede_processo_s": parede,
                "diagnostico_processo": parse["diagnostico"],
                "stderr_cauda": proc.stderr[-500:],
            }
            reg.update(classificar(p["prompt"], texto, p["entidades"]))
            registros.append(reg)
        return registros

    saida = Path(args.saida)
    saida.parent.mkdir(parents=True, exist_ok=True)
    feitos = 0
    with saida.open("w", encoding="utf-8") as f, concurrent.futures.ThreadPoolExecutor(max_workers=args.paralelo) as ex:
        for registros in ex.map(rodar, tarefas):
            for reg in registros:
                f.write(json.dumps(reg, ensure_ascii=False, sort_keys=True) + "\n")
            feitos += 1
            print(f"processo {feitos}/{len(tarefas)}", flush=True)
    print(f"celulas={feitos * 3} saida={saida}")
    return 0


def media(valores):
    valores = [v for v in valores if v is not None]
    return statistics.fmean(valores) if valores else None


def resumir(registros: list[dict]) -> dict:
    grupos: dict[str, list[dict]] = defaultdict(list)
    for r in registros:
        grupos[f"{r['condicao']}/{r['modelo']}"].append(r)
        grupos[f"{r['condicao']}/todos"].append(r)
        grupos[f"estrato/{r['estrato']}"].append(r) if r["condicao"] == "padrao_atual" else None
    resumo = {}
    tipos = ["numero_sem_funcao", "repeticao", "eco_prompt", "parada", "topico", "referencia", "sintaxe"]
    for nome, rs in sorted(grupos.items()):
        item = {
            "celulas": len(rs),
            "falhas": sum(1 for r in rs if r["retorno"] != 0 or not r["texto"]),
            "n_quebras_medio": media([r["n_quebras"] for r in rs]),
            "sem_quebra_grave_rate": media([1.0 if r["primeira_quebra_frase"] is None else 0.0 for r in rs]),
            "primeira_quebra_palavras_mediana": (
                statistics.median([r["primeira_quebra_palavras"] for r in rs if r["primeira_quebra_palavras"] is not None])
                if any(r["primeira_quebra_palavras"] is not None for r in rs) else None
            ),
            "retencao_entidades": media([r["retencao_entidades"] for r in rs]),
            "retencao_primeira_metade": media([r["retencao_primeira_metade"] for r in rs]),
            "retencao_segunda_metade": media([r["retencao_segunda_metade"] for r in rs]),
            "frases": media([r["frases"] for r in rs]),
            "quebras_por_60_palavras": media(
                [r["n_quebras"] * 60.0 / max(1, r["metricas"]["palavras"]) for r in rs]
            ),
            "tempo_parede_processo_mediano_s": statistics.median(
                [r["tempo_parede_processo_s"] for r in rs]
            ),
            "maior_frase_palavras": media([r["maior_frase_palavras"] for r in rs]),
        }
        for t in tipos:
            item[f"quebra_{t}_rate"] = media([1.0 if r["quebras"][t] else 0.0 for r in rs])
        for met in ("distinct_1", "distinct_2", "taxa_loop_4", "taxa_numero", "taxa_pontuacao", "palavras"):
            item[met] = media([r["metricas"][met] for r in rs])
        for diag in ("massa_unigrama", "massa_ordem1", "massa_ordem2", "massa_ordem3", "entropia_bits", "contexto_hit_rate", "superficie_fallback_rate", "superficie_reparo_rate", "coerencia_reranqueios", "coerencia_numeros_bloqueados", "coerencia_entidades_escolhidas"):
            vals = [r["diagnostico_processo"].get(diag) for r in rs]
            if any(v is not None for v in vals):
                item[diag] = media(vals)
        resumo[nome] = item
    return resumo


def analisar(args: argparse.Namespace) -> int:
    registros = [json.loads(l) for l in Path(args.entrada).read_text(encoding="utf-8").splitlines() if l.strip()]
    resumo = {"celulas": len(registros), "grupos": resumir(registros)}
    Path(args.saida).write_text(json.dumps(resumo, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    for nome, item in resumo["grupos"].items():
        print(nome, json.dumps(item, ensure_ascii=False, sort_keys=True))
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("coletar")
    c.add_argument("--bin", required=True)
    c.add_argument("--regen", required=True)
    c.add_argument("--prompts", default="eval/prompts_ordem5.jsonl")
    c.add_argument("--saida", required=True)
    c.add_argument("--paralelo", type=int, default=3)
    c.set_defaults(fn=coletar)
    a = sub.add_parser("analisar")
    a.add_argument("--entrada", required=True)
    a.add_argument("--saida", required=True)
    a.set_defaults(fn=analisar)
    args = ap.parse_args()
    return args.fn(args)


if __name__ == "__main__":
    raise SystemExit(main())
