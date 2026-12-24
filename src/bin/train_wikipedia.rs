use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use amadeus::amadeus_m::compiler::Compiler;
use amadeus::amadeus_m::token7::Token7;
use amadeus::amadeus_m::morph_vocab::AffixVocabulary;
use amadeus::amadeus_m::document_freq::{contar_df, filtrar_df, min_df_do_ambiente};
use amadeus::amadeus_m::corpus::is_ruido_numerico;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// Strip Project Gutenberg header/footer from text
fn strip_gutenberg(text: &str) -> String {
    let markers_start = [
        "*** START OF",
        "*** START THE PROJECT GUTENBERG",
        "*** INÍCIO DO PROJETO",
        "INÍCIO DESTE PROJETO",
        "*** BEGIN THE PROJECT GUTENBERG",
    ];
    let markers_end = [
        "*** END OF",
        "*** END THE PROJECT GUTENBERG",
        "*** FIM DO PROJETO",
        "FIM DESTE PROJETO",
        "*** END THE SMALL PRINT",
    ];

    let mut start = 0;
    for marker in &markers_start {
        if let Some(pos) = text.find(marker) {
            start = text[pos..].find('\n').map(|i| pos + i + 1).unwrap_or(pos + marker.len());
            break;
        }
    }

    let mut end = text.len();
    for marker in &markers_end {
        if let Some(pos) = text[start..].find(marker) {
            end = start + pos;
            break;
        }
    }

    let cleaned = &text[start..end];
    let lines: Vec<&str> = cleaned.lines().collect();
    let mut skip = 0;
    for line in &lines {
        let l = line.to_lowercase();
        if l.starts_with("project gutenberg") || l.starts_with("e-text") || l.starts_with("etext") || l.trim().is_empty() {
            skip += 1;
        } else {
            break;
        }
    }
    lines[skip..].join("\n")
}

/// Check if text is predominantly Portuguese (>60% Portuguese chars)
fn is_portuguese(text: &str) -> bool {
    if text.is_empty() { return false; }

    // Find safe boundary at char boundary
    let sample_len = text.len().min(8000);
    let mut end = sample_len;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    let sample = &text[..end];
    let lower = sample.to_lowercase();

    // Palavras que não aparecem em inglês/francês/italiano/alemão no mesmo
    // contexto. Este é o sinal mais forte: nos arquivos reais do corpus, textos
    // portugueses ficam em 31-43 ocorrências e os foreigners em 0-11.
    let pt_unicas = [
        " não ", " uma ", " dos ", " das ", " pelo ", " pela ", " também ",
        " então ", " depois ", " porque ", " quando ", " muito ", " era ", " ela ",
    ];
    let unic_count: usize = pt_unicas.iter().map(|w| lower.matches(w).count()).sum();

    // Stopwords não separam nada: PT, FR, IT e EN compartilham "a", "o",
    // "de", "que". O que separa são palavras que NÃO existem em PT.
    const FR: &[&str] = &[" le ", " la ", " les ", " des ", " est ", " une ",
        " dans ", " que ", " pour ", " qui ", " sur ", " avec ", " pas ", " plus ",
        " son ", " ses ", " cette ", " elle ", " nous ", " vous ", " mais ",
        " tout ", " bien ", " aux ", " ont ", " ete ", " tres "];
    const IT: &[&str] = &[" il ", " lo ", " gli ", " di ", " che ", " per ",
        " non ", " una ", " con ", " sono ", " questo ", " della ", " nel ",
        " alla ", " si ", " ma ", " come ", " piu ", " anche ", " degli ",
        " essere "];
    const EN: &[&str] = &[" the ", " of ", " and ", " to ", " in ", " is ",
        " that ", " it ", " for ", " with ", " as ", " was ", " on ", " be ",
        " at ", " by ", " this ", " have ", " from ", " or ", " an ", " they ",
        " which "];

    let n: f32 = sample.split_whitespace().count().max(1) as f32;
    let pct = |arr: &[&str]| -> f32 {
        arr.iter().map(|w| lower.matches(w).count()).sum::<usize>() as f32 / n
    };
    let fr_pct = pct(FR);
    let it_pct = pct(IT);
    let en_pct = pct(EN);
    let pt_pct = pct(&[" de ", " que ", " e ", " a ", " o ", " os ", " as ",
        " um ", " uma ", " para ", " com ", " não ", " se ", " na ", " no ",
        " por ", " mas ", " foi ", " do ", " da ", " dos ", " das "]);

    let pt_chars = ['ã', 'õ', 'á', 'é', 'í', 'ó', 'ú', 'â', 'ê', 'ô', 'ç', 'à'];
    let char_count = sample.chars().filter(|c| pt_chars.contains(c)).count();
    let char_ratio = char_count as f32 / sample_len.max(1) as f32;

    // O bug anterior: `word_count >= 10` era verdadeiro para qualquer texto
    // com mais de 10 palavras, e todo idioma tem acentos. O OU então dava
    // `true` sempre, e o filtro aceitava os 21 arquivos — 9 em inglês,
    // 2 em francês, 1 em italiano. Por isso o modelo gerava jabuticaba.
    let tem_palavras_unicas = unic_count >= 20;
    let tem_acentos = char_ratio > 0.0015;

    // Estrangeiro relevante reprova sempre. Estes textos genuinamente PT
    // (Dom Casmurro, Iaciara) têm marcadores compartilhados com FR/EN por
    // causa das palavras comuns — daí a necessidade de checar `unic_count`
    // forte junto. Francês/italiano do corpus (Le musée du Louvre, Dalla
    // rupe) têm unic=0-6 e por isso caem aqui.
    let estrangeiro_forte = fr_pct > 0.03 || it_pct > 0.03 || en_pct > 0.05;

    if estrangeiro_forte && unic_count < 20 {
        return false;
    }
    tem_palavras_unicas || (tem_acentos && pt_pct > 0.02)
}

