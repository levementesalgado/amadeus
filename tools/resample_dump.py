#!/usr/bin/env python3
"""Reservoir sampling ao longo do dump ptwiki (Fase 1).

O corpus atual veio do começo do dump (viés alfabético: Astronomia etc.).
Este script faz streaming do `ptwiki-latest-pages-articles.xml.bz2`
(2,6 GB) com **reservoir sampling** (R, seed fixa) para amostrar páginas
uniformemente ao longo de todo o arquivo, com filtro de qualidade textual
e limpeza de wikitexto (html.unescape, refs, templates, ''/\"\" etc.).

Uso:
  python3 tools/resample_dump.py --k 3000 --out training/wikipedia_resampled
  python3 tools/resample_dump.py --k 3000 --out training/wikipedia_resampled --seed 42

Saída: um .txt por artigo, como em `training/wikipedia/`.
Registra em `resample_log.json` {k, seed, escaneados, aceitos, descartados, amostra}.
"""

import argparse
import bz2
import html
import json
import random
import re
import sys
from pathlib import Path
import xml.etree.ElementTree as ET

# ── limpeza (mesma família do reclean 2026-11-07) ──
def limpar(texto: str) -> str:
    t = html.unescape(texto)
    t = re.sub(r"<ref[^>]*>.*?</ref>|<ref[^>]*/>", " ", t, flags=re.S | re.I)
    t = re.sub(r"<gallery[^>]*>.*?</gallery>", " ", t, flags=re.S | re.I)
    t = re.sub(r"<noinclude[^>]*>.*?</noinclude>", " ", t, flags=re.S | re.I)
    t = re.sub(r"<nowiki[^>]*>.*?</nowiki>", " ", t, flags=re.S | re.I)
    t = re.sub(r"<!--.*?-->", " ", t, flags=re.S)
    t = re.sub(r"<[^>]+>", " ", t)
    # Atributos residuais de <table>/<infobox> sem tags (RESAMPLE_UNIFORME):
    # `align="left"`, `style="..."`, `class="..."`, `width=5`, `categoria:...`
    t = re.sub(r"(?i)\b(?:align|style|class|width|height|valign|bgcolor|colspan|rowspan)=\"[^\"]*\"", " ", t)
    # Aspas simples e tabelas wiki (`{| class='wikitable'`, `|chave=valor`):
    # apareciam 36× no corpus resampleado de 40 MB (resíduo pequeno).
    t = re.sub(r"(?i)\b(?:align|style|class|width|height|valign|bgcolor|colspan|rowspan)='[^']*'", " ", t)
    t = re.sub(r"(?i)^\s*\|\s*[\w-]+\s*=", " ", t, flags=re.M)
    t = re.sub(r"(?i)^\s*\{\|.*$", " ", t, flags=re.M)
    t = re.sub(r"(?i)^\s*\|\}.*$", " ", t, flags=re.M)
    t = re.sub(r"(?i)\b(?:align|style|class|width|height|valign|bgcolor|colspan|rowspan)=[^\s\"']+", " ", t)
    t = re.sub(r"(?i)\bcategoria:[^\s]*", " ", t)
    t = re.sub(r"\{\{.*?\}\}", " ", t, flags=re.S)
    t = re.sub(r"\[\[(?:[^\|\]]*\|)?([^\]]+)\]\]", r"\1", t)
    t = re.sub(r"\[\[|\]\]", " ", t)
    t = re.sub(r"^==+[^=]*==+.*$", "", t, flags=re.M)
    t = re.sub(r"\n\s*[*#;].*$", "", t, flags=re.M)
    t = re.sub(r"https?://\S+", " ", t)
    t = t.replace("'''", " ").replace("''", " ")
    t = re.sub(r"(?im)^\s*(ver também|leia também|referências|bibliografia|ligações externas|notas).*$", "", t)
    t = re.sub(r"\n{3,}", "\n\n", t)
    t = re.sub(r"[ \t]+", " ", t)
    return t.strip()

PT_STOP = [" de ", " que ", " e ", " a ", " o ", " os ", " as ", " um ", " uma ",
           " para ", " com ", " não ", " se ", " na ", " no ", " por ", " mas ",
           " foi ", " do ", " da ", " dos ", " das "]
EN_STOP = [" the ", " of ", " and ", " to ", " in ", " is ", " that ", " it ",
           " for ", " with ", " as ", " was ", " on ", " be ", " at ", " by "]

