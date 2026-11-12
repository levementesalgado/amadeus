#!/usr/bin/env python3
"""Gera os esquemas SVG da AMADEUS sem dependências externas.

Uso:
    python3 docs/diagramas/gerar_svg.py
    rsvg-convert -z 1.4 docs/diagramas/01-token7.svg -o docs/diagramas/01-token7.png
"""

from __future__ import annotations

import html
import math
import os

INK = "#1f2937"
MUTED = "#64748b"
BORDER = "#94a3b8"
BG = "#ffffff"
FONT = "DejaVu Sans Mono, monospace"

# preenchimento / traço
C = {
    "blue": ("#dbeafe", "#2563eb"),
    "violet": ("#ede9fe", "#7c3aed"),
    "amber": ("#fef3c7", "#d97706"),
    "rose": ("#ffe4e6", "#e11d48"),
    "green": ("#dcfce7", "#16a34a"),
    "cyan": ("#cffafe", "#0891b2"),
    "slate": ("#e2e8f0", "#475569"),
    "white": ("#ffffff", BORDER),
}


def esc(s: str) -> str:
    return html.escape(str(s), quote=True)


class SVG:
    def __init__(self, w: int, h: int):
        self.w = w
        self.h = h
        self.parts: list[str] = []
        self.boxes: dict[str, tuple[float, float, float, float]] = {}

    def add(self, s: str) -> None:
        self.parts.append(s)

    def rect(self, x, y, w, h, fill="none", stroke=BORDER, sw=1.6, rx=10, dash=None):
        d = f' stroke-dasharray="{dash}"' if dash else ""
        self.add(
            f'<rect x="{x}" y="{y}" width="{w}" height="{h}" rx="{rx}" '
            f'fill="{fill}" stroke="{stroke}" stroke-width="{sw}"{d}/>'
        )

    def line(self, x1, y1, x2, y2, stroke=INK, sw=1.6, dash=None):
        d = f' stroke-dasharray="{dash}"' if dash else ""
        self.add(
            f'<line x1="{x1}" y1="{y1}" x2="{x2}" y2="{y2}" '
            f'stroke="{stroke}" stroke-width="{sw}"{d}/>'
        )

    def text(self, x, y, s, size=13, fill=INK, anchor="start", weight="normal", mono=True):
        fam = FONT if mono else "DejaVu Sans, sans-serif"
        self.add(
            f'<text x="{x}" y="{y}" font-family="{fam}" font-size="{size}" '
            f'fill="{fill}" text-anchor="{anchor}" font-weight="{weight}">{esc(s)}</text>'
        )

    def arrow(self, x1, y1, x2, y2, stroke=INK, sw=1.6, dash=None):
        # encurta a linha para o triângulo não invadir a caixa
        ang = math.atan2(y2 - y1, x2 - x1)
        L, W = 11, 5.5
        bx = x2 - L * math.cos(ang)
        by = y2 - L * math.sin(ang)
        self.line(x1, y1, bx, by, stroke=stroke, sw=sw, dash=dash)
        p1 = (bx + W * math.sin(ang), by - W * math.cos(ang))
        p2 = (bx - W * math.sin(ang), by + W * math.cos(ang))
        self.add(
            f'<polygon points="{x2},{y2} {p1[0]:.2f},{p1[1]:.2f} '
            f'{p2[0]:.2f},{p2[1]:.2f}" fill="{stroke}"/>'
        )

    def diamond(self, x, y, stroke=INK, size=8):
        self.add(
            f'<polygon points="{x},{y-size} {x+size},{y} {x},{y+size} '
            f'{x-size},{y}" fill="#ffffff" stroke="{stroke}" stroke-width="1.6"/>'
        )

    def box(self, x, y, w, h, title, lines, color="blue", title_size=15, line_size=12):
        fill, stroke = C[color]
        self.rect(x, y, w, h, fill=fill, stroke=stroke, rx=10)
        self.text(x + 12, y + 24, title, title_size, INK, "start", "bold")
        self.line(x + 12, y + 33, x + w - 12, y + 33, stroke=stroke, sw=1)
        yy = y + 52
        for ln in lines:
            self.text(x + 12, yy, ln, line_size, MUTED)
            yy += 17
        self.boxes[title] = (x, y, w, h)

    def uml(self, x, y, w, name, fields, methods, color="blue"):
        fill, stroke = C[color]
        head, fs, ms = 30, 15, 15
        h = head + fs * len(fields) + 10 + ms * len(methods) + 12
        self.rect(x, y, w, h, fill=fill, stroke=stroke, rx=8)
        self.add(
            f'<path d="M{x} {y+head} h{w}" stroke="{stroke}" stroke-width="1.4"/>'
        )
        sep = y + head + fs * len(fields) + 5
        if methods:
            self.add(f'<path d="M{x} {sep} h{w}" stroke="{stroke}" stroke-width="1.4"/>')
        self.text(x + 12, y + 21, name, 15, INK, "start", "bold")
        yy = y + head + 15
        for f in fields:
            self.text(x + 12, yy, f, 10.5, INK)
            yy += fs
        if methods:
            yy = sep + 16
            for m in methods:
                self.text(x + 12, yy, m, 10.5, MUTED)
                yy += ms
        self.boxes[name] = (x, y, w, h)
        return h

    def anchor(self, name, side):
        x, y, w, h = self.boxes[name]
        if side == "top":
            return (x + w / 2, y)
        if side == "bottom":
            return (x + w / 2, y + h)
        if side == "left":
            return (x, y + h / 2)
        return (x + w, y + h / 2)

    def edge(self, a, sa, b, sb, label=None, kind="arrow", color=INK):
        x1, y1 = self.anchor(a, sa)
        x2, y2 = self.anchor(b, sb)
        if kind == "composition":
            self.line(x1, y1, x2, y2, stroke=color, sw=1.6)
            self.diamond(x1, y1, stroke=color)
            self.arrow(x1, y1, x2, y2, stroke=color)
        elif kind == "dependency":
            self.arrow(x1, y1, x2, y2, stroke=color, dash="6 5")
        else:
            self.arrow(x1, y1, x2, y2, stroke=color)
        if label:
            mx, my = (x1 + x2) / 2, (y1 + y2) / 2
            # fundo branco para o rótulo não competir com a linha
            tw = len(label) * 6.2 + 8
            self.rect(mx - tw / 2, my - 12, tw, 17, fill=BG, stroke="none", rx=3)
            self.text(mx, my, label, 10, MUTED, "middle")

    def save(self, path: str):
        head = (
            f'<svg xmlns="http://www.w3.org/2000/svg" width="{self.w}" height="{self.h}" '
            f'viewBox="0 0 {self.w} {self.h}">\n'
            f'<rect width="100%" height="100%" fill="{BG}"/>\n'
        )
        with open(path, "w", encoding="utf-8") as f:
            f.write(head + "\n".join(self.parts) + "\n</svg>\n")


