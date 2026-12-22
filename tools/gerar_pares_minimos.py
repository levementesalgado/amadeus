#!/usr/bin/env python3
"""Gera pares mínimos gramaticais versionados do AMADEUS.

O conjunto inicial é determinístico e extensível. Cada família combina
moldes e itens lexicais revisados manualmente. A meta confirmatória do plano
é 120 pares por família; este arquivo deixa a expansão explícita sem encher
o conjunto com variações repetidas sem valor linguístico.
"""

from __future__ import annotations

import argparse
import json
from pathlib import Path

# Cada entrada: fenômeno, frase aceitável, frase inaceitável, contraste.
# As frases foram escritas para diferir no ponto testado sempre que possível.
BASE: dict[str, list[tuple[str, str, str, str]]] = {
    "genero_artigo": [
        ("artigo feminino", "A casa antiga fica perto da praça.", "O casa antiga fica perto da praça.", "a contra o"),
        ("artigo masculino", "O livro novo está sobre a mesa.", "A livro novo está sobre a mesa.", "o contra a"),
        ("artigo feminino abstrato", "A decisão foi tomada ontem.", "O decisão foi tomada ontem.", "a contra o"),
        ("artigo masculino abstrato", "O problema exige uma resposta rápida.", "A problema exige uma resposta rápida.", "o contra a"),
        ("indefinido feminino", "Uma ponte liga as duas margens.", "Um ponte liga as duas margens.", "uma contra um"),
        ("indefinido masculino", "Um rio atravessa a região.", "Uma rio atravessa a região.", "um contra uma"),
        ("plural feminino", "As escolas abriram cedo.", "Os escolas abriram cedo.", "as contra os"),
        ("plural masculino", "Os alunos chegaram cedo.", "As alunos chegaram cedo.", "os contra as"),
        ("substantivo em a masculino", "O mapa mostra a fronteira.", "A mapa mostra a fronteira.", "gênero lexical"),
        ("substantivo em o feminino", "A foto ficou nítida.", "O foto ficou nítida.", "gênero lexical"),
        ("nome de cidade feminino", "A cidade cresceu depressa.", "O cidade cresceu depressa.", "a contra o"),
        ("nome de objeto masculino", "O relógio parou ao meio-dia.", "A relógio parou ao meio-dia.", "o contra a"),
    ],
    "numero_sujeito_verbo": [
        ("singular", "O aluno chegou cedo.", "O aluno chegaram cedo.", "chegou contra chegaram"),
        ("plural", "Os alunos chegaram cedo.", "Os alunos chegou cedo.", "chegaram contra chegou"),
        ("sujeito composto", "Maria e João viajaram ontem.", "Maria e João viajou ontem.", "plural composto"),
        ("coletivo singular", "A equipe venceu o jogo.", "A equipe venceram o jogo.", "coletivo singular"),
        ("existencial haver", "Havia muitos livros na sala.", "Haviam muitos livros na sala.", "haver impessoal"),
        ("existencial existir", "Existiam muitos livros na sala.", "Existia muitos livros na sala.", "existir pessoal"),
        ("pronome plural", "Eles estudam à noite.", "Eles estuda à noite.", "eles contra estuda"),
        ("pronome singular", "Ela estuda à noite.", "Ela estudam à noite.", "ela contra estudam"),
        ("sujeito posposto plural", "Chegaram os visitantes.", "Chegou os visitantes.", "verbo antes do sujeito"),
        ("sujeito posposto singular", "Chegou o visitante.", "Chegaram o visitante.", "verbo antes do sujeito"),
        ("quantidade plural", "Muitos problemas surgiram.", "Muitos problemas surgiu.", "muitos contra surgiu"),
        ("quantidade singular", "Muito problema surgiu.", "Muito problema surgiram.", "muito contra surgiram"),
    ],
    "pessoa_verbo": [
        ("primeira singular", "Eu estudo português.", "Eu estuda português.", "eu contra estuda"),
        ("segunda singular", "Tu estudas português.", "Tu estuda português.", "tu contra estuda"),
        ("terceira singular", "Ele estuda português.", "Ele estudo português.", "ele contra estudo"),
        ("primeira plural", "Nós estudamos português.", "Nós estuda português.", "nós contra estuda"),
        ("terceira plural", "Eles estudam português.", "Eles estudamos português.", "eles contra estudamos"),
        ("você", "Você chegou cedo.", "Você cheguei cedo.", "você contra cheguei"),
        ("vocês", "Vocês chegaram cedo.", "Vocês chegou cedo.", "vocês contra chegou"),
        ("a gente", "A gente chegou cedo.", "A gente chegamos cedo.", "a gente com terceira singular"),
        ("imperativo tu", "Fala mais baixo, por favor.", "Fale mais baixo, por favor, tu.", "imperativo de tu"),
        ("imperativo você", "Fale mais baixo, por favor.", "Fala mais baixo, por favor, você.", "imperativo de você"),
        ("futuro primeira", "Eu viajarei amanhã.", "Eu viajará amanhã.", "viajarei contra viajará"),
        ("futuro terceira", "Ela viajará amanhã.", "Ela viajarei amanhã.", "viajará contra viajarei"),
    ],
    "concordancia_adjetivo": [
        ("feminino singular", "A casa é pequena.", "A casa é pequeno.", "pequena contra pequeno"),
        ("masculino singular", "O carro é pequeno.", "O carro é pequena.", "pequeno contra pequena"),
        ("feminino plural", "As casas são pequenas.", "As casas são pequena.", "pequenas contra pequena"),
        ("masculino plural", "Os carros são pequenos.", "Os carros são pequeno.", "pequenos contra pequeno"),
        ("adjetivo posposto", "Comprei uma camisa azul.", "Comprei uma camisa azuis.", "azul invariável no singular"),
        ("adjetivo plural", "Comprei camisas azuis.", "Comprei camisas azul.", "azuis contra azul"),
        ("particípio feminino", "A porta foi fechada.", "A porta foi fechado.", "fechada contra fechado"),
        ("particípio masculino", "O portão foi fechado.", "O portão foi fechada.", "fechado contra fechada"),
        ("predicativo composto", "Maria e Ana estão cansadas.", "Maria e Ana estão cansada.", "plural feminino"),
        ("predicativo misto", "Maria e João estão cansados.", "Maria e João estão cansadas.", "masculino plural genérico"),
        ("adjetivo anteposto", "Foi uma longa viagem.", "Foi uma longo viagem.", "longa contra longo"),
        ("adjetivo de cor composto", "Ela usa uma blusa verde-clara.", "Ela usa uma blusa verde-claras.", "composto no singular"),
    ],
    "regencia_preposicao": [
        ("assistir a", "Assistimos ao filme ontem.", "Assistimos o filme ontem.", "assistir pede a no sentido de presenciar"),
        ("chegar a", "Chegamos à cidade cedo.", "Chegamos na cidade cedo.", "chegar pede a"),
        ("ir a", "Fomos ao mercado pela manhã.", "Fomos no mercado pela manhã.", "ir pede a"),
        ("preferir a", "Prefiro chá a café.", "Prefiro chá do que café.", "preferir um a outro"),
        ("obedecer a", "Obedeceu às regras do jogo.", "Obedeceu as regras do jogo.", "obedecer pede a"),
        ("responder a", "Respondeu à pergunta com calma.", "Respondeu a pergunta com calma.", "responder pede a"),
        ("gostar de", "Gosto de música brasileira.", "Gosto música brasileira.", "gostar pede de"),
        ("precisar de", "Precisamos de ajuda agora.", "Precisamos ajuda agora.", "precisar pede de"),
        ("lembrar-se de", "Lembrei-me do endereço.", "Lembrei-me o endereço.", "lembrar-se pede de"),
        ("esquecer-se de", "Esqueci-me da chave.", "Esqueci-me a chave.", "esquecer-se pede de"),
        ("simpatizar com", "Simpatizei com a proposta.", "Simpatizei a proposta.", "simpatizar pede com"),
        ("visar a", "O projeto visa à redução de custos.", "O projeto visa a redução de custos.", "visar pede a no sentido de objetivar"),
    ],
    "crase": [
        ("destino feminino definido", "Vou à escola hoje.", "Vou a escola hoje.", "a mais a"),
        ("destino masculino", "Vou ao mercado hoje.", "Vou à mercado hoje.", "ao contra à"),
        ("hora determinada", "A reunião começa às oito.", "A reunião começa as oito.", "hora com crase"),
        ("hora indeterminada", "Chegarei por volta das oito.", "Chegarei por volta às oito.", "sem crase após das"),
        ("antes de verbo", "Começou a chover cedo.", "Começou à chover cedo.", "sem crase antes de verbo"),
        ("antes de pronome", "Entreguei o livro a ela.", "Entreguei o livro à ela.", "sem crase antes de ela"),
        ("cidade com artigo", "Viajei à Bahia no verão.", "Viajei a Bahia no verão.", "Bahia admite artigo"),
        ("cidade sem artigo", "Viajei a Curitiba no verão.", "Viajei à Curitiba no verão.", "Curitiba sem artigo no uso comum"),
        ("expressão feminina", "Fez tudo às pressas.", "Fez tudo as pressas.", "locução com crase"),
        ("masculino plural", "Entreguei aos alunos as provas.", "Entreguei às alunos as provas.", "aos contra às"),
        ("feminino plural", "Entreguei às alunas as provas.", "Entreguei as alunas as provas.", "às contra as"),
        ("a distância indeterminada", "Ficou a distância de dois metros.", "Ficou à distância de dois metros.", "distância não especificada"),
    ],
    "clitico": [
        ("objeto direto masculino", "Vi o filme e o recomendei.", "Vi o filme e lhe recomendei.", "o contra lhe"),
        ("objeto indireto", "Falei com Ana e lhe contei tudo.", "Falei com Ana e a contei tudo.", "lhe contra a"),
        ("próclise com negação", "Não o vi ontem.", "Não vi-o ontem.", "próclise após não"),
        ("ênclise afirmativa", "Vi-o ontem na praça.", "O vi ontem na praça.", "ênclise em início afirmativo"),
        ("mesóclise futuro", "Entregar-lhe-ei o documento amanhã.", "Entregarei-lhe o documento amanhã.", "mesóclise no futuro"),
        ("condicional", "Dir-lhe-ia a verdade.", "Diria-lhe a verdade.", "mesóclise no condicional"),
        ("infinitivo", "Quero vê-lo amanhã.", "Quero ver-lhe amanhã.", "lo após infinitivo"),
        ("gerúndio", "Estou vendo-o agora.", "Estou o vendo agora.", "ênclise com gerúndio"),
        ("pronome reflexivo", "Ela se levantou cedo.", "Ela lhe levantou cedo.", "se reflexivo"),
        ("objeto feminino", "Comprei a revista e a li ontem.", "Comprei a revista e lhe li ontem.", "a contra lhe"),
        ("plural direto", "Encontrei os alunos e os ajudei.", "Encontrei os alunos e lhes ajudei.", "os contra lhes"),
        ("plural indireto", "Escrevi aos alunos e lhes enviei o aviso.", "Escrevi aos alunos e os enviei o aviso.", "lhes contra os"),
    ],
    "passiva_agente": [
        ("agente por", "A ponte foi construída pelos engenheiros.", "A ponte foi construída aos engenheiros.", "agente com por"),
        ("agente feminino", "O relatório foi revisado pela equipe.", "O relatório foi revisado à equipe.", "pela contra à"),
        ("sujeito paciente plural", "As casas foram vendidas ontem.", "As casas foi vendidas ontem.", "foram contra foi"),
        ("particípio plural", "Os documentos foram assinados.", "Os documentos foram assinado.", "assinados contra assinado"),
        ("passiva sintética", "Vendem-se casas na região.", "Vende-se casas na região.", "verbo concorda com casas"),
        ("passiva sintética singular", "Vende-se uma casa na região.", "Vendem-se uma casa na região.", "verbo concorda com casa"),
        ("agente inanimado", "A janela foi quebrada pelo vento.", "A janela foi quebrada ao vento.", "pelo contra ao"),
        ("tempo composto", "O trabalho tinha sido concluído.", "O trabalho tinha sido concluiu.", "particípio após sido"),
        ("ser mais particípio", "A decisão será anunciada amanhã.", "A decisão será anunciar amanhã.", "anunciada contra anunciar"),
        ("agente omitido", "O museu foi inaugurado em 1900.", "O museu foi inaugurar em 1900.", "particípio"),
        ("passiva com modal", "A regra deve ser cumprida.", "A regra deve ser cumprir.", "cumprida contra cumprir"),
        ("passiva plural modal", "As regras devem ser cumpridas.", "As regras devem ser cumprida.", "cumpridas contra cumprida"),
    ],
    "mesoclise": [
        ("futuro entregar", "Entregar-te-ei o livro amanhã.", "Entregarei-te o livro amanhã.", "mesóclise"),
        ("futuro dizer", "Dir-lhe-ei a verdade depois.", "Direi-lhe a verdade depois.", "mesóclise com dizer"),
        ("condicional fazer", "Far-lhe-ia um favor.", "Faria-lhe um favor.", "mesóclise com fazer"),
        ("futuro trazer", "Trar-lhe-ei notícias boas.", "Trarei-lhe notícias boas.", "mesóclise com trazer"),
        ("negacao proclise", "Não lhe entregarei o livro.", "Não entregar-lhe-ei o livro.", "negação atrai próclise"),
        ("advérbio proclise", "Sempre lhe direi a verdade.", "Sempre dir-lhe-ei a verdade.", "advérbio atrai próclise"),
        ("interrogativo proclise", "Quem lhe entregará o livro?", "Quem entregar-lhe-á o livro?", "interrogativo atrai próclise"),
        ("futuro plural", "Entregar-lhes-emos os documentos.", "Entregaremos-lhes os documentos.", "mesóclise plural"),
        ("condicional plural", "Dir-lhes-íamos tudo.", "Diríamos-lhes tudo.", "mesóclise condicional plural"),
        ("pronome o futuro", "Vê-lo-ei amanhã.", "Verei-o amanhã.", "mesóclise com lo"),
        ("pronome a futuro", "Encontrá-la-ei amanhã.", "Encontrarei-a amanhã.", "mesóclise com la"),
        ("reflexivo futuro", "Levantar-me-ei cedo.", "Levantarei-me cedo.", "mesóclise reflexiva"),
    ],
    "possessivo": [
        ("meu masculino", "Meu livro está aqui.", "Minha livro está aqui.", "meu contra minha"),
        ("minha feminino", "Minha casa fica ali.", "Meu casa fica ali.", "minha contra meu"),
        ("seus plural", "Seus irmãos chegaram.", "Seu irmãos chegaram.", "seus contra seu"),
        ("suas plural", "Suas irmãs chegaram.", "Sua irmãs chegaram.", "suas contra sua"),
        ("nosso masculino", "Nosso projeto venceu.", "Nossa projeto venceu.", "nosso contra nossa"),
        ("nossa feminino", "Nossa equipe venceu.", "Nosso equipe venceu.", "nossa contra nosso"),
        ("teu masculino", "Teu caderno caiu.", "Tua caderno caiu.", "teu contra tua"),
        ("tua feminino", "Tua caneta caiu.", "Teu caneta caiu.", "tua contra teu"),
        ("dele invariável", "O carro dele é novo.", "O carro deles é novo, falando de uma pessoa.", "dele singular"),
        ("delas plural", "A casa delas é nova.", "A casa dela é nova, falando de várias pessoas.", "delas plural"),
        ("possessivo posposto", "Um amigo meu chegou.", "Um amigo minha chegou.", "meu contra minha"),
        ("possessivo plural posposto", "Amigos meus chegaram.", "Amigos meu chegaram.", "meus contra meu"),
    ],
    "demonstrativo": [
        ("este masculino", "Este livro é meu.", "Esta livro é meu.", "este contra esta"),
        ("esta feminino", "Esta casa é minha.", "Este casa é minha.", "esta contra este"),
        ("esses plural", "Esses alunos estudam aqui.", "Esse alunos estudam aqui.", "esses contra esse"),
        ("essas plural", "Essas alunas estudam aqui.", "Essa alunas estudam aqui.", "essas contra essa"),
        ("aquele distante", "Aquele prédio é antigo.", "Aquela prédio é antigo.", "aquele contra aquela"),
        ("aquela distante", "Aquela ponte é antiga.", "Aquele ponte é antiga.", "aquela contra aquele"),
        ("isto neutro", "Isto é importante.", "Este é importante, falando de uma ideia.", "isto para ideia"),
        ("isso neutro", "Isso aconteceu ontem.", "Esse aconteceu ontem, falando de um fato.", "isso para fato"),
        ("deste contração", "Gosto deste bairro.", "Gosto desta bairro.", "deste contra desta"),
        ("desta contração", "Gosto desta cidade.", "Gosto deste cidade.", "desta contra deste"),
        ("naqueles plural", "Naqueles anos, chovia muito.", "Naquele anos, chovia muito.", "naqueles contra naquele"),
        ("naquelas plural", "Naquelas ruas, havia árvores.", "Naquela ruas, havia árvores.", "naquelas contra naquela"),
    ],
    "quantificador": [
        ("muito masculino", "Há muito trabalho hoje.", "Há muita trabalho hoje.", "muito contra muita"),
        ("muita feminino", "Há muita gente hoje.", "Há muito gente hoje.", "muita contra muito"),
        ("muitos plural", "Muitos alunos faltaram.", "Muito alunos faltaram.", "muitos contra muito"),
        ("muitas plural", "Muitas alunas faltaram.", "Muita alunas faltaram.", "muitas contra muita"),
        ("pouco singular", "Tenho pouco tempo.", "Tenho pouca tempo.", "pouco contra pouca"),
        ("pouca singular", "Tenho pouca paciência.", "Tenho pouco paciência.", "pouca contra pouco"),
        ("todo singular", "Todo aluno deve participar.", "Todos aluno deve participar.", "todo contra todos"),
        ("todos plural", "Todos os alunos participaram.", "Todo os alunos participaram.", "todos contra todo"),
        ("toda singular", "Toda a turma participou.", "Todo a turma participou.", "toda contra todo"),
        ("nenhum masculino", "Nenhum aluno faltou.", "Nenhuma aluno faltou.", "nenhum contra nenhuma"),
        ("nenhuma feminino", "Nenhuma aluna faltou.", "Nenhum aluna faltou.", "nenhuma contra nenhum"),
        ("bastante plural", "Bastantes pessoas vieram.", "Bastante pessoas vieram.", "bastantes como adjetivo plural"),
    ],
}


def gerar() -> list[dict[str, object]]:
    registros: list[dict[str, object]] = []
    for familia, itens in BASE.items():
        for indice, (fenomeno, aceitavel, inaceitavel, contraste) in enumerate(itens, 1):
            registros.append(
                {
                    "id": f"pm-{familia}-{indice:03d}",
                    "familia": familia,
                    "fenomeno": fenomeno,
                    "aceitavel": aceitavel,
                    "inaceitavel": inaceitavel,
                    "contraste": contraste,
                    "versao": 1,
                    "fonte": "manual determinístico versionado",
                    "meta_familia": 120,
                }
            )
    return registros


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--saida", type=Path, default=Path("eval/pares_minimos.jsonl"))
    args = parser.parse_args()
    registros = gerar()
    args.saida.parent.mkdir(parents=True, exist_ok=True)
    args.saida.write_text(
        "".join(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n" for r in registros),
        encoding="utf-8",
    )
    print(f"{len(registros)} pares mínimos escritos em {args.saida}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