def is_low_textual(texto: str) -> bool:
    """Listas, táxons, esboços: pouco texto corrido."""
    if len(texto) < 2000:
        return True
    lines = [l for l in texto.split("\n") if l.strip()]
    if not lines:
        return True
    short = sum(1 for l in lines if len(l.strip()) < 30)
    if short / max(1, len(lines)) > 0.6:
        return True
    # táxon típico: muitas linhas curtas de nomes latinos + "Família|Gênero|Espécie"
    low = texto[:6000].lower()
    if ("família" in low or "gênero" in low or "espécie" in low) and texto.count("\n") > 30:
        # só descarta se o texto for majoritariamente lista/tabela
        if short / max(1, len(lines)) > 0.4:
            return True
    if re.search(r"pode (?:se )?referir", texto[:2000], re.I):
        return True
    # sinal de inglês: stopwords EN sem PT
    n = max(1, len(texto.split()))
    pt = sum(texto.lower().count(w) for w in PT_STOP)
    en = sum(texto.lower().count(w) for w in EN_STOP)
    if en / n > 0.08 and pt < 50:
        return True
    return False

def iter_pages(path: Path):
    """Streaming: (título, texto) por <page>, sem carregar o dump."""
    ns = {"mw": "http://www.mediawiki.org/xml/export-0.10/"}
    with bz2.open(path, "rb") as fh:
        context = ET.iterparse(fh, events=("end",))
        for _, elem in context:
            tag = elem.tag.split("}")[-1]  # sem namespace
            if tag != "page":
                continue
            title = elem.findtext(".//{*}title") or "sem_titulo"
            text_el = elem.find(".//{*}text")
            text = (text_el.text or "") if text_el is not None else ""
            yield title, text
            elem.clear()

def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--dump", default="training/ptwiki-latest-pages-articles.xml.bz2")
    ap.add_argument("--out", default="training/wikipedia_resampled")
    ap.add_argument("--k", type=int, default=3000, help="tamanho do reservoir")
    ap.add_argument("--seed", type=int, default=42)
    ap.add_argument("--max-pages", type=int, default=0, help="limite de páginas escaneadas (0 = dump inteiro; útil para teste)")
    ap.add_argument("--narrative-dir", default="training/narrative",
                    help="misturar narrativa (v6); '' para pular")
    args = ap.parse_args()

    dump = Path(args.dump)
    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    if not dump.exists():
        print(f"dump não encontrado: {dump}", file=sys.stderr)
        return 1

    rng = random.Random(args.seed)
    reservoir: list[tuple[str, str]] = []
    seen = 0
    kept = 0
    dropped = 0
    for title, raw in iter_pages(dump):
        seen += 1
        if args.max_pages > 0 and seen > args.max_pages:
            break
        if seen % 50000 == 0:
            print(f"  escaneadas {seen} páginas, reservoir {len(reservoir)}", flush=True)
        cleaned = limpar(raw)
        if is_low_textual(cleaned):
            dropped += 1
            continue
        kept += 1
        item = (title, cleaned)
        if len(reservoir) < args.k:
            reservoir.append(item)
        else:
            j = rng.randint(1, kept)  # kept = nº elegível visto (inclui descarte? não: elegível)
            # Algoritmo R: troque se j <= K
            if j <= args.k:
                reservoir[j - 1] = item
        if seen % 200000 == 0:
            print(f"  {seen} escaneadas | elegíveis {kept} | descartadas {dropped}", flush=True)

    for i, (title, text) in enumerate(reservoir):
        safe = re.sub(r"[^0-9A-Za-zÀ-ÿ_ -]+", "_", title).strip().replace(" ", "_")[:120] or f"artigo_{i}"
        (out / f"{i:04d}_{safe}.txt").write_text(f"# {title}\n\n{text}", encoding="utf-8")

    log = {
        "dump": str(dump),
        "k": args.k,
        "seed": args.seed,
        "escaneadas": seen,
        "elegiveis": kept,
        "descartadas": dropped,
        "amostra_titulos": [t for t, _ in reservoir[:20]],
    }
    (out / "resample_log.json").write_text(json.dumps(log, ensure_ascii=False, indent=2), encoding="utf-8")

    # Mistura narrativa (v6): copia .txt de training/narrative para o out
    narr = Path(args.narrative_dir) if args.narrative_dir else None
    extra = 0
    if narr and narr.exists():
        for e in sorted(narr.glob("*.txt")):
            (out / f"N_{e.name}").write_text(e.read_text(encoding="utf-8", errors="ignore"), encoding="utf-8")
            extra += 1
        print(f"narrativa misturada: {extra} arquivos de {narr}", flush=True)

    print(f"concluído: {seen} escaneadas | elegíveis {kept} | descartadas {dropped} | reservatório {len(reservoir)} (+{extra} narrativa) em {out}", flush=True)
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
