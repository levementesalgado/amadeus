TEX = memory_you_need_more_this

all: $(TEX).pdf

$(TEX).pdf: $(TEX).tex refs.bib
	pdflatex -interaction=nonstopmode $(TEX).tex
	bibtex $(TEX)
	pdflatex -interaction=nonstopmode $(TEX).tex
	pdflatex -interaction=nonstopmode $(TEX).tex

clean:
	rm -f $(TEX).aux $(TEX).bbl $(TEX).blg $(TEX).log $(TEX).out \
	      $(TEX).pdf $(TEX).toc

.PHONY: all clean
