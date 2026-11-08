#!/usr/bin/env python3
"""Ingestão do Corpus Carolina (Hugging Face, carolina-c4ai) para o
AMADEUS (Fase 4D). Baixa XMLs TEI por taxonomia via `hf_hub_download`
(sem `datasets`, que não suporta scripts) e exporta um .txt por documento
(`text` = concatenação de <p>/<div> do corpo), com a mesma limpeza e
filtro textual do `resample_dump.py`.

Licença: cabeçalhos Carolina CC-BY-4.0; os textos têm licenças múltiplas
(observar). Uso:

  python3 tools/carolina_load.py --taxonomy pub   --out training/narrative_carolina
  python3 tools/carolina_load.py --taxonomy wik   --out training/wikipedia_carolina --k 3000

Registra `carolina_log.json` {taxonomia, docs, escaneados, elegíveis,
amostra_titulos}.
"""

import argparse
import gzip
import html
import json
import re
import sys
from pathlib import Path
import xml.etree.ElementTree as ET

# ── limpeza (espelho do resample_dump.py, incluindo fix de atributos) ──
def limpar(texto: str) -> str:
    t = html.unescape(texto)
    t = re.sub(r"<ref[^>]*>.*?</ref>|<ref[^>]*/>", " ", t, flags=re.S | re.I)
    t = re.sub(r"<gallery[^>]*>.*?</gallery>", " ", t, flags=re.S | re.I)
    t = re.sub(r"<noinclude[^>]*>.*?</noinclude>", " ", t, flags=re.S | re.I)
    t = re.sub(r"<nowiki[^>]*>.*?</nowiki>", " ", t, flags=re.S | re.I)
    t = re.sub(r"<!--.*?-->", " ", t, flags=re.S)
    t = re.sub(r"<[^>]+>", " ", t)
    t = re.sub(r"(?i)\b(?:align|style|class|width|height|valign|bgcolor|colspan|rowspan)=\"[^\"]*\"", " ", t)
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
    if len(texto) < 2000:
        return True
    lines = [l for l in texto.split("\n") if l.strip()]
    if not lines:
        return True
    short = sum(1 for l in lines if len(l.strip()) < 30)
    if short / max(1, len(lines)) > 0.6:
        return True
    low = texto[:6000].lower()
    if ("família" in low or "gênero" in low or "espécie" in low) and texto.count("\n") > 30:
        if short / max(1, len(lines)) > 0.4:
            return True
    if re.search(r"pode (?:se )?referir", texto[:2000], re.I):
        return True
    n = max(1, len(texto.split()))
    pt = sum(texto.lower().count(w) for w in PT_STOP)
    en = sum(texto.lower().count(w) for w in EN_STOP)
    if en / n > 0.08 and pt < 50:
        return True
    return False

TAXONOMIES = {
    "pub": "corpus/public_domain_works/PUBa.xml.gz",
    "uni": ["corpus/university_domains/" + f"UNI{c}.xml.gz" for c in "abcdefg"],
    "soc": ["corpus/social_media/SOCa.xml.gz", "corpus/social_media/SOCb.xml.gz"],
}

def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--taxonomy", choices=["pub", "uni", "soc"], default="pub")
    ap.add_argument("--out", default="training/narrative_carolina")
    ap.add_argument("--k", type=int, default=0, help="0 = tudo (pub tem 26 docs)")
    args = ap.parse_args()

    try:
        from huggingface_hub import hf_hub_download
    except ImportError:
        print("precisa: pip install --break-system-packages huggingface_hub", file=sys.stderr)
        return 1

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)
    files = [TAXONOMIES[args.taxonomy]] if isinstance(TAXONOMIES[args.taxonomy], str) else TAXONOMIES[args.taxonomy]
    docs: list[tuple[str, str]] = []
    for f in files:
        p = hf_hub_download("carolina-c4ai/corpus-carolina", f, repo_type="dataset")
        raw = gzip.decompress(open(p, "rb").read()).decode("utf-8", errors="ignore")
        for m in re.finditer(r"<TEI.*?</TEI>", raw, re.S):
            xml_text = m.group(0)
            title_m = re.search(r"<title[^>]*>(.*?)</title>", xml_text, re.S)
            title = re.sub(r"<[^>]+>", " ", title_m.group(1)).strip()[:80] if title_m else f"doc_{len(docs)}"
            # corpo: p/div/s/lg dentro de <text>
            body_m = re.search(r"<text[^>]*>(.*?)</text>", xml_text, re.S)
            body = re.sub(r"<[^>]+>", " ", body_m.group(1)) if body_m else ""
            docs.append((title, body))
    print(f"taxonomia {args.taxonomy}: {len(docs)} docs extraídos")
    kept = 0
    dropped = 0
    sample = []
    for i, (title, body) in enumerate(docs):
        cleaned = limpar(body)
        if is_low_textual(cleaned):
            dropped += 1
            continue
        if args.k > 0 and kept >= args.k:
            continue
        safe = re.sub(r"[^0-9A-Za-zÀ-ÿ_ -]+", "_", title).strip().replace(" ", "_")[:100] or f"doc_{i}"
        (out / f"{kept:04d}_{safe}.txt").write_text(f"# {title}\n\n{cleaned}", encoding="utf-8")
        if kept < 20:
            sample.append(title)
        kept += 1
    log = {
        "fonte": "carolina-c4ai/corpus-carolina (HF)",
        "taxonomia": args.taxonomy,
        "licenca_cabecalho": "CC-BY-4.0 (headers); textos com licenças múltiplas — observar",
        "docs_extraidos": len(docs),
        "elegiveis": kept,
        "descartados": dropped,
        "amostra_titulos": sample,
    }
    (out / "carolina_log.json").write_text(json.dumps(log, ensure_ascii=False, indent=2), encoding="utf-8")
    print(f"concluído: {kept} elegíveis ({dropped} descartados) em {out}")
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
