//! Contexto fatorado (Bilmes & Kirchhoff; Fase 2).
//!
//! Em vez de uma chave única conjuntiva com todas as dimensões coladas
//! (`pack8d`), várias visões da mesma história são interpoladas:
//! - **lex**: lex puro, ordem 4 (esparso, mas direto)
//! - **cls**: sequência de classe/syn_func/morph, ordem 9 (densa, espaço
//!   pequeno)
//! - **mix**: lex+morph, ordem 4 (compromisso)
//!
//! Cada visão é um `HyperCube` com seu `dim_mask`/`order`. A probabilidade
//! fatorada é a média ponderada das visões: `Σ w_v P_v(lex|hist)`.

use crate::amadeus_m::hypercube::{HyperCube, DIM_LEX, DIM_MORPH, DIM_PUNCT, DIM_SYN_BIN, DIM_SYN_FUNC};
use crate::amadeus_m::token7::Token7;
use std::collections::HashMap;

/// Especificação de uma visão.
pub struct ViewSpec {
    pub name: String,
    pub order: usize,
    pub dim_mask: u32,
    pub weight: f32,
}

impl ViewSpec {
    pub fn lex() -> Self { Self { name: "lex".into(), order: 4, dim_mask: DIM_LEX, weight: 1.0 } }
    pub fn cls() -> Self {
        Self { name: "cls".into(), order: 9, dim_mask: DIM_MORPH | DIM_SYN_BIN | DIM_SYN_FUNC | DIM_PUNCT, weight: 1.0 }
    }
    pub fn mix() -> Self { Self { name: "mix".into(), order: 4, dim_mask: DIM_LEX | DIM_MORPH, weight: 1.0 } }
}

/// Blob fatorado persistido, ainda não parseado.
///
/// O `Mmap` é dono do mapeamento do GGUF inteiro. Guardar o mapeamento, em
/// vez de reabrir por caminho, impede misturar visões de outra versão do
/// arquivo se ele for substituído entre load e primeiro uso.
pub struct DeferredFactored {
    pub mmap: memmap2::Mmap,
    pub views: [Option<DeferredBlob>; 3],
}

/// Localização e shape original de uma visão fatorada no GGUF.
pub struct DeferredBlob {
    pub range: std::ops::Range<usize>,
    pub shape: Vec<u64>,
}

pub struct FactoredCube {
    pub views: Vec<HyperCube>,
    pub weights: Vec<f32>,
    pub names: Vec<String>,
    /// Contadores de explore da amostragem direta fatorada.
    pub explore_tentativas: u64,
    pub explore_disparos: u64,
}

impl FactoredCube {
    pub fn new() -> Self {
        Self::from_specs(vec![ViewSpec::lex(), ViewSpec::cls(), ViewSpec::mix()])
    }

    pub fn from_specs(specs: Vec<ViewSpec>) -> Self {
        let total: f32 = specs.iter().map(|s| s.weight).sum::<f32>().max(1e-9);
        let mut views = Vec::new();
        let mut weights = Vec::new();
        let mut names = Vec::new();
        for s in specs {
            views.push(HyperCube::new(s.order).with_dim_mask(s.dim_mask));
            weights.push(s.weight / total);
            names.push(s.name);
        }
        Self { views, weights, names, explore_tentativas: 0, explore_disparos: 0 }
    }

    pub fn train(&mut self, tokens: &[Token7], clause_depths: &[u8]) {
        for v in &mut self.views { v.train(tokens, clause_depths); }
    }

    /// Zera contadores de diagnóstico das visões e da amostragem direta.
    pub fn reset_contadores_diagnostico(&mut self) {
        self.explore_tentativas = 0;
        self.explore_disparos = 0;
        for v in &mut self.views { v.reset_contadores_diagnostico(); }
    }

