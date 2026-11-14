//! Verifica que o GGUF treinado carrega no TripleGrammar e mede o
//! comportamento com spill habilitado.
//!
//! O artefato de produção é **GGUF + diretório de shards**: com spill, o
//! CUBO `clause` vive em disco e o blob no GGUF fica pequeno (só o que não
//! foi descarregado). Os testes sem o artefato retornam cedo em vez de
//! falhar, para não quebrar clone limpo.

use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use std::path::{Path, PathBuf};

fn gguf_padrao() -> String {
    if let Ok(p) = std::env::var("AMADEUS_GGUF") {
        return p;
    }
    for candidato in ["training/wikipedia_v9.gguf", "training/wikipedia_grammar.gguf"] {
        if Path::new(candidato).exists() {
            return candidato.to_string();
        }
    }
    "training/wikipedia_grammar.gguf".into()
}

/// Diretório de shards do artefato. Aceita `AMADEUS_SHARDS`; senão tenta o
/// padrão do `gerar` (`training/spills/<nome>`) e o diretório ao lado.
fn shards_do(gguf: &str) -> Option<PathBuf> {
    if let Ok(p) = std::env::var("AMADEUS_SHARDS") {
        return Some(PathBuf::from(p));
    }
    let stem = Path::new(gguf)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    for candidato in [
        format!("training/spills/{stem}"),
        format!("{stem}_shards"),
    ] {
        let p = PathBuf::from(&candidato);
        if p.exists() {
            return Some(p);
        }
    }
    None
}

fn carrega(gguf: &str) -> Option<TripleGrammar> {
    if !Path::new(gguf).exists() {
        eprintln!("{gguf} ausente; teste ignorado");
        return None;
    }
    let mut g = TripleGrammar::new(3);
    g.load_gguf(gguf).expect("load_gguf falhou");
    if g.hier.clause.table.is_empty() && g.hier.clause.pending.is_empty() {
        if let Some(dir) = shards_do(gguf) {
            g.hier.clause
                .load_shards(&dir)
                .unwrap_or_else(|e| panic!("load_shards {dir:?}: {e}"));
        }
    }
    Some(g)
}

#[test]
fn gguf_treinado_carrega_na_gramatica() {
    let gguf = gguf_padrao();
    let Some(g) = carrega(&gguf) else { return };

    assert!(
        g.graph.len() > 50_000,
        "GRAPH pequena: {} entradas (esperado >50k)",
        g.graph.len()
    );
    // Varia com o corpus e com o filtro de DF.
    assert!(
        g.lexicon.len() > 500,
        "léxico pequeno: {} entradas (esperado >500)",
        g.lexicon.len()
    );
    assert!(
        g.agreement.len() > 1_000,
        "T2 pequeno: {} contextos (esperado >1000)",
        g.agreement.len()
    );
    assert!(
        !g.lex_to_class.is_empty(),
        "lex_to_class vazio — sem mapeamento de classe morfológica"
    );
}

/// Carrega o modelo e calcula a distribuição do próximo lexema com os pesos
/// reais. Com o CUBO `clause` em shards, a distribuição não vem da tabela em
/// RAM; o teste garante que o caminho de inferência (lookup + unigram +
/// amostrador) continua produzindo probabilidades válidas.
#[test]
fn modelo_grande_calcula_distribuicao() {
    use amadeus::amadeus_m::hierarchical::compute_clause_depths;
    use amadeus::amadeus_m::syntax::assign_dependencies;
    use amadeus::amadeus_m::token7::Token7;

    let gguf = gguf_padrao();
    let Some(mut g) = carrega(&gguf) else { return };

    let em_ram = g.hier.clause.table.len() + g.hier.clause.pending.len();
    eprintln!(
        "modelo: {} contextos em RAM, shards={}",
        em_ram,
        g.hier.clause.shards.is_some()
    );

    // Usa pares (lex, morph) que existem no modelo. Ids fixos como 100/200
    // não têm contexto neste corpus.
    let mut pares: Vec<(u32, u16)> = g
        .form_to_id
        .values()
        .copied()
        .filter(|&(id, _)| id != 0)
        .collect();
    pares.sort_unstable();
    pares.dedup();
    let janela = pares.first().expect("modelo sem formas utilizáveis");
    let hist = vec![Token7::new(janela.0, janela.1), Token7::new(janela.0, janela.1)];
    let deps = assign_dependencies(&hist);
    let depths = compute_clause_depths(&deps);

    let dist = g.hier.clause.lex_dist(&hist, &depths, None, 0.0);
    assert!(
        !dist.is_empty(),
        "distribuição vazia: inferência não produziu candidatos"
    );
    assert!(
        dist.values().any(|&p| p > 0.0),
        "distribuição só com massa zero"
    );

    let mut rng = fastrand::Rng::with_seed(7);
    let amostrado = g
        .hier
        .clause
        .sample_lex(&hist, &depths, 0.8, 0.1, &mut rng);
    assert!(
        dist.contains_key(&amostrado),
        "amostrador devolveu {amostrado}, fora da distribuição"
    );
}
