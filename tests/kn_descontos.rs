//! KN completo: estimativa dos descontos modificados e persistência.
//!
//! O KN por visão só é útil se os descontos estimados sobreviverem ao
//! save/load do GGUF e não quebrarem blobs antigos (sem a seção).

use amadeus::amadeus_m::hypercube::HyperCube;
use amadeus::amadeus_m::token7::Token7;

fn corpus() -> (Vec<Token7>, Vec<u8>) {
    // Sequência com repetições suficientes para o histograma de contagens
    // ter N1, N2, N3 e N4 > 0.
    let toks: Vec<Token7> = (0..240)
        .map(|i| Token7::new((i % 7 + 1) as u32, 0))
        .collect();
    let depths = vec![0u8; toks.len()];
    (toks, depths)
}

#[test]
fn descontos_kn_sao_estimados_e_limitados() {
    let mut hc = HyperCube::new(3);
    let (t, d) = corpus();
    hc.train(&t, &d);
    hc.compute_kn_discounts();
    let ds = hc.kn_discounts.expect("deve estimar descontos");
    for v in ds {
        assert!((0.05..=1.0).contains(&v), "desconto fora da faixa: {v}");
    }
}

#[test]
fn descontos_kn_sobrevivem_ao_save_load() {
    let mut hc = HyperCube::new(3);
    let (t, d) = corpus();
    hc.train(&t, &d);
    hc.compute_kn_discounts();
    let antes = hc.kn_discounts;

    let mut buf = Vec::new();
    hc.save(&mut buf);

    let mut hc2 = HyperCube::new(3);
    let mut off = 0;
    hc2.load(&buf, &mut off);
    assert_eq!(antes, hc2.kn_discounts, "descontos devem voltar idênticos");
    assert_eq!(off, buf.len(), "load deve consumir o blob inteiro");
}

#[test]
fn blob_antigo_sem_secao_kn_continua_legivel() {
    let mut hc = HyperCube::new(3);
    let (t, d) = corpus();
    hc.train(&t, &d);
    // Sem KN: o save atual escreve a flag 0 no fim. O formato antigo
    // terminava depois das bandas, então truncar 4 bytes simula um blob
    // gravado antes desta seção existir.
    let mut buf = Vec::new();
    hc.save(&mut buf);
    buf.truncate(buf.len() - 4);

    let mut hc2 = HyperCube::new(3);
    let mut off = 0;
    hc2.load(&buf, &mut off);
    assert_eq!(hc2.kn_discounts, None);
    assert_eq!(off, buf.len());
}
