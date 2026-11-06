//! Testes unitários da `CtxTable` (índice + `Slot` 20 B + `Candidate` 6 B).
//!
//! Cobrem o que o shard v3 e a arena dependem: quantização da contagem,
//! crescimento de slot, `add_existing` com piso, `merge_sorted` com peso,
//! `insert_record`/`iter` e as medidas de memória.

use amadeus::amadeus_m::compact::CtxKey;
use amadeus::amadeus_m::ctx_table::{merge_sorted, Candidate, CtxTable};

const TOL: f32 = 0.02;

fn assert_close(got: f32, want: f32) {
    assert!(
        (got - want).abs() < TOL,
        "got={got} want={want} (|d|={})",
        (got - want).abs()
    );
}

// ─── quantização ──────────────────────────────────────────────────────────

#[test]
fn candidate_tem_6_bytes() {
    assert_eq!(std::mem::size_of::<Candidate>(), 6);
}

#[test]
fn candidate_zero_mapeia_para_zero() {
    let c = Candidate::new(7, 0.0);
    let raw_cnt = c.cnt;
    assert_eq!(raw_cnt, 0);
    assert_eq!(c.count(), 0.0);
}

#[test]
fn candidate_round_trip_casos_pequenos() {
    for v in [0.5_f32, 1.0, 2.0, 5.0, 10.0, 100.0, 1000.0] {
        let c = Candidate::new(42, v);
        let got = c.count();
        assert!((got - v).abs() < 0.1 + v * 1e-3, "v={v} got={got}");
    }
}

#[test]
fn candidate_erro_relativo_baixo() {
    // ln(1+c)*4096 → erro relativo ~1/4096 até o teto da u16
    for v in [3.0_f32, 37.0, 391.0, 5000.0, 50_000.0] {
        let got = Candidate::new(1, v).count();
        assert!(
            ((got - v) / v).abs() < 1e-3,
            "v={v} got={got} rel={}",
            ((got - v) / v).abs()
        );
    }
}

#[test]
fn candidate_teto_da_u16() {
    // q saturado em 0xFFFF: ln(1+c) = 65535/4096 → c = e^16 − 1 ≈ 8,9 M
    let c = Candidate::new(1, f32::INFINITY);
    let raw_cnt = c.cnt;
    assert_eq!(raw_cnt, u16::MAX);
    let got = c.count();
    assert!(got > 8_000_000.0 && got < 9_500_000.0, "got={got}");
}

#[test]
fn candidate_negativo_vira_zero() {
    let c = Candidate::new(1, -5.0);
    let raw_cnt = c.cnt;
    assert_eq!(raw_cnt, 0);
    assert_eq!(c.count(), 0.0);
}

#[test]
fn candidate_set_count_round_trip() {
    let mut c = Candidate::new(9, 1.0);
    c.set_count(25.0);
    assert_close(c.count(), 25.0);
    let raw_lex = c.lex;
    assert_eq!(raw_lex, 9);
}

// ─── add / get ────────────────────────────────────────────────────────────

#[test]
fn add_e_get_uma_chave() {
    let mut t = CtxTable::new();
    let k: CtxKey = 0x1234_5678_9ABC_DEF0;
    t.add(k, 123, 1.5);
    let v = t.get(k).expect("chave inserida");
    assert_eq!(v.len(), 1);
    assert_close(v.total(), 1.5);
    assert_close(v.get(123).unwrap(), 1.5);
    assert_eq!(t.sum(k), Some(1.5));
    assert_close(t.get_cand(k, 123).unwrap(), 1.5);
}

#[test]
fn add_acumula_e_ordena() {
    let mut t = CtxTable::new();
    let k: CtxKey = 42;
    t.add(k, 30, 1.0);
    t.add(k, 10, 2.0);
    t.add(k, 20, 3.0);
    t.add(k, 10, 1.0); // acumula no mesmo lexema
    let v = t.get(k).unwrap();
    assert_eq!(v.len(), 3);
    // ordenado por lexema (busca binária no `get`/`get_cand`)
    let lexemas: Vec<u32> = v.items.iter().map(|c| { let l = c.lex; l }).collect();
    assert_eq!(lexemas, vec![10, 20, 30]);
    assert_close(v.get(10).unwrap(), 3.0);
    assert_close(v.total(), 7.0);
    assert_close(t.sum(k).unwrap(), 7.0);
}

