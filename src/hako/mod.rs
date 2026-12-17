/// Hako compiler integration.
///
/// O Hako é uma DSL de baixo nível otimizada para LLMs que transpila para
/// Rust puro (`~/repo/Hako`, `hako input.hako -o output.rs`). Este módulo é o
/// elo do lado Amadeus: descreve kernels de inferência como IR e emite
/// **código Hako** (block mode) que o transpilador do Hako converte em Rust.
///
/// O código Hako emitido referencia o runtime do Amadeus
/// (`crate::hako::rt`: tensores, `gemv`, `silu`, `softmax`, `rmsnorm`,
/// `saida`). Assim o plano gerado é legível e verificável pelo Hako sem
/// arrastar o runtime para dentro do `.hako`.
///
/// This module will grow as the Hako compiler takes shape.

pub mod rt;

/// Hako IR node types (planned).
pub enum HakoIrNode {
    /// Load a model weight from a named tensor.
    LoadTensor(String),
    /// Matrix-vector multiply (GEMV).
    ///
    /// Semântica no plano: `regs[output_reg] = dot(tensor(weight_tensor),
    /// regs[input_reg..])`. `quant` é anotação para o backend (os tensores
    /// chegam ao plano já desquantizados em `f32`).
    Gemv {
        input_reg: usize,
        weight_tensor: String,
        output_reg: usize,
        quant: QuantMode,
    },
    /// Element-wise operation.
    ///
    /// `Relu`/`Silu` operam no escalar `regs[input_reg]` → `regs[output_reg]`.
    /// `Softmax`/`RmsNorm` tratam `input_reg` como início e `output_reg` como
    /// fim (exclusivo) da janela normalizada no lugar.
    ElementWise {
        op: ElemOp,
        input_reg: usize,
        output_reg: usize,
    },
    /// Call into a native Amadeus kernel (fallback).
    NativeCall(String),
}

/// Quantization mode for Hako GEMV instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuantMode {
    F32,
    F16,
    Q4_0,
}

impl QuantMode {
    fn nome(&self) -> &'static str {
        match self {
            QuantMode::F32 => "F32",
            QuantMode::F16 => "F16",
            QuantMode::Q4_0 => "Q4_0",
        }
    }
}

/// Element-wise operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElemOp {
    Relu,
    Silu,
    Softmax,
    RmsNorm,
    /// `regs[output_reg] += regs[input_reg]` (resíduo).
    Residual,
}

/// A Hako compilation unit.
pub struct HakoModule {
    pub name: String,
    pub nodes: Vec<HakoIrNode>,
}

/// Identificador Hako/Rust seguro a partir de um nome de tensor
/// (`attn.q.peso` → `attn_q_peso`).
fn ident(nome: &str) -> String {
    let mut s = String::new();
    for c in nome.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            s.push(c.to_ascii_lowercase());
        } else {
            s.push('_');
        }
    }
    if s.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        s.insert(0, 't');
    }
    if s.is_empty() {
        s.push_str("anon");
    }
    s
}

