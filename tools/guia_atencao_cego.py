#!/usr/bin/env python3
"""Guia de atenção cego para julgamento humano do AMADEUS.

Lê somente amostras cegas com id, prompt e texto. Recusa campos que revelem
condição, modelo, modo ou seed. O relatório ajuda o avaliador a notar
padrões observáveis e pontos de atenção antes e durante as notas, sem
ranquear amostras, sem recomendar nota e sem comparar condições.

Análise por condição só deve ser feita depois que as notas estiverem
congeladas e com hash registrado.
"""

from __future__ import annotations

import argparse
import json
import math
import re
import statistics
import sys
from collections import Counter
from pathlib import Path
from typing import Mapping, Sequence

sys.path.insert(0, str(Path(__file__).resolve().parent))
import avaliacao

CAMPOS_PERMITIDOS = {"id", "prompt", "texto"}
CAMPOS_PROIBIDOS = {"modelo", "modo", "seed", "condicao", "condição", "tratamento", "grupo"}
VOGAIS = set("aeiouáéíóúâêôãõàü")
FUNCIONAIS = {
    "a", "o", "as", "os", "um", "uma", "uns", "umas", "de", "do", "da", "dos", "das",
    "em", "no", "na", "nos", "nas", "por", "pelo", "pela", "para", "com", "sem",
    "e", "ou", "mas", "que", "se", "como", "ao", "à", "aos", "às",
}


def carregar_amostras_cegas(caminho: Path) -> list[dict[str, object]]:
    amostras = avaliacao.carregar_jsonl(caminho)
    ids: set[str] = set()
    for numero, amostra in enumerate(amostras, 1):
        campos = set(amostra)
        proibidos = campos & CAMPOS_PROIBIDOS
        if proibidos:
            raise ValueError(
                f"linha {numero}: campos proibidos no guia cego: {sorted(proibidos)}"
            )
        extras = campos - CAMPOS_PERMITIDOS
        if extras:
            raise ValueError(f"linha {numero}: campos não permitidos: {sorted(extras)}")
        faltando = CAMPOS_PERMITIDOS - campos
        if faltando:
            raise ValueError(f"linha {numero}: campos faltando: {sorted(faltando)}")
        identificador = str(amostra["id"])
        if identificador in ids:
            raise ValueError(f"linha {numero}: id duplicado {identificador}")
        ids.add(identificador)
    if not amostras:
        raise ValueError("nenhuma amostra cega encontrada")
    return amostras


def _quantil(valores: Sequence[float], q: float) -> float:
    if not valores:
        return 0.0
    ordenados = sorted(valores)
    posicao = (len(ordenados) - 1) * q
    inferior = math.floor(posicao)
    superior = math.ceil(posicao)
    if inferior == superior:
        return float(ordenados[int(posicao)])
    peso = posicao - inferior
    return float(ordenados[inferior] * (1 - peso) + ordenados[superior] * peso)


def _resumo(valores: Sequence[float]) -> dict[str, float]:
    return {
        "minimo": float(min(valores)) if valores else 0.0,
        "q1": _quantil(valores, 0.25),
        "mediana": float(statistics.median(valores)) if valores else 0.0,
        "q3": _quantil(valores, 0.75),
        "maximo": float(max(valores)) if valores else 0.0,
    }


