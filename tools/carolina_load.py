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
    # IDs de documento Carolina (title = WIK000577417dq etc.) vazam para o
    # corpo e viram "palavras" de alta frequência no treino (Fase 7,
    # 2026-11-11: 3000 em wik, 13456 em uni — um por arquivo).
    t = re.sub(r"\b(?:WIK|UNI|PUB|SOC|DAT|LEG|JUD)\d{6,}[a-z]*\b", " ", t, flags=re.I)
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
    # "wik": ~957k docs / 5,3 GB em corpus/wikis/pt/WIK*.xml.gz (195 arquivos);
    # descobertos em runtime e amostrados por reservatório (streaming).
    "wik": None,
}

def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--taxonomy", choices=["pub", "uni", "soc", "wik"], default="pub")
    ap.add_argument("--out", default="training/narrative_carolina")
    ap.add_argument("--k", type=int, default=0, help="0 = tudo (pub) ou 3000 (wik, reservatório)")
    args = ap.parse_args()

    try:
        from huggingface_hub import hf_hub_download
    except ImportError:
        print("precisa: pip install --break-system-packages huggingface_hub", file=sys.stderr)
        return 1

    out = Path(args.out)
    out.mkdir(parents=True, exist_ok=True)

    def doc_of(xml_text: str) -> tuple[str, str]:
        title_m = re.search(r"<title[^>]*>(.*?)</title>", xml_text, re.S)
        title = re.sub(r"<[^>]+>", " ", title_m.group(1)).strip()[:80] if title_m else "doc"
        # corpo: p/div/s/lg dentro de <text>
        body_m = re.search(r"<text[^>]*>(.*?)</text>", xml_text, re.S)
        body = re.sub(r"<[^>]+>", " ", body_m.group(1)) if body_m else ""
        return title, body

    def save_doc(kept: int, title: str, cleaned: str) -> str:
        safe = re.sub(r"[^0-9A-Za-zÀ-ÿ_ -]+", "_", title).strip().replace(" ", "_")[:100] or f"doc_{kept}"
        # O `<title>` da Carolina é o ID do documento (WIK000577417dq), não
        # um título: escrevê-lo como cabeçalho injetava o ID no treino.
        if re.fullmatch(r"[A-Za-z]{3}\d{6,}[a-z]*", title):
            corpo = cleaned
        else:
            corpo = f"# {title}\n\n{cleaned}"
        (out / f"{kept:04d}_{safe}.txt").write_text(corpo, encoding="utf-8")
        return title

    if args.taxonomy == "wik":
        import random
        import time
        from huggingface_hub import list_repo_files
        # 5,3 GB / ~957k docs: streaming por arquivo + reservatório
        # (algo R, seed 42), sem materializar o corpus em memória.
        R = args.k if args.k > 0 else 3000
        rng = random.Random(42)
        all_files = list_repo_files("carolina-c4ai/corpus-carolina", repo_type="dataset")
        files = sorted(f for f in all_files if f.startswith("corpus/wikis/")
                       and f.endswith(".xml.gz") and "/WIK" in f)
        print(f"taxonomia wik: {len(files)} arquivos XML")
        reservoir: list[tuple[str, str]] = []
        scanned = dropped = eligible = 0
        for fi, f in enumerate(files):
            for attempt in range(5):
                try:
                    p = hf_hub_download("carolina-c4ai/corpus-carolina", f, repo_type="dataset")
                    break
                except Exception as e:
                    if attempt == 4:
                        print(f"falha em {f}: {e}; seguindo", file=sys.stderr)
                        p = None
                    else:
                        time.sleep(5 * (attempt + 1))
            if p is None:
                continue
            raw = gzip.decompress(open(p, "rb").read()).decode("utf-8", errors="ignore")
            for m in re.finditer(r"<TEI.*?</TEI>", raw, re.S):
                scanned += 1
                title, body = doc_of(m.group(0))
                cleaned = limpar(body)
                if is_low_textual(cleaned):
                    dropped += 1
                    continue
                eligible += 1
                if len(reservoir) < R:
                    reservoir.append((title, cleaned))
                else:
                    j = rng.randrange(eligible)
                    if j < R:
                        reservoir[j] = (title, cleaned)
            if (fi + 1) % 20 == 0:
                print(f"  {fi + 1}/{len(files)} arquivos: {scanned} escaneados, {eligible} elegíveis")
        print(f"taxonomia wik: {scanned} docs escaneados")
        sample = []
        for kept, (title, cleaned) in enumerate(reservoir):
            t = save_doc(kept, title, cleaned)
            if kept < 20:
                sample.append(t)
        log = {
            "fonte": "carolina-c4ai/corpus-carolina (HF)",
            "taxonomia": "wik",
            "licenca_cabecalho": "CC-BY-4.0 (headers); textos com licenças múltiplas — observar",
            "docs_escaneados": scanned,
            "elegiveis_total": eligible,
            "descartados": dropped,
            "reservatorio": len(reservoir),
            "amostra_titulos": sample,
        }
        (out / "carolina_log.json").write_text(json.dumps(log, ensure_ascii=False, indent=2), encoding="utf-8")
        print(f"concluído: {len(reservoir)} no reservatório ({eligible} elegíveis, {dropped} descartados) em {out}")
        return 0

    files = [TAXONOMIES[args.taxonomy]] if isinstance(TAXONOMIES[args.taxonomy], str) else TAXONOMIES[args.taxonomy]
    docs: list[tuple[str, str]] = []
    for f in files:
        p = hf_hub_download("carolina-c4ai/corpus-carolina", f, repo_type="dataset")
        raw = gzip.decompress(open(p, "rb").read()).decode("utf-8", errors="ignore")
        for m in re.finditer(r"<TEI.*?</TEI>", raw, re.S):
            docs.append(doc_of(m.group(0)))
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
        t = save_doc(kept, title, cleaned)
        if kept < 20:
            sample.append(t)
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
