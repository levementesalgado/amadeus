#!/usr/bin/env python3
"""Ordem 8: portão ampliado de número e dígito do AMADEUS.

Coleta geração nos conjuntos de desenvolvimento e número legítimo,
classifica com a rubrica das Ordens 5 e 7 mais métricas de dígito
pré-registradas em docs/ORDEM8_PORTAO_AMPLIADO.md. Não muda padrão.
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
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from ordem7_coerencia import classificar, media, parse_saida, remover_prompt  # noqa: E402
from avaliacao import tokenizar  # noqa: E402

LEXICO_EXCECAO = [
    "quantos", "quantas", "quanto", "quanta", "que ano", "a que horas",
    "qual é a temperatura", "temperatura", "data", "ano", "hora", "horas",
    "preço", "custa", "idade", "distância", "quilômetros", "gramas",
    "metros", "litros", "por cento",
]


def prompt_pede_numero(prompt: str) -> bool:
    if any(c.isdigit() for c in prompt):
        return True
    texto = " " + re.sub(r"[^\wÀ-ÿ]+", " ", prompt.lower()).strip() + " "
    return any(f" {termo} " in texto for termo in LEXICO_EXCECAO)


def metricas_digito(prompt: str, texto: str) -> dict:
    toks = tokenizar(texto)
    com_digito = [t for t in toks if any(c.isdigit() for c in t)]
    digitos_prompt = re.findall(r"\d+(?:[.,]\d+)?", prompt)
    return {
        "tem_digito": bool(com_digito),
        "tokens_com_digito": len(com_digito),
        "taxa_tokens_digito": len(com_digito) / len(toks) if toks else 0.0,
        "quebra_digito_sem_funcao": bool(com_digito) and not prompt_pede_numero(prompt),
        "presenca_digito_legitimo": bool(com_digito) if prompt_pede_numero(prompt) else None,
        "retencao_digito_exato": (
            media([1.0 if d in texto else 0.0 for d in digitos_prompt])
            if digitos_prompt else None
        ),
    }


def coletar(args: argparse.Namespace) -> int:
    regen = Path(args.regen)

    def base(modelo, *flags):
        return ["--shards", str(regen / "promocao-consolidacao" / f"consolidado-{modelo}"), *flags]

    conjuntos = {
        "desenvolvimento": (
            args.prompts_dev,
            {
                "padrao_atual": lambda m: base(m),
                "portao_estreito": lambda m: base(m, "--coerencia-portao-numero"),
                "portao_ampliado_total": lambda m: base(m, "--coerencia-portao-digito"),
            },
        ),
        "numero_legitimo": (
            args.prompts_legitimo,
            {
                "padrao_atual": lambda m: base(m),
                "portao_estreito": lambda m: base(m, "--coerencia-portao-numero"),
                "portao_ampliado_total": lambda m: base(m, "--coerencia-portao-digito"),
                "portao_ampliado_excecao": lambda m: base(m, "--coerencia-portao-digito-excecao"),
            },
        ),
    }
    tarefas = []
    for conjunto, (arquivo, condicoes) in conjuntos.items():
        prompts = [json.loads(l) for l in Path(arquivo).read_text(encoding="utf-8").splitlines() if l.strip()]
        for modelo in ("v11", "v12"):
            for condicao, extra in condicoes.items():
                for p in prompts:
                    cmd = [
                        args.bin, "--modelo", str(regen / "training" / f"wikipedia_{modelo}.gguf"),
                        *extra(modelo), "--ctx", "1.0", "--continuar", "--reset-geracao",
                        "--diagnostico-mecanismo", "--n", "60", "--reps", "3", "--seed", "7",
                        p["prompt"],
                    ]
                    tarefas.append((conjunto, modelo, condicao, p, cmd))

    def rodar(tarefa):
        conjunto, modelo, condicao, p, cmd = tarefa
        inicio = time.time()
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=600)
        parede = time.time() - inicio
        parse = parse_saida(proc.stdout)
        registros = []
        for rep in range(3):
            bruto = parse["textos"].get(rep, "")
            texto = remover_prompt(p["prompt"], bruto)
            reg = {
                "conjunto": conjunto, "modelo": modelo, "condicao": condicao,
                "prompt_id": p["id"], "estrato": p["estrato"], "prompt": p["prompt"],
                "entidades": p["entidades"], "rep": rep, "seed_efetiva": 7 + rep,
                "texto_bruto": bruto, "texto": texto,
                "retorno": proc.returncode, "tempo_parede_processo_s": parede,
                "diagnostico_processo": parse["diagnostico"],
                "stderr_cauda": proc.stderr[-500:],
            }
            reg.update(classificar(p["prompt"], texto, p["entidades"]))
            reg.update(metricas_digito(p["prompt"], texto))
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


def resumir(registros: list[dict]) -> dict:
    grupos: dict[str, list[dict]] = defaultdict(list)
    for r in registros:
        grupos[f"{r['conjunto']}/{r['condicao']}/todos"].append(r)
        grupos[f"{r['conjunto']}/{r['condicao']}/{r['modelo']}"].append(r)
        grupos[f"{r['conjunto']}/estrato/{r['estrato']}/{r['condicao']}"].append(r)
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
            "frases": media([r["frases"] for r in rs]),
            "quebras_por_60_palavras": media([r["n_quebras"] * 60.0 / max(1, r["metricas"]["palavras"]) for r in rs]),
            "tempo_parede_processo_mediano_s": statistics.median([r["tempo_parede_processo_s"] for r in rs]),
            "maior_frase_palavras": media([r["maior_frase_palavras"] for r in rs]),
            "textos_com_digito_rate": media([1.0 if r["tem_digito"] else 0.0 for r in rs]),
            "taxa_tokens_digito": media([r["taxa_tokens_digito"] for r in rs]),
            "quebra_digito_sem_funcao_rate": media([1.0 if r["quebra_digito_sem_funcao"] else 0.0 for r in rs]),
            "presenca_digito_legitimo_rate": media([
                1.0 if r["presenca_digito_legitimo"] else 0.0
                for r in rs if r["presenca_digito_legitimo"] is not None
            ]),
            "retencao_digito_exato": media([r["retencao_digito_exato"] for r in rs]),
        }
        for t in tipos:
            item[f"quebra_{t}_rate"] = media([1.0 if r["quebras"][t] else 0.0 for r in rs])
        for met in ("distinct_1", "distinct_2", "taxa_loop_4", "taxa_numero", "taxa_pontuacao", "palavras"):
            item[met] = media([r["metricas"][met] for r in rs])
        for diag in ("massa_unigrama", "massa_ordem1", "massa_ordem2", "massa_ordem3", "entropia_bits", "contexto_hit_rate", "superficie_fallback_rate", "superficie_reparo_rate", "coerencia_numeros_bloqueados"):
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
        if "/estrato/" not in nome:
            print(nome, json.dumps(item, ensure_ascii=False, sort_keys=True))
    return 0


def main() -> int:
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("coletar")
    c.add_argument("--bin", required=True)
    c.add_argument("--regen", required=True)
    c.add_argument("--prompts-dev", default="eval/prompts_ordem5.jsonl")
    c.add_argument("--prompts-legitimo", default="eval/prompts_ordem8_numero_legitimo.jsonl")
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
