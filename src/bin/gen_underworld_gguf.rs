use amadeus::amadeus_m::compiler::Compiler;
use amadeus::amadeus_m::pcfg::generate_many;
use amadeus::amadeus_m::token7::Token7;
use amadeus::amadeus_m::triple_grammar::TripleGrammar;

fn main() {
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
    grammar.save_gguf("/home/whimehime/repo/amadeus/underworld.gguf", &c.lexicon, &c.roots).expect("save_gguf");
    println!("saved underworld.gguf");
}