#[test]
fn get_chave_ausente_devolve_none() {
    let t = CtxTable::new();
    assert!(t.get(0xDEAD).is_none());
    assert_eq!(t.sum(0xDEAD), None);
    assert!(t.get_cand(0xDEAD, 1).is_none());
    assert!(t.is_empty());
}

#[test]
fn len_conta_contextos() {
    let mut t = CtxTable::new();
    assert_eq!(t.len(), 0);
    t.add(1, 10, 1.0);
    t.add(2, 20, 1.0);
    t.add(1, 30, 1.0); // mesmo contexto, não cria novo slot
    assert_eq!(t.len(), 2);
    assert!(!t.is_empty());
}

#[test]
fn slot_cresce_e_aloca_de_novo() {
    // 10 candidatos no mesmo contexto: força grow_slot (cap dobra)
    let mut t = CtxTable::new();
    let k: CtxKey = 7;
    for lex in 0..10_u32 {
        t.add(k, lex, 1.0);
    }
    let v = t.get(k).unwrap();
    assert_eq!(v.len(), 10);
    assert_close(v.total(), 10.0);
    for lex in 0..10_u32 {
        assert_close(v.get(lex).unwrap(), 1.0);
    }
    // lê de novo depois que grow_slot moveu a faixa
    t.add(k, 99, 2.0);
    let v2 = t.get(k).unwrap();
    assert_eq!(v2.len(), 11);
    assert_close(v2.get(99).unwrap(), 2.0);
}

#[test]
fn clear_esvazia() {
    let mut t = CtxTable::new();
    t.add(1, 10, 1.0);
    assert_eq!(t.len(), 1);
    t.clear();
    assert!(t.is_empty());
    assert_eq!(t.len(), 0);
    assert!(t.get(1).is_none());
    // continua usável depois
    t.add(2, 5, 3.0);
    assert_close(t.get_cand(2, 5).unwrap(), 3.0);
}

// ─── add_existing + floor ────────────────────────────────────────────────

#[test]
fn add_existing_sem_contexto_retorna_false() {
    let mut t = CtxTable::new();
    assert!(!t.add_existing(1, 10, 1.0, 0.0));
}

#[test]
fn add_existing_sem_candidato_retorna_false() {
    let mut t = CtxTable::new();
    t.add(1, 10, 5.0);
    assert!(!t.add_existing(1, 20, 1.0, 0.0));
    // não criou nada
    assert_eq!(t.get(1).unwrap().len(), 1);
}

#[test]
fn add_existing_respeita_floor() {
    let mut t = CtxTable::new();
    t.add(1, 10, 3.0);
    // old + delta = 5 < floor 7 → fica em 7
    assert!(t.add_existing(1, 10, 2.0, 7.0));
    assert_close(t.get_cand(1, 10).unwrap(), 7.0);
    assert_close(t.sum(1).unwrap(), 7.0);
}

#[test]
fn add_existing_acima_do_floor_soma() {
    let mut t = CtxTable::new();
    t.add(1, 10, 3.0);
    assert!(t.add_existing(1, 10, 2.0, 1.0)); // 3+2=5 > 1
    assert_close(t.get_cand(1, 10).unwrap(), 5.0);
    assert_close(t.sum(1).unwrap(), 5.0);
}

#[test]
fn add_existing_delta_negativo_com_floor() {
    let mut t = CtxTable::new();
    t.add(1, 10, 10.0);
    assert!(t.add_existing(1, 10, -3.0, 4.0)); // 10-3=7 > 4
    assert_close(t.get_cand(1, 10).unwrap(), 7.0);
}

// ─── merge_sorted ────────────────────────────────────────────────────────

#[test]
fn merge_sorted_intercala() {
    let mut dst: Vec<Candidate> = vec![
        Candidate::new(1, 1.0),
        Candidate::new(3, 3.0),
        Candidate::new(5, 5.0),
    ];
    let outra = vec![Candidate::new(2, 2.0), Candidate::new(4, 4.0)];
    merge_sorted(&mut dst, &outra, 1.0);
    let lex: Vec<u32> = dst.iter().map(|c| { let l = c.lex; l }).collect();
    assert_eq!(lex, vec![1, 2, 3, 4, 5]);
    for c in &dst {
        let l = c.lex;
        assert_close(c.count(), l as f32);
    }
}

