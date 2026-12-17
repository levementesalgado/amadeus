//! Filtro de ruído numérico/código/markup do corpus (Fase 7).
//!
//! A geração do v9/v11 ainda produz `q\d+`, ISBN, horas e resíduos de
//! wikitexto (`{|`, `style=`, `=`). Eles vêm do corpus: são tokens que o
//! compilador aceita, mas que não têm valor linguístico e inflam a cauda
//! rara. Este módulo detecta sentenças dominadas por esse ruído.
//!
//! Uso no treino é **opt-in** (`AMADEUS_FILTRO_RUIDO=1`): o default não
//! muda e a medição do efeito exige re-treino.

/// Marca forte: a sentença inteira é ruído, independente da proporção.
const MARCADORES_FORTES: &[&str] = &[
    "isbn", "http://", "https://", "www.", "wikitable", "style=", "align=",
    "categoria:", "imagem=", "ficheiro:", "predefinição:",
];

/// Caracteres de markup que, em conjunto, indicam tabela/infobox.
fn e_markup(c: char) -> bool {
    matches!(c, '{' | '}' | '|' | '=' | '[' | ']' | '<' | '>')
}

/// Um token é "ruidoso" quando é número/código em vez de palavra:
/// dígitos com pelo menos 2 caracteres (anos, horas, medidas), mistura de
/// letra e dígito (`q1`, `2ª`), ou sequência só de markup.
fn token_ruidoso(t: &str) -> bool {
    let tem_digito = t.chars().any(|c| c.is_ascii_digit());
    let tem_letra = t.chars().any(|c| c.is_alphabetic());
    let so_markup = !t.is_empty() && t.chars().all(e_markup);
    if so_markup {
        return true;
    }
    if tem_digito {
        // "1920", "12:30", "3,5" contam; "1" sozinho não (artigo/numeral).
        let digitos = t.chars().filter(|c| c.is_ascii_digit()).count();
        return digitos >= 2 || tem_letra;
    }
    false
}

/// `true` se a sentença parece dominada por números, códigos ou markup.
///
/// Critério: marcador forte (ISBN/URL/wikitable/…) ou ≥30% dos tokens
/// ruidosos numa sentença de pelo menos 4 tokens. Sentenças curtas com
/// números comuns ("Ele tinha 3 anos.") passam.
pub fn is_ruido_numerico(frase: &str) -> bool {
    let baixa = frase.to_lowercase();
    if MARCADORES_FORTES.iter().any(|m| baixa.contains(m)) {
        return true;
    }
    let tokens: Vec<&str> = frase.split_whitespace().collect();
    if tokens.len() < 4 {
        return false;
    }
    let ruidosos = tokens.iter().filter(|t| token_ruidoso(t)).count();
    ruidosos as f32 / tokens.len() as f32 >= 0.30
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texto_normal_passa() {
        assert!(!is_ruido_numerico("O Brasil é um país grande."));
        assert!(!is_ruido_numerico("Ele tinha 3 anos e 2 meses."));
        assert!(!is_ruido_numerico("A Constituição de 1988 mudou o país."));
    }

    #[test]
    fn numeros_e_codigos_caem() {
        assert!(is_ruido_numerico("1920 1930 1940 1950 1960"));
        assert!(is_ruido_numerico("q1 q2 q3 q4 q5"));
        assert!(is_ruido_numerico("12:30 14:45 18:00 22:15"));
    }

    #[test]
    fn marcadores_fortes_caem() {
        assert!(is_ruido_numerico("ISBN 978-85-7326-000-0"));
        assert!(is_ruido_numerico("{| class=wikitable |}"));
        assert!(is_ruido_numerico("veja em https://exemplo.org/pagina"));
    }

    #[test]
    fn sentenca_curta_com_numero_passa() {
        assert!(!is_ruido_numerico("Capítulo 2."));
        assert!(!is_ruido_numerico("Em 1988."));
    }
}
