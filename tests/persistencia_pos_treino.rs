//! Persistência do estado final do pipeline (Fases 9 a 12).
//!
//! As Fases 9 a 11 retreinam SNN e gramática depois do save da Fase 8. Sem
//! um re-save explícito, o `.bin` e o `.gguf` persistidos ficam no estado da
//! Fase 8 e o self-play não chega ao artefato final. Estes testes cobrem o
//! round-trip da SNN treinada e o comportamento de sobrescrita do re-save.

use amadeus::amadeus_m::compiler::Compiler;
use amadeus::amadeus_m::pcfg::generate_many;
use amadeus::amadeus_m::token7::Token7;
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use std::path::PathBuf;

/// Treina uma gramática com dados sintéticos, determinísticos (semente 42).
fn gramatica_treinada() -> (TripleGrammar, Compiler) {
    let compiler = Compiler::new("underworld");
    let mut grammar = TripleGrammar::new(3);

    let seqs = generate_many(&compiler, 500, 42);
    for seq in &seqs {
        if seq.len() >= 2 {
            grammar.train(seq);
        }
    }

    let all_tokens: Vec<Token7> = seqs.iter().flat_map(|s| s.iter().copied()).collect();
    let mut c = compiler;
    c.build_graph(&all_tokens, 3);
    grammar.graph = c.graph.clone();
    grammar.graph_alpha = 0.15;

    (grammar, c)
}

fn arquivo(nome: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!(
        "amadeus_pos_treino_{}_{}",
        nome,
        std::process::id()
    ));
    let _ = std::fs::remove_file(&p);
    p
}

#[test]
fn snn_treinada_sobrevive_ao_save_load() {
    let (mut original, compiler) = gramatica_treinada();
    original.build_snn();
    original.train_snn_iterative(2, 0.001);

    let snn = original.snn.as_ref().expect("SNN construída");
    let ih = snn.flat_ih();
    let ho = snn.flat_ho();
    let labels = snn.flat_labels();

    let path = arquivo("snn_treinada.gguf");
    original
        .save_gguf(path.to_str().unwrap(), &compiler.lexicon, &compiler.roots)
        .expect("save_gguf");

    let mut loaded = TripleGrammar::new(3);
    loaded.load_gguf(path.to_str().unwrap()).expect("load_gguf");

    let snn = loaded.snn.as_ref().expect("GGUF deve conter a SNN");
    assert_eq!(snn.flat_ih(), ih, "pesos ih pós-treino");
    assert_eq!(snn.flat_ho(), ho, "pesos ho pós-treino");
    assert_eq!(snn.flat_labels(), labels, "rótulos de saída");

    let _ = std::fs::remove_file(&path);
}