def caracteristicas(amostra: Mapping[str, object]) -> dict[str, object]:
    prompt = str(amostra["prompt"])
    texto = str(amostra["texto"])
    tokens = avaliacao.tokenizar(texto)
    palavras = avaliacao.palavras(texto)
    palavras_prompt = set(avaliacao.palavras(prompt))
    conjunto_palavras = set(palavras)
    metricas = avaliacao.metricas_texto(texto, prompt)
    frases = [f for f in re.split(r"[.!?]+", texto) if f.strip()]
    tamanhos_frase = [len(avaliacao.palavras(f)) for f in frases]
    sem_vogal = [p for p in palavras if len(p) >= 3 and not (set(p) & VOGAIS)]
    curtas = [p for p in palavras if len(p) <= 2]
    funcionais = [p for p in palavras if p in FUNCIONAIS]
    eco_prompt = (
        len(conjunto_palavras & palavras_prompt) / len(palavras_prompt)
        if palavras_prompt else 0.0
    )
    resultado: dict[str, object] = {
        "id": str(amostra["id"]),
        "prompt": prompt,
        "tokens": len(tokens),
        "palavras": len(palavras),
        "frases": len(frases),
        "palavras_por_frase_mediana": float(statistics.median(tamanhos_frase)) if tamanhos_frase else 0.0,
        "distinct_1": metricas["distinct_1"],
        "distinct_2": metricas["distinct_2"],
        "taxa_loop_4": metricas["taxa_loop_4"],
        "maior_ngrama_repetido": metricas["maior_ngrama_repetido"],
        "taxa_numero": metricas["taxa_numero"],
        "taxa_markup": metricas["taxa_markup"],
        "taxa_codigo": metricas["taxa_codigo"],
        "taxa_pontuacao": metricas["taxa_pontuacao"],
        "retencao_entidades_prompt": metricas["retencao_entidades_prompt"],
        "eco_lexical_prompt": eco_prompt,
        "taxa_sem_vogal": len(sem_vogal) / len(palavras) if palavras else 0.0,
        "taxa_palavras_curtas": len(curtas) / len(palavras) if palavras else 0.0,
        "taxa_funcionais": len(funcionais) / len(palavras) if palavras else 0.0,
    }
    resultado["pontos_atencao"] = pontos_atencao(resultado)
    resultado["perguntas_foco"] = perguntas_foco(resultado["pontos_atencao"])
    return resultado


def pontos_atencao(c: Mapping[str, object]) -> list[str]:
    pontos: list[str] = []
    if int(c["palavras"]) == 0:
        pontos.append("texto_vazio_ou_sem_palavras")
    if int(c["palavras"]) < 20:
        pontos.append("texto_muito_curto")
    if float(c["distinct_2"]) < 0.55 and int(c["palavras"]) >= 20:
        pontos.append("diversidade_local_baixa")
    if float(c["taxa_loop_4"]) > 0.05 or int(c["maior_ngrama_repetido"]) >= 6:
        pontos.append("repeticao_ou_loop")
    if float(c["taxa_markup"]) > 0:
        pontos.append("markup_visivel")
    if float(c["taxa_codigo"]) > 0.03:
        pontos.append("codigo_ou_simbolos")
    if float(c["taxa_numero"]) > 0.08:
        pontos.append("muitos_numeros")
    if float(c["taxa_sem_vogal"]) > 0.05:
        pontos.append("fragmentos_sem_vogal")
    if float(c["taxa_funcionais"]) > 0.55 and int(c["palavras"]) >= 20:
        pontos.append("muitas_palavras_funcionais")
    if float(c["eco_lexical_prompt"]) > 0.80 and int(c["palavras"]) >= 20:
        pontos.append("eco_forte_do_prompt")
    if float(c["eco_lexical_prompt"]) == 0 and int(c["palavras"]) >= 20:
        pontos.append("sem_eco_lexical_do_prompt")
    if int(c["frases"]) <= 1 and int(c["palavras"]) >= 45:
        pontos.append("frase_unica_longa")
    if float(c["palavras_por_frase_mediana"]) > 35:
        pontos.append("frases_longas")
    return pontos