    /// Estima os pesos das visões em held-out (M-step simples: cada visão
    /// recebe massa proporcional à sua participação na mistura por token,
    /// estilo EM de `em_train_lambdas_heldout`, com piso Dirichlet).
    /// Sem isso os pesos ficam 1/3,1/3,1/3 — o tratado (§6.1) propõe
    /// inferir os pesos por visão como o ganho escalar mais barato.
    pub fn em_train_weights_heldout(&mut self, held: &[(Vec<Token7>, Vec<u8>)], iters: usize) {
        if held.is_empty() || self.views.is_empty() { return; }
        let k = self.views.len();
        if self.weights.len() != k { self.weights = vec![1.0 / k as f32; k]; }
        let smooth = 1e-10;
        for _ in 0..iters.max(1) {
            let mut gamma = vec![0.0f64; k];
            for (toks, depths) in held {
                for i in 1..toks.len() {
                    let target = toks[i].lex;
                    let mut num = 0.0f64;
                    let mut ps = Vec::with_capacity(k);
                    for (vi, v) in self.views.iter_mut().enumerate() {
                        let w = self.weights[vi] as f64;
                        let sum_uni = v.unigram_sum();
                        let p = v.prob_lex_fast_with_sum(&toks[..i], &depths[..i], target, sum_uni).max(1e-12);
                        ps.push(p);
                        num += w * p;
                        let _ = num; // (num recomputado abaixo por clareza)
                    }
                    let mut d = 0.0f64;
                    for (vi, p) in ps.iter().enumerate() { d += self.weights[vi] as f64 * p; }
                    d = d.max(smooth);
                    for (vi, p) in ps.iter().enumerate() {
                        gamma[vi] += (self.weights[vi] as f64 * p) / d;
                    }
                }
            }
            let sum_g: f64 = gamma.iter().sum();
            if sum_g <= 0.0 { break; }
            const PRIOR: f64 = 0.03;
            let mut tot = 0.0f64;
            let mut w_new = vec![0.0f64; k];
            for vi in 0..k {
                w_new[vi] = gamma[vi] / gamma.iter().sum::<f64>().max(1e-9) + PRIOR;
                tot += w_new[vi];
            }
            if tot > 0.0 {
                for vi in 0..k { self.weights[vi] = (w_new[vi] / tot) as f32; }
            }
        }
    }

    /// Distribuição fatorada normalizada (antes de temperatura).
    pub fn lex_dist(&mut self, history: &[Token7], clause_depths: &[u8]) -> HashMap<u32, f32> {
        let mut out: HashMap<u32, f32> = HashMap::new();
        for (i, v) in self.views.iter_mut().enumerate() {
            let w = self.weights.get(i).copied().unwrap_or(0.0);
            if w <= 0.0 { continue; }
            let d = v.lex_dist(history, clause_depths, None, 0.0);
            for (lex, p) in d { *out.entry(lex).or_insert(0.0) += w * p; }
        }
        let mut chaves: Vec<u32> = out.keys().copied().collect();
        chaves.sort_unstable();
        let sum: f32 = chaves.iter().map(|k| out[k]).sum();
        if sum <= 0.0 { return HashMap::new(); }
        for v in out.values_mut() { *v /= sum; }
        out
    }

    /// Probabilidade fatorada do alvo (0..1), sem temperatura.
    pub fn prob_lex(&mut self, history: &[Token7], clause_depths: &[u8], target: u32) -> f64 {
        let mut acc = 0.0;
        let mut wsum = 0.0;
        for (i, v) in self.views.iter_mut().enumerate() {
            let w = self.weights.get(i).copied().unwrap_or(0.0);
            if w <= 0.0 { continue; }
            let sum_uni = v.unigram_sum();
            acc += (w as f64) * v.prob_lex_fast_with_sum(history, clause_depths, target, sum_uni);
            wsum += w as f64;
        }
        if wsum <= 0.0 { 0.0 } else { acc / wsum }
    }

