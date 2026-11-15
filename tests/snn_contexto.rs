//! Produto de especialistas da geração SNN condicionada ao contexto.
//!
//! `sample_cohesive_ctx` combina a distribuição do CUBO `clause` com o score
//! coeso (features + tópico + sufixo). Com peso de contexto 1, o lexema
//! amostrado tem de vir do suporte do contexto; com peso 0, o contexto não
//! pode zerar candidatos. Estes testes travam as duas pontas.

use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use std::collections::HashMap;

fn gramatica() -> TripleGrammar {
    let mut g = TripleGrammar::new(3);
    g.lexicon_class
        .insert(1, HashMap::from([(10u32, 1.0f32), (20, 1.0f32), (30, 1.0f32)]));
    g.rng = fastrand::Rng::with_seed(7);
    g
}

#[test]
fn peso_de_contexto_1_escolhe_so_o_candidato_do_contexto() {
    let mut g = gramatica();
    let ctx: HashMap<u32, f32> = HashMap::from([(20u32, 1.0f32)]);
    for _ in 0..50 {
        assert_eq!(
            g.sample_cohesive_ctx(0, 0, 0, 1, 1.0, &ctx, 1.0),
            20,
            "com peso 1 o contexto deve mandar na amostra"
        );
    }
}

#[test]
fn peso_de_contexto_0_nao_zera_candidatos_fora_do_contexto() {
    let mut g = gramatica();
    let ctx: HashMap<u32, f32> = HashMap::from([(20u32, 1.0f32)]);
    let mut vistos = std::collections::HashSet::new();
    for _ in 0..200 {
        vistos.insert(g.sample_cohesive_ctx(0, 0, 0, 1, 1.0, &ctx, 0.0));
    }
    assert!(vistos.contains(&10), "candidato 10 nunca amostrado");
    assert!(vistos.contains(&30), "candidato 30 nunca amostrado");
    assert!(!vistos.contains(&0), "não pode devolver 0 com candidatos válidos");
}

#[test]
fn contexto_vazio_nao_quebra() {
    let mut g = gramatica();
    let ctx: HashMap<u32, f32> = HashMap::new();
    for _ in 0..20 {
        let lex = g.sample_cohesive_ctx(0, 0, 0, 1, 1.0, &ctx, 0.5);
        assert!([10, 20, 30].contains(&lex), "lex inesperado: {lex}");
    }
}

#[test]
fn sem_candidatos_devolve_zero() {
    let mut g = gramatica();
    let ctx: HashMap<u32, f32> = HashMap::from([(20u32, 1.0f32)]);
    // Classe 9 não existe no léxico construído.
    assert_eq!(g.sample_cohesive_ctx(0, 0, 0, 9, 1.0, &ctx, 0.5), 0);
}
