//! Contadores de consulta do CUBO por ordem de contexto.
//!
//! `gerar` imprime a taxa de acerto por ordem (`n=1`, `n=2`, ...). Se esses
//! contadores não somarem os totais, a leitura "a ordem 1 acerta X% e a
//! ordem 2 cai para Y%" fica sem base. Este teste treina um cubo pequeno,
//! faz consultas de ordens variadas (com acerto e sem acerto) e verifica a
//! invariante.

use amadeus::amadeus_m::hierarchical::compute_clause_depths;
use amadeus::amadeus_m::hypercube::{pack8d, HyperCube};
use amadeus::amadeus_m::syntax::assign_dependencies;
use amadeus::amadeus_m::token7::Token7;

fn treina(frases: &[&str], order: usize) -> HyperCube {
    let mut cube = HyperCube::new(order);
    for frase in frases {
        let tokens: Vec<Token7> = frase
            .split_whitespace()
            .enumerate()
            .map(|(i, w)| Token7::new((i as u32 * 7 + w.len() as u32) % 500, 0))
            .collect();
        if tokens.len() < 2 {
            continue;
        }
        let deps = assign_dependencies(&tokens);
        let depths = compute_clause_depths(&deps);
        cube.train(&deps, &depths);
    }
    cube
}

fn frases() -> Vec<&'static str> {
    vec![
        "o gato dormiu no sofa",
        "o gato correu pela casa",
        "a casa era grande e clara",
        "o cachorro latiu no quintal",
        "a menina leu o livro novo",
    ]
}

fn contextos_do_treino() -> Vec<Vec<u128>> {
    let mut out = Vec::new();
    for frase in frases() {
        let tokens: Vec<Token7> = frase
            .split_whitespace()
            .enumerate()
            .map(|(i, w)| Token7::new((i as u32 * 7 + w.len() as u32) % 500, 0))
            .collect();
        let deps = assign_dependencies(&tokens);
        let depths = compute_clause_depths(&deps);
        for i in 1..deps.len() {
            for n in 1..=3.min(i) {
                out.push(
                    (i - n..i)
                        .map(|j| pack8d(&deps[j], depths.get(j).copied().unwrap_or(0)))
                        .collect(),
                );
            }
        }
    }
    out
}

#[test]
fn contadores_por_ordem_somam_os_totais() {
    let mut cube = treina(&frases(), 3);

    // `train` já consulta o próprio cubo no EM de lambdas; medir deltas
    // isola as consultas explícitas deste teste.
    let base_l = cube.lookups;
    let base_h = cube.hits;
    let (base_l1, base_l2, base_l3) = (
        cube.lookups_ordem[1],
        cube.lookups_ordem[2],
        cube.lookups_ordem[3],
    );
    let (base_h1, base_h2, base_h3) = (
        cube.hits_ordem[1],
        cube.hits_ordem[2],
        cube.hits_ordem[3],
    );
    let ctxs = contextos_do_treino();

    // Consultas que devem acertar (contextos vistos no treino).
    for ctx in &ctxs {
        let _ = cube.lookup_ctx(ctx);
    }
    let (d1, d2, d3) = (
        cube.lookups_ordem[1] - base_l1,
        cube.lookups_ordem[2] - base_l2,
        cube.lookups_ordem[3] - base_l3,
    );
    let (h1, h2, h3) = (
        cube.hits_ordem[1] - base_h1,
        cube.hits_ordem[2] - base_h2,
        cube.hits_ordem[3] - base_h3,
    );

    // Consultas que devem errar: mesmo tamanho, conteúdo impossível.
    for n in 1..=3 {
        let ctx: Vec<u128> = (0..n).map(|k| 0xDEAD_BEEF_0000_0000 | k as u128).collect();
        assert!(cube.lookup_ctx(&ctx).is_none(), "contexto inventado não deveria existir");
    }

    assert!(base_l > 0, "treino não consultou o cubo (EM de lambdas)");
    assert!(cube.lookups > base_l, "nenhuma consulta registrada");
    assert!(cube.hits > base_h, "nenhum acerto registrado");

    let soma_lookups: u64 = cube.lookups_ordem.iter().sum();
    let soma_hits: u64 = cube.hits_ordem.iter().sum();
    assert_eq!(
        soma_lookups, cube.lookups,
        "lookups_ordem soma {soma_lookups}, total { }",
        cube.lookups
    );
    assert_eq!(
        soma_hits, cube.hits,
        "hits_ordem soma {soma_hits}, total { }",
        cube.hits
    );
    // Frases de 5, 5, 6, 5 e 6 palavras: 22 contextos de ordem 1, 17 de
    // ordem 2 e 12 de ordem 3, todos vistos no treino.
    let (mut c1, mut c2, mut c3) = (0, 0, 0);
    for ctx in &ctxs {
        match ctx.len() {
            1 => c1 += 1,
            2 => c2 += 1,
            3 => c3 += 1,
            _ => panic!("contexto de ordem inesperada"),
        }
    }
    assert_eq!((c1, c2, c3), (22, 17, 12));
    assert_eq!((d1, d2, d3), (22, 17, 12), "consultas por ordem");
    assert_eq!((h1, h2, h3), (22, 17, 12), "acertos por ordem: tudo visto no treino");
}

#[test]
fn lookup_mal_formado_nao_panic() {
    let mut cube = treina(&frases(), 3);
    // Contexto vazio: `chave` precisa lidar sem indexar fora dos limites.
    let vazio: Vec<u128> = Vec::new();
    let _ = cube.lookup_ctx(&vazio);
    // Ordem maior que a do cubo: o contador não pode indexar fora do vetor.
    let antes = cube.lookups;
    let ctx: Vec<u128> = (0..9).map(|k| k as u128).collect();
    let _ = cube.lookup_ctx(&ctx);
    assert_eq!(cube.lookups - antes, 1);
    // Ordem fora do vetor não entra em nenhum balde, mas soma nos totais:
    // a invariante vale só para ordens cobertas.
    assert_eq!(cube.lookups_ordem.iter().sum::<u64>(), cube.lookups - 1);
}