impl HakoModule {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.into(),
            nodes: Vec::new(),
        }
    }

    /// Lower an Amadeus attention layer to Hako IR.
    ///
    /// Convenção de registradores: `0` é a entrada da camada (preservada); por
    /// cabeça, `base = 1 + 4*h` guarda `q`, `k`, `v` e a saída. O plano termina
    /// cada cabeça com a projeção de saída e o resíduo da entrada.
    pub fn lower_attention(&mut self, n_cabecas: usize) {
        let n_cabecas = n_cabecas.max(1);
        for h in 0..n_cabecas {
            let base = 1 + 4 * h;
            for (peso, reg) in [
                (format!("attn.q.peso.{h}"), base),
                (format!("attn.k.peso.{h}"), base + 1),
                (format!("attn.v.peso.{h}"), base + 2),
            ] {
                self.nodes.push(HakoIrNode::LoadTensor(peso.clone()));
                self.nodes.push(HakoIrNode::Gemv {
                    input_reg: 0,
                    weight_tensor: peso,
                    output_reg: reg,
                    quant: QuantMode::F32,
                });
            }
            // softmax sobre a janela [base, base+3)
            self.nodes.push(HakoIrNode::ElementWise {
                op: ElemOp::Softmax,
                input_reg: base,
                output_reg: base + 3,
            });
            let o = format!("attn.o.peso.{h}");
            self.nodes.push(HakoIrNode::LoadTensor(o.clone()));
            self.nodes.push(HakoIrNode::Gemv {
                input_reg: base,
                weight_tensor: o,
                output_reg: base + 3,
                quant: QuantMode::F32,
            });
            self.nodes.push(HakoIrNode::ElementWise {
                op: ElemOp::Residual,
                input_reg: 0,
                output_reg: base + 3,
            });
        }
    }

    /// Lower an Amadeus FFN layer to Hako IR.
    pub fn lower_ffn(&mut self) {
        self.nodes.push(HakoIrNode::LoadTensor("ffn.up.peso".into()));
        self.nodes.push(HakoIrNode::Gemv {
            input_reg: 0,
            weight_tensor: "ffn.up.peso".into(),
            output_reg: 1,
            quant: QuantMode::F32,
        });
        self.nodes.push(HakoIrNode::ElementWise {
            op: ElemOp::Silu,
            input_reg: 1,
            output_reg: 1,
        });
        self.nodes.push(HakoIrNode::LoadTensor("ffn.down.peso".into()));
        self.nodes.push(HakoIrNode::Gemv {
            input_reg: 1,
            weight_tensor: "ffn.down.peso".into(),
            output_reg: 2,
            quant: QuantMode::F32,
        });
        self.nodes.push(HakoIrNode::ElementWise {
            op: ElemOp::Residual,
            input_reg: 0,
            output_reg: 2,
        });
    }

    /// Emit Hako source (block mode) from the IR.
    ///
    /// A função gerada recebe os registradores de entrada; o runtime
    /// `crate::hako::rt` fornece tensores, kernels e a saída
    /// (`crate::hako::rt::saida`).
    pub fn emit(&self) -> String {
        let box_name = ident(&self.name);
        let mut out = String::new();
        out.push_str("// Gerado por amadeus::amadeus_m::hako::HakoModule::emit\n");
        out.push_str(&format!("// Módulo: {}\n", self.name));
        out.push_str("// Runtime: crate::hako::rt (tensores + kernels do Amadeus)\n\n");
        out.push_str(&format!("box {box_name} {{\n"));
        out.push_str("    run(regs: &[f32]) {\n");
        out.push_str("        let mut r = regs.to_vec()\n");

        for node in &self.nodes {
            match node {
                HakoIrNode::LoadTensor(t) => {
                    out.push_str(&format!(
                        "        let t_{} = crate::hako::rt::tensor(\"{t}\")\n",
                        ident(t)
                    ));
                }
                HakoIrNode::Gemv {
                    input_reg,
                    weight_tensor,
                    output_reg,
                    quant,
                } => {
                    out.push_str(&format!(
                        "        // gemv {} quant={}\n",
                        weight_tensor,
                        quant.nome()
                    ));
                    out.push_str(&format!(
                        "        r[{output_reg}] = crate::hako::rt::gemv(&t_{}, &r, {input_reg})\n",
                        ident(weight_tensor)
                    ));
                }
                HakoIrNode::ElementWise {
                    op,
                    input_reg,
                    output_reg,
                } => match op {
                    ElemOp::Relu => out.push_str(&format!(
                        "        r[{output_reg}] = r[{input_reg}].max(0.0)\n"
                    )),
                    ElemOp::Silu => out.push_str(&format!(
                        "        r[{output_reg}] = crate::hako::rt::silu(r[{input_reg}])\n"
                    )),
                    ElemOp::Softmax => out.push_str(&format!(
                        "        crate::hako::rt::softmax(&mut r, {input_reg}, {output_reg})\n"
                    )),
                    ElemOp::RmsNorm => out.push_str(&format!(
                        "        crate::hako::rt::rmsnorm(&mut r, {input_reg}, {output_reg})\n"
                    )),
                    ElemOp::Residual => out.push_str(&format!(
                        "        r[{output_reg}] += r[{input_reg}]\n"
                    )),
                },
                HakoIrNode::NativeCall(f) => {
                    out.push_str(&format!("        crate::hako::rt::{f}(&mut r)\n"));
                }
            }
        }

        // O block mode do Hako descarta o valor da última expressão, então a
        // saída passa pelo runtime em vez de um `return`.
        out.push_str("        crate::hako::rt::saida(&r)\n");
        out.push_str("    }\n");
        out.push_str("}\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atencao_vira_hako_com_gemv_e_softmax() {
        let mut m = HakoModule::new("aten");
        m.lower_attention(2);
        let h = m.emit();
        assert!(h.contains("box aten {"), "{h}");
        assert!(h.contains("run(regs: &[f32])"), "{h}");
        assert!(h.contains("crate::hako::rt::tensor(\"attn.q.peso.0\")"), "{h}");
        assert!(h.contains("crate::hako::rt::gemv(&t_attn_q_peso_0, &r, 0)"), "{h}");
        assert!(h.contains("crate::hako::rt::softmax(&mut r, 1, 4)"), "{h}");
        assert!(h.contains("crate::hako::rt::softmax(&mut r, 5, 8)"), "{h}");
        assert!(h.contains("r[4] += r[0]"), "{h}");
        assert!(h.contains("crate::hako::rt::saida(&r)"), "{h}");
    }

    #[test]
    fn ffn_vira_hako_com_silu() {
        let mut m = HakoModule::new("ffn-1");
        m.lower_ffn();
        let h = m.emit();
        assert!(h.contains("box ffn_1 {"), "{h}");
        assert!(h.contains("crate::hako::rt::silu(r[1])"), "{h}");
        assert!(h.contains("crate::hako::rt::gemv(&t_ffn_down_peso, &r, 1)"), "{h}");
        assert!(h.contains("r[2] += r[0]"), "{h}");
    }

    #[test]
    fn ident_nao_comeca_com_digito() {
        assert_eq!(ident("123"), "t123");
        assert_eq!(ident("a.b c"), "a_b_c");
        assert_eq!(ident(""), "anon");
    }
}