#[test]
fn re_save_sobrescreve_com_estado_pos_treino() {
    let (mut grammar, compiler) = gramatica_treinada();
    grammar.build_snn();

    let path = arquivo("re_save.gguf");

    // Fase 8: primeiro save, no estado anterior ao self-play.
    grammar
        .save_gguf(path.to_str().unwrap(), &compiler.lexicon, &compiler.roots)
        .expect("save_gguf fase 8");

    let mut antes = TripleGrammar::new(3);
    antes
        .load_gguf(path.to_str().unwrap())
        .expect("load_gguf fase 8");
    let ih_antes = antes.snn.as_ref().unwrap().flat_ih();

    // Simula a Fase 12: o estado muda depois do self-play e é re-salvo no
    // mesmo caminho.
    {
        let snn = grammar.snn.as_mut().expect("SNN");
        for linha in &mut snn.synapses_ih {
            for peso in linha {
                *peso += 0.125;
            }
        }
    }
    let ih_depois = grammar.snn.as_ref().unwrap().flat_ih();
    grammar
        .save_gguf(path.to_str().unwrap(), &compiler.lexicon, &compiler.roots)
        .expect("re-save fase 12");

    let mut depois = TripleGrammar::new(3);
    depois
        .load_gguf(path.to_str().unwrap())
        .expect("load_gguf fase 12");

    assert_ne!(ih_antes, ih_depois, "o teste precisa mudar o estado");
    assert_eq!(
        depois.snn.as_ref().unwrap().flat_ih(),
        ih_depois,
        "o segundo save deve sobrescrever o arquivo com o estado final"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn save_gguf_inclui_contextos_pendentes_do_spill() {
    // Com spill ligado, `train()` acumula em `pending` em vez de `table`.
    // Sem flush, esses contextos precisam entrar no blob salvo; caso
    // contrário o GGUF sai com o CUBO clause vazio.
    let (mut grammar, compiler) = gramatica_treinada();

    let dir = std::env::temp_dir().join(format!(
        "amadeus_spill_pendente_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    grammar
        .hier
        .clause
        .enable_spill(&dir)
        .expect("enable_spill");

    // Treina depois de ligar o spill: `train()` passa a acumular em `pending`.
    let extras = generate_many(&compiler, 100, 7);
    for seq in &extras {
        if seq.len() >= 2 {
            grammar.train(seq);
        }
    }

    assert!(
        grammar.hier.clause.pending.len() > 0,
        "o treino precisa deixar contextos pendentes"
    );
    let pendentes = grammar.hier.clause.pending.len();

    let path = arquivo("spill_pendente.gguf");
    grammar
        .save_gguf(path.to_str().unwrap(), &compiler.lexicon, &compiler.roots)
        .expect("save_gguf");

    let mut loaded = TripleGrammar::new(3);
    loaded.load_gguf(path.to_str().unwrap()).expect("load_gguf");
    assert!(
        loaded.hier.clause.table.len() >= pendentes,
        "GGUF perdeu contextos pendentes: {} < {}",
        loaded.hier.clause.table.len(),
        pendentes
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dim_mask_sobrevive_ao_gguf() {
    let (mut grammar, compiler) = gramatica_treinada();
    grammar.hier.clause.dim_mask = 0x13; // LEX | MORPH | PUNCT

    let path = arquivo("dim_mask.gguf");
    grammar
        .save_gguf(path.to_str().unwrap(), &compiler.lexicon, &compiler.roots)
        .expect("save_gguf");

    let mut loaded = TripleGrammar::new(3);
    loaded.load_gguf(path.to_str().unwrap()).expect("load_gguf");
    assert_eq!(
        loaded.hier.clause.dim_mask, 0x13,
        "a máscara de contexto precisa ser persistida: a geração usa a mesma chave do treino"
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn load_gguf_anexa_shards_sem_perder_o_blob() {
    let (mut grammar, compiler) = gramatica_treinada();

    let dir = std::env::temp_dir().join(format!(
        "amadeus_attach_shards_{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    grammar.hier.clause.enable_spill(&dir).expect("spill");

    let extras = generate_many(&compiler, 100, 7);
    for seq in &extras {
        if seq.len() >= 2 {
            grammar.train(seq);
        }
    }
    grammar.hier.clause.flush_pending().expect("flush");
    // Depois do flush, novos contextos ficam em `pending` e vão no blob.
    for seq in &extras {
        if seq.len() >= 2 {
            grammar.train(seq);
        }
    }
    assert!(!grammar.hier.clause.pending.is_empty(), "precisa haver pending");

    let path = arquivo("attach_shards.gguf");
    grammar
        .save_gguf(path.to_str().unwrap(), &compiler.lexicon, &compiler.roots)
        .expect("save_gguf");

    let mut loaded = TripleGrammar::new(3);
    loaded.shard_dir = Some(dir.to_string_lossy().into_owned());
    loaded.load_gguf(path.to_str().unwrap()).expect("load_gguf");

    assert!(
        loaded.hier.clause.shards.is_some(),
        "load_gguf deve anexar os shards quando shard_dir aponta para eles"
    );
    assert!(
        !loaded.hier.clause.table.is_empty(),
        "o blob (table) deve continuar disponível junto dos shards"
    );

    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_dir_all(&dir);
}