# ─────────────────────────────────────────────────────────────────────────────
# 1) Tokenização de bits
# ─────────────────────────────────────────────────────────────────────────────

def diagrama_token7(path: str):
    s = SVG(1200, 790)
    s.text(40, 42, "AMADEUS — tokenização de bits", 24, INK, "start", "bold")
    s.text(40, 66, "Token7 em memória, bitfield morfológico e packing do contexto (pack8d)", 13, MUTED)

    # 1. Token7
    s.text(40, 108, "1) Token7 — 20 bytes contíguos (repr(C))", 16, INK, "start", "bold")
    bar_x, bar_y, bw, bh = 80, 132, 52, 54
    campos = [
        ("lex", 4, "blue"),
        ("graph", 4, "violet"),
        ("morph", 2, "amber"),
        ("syn_off", 2, "rose"),
        ("style", 2, "green"),
        ("semantic", 2, "cyan"),
        ("syn_func", 1, "slate"),
        ("orth", 1, "slate"),
        ("punct", 1, "slate"),
        ("phonetic", 1, "slate"),
    ]
    byte = 0
    for nome, n, cor in campos:
        fill, stroke = C[cor]
        w = bw * n
        x = bar_x + byte * bw
        s.rect(x, bar_y, w, bh, fill=fill, stroke=stroke, rx=3)
        s.text(x + w / 2, bar_y + 22, nome, 10 if n == 1 else 11, INK, "middle", "bold")
        s.text(x + w / 2, bar_y + 40, f"{byte}–{byte+n-1}", 9, MUTED, "middle")
        byte += n
    for i in range(0, 21, 4):
        s.text(bar_x + i * bw, bar_y + bh + 16, str(i), 9, MUTED, "middle")

    legenda = [
        ("lex", "u32", "raiz / lexema"),
        ("graph", "u32", "assinatura semântica"),
        ("morph", "u16", "flexão (bitfield)"),
        ("syn_off", "i16", "distância sintática"),
        ("style", "u16", "registro / estilo"),
        ("semantic", "u16", "classe semântica"),
        ("syn_func", "u8", "função sintática 0–15"),
        ("orth", "u8", "fonologia ortográfica"),
        ("punct", "u8", "pontuação"),
        ("phonetic", "u8", "classe fonética"),
    ]
    for i, (nome, tipo, desc) in enumerate(legenda):
        cx = 80 + (i % 5) * 220
        cy = 226 + (i // 5) * 26
        fill, stroke = C[campos[i][2]]
        s.rect(cx, cy - 10, 10, 10, fill=fill, stroke=stroke, rx=2)
        s.text(cx + 17, cy, f"{nome} {tipo}", 10.5, INK)
        s.text(cx + 17, cy + 14, desc, 9.5, MUTED)

    # 2. morph
    s.text(40, 320, "2) morph — u16 (16 bits; bit 0 à esquerda)", 16, INK, "start", "bold")
    mx, my, cell, ch = 120, 348, 56, 46
    grupos = [
        (0, 3, "class", "amber"),
        (3, 1, "gender", "rose"),
        (4, 1, "number", "rose"),
        (5, 3, "tense", "green"),
        (8, 3, "person", "green"),
        (11, 4, "subtype", "violet"),
        (15, 1, "livre", "slate"),
    ]
    for bit in range(16):
        s.line(mx + bit * cell, my, mx + bit * cell, my + ch, stroke=BORDER, sw=0.8)
        s.text(mx + bit * cell + cell / 2, my - 8, str(bit), 8.5, MUTED, "middle")
    s.line(mx + 16 * cell, my, mx + 16 * cell, my + ch, stroke=BORDER, sw=0.8)
    for ini, n, nome, cor in grupos:
        fill, stroke = C[cor]
        x = mx + ini * cell
        w = n * cell
        s.rect(x, my, w, ch, fill=fill, stroke=stroke, rx=2)
        s.text(x + w / 2, my + 20, nome, 11, INK, "middle", "bold")
        s.text(x + w / 2, my + 36, f"bits {ini}–{ini+n-1}", 9, MUTED, "middle")
    s.text(120, my + ch + 26,
           "class: 0=SUBST 1=VERBO 2=ADJ 3=ART 4=PREP 5=PONT 6=OUTRO", 11, MUTED)
    s.text(120, my + ch + 44,
           "subtype (11–14): pronome, numeral, advérbio, conjunção, interjeição, crase, clítico", 11, MUTED)

    # 3. pack8d
    s.text(40, 500, "3) pack8d — contexto de 128 bits (u128) por token histórico", 16, INK, "start", "bold")
    px, pwidth = 80, 1040
    escala = pwidth / 128.0

    def faixa(y, bits, cor, nome, ini, n, mostrar_bits=True):
        fill, stroke = C[cor]
        w = n * escala
        s.rect(px + ini * escala, y, w, 46, fill=fill, stroke=stroke, rx=2)
        if n * escala >= 30:
            s.text(px + ini * escala + w / 2, y + 21, nome, 8 if n <= 4 else 11, INK, "middle", "bold")
            if mostrar_bits and n >= 8:
                s.text(px + ini * escala + w / 2, y + 37, f"{ini}–{ini+n-1}", 8.5, MUTED, "middle")
        else:
            s.text(px + ini * escala + w / 2, y - 6, nome, 8, MUTED, "middle")

    s.text(px, 536, "bits 0–63 (u64 baixo)", 10, MUTED)
    y1 = 544
    faixa(y1, 64, "blue", "LEX_HASH", 0, 16)
    faixa(y1, 64, "amber", "MORPH", 16, 16)
    faixa(y1, 64, "violet", "SYNB", 32, 4)
    faixa(y1, 64, "violet", "SYNF", 36, 4)
    faixa(y1, 64, "rose", "PUN", 40, 4)
    faixa(y1, 64, "green", "STYLE", 44, 8)
    faixa(y1, 64, "cyan", "CL", 52, 4)
    faixa(y1, 64, "slate", "ORTH", 56, 8)

    s.text(px + 64 * escala, 626, "bits 64–127 (u64 alto)", 10, MUTED)
    y2 = 634
    faixa(y2, 64, "violet", "GRAPH", 64, 32)
    faixa(y2, 64, "cyan", "PHON", 96, 8)
    faixa(y2, 64, "green", "SEM", 104, 16)
    faixa(y2, 64, "slate", "livre", 120, 8)

    s.text(40, 716, "LEX_HASH = (lex ^ (lex >> 16)) & 0xFFFF", 11, MUTED)
    s.text(40, 734, "SYN_BIN: syn_off categorizado em 5 faixas (0, -1, -3, -7, resto)", 11, MUTED)
    s.text(40, 752, "PHONETIC/FEATURE e SEMANTIC ocupam bits que já estavam livres: a chave continua 128 bits.", 11, MUTED)

    s.save(path)


# ─────────────────────────────────────────────────────────────────────────────
# 2) Compressão de memória
# ─────────────────────────────────────────────────────────────────────────────

def diagrama_memoria(path: str):
    s = SVG(1240, 760)
    s.text(40, 42, "AMADEUS — compressão de memória", 24, INK, "start", "bold")
    s.text(40, 66, "Do HashMap por contexto ao índice quente + arena quantizada + mmap", 13, MUTED)

    # três estágios
    s.box(40, 110, 360, 285, "ANTES — FxHashMap<u64, Vec>", [
        "182 B por entrada (medido)",
        "hashbrown + FxHash por chave",
        "cada valor é um Vec:",
        "  ptr 8 + cap 8 + len 8",
        "  + alocação no heap",
        "",
        "7,67 M contextos ≈ 2,0 GB",
        "muita indireção: 2 níveis",
    ], "rose", 14)

    s.box(440, 110, 360, 285, "AGORA — CtxTable em RAM", [
        "index: Vec<u32>  4 B/balde",
        "  sondagem linear, carga 2/3–3/4",
        "",
        "slots: Vec<Slot>  20 B",
        "  key_lo4 key_hi4 sum4 off4 len4",
        "",
        "items: Vec<Candidate>  6 B",
        "  lex u32 + cnt u16 (log)",
        "",
        "200 mil contextos = 50 B/entrada",
    ], "green", 14)

    s.box(840, 110, 360, 285, "AGORA — Shard v3 (mmap)", [
        "RAM: índice do shard",
        "  slots u32 + offs u32",
        "  1,167 M ctx → 13,06 MB",
        "",
        "DISCO: registros + candidatos",
        "  header 16 B + 6 B/candidato",
        "  Wikipédia → 26,45 MB",
        "",
        "v2 (cnt f32) ainda é lido:",
        "  converte para buffer do shard",
    ], "blue", 14)

    # setas entre estágios
    s.arrow(402, 250, 438, 250, INK)
    s.text(420, 238, "4×", 10, MUTED, "middle")
    s.arrow(802, 250, 838, 250, INK)
    s.text(820, 238, "mmap", 10, MUTED, "middle")

    # barras comparativas
    s.text(40, 430, "Pegada por contexto (escala 3 px/B)", 14, INK, "start", "bold")
    barras = [
        ("HashMap (medido)", 182, "rose"),
        ("CtxTable 200k", 50, "green"),
        ("sentence (Wikipédia)", 38, "blue"),
    ]
    esc = 3.0
    for i, (nome, b, cor) in enumerate(barras):
        y = 452 + i * 40
        fill, stroke = C[cor]
        s.text(40, y + 14, nome, 11, INK)
        s.rect(210, y, b * esc, 22, fill=fill, stroke=stroke, rx=3)
        s.text(216 + b * esc, y + 15, f"{b} B", 11, INK, "start", "bold")

    # quantização
    s.box(40, 600, 700, 120, "Quantização do candidato (cnt)", [
        "q = round( ln(1 + c) · 4096 )   →   u16",
        "c = exp(q / 4096) − 1",
        "u16 cobre c ≈ 8,9 M com erro relativo ~1/4096",
        "decode só na borda (probabilidade, dump GGUF, debug)",
    ], "violet", 14, 11)

    s.box(770, 600, 430, 120, "Por que 20 bytes no Slot?", [
        "u64 forçaria alinhamento 8 → 24 B.",
        "key_lo + key_hi (u32) mantêm a chave",
        "completa e o registro em 20 B.",
    ], "amber", 14, 11)
    s.save(path)


# ─────────────────────────────────────────────────────────────────────────────
# 3) Geração de conteúdo
# ─────────────────────────────────────────────────────────────────────────────

def diagrama_geracao(path: str):
    s = SVG(1320, 1140)
    s.text(40, 42, "AMADEUS — geração de conteúdo", 24, INK, "start", "bold")
    s.text(40, 66, "Do seed ao texto: contexto, interpolação, amostragem e descompilação", 13, MUTED)

    x, w, h, passo = 60, 520, 60, 80
    passos = [
        ("Seed: Vec<Token7>", "prompt já compilado (lex + morph)"),
        ("assign_dependencies()", "preenche syn_off / syn_func"),
        ("compute_clause_depths()", "profundidade de oração por token"),
        ("pack8d(token, depth) → u128", "contexto de 128 bits por token"),
        ("chave() FxHash → CtxKey u64", "chave canônica do contexto"),
        ("HyperCube::lookup_ctx", "pending → shards (mmap) → table"),
        ("Interpolação Jelinek–Mercer", "λ por ordem + peso do unigram"),
        ("sample_lex_modulated", "temperatura · exploração · top-p opt-in"),
        ("refine_token + concordância", "morph/style via T2 agreement"),
        ("SNN + T3 coesão", "amostragem coesa; fallback lexical"),
        ("Token7 final → append", "histórico cresce; repete o laço"),
    ]
    ys = []
    for i, (titulo, sub) in enumerate(passos):
        y = 110 + i * passo
        ys.append(y)
        cor = "blue" if i < 6 else ("violet" if i < 9 else "green")
        s.box(x, y, w, h, titulo, [sub], cor, 13, 10.5)
        if i:
            s.arrow(x + w / 2, ys[i - 1] + h, x + w / 2, y - 2, INK)

    # decisão / descompilação
    yf = 110 + len(passos) * passo
    s.text(x + w / 2, yf + 18, "lex == 0  ou  max_len?", 12, INK, "middle", "bold")
    s.arrow(x + w / 2, ys[-1] + h, x + w / 2, yf + 2, INK)
    s.text(x + w + 16, yf + 18, "não → laço", 10.5, MUTED)
    s.text(x + w + 16, yf + 34, "sim → descompila", 10.5, MUTED)

    # laço de volta ao passo 2
    lx = x + w + 170
    s.line(x + w + 72, yf + 10, lx, yf + 10, stroke=MUTED, sw=1.4, dash="5 4")
    s.line(lx, yf + 10, lx, ys[1] + h / 2, stroke=MUTED, sw=1.4, dash="5 4")
    s.arrow(lx, ys[1] + h / 2, x + w + 2, ys[1] + h / 2, stroke=MUTED, sw=1.4, dash="5 4")
    s.text(lx + 6, (yf + ys[1]) / 2, "laço", 10, MUTED)

    # descompilação
    yd = yf + 52
    s.box(x, yd, w, 72, "Compiler::decompile(tokens) → String", [
        "(id, morph) → forma superficial determinística",
        "pontos internos viram novas frases capitalizadas",
    ], "amber", 13, 10.5)
    s.line(x + w / 2, yf + 26, x + w / 2, yd - 2, stroke=INK, sw=1.6)
    s.arrow(x + w / 2, yf + 26, x + w / 2, yd - 2, stroke=INK)

    # painel hierárquico
    px, pw = 760, 500
    s.text(px, 108, "Geração hierárquica — 4 níveis", 16, INK, "start", "bold")
    niveis = [
        ("text  (ordem 4)", "prevê o resumo do parágrafo"),
        ("paragraph  (ordem 64)", "prevê o resumo da sentença"),
        ("sentence  (ordem 4)", "prevê o resumo da oração"),
        ("clause  (ordem 9)", "prevê o próximo token"),
    ]
    for i, (titulo, sub) in enumerate(niveis):
        y = 130 + i * 94
        s.box(px, y, pw, 66, titulo, [sub], ["blue", "violet", "green", "amber"][i], 13, 10.5)
        if i:
            s.arrow(px + pw / 2, y - 28, px + pw / 2, y - 2, INK)
    ytok = 130 + 4 * 94
    s.box(px, ytok, pw, 60, "tokens da oração", [
        "viram contexto para o próximo nível",
    ], "cyan", 13, 10.5)
    s.arrow(px + pw / 2, ytok - 28, px + pw / 2, ytok - 2, INK)

    s.box(px, 580, pw, 160, "Treino (HyperCube::train)", [
        "contextos de ordem 1..N por posição",
        "EM aprende λ (interpolação)",
        "acima de 1 M de contextos → spill",
        "  flush_pending() grava shard v3",
        "  table/pending ficam vazios",
    ], "green", 14, 11)

    s.box(px, 770, pw, 184, "Decisões de amostragem", [
        "temperatura t → distribuição mais plana/afiada",
        "exploration_rate → mistura com uniforme",
        "graph_alpha → similaridade por Hamming",
        "cohesion_alpha → tópico corrente (momentum)",
        "top_p (opt-in) → corta a cauda de candidatos",
        "continuar → retoma após o ponto até completar n",
    ], "violet", 14, 11)

    s.save(path)


# ─────────────────────────────────────────────────────────────────────────────
# 4) UML de classes
# ─────────────────────────────────────────────────────────────────────────────

def diagrama_uml(path: str):
    s = SVG(1440, 1240)
    s.text(40, 42, "AMADEUS — UML de classes (visão estrutural)", 24, INK, "start", "bold")
    s.text(40, 66, "Relações de composição (◆), uso (→) e dependência opcional (⇢)", 13, MUTED)

    # coluna 1
    s.uml(40, 96, 360, "Token7", [
        "lex: u32          graph: u32",
        "morph: u16        syn_off: i16",
        "style: u16        semantic: u16",
        "syn_func: u8      orth: u8",
        "punct: u8         phonetic: u8",
        "— 20 bytes, repr(C) —",
    ], [
        "to_flat() / from_flat()",
        "flatten_all() / unflatten_all()",
        "morph_class/gender/number/…",
    ], "blue")

    s.uml(40, 330, 360, "Compiler", [
        "lexicon: Map<String, (u32,u16,u8,u16)>",
        "roots / root_to_id / next_id",
        "forms: Map<u32, Vec<(u16,String)>>",
        "lemma / verb_inf_ending",
    ], [
        "compile(text) -> Vec<Token7>",
        "decompile(tokens) -> String",
        "classify_root(word) -> RootSource",
        "save_state() / load_state()",
    ], "green")

    s.uml(40, 640, 360, "AffixVocabulary", [
        "prefixos: 84",
        "sufixos: 217",
        "raízes: 521",
    ], [
        "split(word) -> decomposição",
        "embedding = XOR(prefixo, raiz, sufixo)",
    ], "amber")

    s.uml(40, 830, 360, "SpikingNetwork", [
        "membrana / pesos",
        "MorphEncoding",
    ], [
        "sample_class() / recorrente",
    ], "slate")

    # coluna 2
    s.uml(540, 96, 360, "TripleGrammar", [
        "hier: HierarchicalCubo",
        "agreement*: Map<(u16,u16,u8), …>",
        "lexicon*: Map<(u16,u8,u16), Map<u32,f32>>",
        "graph: Map<u32,u32>   graph_alpha",
        "snn: Option<SpikingNetwork>",
        "lex_forms: Vec<String>",
        "form_to_id: Map<String, (u32,u16)>",
        "shard_dir: Option<String>",
        "factored: Option<FactoredCube>",
    ], [
        "train(tokens)",
        "generate(seed, max_len)",
        "generate_with_snn(seed, max_len)",
        "generate_two_phase(seed, max_len)",
        "save_gguf() / load_gguf()",
    ], "violet")

    s.uml(540, 470, 360, "HierarchicalCubo", [
        "clause: HyperCube    ordem 9",
        "sentence: HyperCube  ordem 4",
        "paragraph: HyperCube ordem 64",
        "text: HyperCube      ordem 4",
    ], [
        "train(tokens)",
        "generate(seed, max_len)",
    ], "cyan")

    s.uml(540, 740, 360, "HyperCube", [
        "order: usize",
        "table: CtxTable",
        "unigram: Map<u32,f32>  total_lex",
        "lambda: Vec<f32>  unigram_weight",
        "shards: Option<ShardStore>",
        "pending: CtxTable",
        "top_p: f32 (nucleus, opt-in)",
        "kn_discounts / lambdas_by_band",
        "dim_mask: u32  spill_threshold",
    ], [
        "train(tokens, depths)",
        "lookup_ctx(ctx) -> CandsView",
        "sample_lex(…) -> u32",
        "sample_lex_modulated(…)",
        "prob_lex_fast_with_sum(…)",
        "migrate_to_spill(dir)",
    ], "blue")

    s.uml(540, 1030, 360, "FactoredCube", [
        "views: Vec<HyperCube> (3)",
        "weights: Vec<f32>   names: Vec<String>",
        "lex (DIM_LEX) · cls (DIM_MORPH) · mix",
    ], [
        "train(tokens, depths)",
        "lex_dist(history, depths)",
        "sample_two_phase(…)",
        "em_train_weights_heldout()",
    ], "rose")

    # coluna 3
    s.uml(1040, 96, 360, "CtxTable", [
        "index: Vec<u32>    (baldes)",
        "slots: Vec<Slot>  20 B",
        "items: Vec<Candidate>  6 B",
        "Slot: key_lo/key_hi/sum/off/len",
    ], [
        "add(key, lex, delta)",
        "get(key) -> CandsView",
        "insert_record(key, sum, items)",
        "memory_bytes() / index_bytes()",
    ], "green")

    s.uml(1040, 400, 360, "Candidate", [
        "lex: u32",
        "cnt: u16 (log)",
    ], [
        "count() / set_count()",
        "new(lex, cnt)",
    ], "amber")

    s.uml(1040, 610, 360, "ShardStore", [
        "dir: PathBuf",
        "shards: Vec<Shard>",
    ], [
        "flush(table, total_lex) -> Path",
        "get_key(key) -> CandsView",
        "index_bytes() / bytes_on_disk()",
    ], "blue")

    s.uml(1040, 830, 360, "Shard", [
        "data: Mmap",
        "index: ShardIndex (slots/offs)",
        "version: 2 | 3",
        "scratch: Vec<Candidate>",
    ], [
        "lookup(key) -> CandsView",
        "open(path)",
    ], "cyan")

    # relações
    s.edge("Compiler", "top", "Token7", "bottom", "produz", "arrow", C["green"][1])
    s.edge("Compiler", "bottom", "AffixVocabulary", "top", "1", "composition", C["green"][1])
    s.edge("TripleGrammar", "left", "Compiler", "right", "ids/forms", "dependency", MUTED)
    s.edge("TripleGrammar", "bottom", "HierarchicalCubo", "top", "1", "composition", C["violet"][1])
    s.edge("HierarchicalCubo", "bottom", "HyperCube", "top", "1..4", "composition", C["cyan"][1])
    s.edge("HyperCube", "right", "CtxTable", "left", "1", "composition", C["blue"][1])
    s.edge("CtxTable", "bottom", "Candidate", "top", "0..n", "composition", C["green"][1])
    s.edge("HyperCube", "right", "ShardStore", "left", "0..1", "composition", C["blue"][1])
    s.edge("ShardStore", "bottom", "Shard", "top", "0..n", "composition", C["blue"][1])
    # TripleGrammar → FactoredCube: rota pelo vão entre as colunas 2 e 3
    s.line(900, 220, 960, 220, stroke=MUTED, sw=1.6, dash="6 5")
    s.line(960, 220, 960, 1101, stroke=MUTED, sw=1.6, dash="6 5")
    s.arrow(960, 1101, 902, 1101, stroke=MUTED, sw=1.6, dash="6 5")
    s.text(966, 660, "0..1 fatorado", 10, MUTED)
    # rota pelo vão entre as colunas para não atravessar HierarchicalCubo
    s.line(540, 380, 510, 380, stroke=MUTED, sw=1.6, dash="6 5")
    s.line(510, 380, 510, 890, stroke=MUTED, sw=1.6, dash="6 5")
    s.arrow(510, 890, 402, 890, stroke=MUTED, sw=1.6, dash="6 5")
    s.text(516, 700, "0..1", 10, MUTED, "middle")

    s.text(40, 1202, "◆ composição   → uso   ⇢ dependência opcional   • Slot e Candidate vivem dentro da arena da CtxTable", 10.5, MUTED)
    s.save(path)


def main():
    out = os.path.dirname(os.path.abspath(__file__))
    diagrama_token7(os.path.join(out, "01-token7.svg"))
    diagrama_memoria(os.path.join(out, "02-memoria.svg"))
    diagrama_geracao(os.path.join(out, "03-geracao.svg"))
    diagrama_uml(os.path.join(out, "04-uml.svg"))
    print("SVGs gerados em", out)


if __name__ == "__main__":
    main()