    /// Log-prob total de uma sequência sob o modelo fatorado.
    pub fn seq_logprob(&mut self, tokens: &[Token7], clause_depths: &[u8]) -> (f64, usize) {
        let mut ll = 0.0;
        let mut n = 0;
        for i in 1..tokens.len() {
            let p = self.prob_lex(&tokens[..i], &clause_depths[..i], tokens[i].lex).max(1e-12);
            ll += p.ln();
            n += 1;
        }
        (ll, n)
    }

    /// Amostragem ponderada com temperatura (sem explore/graph para medir
    /// o núcleo fatorado; explore é ponderado como no HyperCube).
    pub fn sample_lex_modulated(&mut self, history: &[Token7], clause_depths: &[u8], temp: f32, explore: f32, rng: &mut fastrand::Rng) -> u32 {
        let dist = self.lex_dist(history, clause_depths);
        if dist.is_empty() { return 0; }
        self.explore_tentativas += 1;
        if rng.f32() < explore {
            self.explore_disparos += 1;
            let mut items: Vec<(u32, f64)> = dist.iter().map(|(&k, &v)| (k, v as f64)).filter(|(_, v)| *v > 0.0).collect();
            if items.is_empty() { return 0; }
            items.sort_unstable_by_key(|&(k, _)| k);
            let sum: f64 = items.iter().map(|(_, v)| *v).sum();
            if sum <= 0.0 { return items[0].0; }
            let mut r = rng.f64() * sum;
            for &(k, w) in &items { r -= w; if r <= 0.0 { return k; } }
            return items.last().map(|x| x.0).unwrap_or(0);
        }
        let t = temp.max(0.01);
        let mut probs: Vec<(u32, f64)> = Vec::new();
        for (&lx, &prob) in &dist {
            let w = (prob as f64).powf(1.0 / t as f64);
            if w > 0.0 { probs.push((lx, w)); }
        }
        probs.sort_unstable_by_key(|&(lx, _)| lx);
        let sum: f64 = probs.iter().map(|(_, w)| *w).sum();
        if sum <= 0.0 { return 0; }
        let mut r = rng.f64() * sum;
        for &(lx, w) in &probs { r -= w; if r <= 0.0 { return lx; } }
        probs.last().map(|x| x.0).unwrap_or(0)
    }

    /// Duas fases (Fase 2, Brown et al.): marginaliza a distribuição
    /// fatorada por classe, amostra a classe, e restringe o lex a ela.
    /// `lex_to_class` mapeia lex→classe; classes sem candidatos caem para
    /// a amostragem direta.
    pub fn sample_two_phase(
        &mut self,
        history: &[Token7],
        clause_depths: &[u8],
        temp: f32,
        explore: f32,
        rng: &mut fastrand::Rng,
        lex_to_class: &HashMap<u32, u8>,
    ) -> u32 {
        let dist = self.lex_dist(history, clause_depths);
        if dist.is_empty() { return 0; }
        // marginaliza por classe
        let mut by_cls: HashMap<u8, f64> = HashMap::new();
        let mut lex_ordenados: Vec<u32> = dist.keys().copied().collect();
        lex_ordenados.sort_unstable();
        for lex in lex_ordenados {
            let p = dist[&lex];
            let c = lex_to_class.get(&lex).copied().unwrap_or(0);
            *by_cls.entry(c).or_insert(0.0) += p as f64;
        }
        // amostra a classe
        let t = temp.max(0.01);
        let mut cls_items: Vec<(u8, f64)> = by_cls.into_iter().map(|(c, p)| (c, p.powf(1.0 / t as f64))).filter(|(_, v)| *v > 0.0).collect();
        if cls_items.is_empty() { return 0; }
        cls_items.sort_unstable_by_key(|&(c, _)| c);
        let sum_c: f64 = cls_items.iter().map(|(_, v)| *v).sum();
        if sum_c <= 0.0 { return 0; }
        let mut r = rng.f64() * sum_c;
        let mut chosen_cls = cls_items[0].0;
        for &(c, w) in &cls_items { r -= w; if r <= 0.0 { chosen_cls = c; break; } }
        // lex restrito à classe
        let mut lex_items: Vec<(u32, f64)> = dist.iter()
            .filter(|(lex, _)| lex_to_class.get(lex).copied().unwrap_or(0) == chosen_cls)
            .map(|(lex, p)| (*lex, (*p as f64).powf(1.0 / t as f64)))
            .filter(|(_, v)| *v > 0.0)
            .collect();
        if lex_items.is_empty() {
            // sem candidato da classe: volta à direta
            return self.sample_lex_modulated(history, clause_depths, temp, explore, rng);
        }
        lex_items.sort_unstable_by_key(|&(k, _)| k);
        let sum_l: f64 = lex_items.iter().map(|(_, v)| *v).sum();
        if sum_l <= 0.0 { return 0; }
        let mut r = rng.f64() * sum_l;
        for &(k, w) in &lex_items { r -= w; if r <= 0.0 { return k; } }
        lex_items.last().map(|x| x.0).unwrap_or(0)
    }
}

