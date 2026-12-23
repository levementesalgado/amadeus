#!/usr/bin/env python3
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from ordem5_diagnostico import classificar, parse_saida, remover_prompt, resumir


def main():
    r = classificar("Clara guardou a carta", "Clara leu a carta em 1998 e sorriu.", ["Clara", "carta"])
    assert r["quebras"]["numero_sem_funcao"] is True
    assert r["retencao_entidades"] == 1.0
    r2 = classificar("o gato viu o passarinho", "Ele correu para longe da casa grande.", ["gato", "passarinho"])
    assert r2["quebras"]["topico"] is True
    assert r2["quebras"]["referencia"] is True
    assert remover_prompt("a gravidade mantém", "A gravidade mantém os planetas giram.") == "os planetas giram."
    p = parse_saida("[0] texto gerado aqui.\n▸ diagnóstico mecanismo: amostras=65 ordem1=0.64 ordem2=0.07 ordem3=0.003 ordem4=0.0 ordem5=0.0 ordem6=0.0 ordem7=0.0 ordem8=0.0 ordem9=0.0 unigrama=0.28 graph=0.0 podada_rel=0.0 entropia_bits=7.64 suporte_medio=77071.0 candidato_suporte=65/65 prob_candidato_media=0.065\n")
    assert p["textos"][0] == "texto gerado aqui."
    assert p["diagnostico"]["massa_ordem2"] == 0.07
    reg = {"modelo": "v11", "condicao": "padrao_novo", "estrato": "narrativo", "retorno": 0,
           "texto": "x", "diagnostico_processo": {}, **r}
    resumo = resumir([reg])
    assert resumo["padrao_novo/todos"]["celulas"] == 1
    print("ordem5_diagnostico_teste ok")


if __name__ == "__main__":
    main()