/// Filtro de frase em inglês (Fase 1): heurística por proporção de
/// stopwords PT. Frases curtas e citações estrangeiras escapam do filtro
/// por artigo; aqui, frase sem stopword PT e com stopword EN cai.
fn is_english_sentence(text: &str) -> bool {
    let lower = text.to_lowercase();
    let n = text.split_whitespace().count().max(1) as f32;
    const EN_SENT: &[&str] = &[" the ", " of ", " and ", " to ", " in ", " is ",
        " that ", " it ", " for ", " with ", " as ", " was ", " on ", " be ",
        " at ", " by ", " this ", " have ", " from ", " or ", " an ", " they ",
        " which ", " are ", " will ", " not ", " but ", " can "];
    const PT_SENT: &[&str] = &[" de ", " que ", " e ", " a ", " o ", " os ", " as ",
        " um ", " uma ", " para ", " com ", " não ", " se ", " na ", " no ",
        " por ", " mas ", " foi ", " do ", " da ", " dos ", " das ", " uma ",
        " também ", " então ", " porque ", " quando ", " muito ", " era ", " ela ",
        " pelo ", " pela "];
    let en: usize = EN_SENT.iter().map(|w| lower.matches(w).count()).sum();
    let pt: usize = PT_SENT.iter().map(|w| lower.matches(w).count()).sum();
    if pt >= 2 { return false; }
    (en as f32 / n) > 0.06 && en >= 2
}

/// Compilador único do projeto: léxico por raiz, descompilação
/// determinística e morfologia em bitfield. Os binários de treino usam
/// `Compiler::new("underworld")` — não existe mais um compilador local.

/// Lê um inteiro de uma flag no formato `--nome N` ou `--nome=N`.
/// Retorna `None` se a flag não existir.
fn arg_usize(nome: &str) -> Option<usize> {
    let args: Vec<String> = std::env::args().collect();
    let prefix_eq = format!("{nome}=");
    for (i, a) in args.iter().enumerate() {
        if a == nome {
            return args.get(i + 1).and_then(|v| v.parse().ok());
        }
        if let Some(v) = a.strip_prefix(&prefix_eq) {
            return v.parse().ok();
        }
    }
    None
}

/// Lê uma string de uma flag no formato `--nome VAL` ou `--nome=VAL`.
fn arg_str(nome: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let prefix_eq = format!("{nome}=");
    for (i, a) in args.iter().enumerate() {
        if a == nome {
            return args.get(i + 1).cloned();
        }
        if let Some(v) = a.strip_prefix(&prefix_eq) {
            return Some(v.to_string());
        }
    }
    None
}

fn arg_f64(nome: &str) -> Option<f64> {
    let args: Vec<String> = std::env::args().collect();
    let prefix_eq = format!("{nome}=");
    for (i, a) in args.iter().enumerate() {
        if a == nome {
            return args.get(i + 1).and_then(|v| v.parse().ok());
        }
        if let Some(v) = a.strip_prefix(&prefix_eq) {
            return v.parse().ok();
        }
    }
    None
}