def perguntas_foco(pontos: Sequence[str]) -> list[str]:
    mapa = {
        "texto_vazio_ou_sem_palavras": "Registrar falha como resultado, sem substituir a amostra.",
        "texto_muito_curto": "A brevidade impede julgar coerência global ou ela é a própria falha?",
        "diversidade_local_baixa": "A baixa diversidade é repetição real ou tema naturalmente restrito?",
        "repeticao_ou_loop": "Onde começa a repetição e ela quebra o sentido ou só reduz naturalidade?",
        "markup_visivel": "O markup contamina a leitura ou é resíduo isolado?",
        "codigo_ou_simbolos": "Símbolos e código substituem português ou aparecem como citação plausível?",
        "muitos_numeros": "Os números têm lastro e função, ou parecem despejo de corpus?",
        "fragmentos_sem_vogal": "Há fragmentos e palavras inventadas que quebram a fluência?",
        "muitas_palavras_funcionais": "A sequência de funcionais sustenta sintaxe ou vira sopa gramatical?",
        "eco_forte_do_prompt": "O texto desenvolve o prompt ou só repete suas palavras?",
        "sem_eco_lexical_do_prompt": "A ausência de eco é deriva de tópico ou paráfrase legítima?",
        "frase_unica_longa": "A falta de pausas prejudica gramática e coerência global?",
        "frases_longas": "As frases longas mantêm referência e concordância até o fim?",
    }
    perguntas = [mapa[p] for p in pontos if p in mapa]
    if not perguntas:
        perguntas.append("Sem sinal automático forte. Julgar transição local, tópico, gramática e naturalidade pelo texto.")
    return perguntas


def analisar(amostras: Sequence[Mapping[str, object]]) -> dict[str, object]:
    detalhes = [caracteristicas(a) for a in amostras]
    # Ordem por id somente. Nunca ordenar por qualidade, métrica ou flag.
    detalhes.sort(key=lambda item: str(item["id"]))
    campos = [
        "palavras", "distinct_1", "distinct_2", "taxa_loop_4",
        "taxa_numero", "taxa_markup", "taxa_codigo", "eco_lexical_prompt",
        "taxa_sem_vogal", "taxa_funcionais",
    ]
    distribuicoes = {
        campo: _resumo([float(d[campo]) for d in detalhes]) for campo in campos
    }
    padroes = Counter(p for d in detalhes for p in d["pontos_atencao"])
    coocorrencia: Counter[tuple[str, str]] = Counter()
    for detalhe in detalhes:
        pontos = sorted(detalhe["pontos_atencao"])
        for i, primeiro in enumerate(pontos):
            for segundo in pontos[i + 1 :]:
                coocorrencia[(primeiro, segundo)] += 1
    prompts = Counter(str(d["prompt"]) for d in detalhes)
    return {
        "total_amostras": len(detalhes),
        "prompts_distintos": len(prompts),
        "amostras_por_prompt": dict(sorted(prompts.items())),
        "distribuicoes": distribuicoes,
        "padroes_observaveis": dict(sorted(padroes.items())),
        "coocorrencia_padroes": [
            {"padroes": list(par), "amostras": total}
            for par, total in sorted(coocorrencia.items())
        ],
        "amostras_sem_ponto_automatico": sum(1 for d in detalhes if not d["pontos_atencao"]),
        "detalhes_por_id": detalhes,
        "limites": [
            "Sinais automáticos são foco de atenção, não nota nem ranking.",
            "Nenhuma condição, modelo, modo ou seed entra neste relatório.",
            "Análise por condição só depois das notas congeladas com hash.",
        ],
    }