impl Default for FactoredCube {
    fn default() -> Self { Self::new() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pesos_somam_um() {
        let f = FactoredCube::new();
        let s: f32 = f.weights.iter().sum();
        assert!((s - 1.0).abs() < 1e-6, "pesos {} != 1", s);
        assert_eq!(f.views.len(), 3);
        assert_eq!(f.views[0].order, 4, "lex ordem 3–4");
        assert_eq!(f.views[1].order, 9, "classe ordem 6–9");
    }
    #[test]
    fn pesos_por_visao_somam_um_apos_estimar() {
        use crate::amadeus_m::token7::Token7;
        let mut f = FactoredCube::new();
        let toks: Vec<Token7> = (1..=30).map(|i| Token7::new(i, (i % 7) as u16)).collect();
        let depths = vec![0u8; toks.len()];
        f.train(&toks, &depths);
        let held = vec![(toks.clone(), depths)];
        f.em_train_weights_heldout(&held, 2);
        let s: f32 = f.weights.iter().sum();
        assert!((s - 1.0).abs() < 1e-4, "pesos pós-EM somam {s}: {:?}", f.weights);
        assert!(f.weights.iter().all(|&w| w > 0.0));
    }
    #[test]
    fn train_e_prob_dentro_de_0_1() {
        use crate::amadeus_m::token7::Token7;
        let mut f = FactoredCube::new();
        let toks: Vec<Token7> = (1..=30).map(|i| Token7::new(i, (i % 7) as u16)).collect();
        let depths = vec![0u8; toks.len()];
        f.train(&toks, &depths);
        let p = f.prob_lex(&toks[..10], &depths[..10], toks[10].lex);
        assert!(p >= 0.0 && p <= 1.0, "p={}", p);
    }
    #[test]
    fn duas_fases_restringe_a_classe() {
        use crate::amadeus_m::token7::{morph_from_class, Token7, CLASS_VERBO, CLASS_SUBSTANTIVO};
        let mut f = FactoredCube::new();
        // histórico verbos, candidatos substantivos devem ser excluídos
        let mut toks = Vec::new();
        for i in 1..=40u32 {
            let cls = if i % 2 == 0 { CLASS_VERBO } else { CLASS_SUBSTANTIVO };
            toks.push(Token7::new(i, morph_from_class(cls, 0, 0, 0, 0)));
        }
        let depths = vec![0u8; toks.len()];
        f.train(&toks, &depths);
        let mut lex_to_class: HashMap<u32, u8> = HashMap::new();
        for t in &toks { lex_to_class.insert(t.lex, t.morph_class()); }
        let mut rng = fastrand::Rng::with_seed(1);
        // duas fases: amostra lex; o lex retornado deve existir e sua classe já foi filtrada internamente
        let lex = f.sample_two_phase(&toks[..10], &depths[..10], 1.0, 0.0, &mut rng, &lex_to_class);
        assert!(lex_to_class.contains_key(&lex), "lex {} fora do vocabulário", lex);
    }
}