/// Mesmo hash do `mede_fase0` (FNV-1a, seed 42) para o split por artigo
/// ser o mesmo entre treino e medição.
fn article_hash(name: &str, seed: u64) -> u64 {
    let mut h: u64 = 1469598103934665603 ^ seed;
    for b in name.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn main() {
    println!("╔══════════════════════════════════════════════════════════╗");
    println!("║  AMADEUS — TREINAMENTO MISTO (WIKIPÉDIA + NARRATIVO)  ║");
    println!("╚══════════════════════════════════════════════════════════╝");
    println!();

    // ─── FASE 1: Coletar textos ───
    println!("▸ FASE 1: Coletando textos...");

    let wiki_dir = arg_str("--wiki-dir").unwrap_or_else(|| "training/wikipedia".to_string());
    let narrative_dir = arg_str("--narrative-dir").unwrap_or_else(|| "training/narrative".to_string());
    let holdout_frac: f64 = arg_f64("--holdout-frac").unwrap_or(0.1).clamp(0.0, 0.5);
    // Coleta por arquivo (nome, texto) para o split por artigo (Fase 4A).
    let mut wiki_arts: Vec<(String, String)> = Vec::new();
    let mut narr_texts: Vec<String> = Vec::new();
    let mut wiki_chars = 0usize;
    let mut narrative_chars = 0usize;

    if Path::new(&wiki_dir).exists() {
        println!("  📚 Wikipédia:");
        for entry in fs::read_dir(wiki_dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "txt").unwrap_or(false) {
                if let Ok(content) = fs::read_to_string(&path) {
                    let file_name = path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("?").to_string();
                    let cleaned = strip_gutenberg(&content);
                    if cleaned.len() > 100 && is_portuguese(&cleaned) {
                        wiki_chars += cleaned.len();
                        wiki_arts.push((file_name, cleaned));
                    }
                }
            }
        }
    }
    wiki_arts.sort_by(|a, b| a.0.cmp(&b.0));

    // Carregar narrativos (sempre treino; sem split).
    if Path::new(&narrative_dir).exists() {
        println!("  📖 Narrativos (romances):");
        for entry in fs::read_dir(narrative_dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "txt").unwrap_or(false) {
                if let Ok(content) = fs::read_to_string(&path) {
                    let file_name = path.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("?");
                    if content.len() > 1000 {
                        let cleaned = strip_gutenberg(&content);
                        if cleaned.len() > 500 && is_portuguese(&cleaned) {
                            println!("    → {} ({} KB)", file_name, cleaned.len() / 1024);
                            narrative_chars += cleaned.len();
                            narr_texts.push(cleaned);
                        }
                    }
                }
            }
        }
    }

    // Split por artigo (mesmo hash do mede_fase0): held-out nunca treina.
    let threshold = (holdout_frac * 1000.0) as u64;
    let mut train_arts: Vec<String> = Vec::new();
    let mut held_arts: Vec<String> = Vec::new();
    for (name, text) in &wiki_arts {
        if article_hash(name, 42) % 1000 < threshold {
            held_arts.push(text.clone());
        } else {
            train_arts.push(text.clone());
        }
    }
    let file_count = train_arts.len() + narr_texts.len() + held_arts.len();
    println!("  artigos wiki: {} treino + {} held-out (frac {})", train_arts.len(), held_arts.len(), holdout_frac);

    // Fase 7: filtro de document frequency (opt-in, `AMADEUS_MIN_DF`).
    // Palavras que aparecem em poucos artigos (nomes próprios de uma
    // página, estrangeirismos, resíduos) são a origem do "sem lastro" na
    // geração: dominam os tipos do unigram mas quase não pesam no corpus.
    // Conta só nos documentos de treino (narrativa incluída); held-out
    // fica intocado.
    let min_df = min_df_do_ambiente();
    if min_df > 1 {
        let df = contar_df(
            train_arts.iter().chain(narr_texts.iter()).map(String::as_str),
        );
        let tipos_removidos = df.values().filter(|&&c| c < min_df).count();
        let mut ocorrencias = 0usize;
        for t in train_arts.iter_mut().chain(narr_texts.iter_mut()) {
            let (novo, n) = filtrar_df(t, &df, min_df);
            *t = novo;
            ocorrencias += n;
        }
        println!(
            "  filtro df≥{min_df}: {tipos_removidos} de {} tipos removidos, {ocorrencias} ocorrências",
            df.len()
        );
    }

    let mut all_text = String::new();
    for t in &train_arts { all_text.push_str(t); all_text.push('\n'); }
    for t in &narr_texts { all_text.push_str(t); all_text.push('\n'); }
    println!("  {} arquivos totais", file_count);
    println!("  Wikipédia: {} KB | Narrativos: {} KB | Total: {} KB",
        wiki_chars / 1024, narrative_chars / 1024, all_text.len() / 1024);
    println!();

    // ─── FASE 2: Compilador único ───
    println!("▸ FASE 2: Compilador único (léxico por raiz)...");
    let mut compiler = Compiler::new("underworld");
    println!("  Léxico pré-carregado: {} formas", compiler.lexicon.len());
    println!();

    // ─── FASE 3: Compilar tokens ───
    println!("▸ FASE 3: Compilando tokens...");

    // Dividir em frases (Fase 1: descarta frase em inglês antes de compilar)
    let raw_sentences: Vec<&str> = all_text
        .split(|c| c == '.' || c == '!' || c == '?')
        .filter(|s| s.trim().len() > 10)
        .collect();
    let filtro_ruido = std::env::var("AMADEUS_FILTRO_RUIDO").is_ok_and(|v| v == "1");
    let sentences: Vec<&str> = raw_sentences
        .iter()
        .copied()
        .filter(|s| !is_english_sentence(s))
        .filter(|s| !(filtro_ruido && is_ruido_numerico(s)))
        .collect();
    let desc_en = raw_sentences
        .iter()
        .filter(|s| is_english_sentence(s))
        .count();
    let desc_ruido = if filtro_ruido {
        raw_sentences
            .iter()
            .filter(|s| !is_english_sentence(s) && is_ruido_numerico(s))
            .count()
    } else {
        0
    };

    println!(
        "  {} frases extraídas ({} em inglês, {} ruído numérico/markup descartadas)",
        sentences.len(),
        desc_en,
        desc_ruido
    );

    // Limite de tokens. A tabela de contextos do CUBO cresce ~quadraticamente
    // com o corpus: 1,19M de tokens produz 7,67 milhões de contextos e ~3,6 GB
    // de RAM ao carregar. Para experimento e teste de interação, 300k de tokens
    // bastam e o modelo cabe folgado. `0` = sem limite.
    let max_tokens: usize = arg_usize("--max-tokens").unwrap_or(300_000);
    // `0` significa "sem limite". `usize::MAX` deixa o `budget` diminuir sem
    // nunca chegar a zero.
    let mut budget = if max_tokens == 0 { usize::MAX } else { max_tokens };
    let mut truncado = false;

    // Compilar cada frase
    let mut all_tokens: Vec<Token7> = Vec::new();
    for sentence in &sentences {
        if budget == 0 {
            truncado = true;
            break;
        }
        let tokens = compiler.compile(sentence);
        if tokens.len() >= 2 {
            let take = tokens.len().min(budget);
            all_tokens.extend_from_slice(&tokens[..take]);
            budget -= take;
        }
    }

    if truncado {
        println!("  (limitado a {} tokens)", max_tokens);
    } else if max_tokens == 0 {
        println!("  (sem limite de tokens)");
    }
    println!("  {} tokens compilados", all_tokens.len());
    println!();

    // ─── FASE 4: Treinar gramática ───
    println!("▸ FASE 4: Treinando gramática...");

    let mut grammar = TripleGrammar::new(3);

    // Máscara do CUBO `clause`. O default (DIM_ALL) inclui dimensões que a
    // inferência não reconstrói (graph, orth, style, syn dependente do
    // futuro); com elas, a chave do contexto nunca casa na geração e o
    // modelo cai no unigram. `AMADEUS_DIM_MASK` permite treinar uma chave
    // compatível com a inferência.
    if let Ok(s) = std::env::var("AMADEUS_DIM_MASK") {
        let parsed = if let Some(h) = s.strip_prefix("0x") {
            u32::from_str_radix(h, 16)
        } else {
            s.parse::<u32>()
        };
        match parsed {
            Ok(m) => {
                grammar.hier.clause.dim_mask = m;
                println!("  dim_mask do clause: 0x{m:03x}");
            }
            Err(_) => eprintln!("  WARN: AMADEUS_DIM_MASK inválida: {s}"),
        }
    }

    // Habilita spill para os cubos hierárquicos se --spill-dir foi passado
    if let Some(dir) = arg_str("--spill-dir") {
        println!("  Spill habilitado em: {}", dir);
        // Cada nível grava com prefixo próprio. Sem isso, dois stores no
        // mesmo diretório escrevem `00000.cuboshard` e o `File::create` de um
        // trunca o mmap do outro (SIGBUS). Só `clause` usa nome canônico,
        // porque é o único religado por padrão na inferência. Os demais
        // níveis só religam por opt-in explícito no load.
        let _ = grammar.hier.clause.enable_spill(&dir);
        let _ = grammar.hier.sentence.enable_spill_prefixado(&dir, "sentence");
        let _ = grammar.hier.paragraph.enable_spill_prefixado(&dir, "paragraph");
        let _ = grammar.hier.text.enable_spill_prefixado(&dir, "text");
    }

    // Treinar por frase (não em todos os tokens de uma vez - O(n²)).
    // O orçamento de `--max-tokens` vale aqui também: antes a Fase 4 recompila
    // todas as frases e ignorava o limite, então `--max-tokens 30000` ainda
    // treinava milhões de tokens.
    let mut processed = 0usize;
    let mut treino_budget = if max_tokens == 0 { usize::MAX } else { max_tokens };
    for sentence in &sentences {
        if treino_budget == 0 {
            break;
        }
        let tokens = compiler.compile(sentence);
        let take = tokens.len().min(treino_budget);
        if take < 2 {
            treino_budget -= take;
            continue;
        }
        let tokens_with_deps = amadeus::amadeus_m::syntax::assign_dependencies(&tokens[..take]);
        grammar.train(&tokens_with_deps);
        processed += tokens_with_deps.len();
        treino_budget -= take;
        if processed % 10000 < 100 {
            println!("  ... {} tokens processados", processed);
        }
    }

    println!("  Treinamento concluído");
    println!();

    // ─── FASE 5: Construir GRAPH embeddings via SVD ───
    println!("▸ FASE 5: Construindo GRAPH embeddings (SVD sobre co-ocorrência)...");

    // Criar vocabulário de afixos
    let morph_vocab = AffixVocabulary::new();
    let stats = morph_vocab.stats();
    println!("  {}", stats);

    // Coletar todas as palavras do léxico
    let word_list: Vec<String> = compiler.lexicon.keys().cloned().collect();

    // ─── 1. Construir matriz de co-ocorrência ───
    let window_size = 5;
    let mut cooccurrence: HashMap<(u32, u32), f32> = HashMap::new();
    let mut word_freq: HashMap<u32, f32> = HashMap::new();
    let mut total_pairs = 0.0f32;

    for window in all_tokens.windows(window_size) {
        let center = window[window_size / 2];
        if center.lex == 0 { continue; }
        *word_freq.entry(center.lex).or_insert(0.0) += 1.0;

        for i in 0..window.len() {
            if i == window_size / 2 { continue; }
            let context = window[i];
            if context.lex == 0 { continue; }

            let dist = (i as i32 - window_size as i32 / 2).unsigned_abs() as f32;
            let weight = 1.0 / (1.0 + dist);

            let key = if center.lex < context.lex {
                (center.lex, context.lex)
            } else {
                (context.lex, center.lex)
            };
            *cooccurrence.entry(key).or_insert(0.0) += weight;
            total_pairs += weight;
        }
    }

    // ─── 2. PPMI sobre co-ocorrência ───
    let mut pmi_scores: HashMap<(u32, u32), f32> = HashMap::new();
    for (&(a, b), &count) in &cooccurrence {
        let p_ab = count / total_pairs;
        let p_a = word_freq.get(&a).copied().unwrap_or(1.0) / total_pairs;
        let p_b = word_freq.get(&b).copied().unwrap_or(1.0) / total_pairs;
        let pmi = (p_ab / (p_a * p_b)).max(1e-10).log2();
        if pmi > 0.0 {
            pmi_scores.insert((a, b), pmi);
        }
    }

    // ─── 2.1 Normalizar PPMI por linha (frequência da palavra) ───
    // Isso evita que palavras frequentes dominem o SVD
    let mut row_norms: HashMap<u32, f32> = HashMap::new();
    for (&(a, _), &ppmi) in &pmi_scores {
        *row_norms.entry(a).or_insert(0.0) += ppmi * ppmi;
    }
    for norm in row_norms.values_mut() {
        *norm = norm.sqrt().max(1e-10);
    }

    // PPMI normalizado: ppmi / ||row||
    let mut ppmi_normalized: HashMap<(u32, u32), f32> = HashMap::new();
    for (&(a, b), &ppmi) in &pmi_scores {
        if let Some(&row_norm) = row_norms.get(&a) {
            ppmi_normalized.insert((a, b), ppmi / row_norm);
        }
    }

    // Usar PPMI normalizado para SVD
    let pmi_scores_for_svd = &ppmi_normalized;

    // ─── 3. SVD simplificado: power iteration para top-k vetores ───
    // Mapear lex_ids para índices — apenas top-2000 mais frequentes
    let mut freq_sorted: Vec<(u32, f32)> = word_freq.iter()
        .map(|(&id, &freq)| (id, freq))
        .collect();
    freq_sorted.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
    freq_sorted.truncate(2000);

    let n_words = freq_sorted.len();
    let lex_to_idx: HashMap<u32, usize> = freq_sorted.iter()
        .enumerate()
        .map(|(i, &(id, _))| (id, i))
        .collect();

    let n_dims = 32;
    let n_iters = 5;

    let mut embeddings: Vec<Vec<f32>> = vec![vec![0.0; n_dims]; n_words];

    let mut rng = fastrand::Rng::with_seed(42);
    for dim in 0..n_dims {
        let mut v: Vec<f32> = (0..n_words).map(|_| rng.f32() - 0.5).collect();
        let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm > 0.0 { v.iter_mut().for_each(|x| *x /= norm); }

        for _ in 0..n_iters {
            let mut u: Vec<f32> = vec![0.0; n_words];
            for (&(a, b), &ppmi) in pmi_scores_for_svd {
                if let (Some(&ia), Some(&ib)) = (lex_to_idx.get(&a), lex_to_idx.get(&b)) {
                    u[ia] += ppmi * v[ib];
                    u[ib] += ppmi * v[ia];
                }
            }

            let mut v_new: Vec<f32> = vec![0.0; n_words];
            for (&(a, b), &ppmi) in pmi_scores_for_svd {
                if let (Some(&ia), Some(&ib)) = (lex_to_idx.get(&a), lex_to_idx.get(&b)) {
                    v_new[ia] += ppmi * u[ib];
                    v_new[ib] += ppmi * u[ia];
                }
            }

            for d in 0..dim {
                let dot: f32 = v_new.iter().enumerate().map(|(i, a)| a * embeddings[i][d]).sum();
                for i in 0..n_words {
                    v_new[i] -= dot * embeddings[i][d];
                }
            }

            let norm: f32 = v_new.iter().map(|x| x * x).sum::<f32>().sqrt();
            if norm > 0.0 {
                v_new.iter_mut().for_each(|x| *x /= norm);
            }
            v = v_new;
        }

        for i in 0..n_words {
            embeddings[i][dim] = v[i];
        }
    }

    // ─── 4. Quantizar embeddings float → 32-bit ───
    let mut graph: HashMap<u32, u32> = HashMap::new();

    // Primeiro: embeddings morfológicos para TODAS as palavras (cobertura total)
    for (word, &(lex_id, _, _, _)) in &compiler.lexicon {
        if lex_id == 0 { continue; }
        let morph_emb = morph_vocab.word_embedding(word);
        if morph_emb != 0 {
            graph.insert(lex_id, morph_emb);
        }
    }

    // Depois: sobrepor com SVD para top-2000 (qualidade semântica)
    for (i, &(lex_id, _)) in freq_sorted.iter().enumerate() {
        let emb = &embeddings[i];

        let mut bits: u32 = 0;
        for dim in 0..n_dims {
            if emb[dim] > 0.0 {
                bits |= 1 << dim;
            }
        }

        let word = compiler.lexicon.iter()
            .find(|(_, v)| v.0 == lex_id)
            .map(|(w, _)| w.as_str())
            .unwrap_or("");

        let morph_emb = morph_vocab.word_embedding(word);
        bits ^= morph_emb;

        graph.insert(lex_id, bits);
    }

    // Copiar GRAPH para a gramática
    grammar.graph = graph.clone();
    grammar.graph_alpha = 0.3;

    // Mostrar estatísticas
    let mut decomposed_count = 0;
    let mut total_count = 0;
    for word in &word_list {
        if let Some(&(lex_id, _, _, _)) = compiler.lexicon.get(word) {
            if lex_id == 0 { continue; }
            total_count += 1;
            let (p, r, s) = morph_vocab.decompose(word);
            if p.is_some() || r.is_some() || s.is_some() {
                decomposed_count += 1;
            }
        }
    }

    println!("  GRAPH: {} embeddings (SVD + morfológico)", graph.len());
    println!("  Decomposição: {}/{} palavras ({:.1}%)",
        decomposed_count, total_count,
        decomposed_count as f32 / total_count as f32 * 100.0);

    // Mostrar exemplos de similaridade via SVD
    println!("  Top-5 similar (SVD) para 'casa':");
    if let Some(casa_id) = compiler.lexicon.get("casa").map(|v| v.0) {
        if let Some(&casa_bits) = graph.get(&casa_id) {
            let mut sims: Vec<(u32, f32)> = graph.iter()
                .filter(|&(id, _)| *id != casa_id)
                .map(|(id, bits)| {
                    let dist = (casa_bits ^ *bits).count_ones() as f32;
                    let sim = 1.0 - dist / 32.0;
                    (*id, sim)
                })
                .collect();
            sims.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
            for &(id, sim) in sims.iter().take(5) {
                let word = compiler.lexicon.iter()
                    .find(|(_, v)| v.0 == id)
                    .map(|(w, _)| w.as_str())
                    .unwrap_or("?");
                println!("    {} ({:.2})", word, sim);
            }
        }
    }

    println!();

    // ─── FASE 6: Métricas ───
    println!("▸ FASE 6: Métricas do treinamento...");

    let lex_count = grammar.lexicon.len();
    let t2_count = grammar.agreement.len();
    let t3_count = grammar.lexicon.len();
    let graph_count = grammar.graph.len();

    println!("  Léxico: {} entradas", lex_count);
    println!("  T2 (concordância): {} padrões", t2_count);
    println!("  T3 (seleção): {} entradas", t3_count);
    println!("  GRAPH: {} embeddings", graph_count);

    // Distribuição de classes
    let mut class_counts = [0u32; 8];
    let lex_size = compiler.lexicon.len();
    for &(_, _, class, _) in compiler.lexicon.values() {
        if (class as usize) < class_counts.len() {
            class_counts[class as usize] += 1;
        }
    }
    let class_names = ["SUBST", "VERBO", "ADJ", "ART/PRON", "ADV", "PREP/CONJ", "PONT", "OUTRO"];
    println!("\n  Distribuição de classes ({} entradas no léxico):", lex_size);
    for (i, name) in class_names.iter().enumerate() {
        let pct = class_counts[i] as f32 / lex_size as f32 * 100.0;
        println!("    {}: {} ({:.1}%)", name, class_counts[i], pct);
    }
    println!();

    // Métricas de memória e spill
    println!("  Métricas de memória / spill:");
    for (name, cube) in [("clause", &grammar.hier.clause), ("sentence", &grammar.hier.sentence), ("paragraph", &grammar.hier.paragraph), ("text", &grammar.hier.text)] {
        let mem = cube.table.memory_bytes();
        let _idx = cube.table.memory_bytes(); // aproximação
        println!("    {}: table {} bytes", name, mem);
    }
    println!();

    // ─── FASE 7: Gerar texto com coesão semântica ───
    println!("▸ FASE 7: Gerando texto com coesão semântica...");

    // Sementes variadas
    let seeds = vec![
        "o Brasil",
        "a música",
        "a ciência",
        "o futebol",
        "a história",
        "a natureza",
        "o cinema",
        "a arte",
        "a vida",
    ];

    // Decompilar: lex_id → palavra (owned strings)
    let reverse_owned: HashMap<u32, String> = compiler.lexicon.iter()
        .map(|(w, &(id, _, _, _))| (id, w.clone()))
        .collect();

    for seed in &seeds {
        let seed_tokens = compiler.compile(seed);
        if seed_tokens.is_empty() { continue; }

        let seed_lex = seed_tokens.first().map(|t| t.lex).unwrap_or(0);
        let generated = grammar.generate_text(seed_lex, 3);

        let words: Vec<&str> = generated.iter()
            .filter(|t| t.lex != 0)
            .filter_map(|t| reverse_owned.get(&t.lex).map(|s| s.as_str()))
            .collect();

        println!("  \"{}\" → {}", seed, words.join(" "));
    }

    // Testar geração com SNN
    println!();
    println!("  Geração com SNN + coesão:");
    grammar.build_snn();
    grammar.train_snn_iterative(10, 0.001);

    for seed in &seeds[..3] {
        let seed_tokens = compiler.compile(seed);
        if seed_tokens.is_empty() { continue; }
        let generated = grammar.generate_with_snn(&seed_tokens, 20);

        let words: Vec<&str> = generated.iter()
            .filter(|t| t.lex != 0)
            .filter_map(|t| reverse_owned.get(&t.lex).map(|s| s.as_str()))
            .collect();
        println!("  \"{}\" (SNN) → {}", seed, words.join(" "));
    }

    // Testar geração retórica
    println!();
    println!("  Geração retórica (planejamento):");
    for seed in &seeds[..3] {
        let seed_tokens = compiler.compile(seed);
        if seed_tokens.is_empty() { continue; }
        let seed_lex = seed_tokens.first().map(|t| t.lex).unwrap_or(0);
        let generated = grammar.generate_text_rhetorical(seed_lex, 3);

        let words: Vec<&str> = generated.iter()
            .filter(|t| t.lex != 0)
            .filter_map(|t| reverse_owned.get(&t.lex).map(|s| s.as_str()))
            .collect();
        println!("  \"{}\" (retórico) → {}", seed, words.join(" "));
    }

    println!();

    // ─── FASE 7.5: Bandas por contagem em held-out (Fase 4A) ───
    // Os artigos held-out nunca entraram em `grammar.train` (split Fase 1).
    // Estima um vetor por faixa sobre a tabela congelada de treino — mesma
    // estimativa do `mede_fase0`, agora persistida no GGUF.
    if !held_arts.is_empty() && std::env::var("AMADEUS_SKIP_LAMBDA_BANDS").is_err() {
        println!("▸ FASE 7.5: Estimando lambdas por faixa em held-out...");
        let mut held_ps: Vec<(Vec<Token7>, Vec<u8>)> = Vec::new();
        for text in &held_arts {
            for sent in text.split(|c| c == '.' || c == '!' || c == '?') {
                if sent.trim().len() <= 10 { continue; }
                if is_english_sentence(sent) { continue; }
                let toks = compiler.compile(sent);
                if toks.len() < 2 { continue; }
                let w = amadeus::amadeus_m::syntax::assign_dependencies(&toks);
                let d = amadeus::amadeus_m::hierarchical::compute_clause_depths(&w);
                held_ps.push((w, d));
            }
        }
        println!("  held_ps: {} frases compiladas", held_ps.len());
        grammar.hier.clause.em_train_lambdas_heldout_by_band(&held_ps, 3);
        if let Some(bands) = &grammar.hier.clause.lambdas_by_band {
            for (name, b) in [("freq", &bands[0]), ("med", &bands[1]), ("rara", &bands[2])] {
                let s: f32 = b.iter().sum();
                println!("  clause {} (soma {:.6}): {:?}", name, s,
                    b.iter().map(|l| format!("{:.4}", l)).collect::<Vec<_>>().join(" "));
            }
        }
        if let Some(f) = grammar.factored.as_mut() {
            for v in f.views.iter_mut() {
                v.em_train_lambdas_heldout_by_band(&held_ps, 3);
            }
            println!("  fatorado: bandas estimadas nas 3 visões");
        }
    }

    // ─── FASE 7.6: KN completo (opt-in) ───
    // Descontos KN modificados por contagem (e, com AMADEUS_KN_CONT,
    // contagens de continuação) estimados no próprio cubo e persistidos no
    // GGUF. Opt-in: o KN modificado mediu pior PPL na Fase 2; esta fase só
    // existe para a forma completa ser reproduzível.
    if std::env::var("AMADEUS_KN_MOD").is_ok_and(|v| v == "1") {
        println!("▸ FASE 7.6: Descontos KN (opt-in)...");
        let cont = std::env::var("AMADEUS_KN_CONT").is_ok_and(|v| v == "1");
        grammar.hier.clause.compute_kn_discounts();
        if cont { grammar.hier.clause.compute_continuation(); }
        if let Some(d) = grammar.hier.clause.kn_discounts {
            println!("  clause: D1={:.3} D2={:.3} D3+={:.3}", d[0], d[1], d[2]);
        }
        if let Some(f) = grammar.factored.as_mut() {
            for (i, v) in f.views.iter_mut().enumerate() {
                v.compute_kn_discounts();
                if cont { v.compute_continuation(); }
                if let Some(d) = v.kn_discounts {
                    println!("  visão {} (ord{}): D1={:.3} D2={:.3} D3+={:.3}",
                        f.names[i], v.order, d[0], d[1], d[2]);
                }
            }
        }
        if cont { println!("  continuação: clause {} lexemas", grammar.hier.clause.cont.len()); }
    }

    // ─── FASE 8: Salvar ───
    println!("▸ FASE 8: Salvando gramática treinada...");

    let bin_path = arg_str("--out-bin").unwrap_or_else(|| "training/wikipedia_grammar.bin".to_string());
    let gguf_path = arg_str("--out-gguf").unwrap_or_else(|| "training/wikipedia_grammar.gguf".to_string());

    grammar.save(&bin_path).unwrap();
    println!("  BIN: {} bytes", fs::metadata(&bin_path).unwrap().len());

    grammar.save_gguf(&gguf_path, &compiler.lexicon, &compiler.roots).unwrap();
    println!("  GGUF: {} bytes", fs::metadata(&gguf_path).unwrap().len());

    println!();

    // ─── FASE 9: Treinar SNN com dados reais ───
    println!("▸ FASE 9: Treinando SNN com dados reais...");

    // Construir SNN a partir da gramática treinada
    grammar.build_snn();

    println!("  SNN construída a partir da gramática");
    if let Some(ref snn) = grammar.snn {
        println!("  Pesos SNN: {} synapses IH, {} synapses HO",
            snn.synapses_ih.len(), snn.synapses_ho.len());
    }

    // ─── FASE 10: STDP iterativo ───
    println!();
    println!("▸ FASE 10: Treinamento STDP iterativo...");

    grammar.train_snn_iterative(10, 0.001);

    // ─── FASE 11: Self-play ───
    println!();
    println!("▸ FASE 11: Self-play com filtro local...");

    let filter = amadeus::amadeus_m::self_play::SelfPlayFilter::new(grammar.graph.clone());
    let mut n_accepted = 0;
    let mut n_total = 0;
    let mut accepted_tokens: Vec<Token7> = Vec::new();
    let mut total_score = 0.0f32;

    // Gerar 100 textos e filtrar
    for i in 0..100 {
        let seed_lex = 1 + (i as u32 % 10); // seeds variados
        let generated = grammar.generate_text(seed_lex, 3);
        let result = filter.evaluate(&generated);

        total_score += result.score;
        n_total += 1;
        if result.passed {
            n_accepted += 1;
            accepted_tokens.extend(generated.clone());
        }

        // Log dos primeiros 10
        if i < 10 {
            let words: Vec<&str> = generated.iter()
                .filter(|t| t.lex != 0)
                .filter_map(|t| reverse_owned.get(&t.lex).map(|s| s.as_str()))
                .collect();
            println!("    [{}] {} (score={:.2} {})",
                i, words.join(" "), result.score,
                if result.passed { "✓" } else { "✗" });
        }
    }

    println!("  Gerados: {}", n_total);
    println!("  Aprovados: {} ({:.0}%)", n_accepted, n_accepted as f32 / n_total as f32 * 100.0);
    println!("  Score médio: {:.2}", total_score / n_total as f32);
    println!("  Tokens aceitos: {}", accepted_tokens.len());

    // Retreinar gramática com textos aceitos
    if !accepted_tokens.is_empty() {
        println!("  Retreinando gramática com {} tokens self-play...", accepted_tokens.len());
        grammar.train(&accepted_tokens);
    }

    // Retreinar SNN com dados expandidos
    if accepted_tokens.len() > 100 {
        println!("  Retreinando SNN...");
        grammar.build_snn();
        grammar.train_snn_iterative(5, 0.001);
    }

    // ─── FASE 12: Re-salvar o estado final ───
    // As fases 9 a 11 retreinam SNN e gramática depois do save da Fase 8.
    // Sem este re-save, o `.bin` e o `.gguf` persistidos ficam no estado da
    // Fase 8 e o self-play não chega ao artefato final.
    println!();
    println!("▸ FASE 12: Re-salvando estado final (pós self-play)...");
    grammar.save(&bin_path).unwrap();
    grammar
        .save_gguf(&gguf_path, &compiler.lexicon, &compiler.roots)
        .unwrap();
    println!("  BIN final: {} bytes", fs::metadata(&bin_path).unwrap().len());
    println!(
        "  GGUF final: {} bytes",
        fs::metadata(&gguf_path).unwrap().len()
    );

    println!();
    println!("  lambdas por ordem (EM data-driven):");
    for (i, l) in grammar.hier.clause.lambda.iter().enumerate() {
        println!("    ordem {}: {:.4}", i + 1, l);
    }
    println!();
    println!("═══════════════════════════════════════════════════════════");
    println!("  TREINAMENTO MISTO COMPLETO");
    println!("═══════════════════════════════════════════════════════════");
}

