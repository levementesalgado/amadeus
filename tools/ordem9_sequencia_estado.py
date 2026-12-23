#!/usr/bin/env python3
"""Ordem 9: sequência completa e estado de entidades. Pré-registro em eval/ordem9_pre_registro.json."""
from __future__ import annotations
import argparse, concurrent.futures, json, re, statistics, subprocess, sys, time
from collections import Counter, defaultdict
from pathlib import Path
sys.path.insert(0, str(Path(__file__).resolve().parent))
from ordem7_coerencia import classificar, media, parse_saida, remover_prompt, conteudo
from avaliacao import palavras, tokenizar

def escore(p, texto):
    c = classificar(p["prompt"], texto, p["entidades"])
    toks = tokenizar(texto)
    dig = sum(1 for t in toks if any(ch.isdigit() for ch in t)) / max(1, len(toks))
    ws = palavras(texto)
    big = list(zip(ws, ws[1:]))
    rep_big = 1 - len(set(big)) / max(1, len(big))
    return 2*c["retencao_entidades"] + c["metricas"]["distinct_1"] - 2*c["metricas"]["taxa_loop_4"] - dig - 0.5*rep_big

def coletar(args):
    regen = Path(args.regen)
    conjuntos = {"desenvolvimento": args.prompts_dev, "novos": args.prompts_novos}
    # processo -> condições derivadas
    processos = {
        "base": ([], 24, ["padrao_atual", "sequencia_reranqueio"]),
        "feixe": (["--coerencia-feixe-curto"], 3, ["feixe_curto"]),
        "estado": (["--coerencia-estado-entidades"], 3, ["estado_entidades"]),
        "feixe_estado": (["--coerencia-feixe-curto", "--coerencia-estado-entidades"], 24, ["feixe_estado", "sequencia_feixe_estado"]),
    }
    tarefas = []
    for conjunto, arquivo in conjuntos.items():
        prompts = [json.loads(l) for l in Path(arquivo).read_text(encoding="utf-8").splitlines() if l.strip()]
        for modelo in ("v11", "v12"):
            for nome, (flags, reps, conds) in processos.items():
                for p in prompts:
                    cmd = [args.bin, "--modelo", str(regen/"training"/f"wikipedia_{modelo}.gguf"),
                           "--shards", str(regen/"promocao-consolidacao"/f"consolidado-{modelo}"),
                           *flags, "--ctx", "1.0", "--continuar", "--reset-geracao",
                           "--diagnostico-mecanismo", "--n", "60", "--reps", str(reps), "--seed", "7", p["prompt"]]
                    tarefas.append((conjunto, modelo, nome, reps, conds, p, cmd))
    def rodar(t):
        conjunto, modelo, nome, reps, conds, p, cmd = t
        ini = time.time(); proc = subprocess.run(cmd, capture_output=True, text=True, timeout=900); parede = time.time()-ini
        parse = parse_saida(proc.stdout)
        textos = [remover_prompt(p["prompt"], parse["textos"].get(r, "")) for r in range(reps)]
        brutos = [parse["textos"].get(r, "") for r in range(reps)]
        regs = []
        def reg(cond, rep_saida, idx, tempo):
            texto = textos[idx]
            r = {"conjunto": conjunto, "modelo": modelo, "condicao": cond, "prompt_id": p["id"],
                 "estrato": p["estrato"], "prompt": p["prompt"], "entidades": p["entidades"],
                 "rep": rep_saida, "candidato_idx": idx, "seed_efetiva": 7+idx,
                 "texto_bruto": brutos[idx], "texto": texto, "retorno": proc.returncode,
                 "tempo_parede_processo_s": tempo, "diagnostico_processo": parse["diagnostico"],
                 "stderr_cauda": proc.stderr[-300:]}
            r.update(classificar(p["prompt"], texto, p["entidades"]))
            toks = tokenizar(texto)
            r["tem_digito"] = any(any(ch.isdigit() for ch in t) for t in toks)
            cp = conteudo(p["prompt"]); ws = palavras(texto)
            r["sobreposicao_5"] = len(cp & conteudo(" ".join(ws[:5]))) / max(1, len(cp))
            r["sobreposicao_10"] = len(cp & conteudo(" ".join(ws[:10]))) / max(1, len(cp))
            return r
        for cond in conds:
            if cond.startswith("sequencia"):
                for g in range(3):
                    grupo = list(range(g*8, g*8+8))
                    melhor = max(grupo, key=lambda i: escore(p, textos[i]))
                    regs.append(reg(cond, g, melhor, parede))
            elif cond in ("padrao_atual", "feixe_estado"):
                for rep_saida in range(3):
                    regs.append(reg(cond, rep_saida, rep_saida, parede if cond=="feixe_estado" else parede/8))
            else:
                for rep_saida in range(3):
                    regs.append(reg(cond, rep_saida, rep_saida, parede))
        return regs
    saida = Path(args.saida); saida.parent.mkdir(parents=True, exist_ok=True); feitos = 0
    with saida.open("w", encoding="utf-8") as f, concurrent.futures.ThreadPoolExecutor(max_workers=args.paralelo) as ex:
        for regs in ex.map(rodar, tarefas):
            for r in regs: f.write(json.dumps(r, ensure_ascii=False, sort_keys=True)+"\n")
            feitos += 1; print(f"processo {feitos}/{len(tarefas)}", flush=True)
    return 0

def resumir(regs):
    grupos = defaultdict(list)
    for r in regs:
        grupos[f"{r['conjunto']}/{r['condicao']}/todos"].append(r)
        grupos[f"{r['conjunto']}/{r['condicao']}/{r['modelo']}"].append(r)
    out = {}
    for nome, rs in sorted(grupos.items()):
        out[nome] = {
            "celulas": len(rs), "falhas": sum(1 for r in rs if r["retorno"]!=0 or not r["texto"]),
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
        }
    return out

def analisar(args):
    regs = [json.loads(l) for l in Path(args.entrada).read_text(encoding="utf-8").splitlines() if l.strip()]
    resumo = {"celulas": len(regs), "grupos": resumir(regs)}
    Path(args.saida).write_text(json.dumps(resumo, ensure_ascii=False, indent=2, sort_keys=True)+"\n", encoding="utf-8")
    for k, v in resumo["grupos"].items(): print(k, json.dumps(v, ensure_ascii=False, sort_keys=True))
    return 0

def main():
    ap = argparse.ArgumentParser(); sub = ap.add_subparsers(dest="cmd", required=True)
    c = sub.add_parser("coletar"); c.add_argument("--bin", required=True); c.add_argument("--regen", required=True)
    c.add_argument("--prompts-dev", default="eval/prompts_ordem5.jsonl"); c.add_argument("--prompts-novos", default="eval/prompts_ordem9_novos.jsonl")
    c.add_argument("--saida", required=True); c.add_argument("--paralelo", type=int, default=4); c.set_defaults(fn=coletar)
    a = sub.add_parser("analisar"); a.add_argument("--entrada", required=True); a.add_argument("--saida", required=True); a.set_defaults(fn=analisar)
    args = ap.parse_args(); return args.fn(args)
if __name__ == "__main__": raise SystemExit(main())