#[test]
fn merge_sorted_peso_aplicado() {
    let mut dst: Vec<Candidate> = vec![Candidate::new(1, 2.0)];
    let outra = vec![Candidate::new(1, 1.0), Candidate::new(2, 3.0)];
    merge_sorted(&mut dst, &outra, 2.0);
    // lex 1: 2 + 1*2 = 4 ; lex 2: 3*2 = 6
    assert_close(dst[0].count(), 4.0);
    assert_close(dst[1].count(), 6.0);
}

#[test]
fn merge_sorted_vazio_noop() {
    let mut dst: Vec<Candidate> = vec![Candidate::new(1, 1.0)];
    let outra: Vec<Candidate> = vec![];
    merge_sorted(&mut dst, &outra, 5.0);
    assert_eq!(dst.len(), 1);
    assert_close(dst[0].count(), 1.0);
}

#[test]
fn merge_sorted_dst_vazio_copia() {
    let mut dst: Vec<Candidate> = vec![];
    let outra = vec![Candidate::new(1, 2.0), Candidate::new(2, 4.0)];
    merge_sorted(&mut dst, &outra, 1.0);
    assert_eq!(dst.len(), 2);
    assert_close(dst[0].count(), 2.0);
    assert_close(dst[1].count(), 4.0);
}

// ─── insert_record / iter ───────────────────────────────────────────────

#[test]
fn insert_record_ordena_e_retrieval() {
    let mut t = CtxTable::new();
    let k: CtxKey = 99;
    let mut items = vec![
        Candidate::new(30, 3.0),
        Candidate::new(10, 1.0),
        Candidate::new(20, 2.0),
    ];
    t.insert_record(k, 6.0, &mut items);
    let v = t.get(k).unwrap();
    assert_eq!(v.len(), 3);
    let lex: Vec<u32> = v.items.iter().map(|c| { let l = c.lex; l }).collect();
    assert_eq!(lex, vec![10, 20, 30]);
    assert_close(v.total(), 6.0);
    assert_close(v.get(20).unwrap(), 2.0);
}

#[test]
fn iter_entrega_todos() {
    let mut t = CtxTable::new();
    t.add(1, 10, 1.0);
    t.add(2, 20, 2.0);
    t.add(2, 30, 3.0);
    let mut pares: Vec<(CtxKey, usize)> =
        t.iter().map(|(k, items, _)| (k, items.len())).collect();
    pares.sort();
    assert_eq!(pares, vec![(1, 1), (2, 2)]);
}

// ─── medidas ─────────────────────────────────────────────────────────────

#[test]
fn medidas_sao_deterministas() {
    let mut t = CtxTable::new();
    let n_ctx = 100_usize;
    for i in 0..n_ctx {
        t.add(i as CtxKey, (i * 7 % 50) as u32, 1.0);
    }
    assert_eq!(t.len(), n_ctx);
    let mem = t.memory_bytes();
    let idx = t.index_bytes();
    // índice é potência de 2 (mínimo 16) * 4 bytes
    assert!(idx >= 64 && idx.is_power_of_two());
    // memória total inclui índice
    assert!(mem >= idx);
}

#[test]
fn stress_2000_contextos_integridade() {
    let mut t = CtxTable::new();
    let mut rng: u64 = 0xDEAD_BEEF;
    let next = |rng: &mut u64| {
        *rng ^= *rng << 13;
        *rng ^= *rng >> 7;
        *rng ^= *rng << 17;
        *rng
    };
    let mut esperado = std::collections::HashMap::new();
    for _ in 0..2000 {
        let k = next(&mut rng) % 500;
        let lex = (next(&mut rng) % 100) as u32;
        let d = 1.0;
        t.add(k, lex, d);
        *esperado.entry((k, lex)).or_insert(0.0) += d;
    }
    for ((k, lex), v) in &esperado {
        assert_close(t.get_cand(*k, *lex).unwrap(), *v);
    }
    assert_eq!(t.len(), esperado.keys().map(|(k, _)| *k).collect::<std::collections::HashSet<_>>().len());
}
