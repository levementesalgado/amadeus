use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use amadeus::amadeus_m::compiler::Compiler;
use amadeus::amadeus_m::token7::Token7;
use amadeus::amadeus_m::morph_vocab::AffixVocabulary;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

fn main() {
    println!("╔══════════════════════════════════════════════════════════╗");
    println!("║  AMADEUS — TREINO MULTI-ITERAÇÃO + TUNING              ║");
    println!("╚══════════════════════════════════════════════════════════╝");
    println!();

    // ─── Carregar corpus ───
    println!("▸ Carregando corpus...");
    let wiki_dir = "training/wikipedia";
    let narrative_dir = "training/narrative";
    let mut all_text = String::new();

    if Path::new(wiki_dir).exists() {
        for entry in fs::read_dir(wiki_dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "txt").unwrap_or(false) {
                if let Ok(content) = fs::read_to_string(&path) {
                    if content.len() > 100 {
                        all_text.push_str(&content);
                        all_text.push('\n');
                    }
                }
            }
        }
    }
    if Path::new(narrative_dir).exists() {
        for entry in fs::read_dir(narrative_dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().map(|e| e == "txt").unwrap_or(false) {
                if let Ok(content) = fs::read_to_string(&path) {
                    if content.len() > 1000 {
                        all_text.push_str(&content);
                        all_text.push('\n');
                    }
                }
            }
        }
    }
    println!("  {} KB totais", all_text.len() / 1024);

    // ─── Compilar tokens ───
    println!("▸ Compilando tokens...");
    let mut compiler = Compiler::new("underworld");

    let sentences: Vec<&str> = all_text.split(|c| c == '.' || c == '!' || c == '?')
        .filter(|s| s.trim().len() > 10)
        .collect();

    let mut all_tokens: Vec<Token7> = Vec::new();
    for sentence in &sentences {
        let tokens = compiler.compile(sentence);
        if tokens.len() >= 2 {
            all_tokens.extend_from_slice(&tokens);
        }
    }
    println!("  {} tokens compilados", all_tokens.len());

    // ─── Vocabulário morfológico ───
    let morph_vocab = AffixVocabulary::new();
    println!("  {}", morph_vocab.stats());

    // ─── Multi-iteração: 5 rodadas de treino completo ───
    let n_iterations = 5;
    let configs = vec![
        ("temp=0.8, alpha=0.3", 0.8, 0.3),
        ("temp=0.8, alpha=0.5", 0.8, 0.5),
        ("temp=1.0, alpha=0.4", 1.0, 0.4),
        ("temp=0.6, alpha=0.6", 0.6, 0.6),
        ("temp=1.2, alpha=0.4", 1.2, 0.4),
    ];

    let seeds = vec!["o Brasil", "a música", "a ciência", "o futebol"];

    for iter in 0..n_iterations {
        println!();
        println!("═══════════════════════════════════════════════════════════");
        println!("  ITERAÇÃO {}/{}", iter + 1, n_iterations);
        println!("═══════════════════════════════════════════════════════════");

        // Treinar gramática
        let mut grammar = TripleGrammar::new(3);

        let mut processed = 0usize;
        for sentence in &sentences {
            let tokens = compiler.compile(sentence);
            if tokens.len() < 2 { continue; }
            let tokens_with_deps = amadeus::amadeus_m::syntax::assign_dependencies(&tokens);
            grammar.train(&tokens_with_deps);
            processed += tokens_with_deps.len();
        }
        println!("  Gramática treinada: {} tokens", processed);

        // GRAPH morfológico
        let mut graph: HashMap<u32, u32> = HashMap::new();
        for (word, &(lex_id, _, _, _)) in &compiler.lexicon {
            if lex_id == 0 { continue; }
            let embedding = morph_vocab.word_embedding(word);
            graph.insert(lex_id, embedding);
        }
        grammar.graph = graph;
        grammar.graph_alpha = 0.3;

        // Treinar SNN
        grammar.build_snn();
        grammar.train_snn_iterative(10, 0.001);

        // Construir reverse map (precisa ser após o treino do compiler)
        // Mas compiler.lexicon é borrowado pelo loop...
        // Solução: coletar IDs únicos antes

        // Testar cada config
        for (name, temp, alpha) in &configs {
            grammar.temperature = *temp;
            grammar.cohesion_alpha = *alpha;

            println!();
            println!("  Config: {} (temp={}, alpha={})", name, temp, alpha);

            for seed in &seeds {
                let seed_tokens = compiler.compile(seed);
                if seed_tokens.is_empty() { continue; }

                let generated = grammar.generate_text(seed_tokens[0].lex, 2);

                // Decompilar inline
                let words: Vec<String> = generated.iter()
                    .filter(|t| t.lex != 0)
                    .filter_map(|t| {
                        compiler.lexicon.iter()
                            .find(|(_, v)| v.0 == t.lex)
                            .map(|(w, _)| w.clone())
                    })
                    .collect();

                let word_refs: Vec<&str> = words.iter().map(|s| s.as_str()).collect();
                println!("    \"{}\" → {}", seed, word_refs.join(" "));
            }
        }
    }

    println!();
    println!("═══════════════════════════════════════════════════════════");
    println!("  TREINO MULTI-ITERAÇÃO COMPLETO");
    println!("═══════════════════════════════════════════════════════════");
}
