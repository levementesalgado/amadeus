# Pesquisa: morfologia induzida e KN por continuação (2026-11-07)

Registro de pesquisa para os itens B/C da Fase 4. Sem afirmar o que não
foi medido aqui.

## Morfessor 2.0 (Creutz & Lagus; Virpioja et al. 2013)

- **O que é:** família de métodos de segmentação morfológica não
  supervisionada/semi-supervisionada baseada em MDL + HMM posicional.
  `a corto-speech/morfessor`, licença **BSD-2-Clause**. Versão instalada
  nesta máquina: **2.0.6** (`pip install morfessor`), treino por
  `morfessor-train` ou biblioteca `BaselineModel.load_data/train_batch`
  + `viterbi_segment` para palavras novas.
- **Premissas úteis aqui:** treina sobre **tipos** (vocabulário), não
  tokens; devolve inventário de morfemas que pode induzir **raízes** para
  o `AffixVocabulary` (hoje 521 fixas, 95% opacas no corpus).
- **Experimento aqui (inconcluso no HH:MM do dia):** tipos alfabéticos
  ≥4 caracteres do uniformizado = **116.852**; treino em 50k tipos
  (`/tmp/opencode/types_top50k.txt`, 1 invocação) — custou 128s e
  convergiu em 7 épocas. Segmentações exemplificadas a seguir; a análise
  de cobertura (quantas opacas resolvem) é o próximo passo, não o
  treino em si.
- **Integração (proposta, não feita):** exportar segmentações
  `palavra → [pre, stem, suf]`; candidatos a raiz = stems que recorrem
  em ≥2 tipos e não já estão nas 521; carregar como inventário extra
  (via arquivo, não `const`) e re-medir opacas/redução/PPL no clone da
  Fase 0. Alternativas: prejudicial sinalizar que polyglot já traz
  modelos `morph2` pré-treinados em PT (50k palavras) — baseline externa
  sem treino próprio, a conferir licença de distrituição.

## RSLP / Snowball-PT

- **RSLP (Orengo & Huyck, SPIRE 2001):** algoritmo de *stemming* para PT.
  Implementação NLTK (`nltk.stem.rslp.RSLPStemmer`, demo/educacional),
  baseada no papel + C de referência (UFRGS). Licença NLTK; **não é
  segmentador probabilístico** — é regra por etapas. Serve como
  inventário de radicais alternativo (sem treino), mas sem MDL/HMM.
- **Snowball-PT:** stemmer europeu+brasileiro (tem notas de variantes).
  Regras em `snowballstem/snowball` (`algorithms/portuguese.sbl`),
  vocabulário de amostras em `snowball-data`. Comparável ao RSLP;
  escolher entre os dois é questão de cobertura do corpus, a medir.
- **Veredito:** RSLP/Snowball são mais baratos (regra, sem treino) e
  menos expressivos (sem inventário induzido por MDL). Se a meta é
  *reduzir opacas*, o Morfessor cobre o caminho principal; RSLP fica
  como fallback determinístico.

## UniMorph

Padrão de esquema morfológico multilingue com dados PT. **Não verificado
nesta sessão** (licença/disponibilidade a conferir antes de usar) —
registrado como pendente, não como descartado.

## KN por continuação (Kneser & Ney 1995; modificado: Chen & Goodman 1998)

- **Ideia:** em vez de retroceder para o unigram bruto `c(w)/c(•)`,
  retira-se para a **probabilidade de continuação**
  `P_cont(w) ∝ |{v : C(vw)>0}| / |{(v,w'): C(vw')>0}|` — quantos
  contextos distintos `w` completa. Palavra frequente mas restrita
  (ex. "Francisco" após "São") ganha massa baixa como continuação.
- **Interpolado (bigramas):**
  `P_KN(wᵢ|wᵢ₋₁) = max(C(wᵢ₋₁wᵢ)−d,0)/C(wᵢ₋₁) + λ(wᵢ₋₁)·P_cont(wᵢ)`,
  com `λ` normalizando a massa descontada.
- **Modificado:** três descontos `d₁,d₂,d₃₊` para contagens 1, 2, ≥3
  (estimados por leave-one-out). É a forma *state of the art* citada em
  SLP (Jurafsky & Martin, Apêndice de Kneser-Ney).
- **O que foi descartado aqui:** desconto **absoluto** puro (`D=0,5`,
  sem continuação) — `docs/KN_NEGATIVO.md`: piorou IV em todos os
  blocos. Não confundir com KN por continuação.
- **Ligação com o AMADEUS:** hoje o termo de ordem baixa usa unigram
  bruto (`unigram_weight`, linear). A continuação exigiria, por cubo,
  contar **contextos distintos por lex** (não ocorrências) sobre
  `table+pending+shards` — custo maior com spill (varredura de shard).
  Proposta mínima: continuação só no cubo cláusula/factorado em memória
  (medição no `mede`), sem tocar o `dist_raw` de produção primeiro.

## Decisão de ordem (registrar)

Bandas em produção (A) → Morfessor experimental (C) → continuação (B).
Motivo: A fecha números honestos de produção; C volta a pergunta da
tokenização (95% opacas); B só vale se a rara continuar dominando
depois de C.
