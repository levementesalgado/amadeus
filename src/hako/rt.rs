//! Runtime mínimo consumido pelo Rust gerado a partir do Hako.
//!
//! O `emit` do módulo `hako` referencia `crate::hako::rt`. Tensores vivem num
//! registro global (o backend/loader popula); kernels leem os registradores e
//! entregam o vetor final em [`saida`], porque o block mode do Hako não
//! propaga valor de retorno.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

fn tensores() -> &'static Mutex<HashMap<String, Vec<f32>>> {
    static T: OnceLock<Mutex<HashMap<String, Vec<f32>>>> = OnceLock::new();
    T.get_or_init(|| Mutex::new(HashMap::new()))
}

fn saida_global() -> &'static Mutex<Vec<f32>> {
    static S: OnceLock<Mutex<Vec<f32>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(Vec::new()))
}

/// Registra um tensor nomeado (o loader do modelo faz isso).
pub fn registrar(nome: impl Into<String>, dados: Vec<f32>) {
    tensores().lock().unwrap().insert(nome.into(), dados);
}

/// Limpa tensores e a última saída (isolamento entre kernels/testes).
pub fn limpar() {
    tensores().lock().unwrap().clear();
    *saida_global().lock().unwrap() = Vec::new();
}

/// Tensor por nome; vetor vazio se não registrado.
pub fn tensor(nome: &str) -> Vec<f32> {
    tensores()
        .lock()
        .unwrap()
        .get(nome)
        .cloned()
        .unwrap_or_default()
}

/// `regs[out] = dot(weight, regs[ini..])` (uma linha de GEMV).
pub fn gemv(weight: &[f32], regs: &[f32], ini: usize) -> f32 {
    weight
        .iter()
        .enumerate()
        .map(|(k, w)| w * regs.get(ini + k).copied().unwrap_or(0.0))
        .sum()
}

/// Ativação SiLU (swish): `x · sigmoid(x)`.
pub fn silu(x: f32) -> f32 {
    x / (1.0 + (-x).exp())
}

/// Softmax in-place da janela `[ini, fim)`.
pub fn softmax(regs: &mut [f32], ini: usize, fim: usize) {
    let fim = fim.min(regs.len());
    if ini >= fim {
        return;
    }
    let max = regs[ini..fim]
        .iter()
        .copied()
        .fold(f32::NEG_INFINITY, f32::max);
    let mut soma = 0.0;
    for v in &mut regs[ini..fim] {
        *v = (*v - max).exp();
        soma += *v;
    }
    if soma > 0.0 && soma.is_finite() {
        for v in &mut regs[ini..fim] {
            *v /= soma;
        }
    }
}

/// RMSNorm in-place da janela `[ini, fim)` (sem peso aprendido).
pub fn rmsnorm(regs: &mut [f32], ini: usize, fim: usize) {
    let fim = fim.min(regs.len());
    if ini >= fim {
        return;
    }
    let n = (fim - ini) as f32;
    let ms = regs[ini..fim].iter().map(|v| v * v).sum::<f32>() / n;
    let escala = 1.0 / (ms + 1e-6).sqrt();
    for v in &mut regs[ini..fim] {
        *v *= escala;
    }
}

/// Entrega o vetor final ao chamador.
pub fn saida(regs: &[f32]) {
    *saida_global().lock().unwrap() = regs.to_vec();
}

/// Último vetor entregue por [`saida`].
pub fn ultima_saida() -> Vec<f32> {
    saida_global().lock().unwrap().clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemv_faz_produto_escalar_na_janela() {
        let w = [1.0, 2.0, 3.0];
        let regs = [10.0, 20.0, 30.0, 40.0];
        // 1*20 + 2*30 + 3*40
        assert_eq!(gemv(&w, &regs, 1), 200.0);
        // janela curta: o que falta vale 0
        assert_eq!(gemv(&w, &regs, 3), 40.0);
    }

    #[test]
    fn silu_limites() {
        assert!((silu(0.0)).abs() < 1e-6);
        assert!((silu(20.0) - 20.0).abs() < 1e-3);
        assert!((silu(-20.0)).abs() < 1e-6);
    }

    #[test]
    fn softmax_normaliza_e_preserva_ordem() {
        let mut r = [1.0, 2.0, 3.0, 99.0];
        softmax(&mut r, 0, 3);
        let soma: f32 = r[..3].iter().sum();
        assert!((soma - 1.0).abs() < 1e-6, "soma={soma}");
        assert!(r[0] < r[1] && r[1] < r[2]);
        assert_eq!(r[3], 99.0, "fora da janela não muda");
    }

    #[test]
    fn rmsnorm_deixa_rms_unitario() {
        let mut r = [3.0, 4.0, 0.0];
        rmsnorm(&mut r, 0, 2);
        let ms = (r[0] * r[0] + r[1] * r[1]) / 2.0;
        assert!((ms - 1.0).abs() < 1e-3, "ms={ms}");
        assert_eq!(r[2], 0.0);
    }

    #[test]
    fn registro_e_saida() {
        limpar();
        assert!(tensor("x").is_empty());
        registrar("x", vec![1.0, 2.0]);
        assert_eq!(tensor("x"), vec![1.0, 2.0]);
        saida(&[7.0, 8.0]);
        assert_eq!(ultima_saida(), vec![7.0, 8.0]);
        limpar();
        assert!(tensor("x").is_empty());
        assert!(ultima_saida().is_empty());
    }
}
