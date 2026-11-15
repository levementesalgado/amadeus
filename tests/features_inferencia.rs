//! Reconstrução das dimensões do token na inferência.
//!
//! `Compiler::compile` preenche graph/orth/phonetic/semantic/style; a
//! geração histórica usava `Token7::new`, que deixa tudo zerado. Como a
//! chave do CUBO inclui essas dimensões, o contexto treinado não casava.
//! Estes testes fixam a reconstrução parcial usada pelo `gerar`.

use amadeus::amadeus_m::compiler::completar_features;
use amadeus::amadeus_m::semantics::assinatura_semantica;
use amadeus::amadeus_m::token7::Token7;
use amadeus::amadeus_m::triple_grammar::TripleGrammar;

#[test]
fn completar_features_preenche_dimensoes_do_treino() {
    let mut t = Token7::new(123, 1); // classe substantivo
    completar_features(&mut t, "casa", 1, Some(42));

    assert_ne!(t.orth, 0, "orth (fonologia ortográfica)");
    assert_ne!(t.phonetic, 0, "phonetic");
    assert_ne!(t.semantic, 0, "semantic");
    assert_eq!(t.graph, 42 ^ assinatura_semantica("casa"));
}

#[test]
fn grammar_reconstroi_token_pelo_mapa_id_morph() {
    let mut g = TripleGrammar::new(3);
    g.form_to_id.insert("casa".into(), (7, 1));
    g.id_morph_form.insert((7, 1), "casa".into());
    g.graph.insert(7, 99);

    let mut t = Token7::new(7, 1);
    g.completar_token(&mut t);

    assert_eq!(t.graph, 99 ^ assinatura_semantica("casa"));
    assert_ne!(t.orth, 0);
    assert_ne!(t.phonetic, 0);
    assert_ne!(t.semantic, 0);
}

#[test]
fn token_sem_forma_conhecida_nao_e_alterado() {
    let g = TripleGrammar::new(3);
    let original = Token7::new(999, 3);
    let mut t = original;
    g.completar_token(&mut t);
    assert_eq!(t, original, "sem forma, não há o que reconstruir");
}
