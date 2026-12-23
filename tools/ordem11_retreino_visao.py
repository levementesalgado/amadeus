#!/usr/bin/env python3
"""Ordem 11: retreino de visao. Pre-registro em eval/ordem11_pre_registro.json."""
from __future__ import annotations
import argparse, concurrent.futures, json, statistics, subprocess, sys, time
from collections import defaultdict
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from ordem7_coerencia import classificar, media, parse_saida, remover_prompt, conteudo
from avaliacao import palavras, tokenizar

def modelos(regen):
    return {
        "v11": (regen/"training/wikipedia_v11.gguf", regen/"promocao-consolidacao/consolidado-v11"),
        "v12": (regen/"training/wikipedia_v12.gguf", regen/"promocao-consolidacao/consolidado-v12"),
        "v13_lex": (regen/"ordem11/v13_lex.gguf", regen/"ordem11/consolidado-v13_lex"),
        "v14_cls": (regen/"ordem11/v14_cls.gguf", regen/"ordem11/consolidado-v14_cls"),
    }

def coletar(args):
    regen = Path(args.regen)
    conjuntos = {"desenvolvimento": args.prompts_dev, "novos": args.prompts_novos}
    tarefas = []
    for conjunto, arquivo in conjuntos.items():
        prompts = [json.loads(l) for l in Path(arquivo).read_text(encoding="utf-8").splitlines() if l.strip()]
        for modelo, (gguf, shards) in modelos(regen).items():
            if not shards.exists():
                shards = regen/"ordem11"/f"spills-{modelo}"
            for p in prompts:
                cmd = [args.bin, "--modelo", str(gguf), "--shards", str(shards),
                       "--ctx", "1.0", "--continuar", "--reset-geracao",
                       "--n", "60", "--reps", "1", "--seed", "7", p["prompt"]]
                tarefas.append((conjunto, modelo, p, cmd))
    def rodar(t):
        conjunto, modelo, p, cmd = t
        ini = time.time()
        proc = subprocess.run(cmd, capture_output=True, text=True, timeout=900)
        parede = time.time() - ini
        parse = parse_saida(proc.stdout)
        bruto = parse["textos"].get(0, "")
        texto = remover_prompt(p["prompt"], bruto)
        r = {"conjunto": conjunto, "modelo": modelo, "condicao": "padrao_atual",
             "prompt_id": p["id"], "estrato": p["estrato"], "prompt": p["prompt"],
             "entidades": p["entidades"], "rep": 0, "seed_efetiva": 7,
             "texto_bruto": bruto, "texto": texto, "retorno": proc.returncode,
             "tempo_parede_processo_s": parede,
             "diagnostico_processo": parse["diagnostico"], "stderr_cauda": proc.stderr[-300:]}
        r.update(classificar(p["prompt"], texto, p["entidades"]))
        toks = tokenizar(texto)
        r["tem_digito"] = any(any(ch.isdigit() for ch in tok) for tok in toks)
        cp = conteudo(p["prompt"]); ws = palavras(texto)
        r["sobreposicao_5"] = len(cp & conteudo(" ".join(ws[:5]))) / max(1, len(cp))
        r["sobreposicao_10"] = len(cp & conteudo(" ".join(ws[:10]))) / max(1, len(cp))
        return r
    saida = Path(args.saida); saida.parent.mkdir(parents=True, exist_ok=True); feitos = 0
    with saida.open("w", encoding="utf-8") as f, concurrent.futures.ThreadPoolExecutor(max_workers=args.paralelo) as ex:
        for r in ex.map(rodar, tarefas):
            f.write(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n")
            feitos += 1; print(f"processo {feitos}/{len(tarefas)}", flush=True)
    return 0

def resumir(regs):
    grupos = defaultdict(list)
    for r in regs:
        grupos[f"{r['conjunto']}/{r['modelo']}"].append(r)
    out = {}
    for nome, rs in sorted(grupos.items()):
        diag = [r.get("diagnostico_processo") or {} for r in rs]
        out[nome] = {
            "celulas": len(rs), "falhas": sum(1 for r in rs if r["retorno"] != 0 or not r["texto"]),
            "n_quebras_medio": media([r["n_quebras"] for r in rs]),
            "retencao_entidades": media([r["retencao_entidades"] for r in rs]),
            "sobreposicao_5": media([r["sobreposicao_5"] for r in rs]),
            "sobreposicao_10": media([r["sobreposicao_10"] for r in rs]),
            "distinct_1": media([r["metricas"]["distinct_1"] for r in rs]),
            "distinct_2": media([r["metricas"]["distinct_2"] for r in rs]),
            "taxa_loop_4": media([r["metricas"]["taxa_loop_4"] for r in rs]),
            "repeticao_rate": media([1.0 if r["quebras"]["repeticao"] else 0.0 for r in rs]),
            "textos_com_digito_rate": media([1.0 if r["tem_digito"] else 0.0 for r in rs]),
            "frases": media([r["frases"] for r in rs]),
            "palavras": media([r["metricas"]["palavras"] for r in rs]),
            "tempo_mediano_s": statistics.median([r["tempo_parede_processo_s"] for r in rs]),
            "entropia_bits": media([d.get("entropia_bits", 0) for d in diag]),
            "massa_unigrama": media([d.get("massa_unigrama", 0) for d in diag]),
            "massa_ordem1": media([d.get("massa_ordem1", 0) for d in diag]),
            "massa_ordem2": media([d.get("massa_ordem2", 0) for d in diag]),
            "massa_ordem3": media([d.get("massa_ordem3", 0) for d in diag]),
            "contexto_hit_rate": media([d.get("contexto_hit_rate", 0) for d in diag]),
        }
    return out

def analisar(args):
    regs = [json.loads(l) for l in Path(args.entrada).read_text(encoding="utf-8").splitlines() if l.strip()]
    resumo = {"celulas": len(regs), "grupos": resumir(regs)}
    Path(args.saida).write_text(json.dumps(resumo, ensure_ascii=False, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    for k, v in resumo["grupos"].items():
        print(k, json.dumps(v, ensure_ascii=False, sort_keys=True))
    return 0

def main():
    ap = argparse.ArgumentParser(); sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("coletar"); c.add_argument("--bin", required=True); c.add_argument("--regen", required=True)
    c.add_argument("--prompts-dev", default="eval/prompts_ordem5.jsonl")
    c.add_argument("--prompts-novos", default="eval/prompts_ordem9_novos.jsonl")
    c.add_argument("--saida", required=True); c.add_argument("--paralelo", type=int, default=2); c.set_defaults(fn=coletar)
    a = sub.add_parser("analisar"); a.add_argument("--entrada", required=True); a.add_argument("--saida", required=True); a.set_defaults(fn=analisar)
    args = ap.parse_args(); return args.fn(args)

if __name__ == "__main__":
    raise SystemExit(main())
