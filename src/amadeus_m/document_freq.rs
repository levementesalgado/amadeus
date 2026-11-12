//! Filtro de document frequency (Fase 7).
//!
//! Palavras que aparecem em poucos documentos (nomes próprios de um único
//! artigo, estrangeirismos, resíduos de tabela) dominam os *tipos* do
//! unigram mas quase não pesam no corpus. Elas são a origem do "sem
//! lastro" na geração: o modelo aprende a distribuí-las e a cauda rara
//! ocupa ~60% das palavras geradas. Removê-las antes do Morfessor troca
//! poucos tokens por uma cauda bem menor.
//!
//! A contagem é por **documento** (artigo/romance): repetição dentro do
//! mesmo documento conta 1. Números, hífens e pontuação não são tocados.

use std::collections::{HashMap, HashSet};

/// Spans (byte) das sequências de caracteres alfabéticos. É a unidade que
/// o DF conta e que o Morfessor segmenta depois.
pub fn palavras_alfabeticas(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut ini: Option<usize> = None;
    for (i, c) in text.char_indices() {
        if c.is_alphabetic() {
            if ini.is_none() {
                ini = Some(i);
            }
        } else if let Some(a) = ini.take() {
            out.push((a, i));
        }
    }
    if let Some(a) = ini {
        out.push((a, text.len()));
    }
    out
}

/// Em quantos documentos cada palavra (minúscula) aparece.
pub fn contar_df<'a>(docs: impl IntoIterator<Item = &'a str>) -> HashMap<String, u32> {
    let mut df: HashMap<String, u32> = HashMap::new();
    for doc in docs {
        let mut vistos: HashSet<String> = HashSet::new();
        for (a, b) in palavras_alfabeticas(doc) {
            vistos.insert(doc[a..b].to_lowercase());
        }
        for w in vistos {
            *df.entry(w).or_insert(0) += 1;
        }
    }
    df
}

/// Remove palavras com `df < min_df`, trocando-as por espaço. Devolve o
/// texto e quantas ocorrências foram removidas.
pub fn filtrar_df(text: &str, df: &HashMap<String, u32>, min_df: u32) -> (String, usize) {
    let mut out = String::with_capacity(text.len());
    let mut removidas = 0usize;
    let mut ultimo = 0usize;
    for (a, b) in palavras_alfabeticas(text) {
        let df_palavra = df.get(&text[a..b].to_lowercase()).copied().unwrap_or(0);
        if df_palavra < min_df {
            out.push_str(&text[ultimo..a]);
            out.push(' ');
            ultimo = b;
            removidas += 1;
        }
    }
    out.push_str(&text[ultimo..]);
    (out, removidas)
}

/// Lê `AMADEUS_MIN_DF` (default 0 = desligado). Compartilhado por treino e
/// avaliação para que a PPL do clone use o mesmo corpus filtrado.
pub fn min_df_do_ambiente() -> u32 {
    std::env::var("AMADEUS_MIN_DF")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn df_conta_uma_vez_por_documento() {
        let docs = ["casa casa rua", "casa mar", "rua"];
        let df = contar_df(docs);
        assert_eq!(df["casa"], 2, "repetição no mesmo documento não conta");
        assert_eq!(df["rua"], 2);
        assert_eq!(df["mar"], 1);
    }

    #[test]
    fn filtro_remove_so_abaixo_do_limiar_e_preserva_o_resto() {
        let docs = ["casa rua rara", "casa rua", "casa outra"];
        let df = contar_df(docs);
        let (saida, n) = filtrar_df("Casa, rara! RUA 42 rara.", &df, 2);
        assert_eq!(n, 2, "duas ocorrências de 'rara' (df=1)");
        assert!(saida.contains("Casa"), "caixa original preservada");
        assert!(saida.contains("RUA"));
        assert!(saida.contains("42"), "números preservados");
        assert!(!saida.to_lowercase().contains("rara"));
    }

    #[test]
    fn spans_alfabeticos_ignoram_pontuacao_e_numeros() {
        let t = "pós-tumoral 2010 x";
        let palavras: Vec<&str> = palavras_alfabeticas(t)
            .iter()
            .map(|&(a, b)| &t[a..b])
            .collect();
        assert_eq!(palavras, vec!["pós", "tumoral", "x"]);
    }
}
