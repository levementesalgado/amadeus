# Paper: Memory, You Need More This

Versão 0.2 (34 páginas) do artigo de posição sobre memória, morfologia e
escala, usando a AMADEUS como estudo de caso. Inclui a descoberta da chave
do CUBO incompatível com a inferência, o v11 com `AMADEUS_DIM_MASK=0x13`,
os resultados negativos de unidade de contexto, morfologia canônica e v12,
a medição de onde a geração perde o contexto (`docs/EXPERIMENTO_CASOS.md`)
e a geração SNN condicionada ao contexto (`docs/EXPERIMENTO_SNN_CTX.md`).

## Arquivos

- `memory_you_need_more_this.tex`: texto principal em português.
- Referências inline nos arquivos `.tex` (não há `refs.bib` no estado auditado em 2026-12-21).
- `memory_you_need_more_this.pdf`: saída compilada.

## Compilar

```bash
make
```

Ou, manualmente:

```bash
pdflatex memory_you_need_more_this.tex
bibtex memory_you_need_more_this
pdflatex memory_you_need_more_this.tex
pdflatex memory_you_need_more_this.tex
```

As figuras são lidas de `../docs/diagramas/` (PNG). Não é preciso copiá-las.

## Estado

Rascunho de posição, incompleto. O que falta está na Seção 13 do texto
(`sec:limitacoes`): baseline externo, múltiplas sementes, conclusão da
AMADEUS e persistência das Fases 9 a 11. Números medidos e fontes estão em
`../docs/DESCOBERTAS.md`.

A versão 0.2 expande a 0.1 com: tese em três afirmações falseáveis,
arquitetura detalhada (Token7, compilador, pack8d, CtxTable, shards),
modelo estatístico (JM, EM com piso, bandas, suporte mínimo), protocolo
experimental, resultados por versão de corpus, seção de resultados
negativos, ameaças à validade, agenda e apêndices com a varredura completa
de `MIN_SUPPORT`, comandos de reprodução e glossário.