def renderizar_markdown(relatorio: Mapping[str, object]) -> str:
    linhas = [
        "# Guia de atenção cego",
        "",
        "Use antes das notas para calibrar o olhar e durante as notas para não",
        "perder sinais observáveis. Este guia não ranqueia amostras, não sugere",
        "nota e não revela condição, modelo, modo ou seed.",
        "",
        "## Análise geral observável",
        "",
        f"- Amostras: {relatorio['total_amostras']}",
        f"- Prompts distintos: {relatorio['prompts_distintos']}",
        f"- Amostras sem ponto automático forte: {relatorio['amostras_sem_ponto_automatico']}",
        "",
        "### Distribuições",
        "",
        "| Métrica | Mínimo | Q1 | Mediana | Q3 | Máximo |",
        "|---|---:|---:|---:|---:|---:|",
    ]
    for campo, resumo in relatorio["distribuicoes"].items():
        linhas.append(
            f"| {campo} | {resumo['minimo']:.3f} | {resumo['q1']:.3f} | "
            f"{resumo['mediana']:.3f} | {resumo['q3']:.3f} | {resumo['maximo']:.3f} |"
        )
    linhas += ["", "### Padrões observáveis", ""]
    padroes = relatorio["padroes_observaveis"]
    if padroes:
        for padrao, total in padroes.items():
            linhas.append(f"- `{padrao}`: {total} amostras")
    else:
        linhas.append("- Nenhum padrão automático forte.")
    linhas += ["", "### Coocorrência de padrões", ""]
    if relatorio["coocorrencia_padroes"]:
        for item in relatorio["coocorrencia_padroes"]:
            linhas.append(f"- {' + '.join(item['padroes'])}: {item['amostras']} amostras")
    else:
        linhas.append("- Sem coocorrência de padrões automáticos.")
    linhas += [
        "",
        "## Ritmo de julgamento para reduzir exaustão",
        "",
        "1. Ler a análise geral e os padrões antes da primeira nota.",
        "2. Julgar em blocos curtos, com pausa entre blocos. Registrar incerteza em vez de forçar precisão falsa.",
        "3. Para cada amostra, olhar primeiro o texto inteiro, depois os pontos de atenção do id.",
        "4. Separar quebra grave, referência ambígua, palavra inventada, despejo de corpus, loop e factualidade suspeita nas marcações.",
        "5. Fazer segunda passagem só nas amostras marcadas como incertas ou com quebra grave, ainda sem abrir a chave.",
        "6. Congelar notas com hash. Só depois abrir a chave e fazer análise por condição.",
        "",
        "## Relatório específico por amostra",
        "",
        "Ordem por id somente. A ordem não indica qualidade.",
        "",
        "| ID | Palavras | Distinct-2 | Loop-4 | Eco do prompt | Pontos de atenção |",
        "|---|---:|---:|---:|---:|---|",
    ]
    for detalhe in relatorio["detalhes_por_id"]:
        pontos = ", ".join(detalhe["pontos_atencao"]) or "nenhum sinal forte"
        linhas.append(
            f"| {detalhe['id']} | {detalhe['palavras']} | {detalhe['distinct_2']:.3f} | "
            f"{detalhe['taxa_loop_4']:.3f} | {detalhe['eco_lexical_prompt']:.3f} | {pontos} |"
        )
    linhas += ["", "### Perguntas de foco por id", ""]
    for detalhe in relatorio["detalhes_por_id"]:
        linhas.append(f"- `{detalhe['id']}`: " + " ".join(detalhe["perguntas_foco"]))
    linhas += ["", "## Limites", ""]
    for limite in relatorio["limites"]:
        linhas.append(f"- {limite}")
    return "\n".join(linhas) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pacote_cego", type=Path, help="JSONL somente com id, prompt e texto")
    parser.add_argument("--saida-md", type=Path)
    parser.add_argument("--saida-json", type=Path)
    args = parser.parse_args()
    try:
        amostras = carregar_amostras_cegas(args.pacote_cego)
        relatorio = analisar(amostras)
    except (OSError, ValueError) as erro:
        print(f"erro: {erro}", file=sys.stderr)
        return 2
    markdown = renderizar_markdown(relatorio)
    if args.saida_md:
        args.saida_md.write_text(markdown, encoding="utf-8")
    if args.saida_json:
        args.saida_json.write_text(
            json.dumps(relatorio, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
        )
    if not args.saida_md and not args.saida_json:
        print(markdown, end="")
    else:
        print(f"guia cego gerado para {relatorio['total_amostras']} amostras")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
