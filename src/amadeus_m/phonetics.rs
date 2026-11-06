//! Fonética/fonologia ortográfica em um `u8` lexical.
//!
//! A representação é propositalmente grosseira: não transcreve fonemas com
//! rigor IPA, mas fornece às dimensões do CUBO uma classe determinística dos
//! dois primeiros fonemas da palavra, além de marcas de nasalidade e dígrafo.
//! A tonicidade, o número de sílabas e o encontro vocálico ficam no `orth` do
//! `Token7`.

fn base_letter(ch: char) -> char {
    match ch {
        'á' | 'à' | 'â' | 'ã' | 'ä' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        x => x,
    }
}

/// Código interno de fonema (não é IPA).
///
/// `c`/`k`/`q` compartilham o mesmo código; dígrafos (`ch`, `lh`, `nh`,
/// `qu`, `gu`, `sc`) são unidades e recebem códigos próprios.
fn phoneme_code(chars: &[char], i: usize) -> u8 {
    let ch = chars[i];
    let next = chars.get(i + 1).copied();
    match ch {
        'a' => 1,
        'e' => 2,
        'i' => 3,
        'o' => 4,
        'u' => 5,
        'b' => 6,
        'c' | 'k' | 'q' => match next {
            Some('h') if ch == 'c' => 23,
            Some('e') | Some('i') => 22,
            _ => 7,
        },
        'd' => 8,
        'f' => 9,
        'g' => match next {
            Some('h') => 27,
            Some('e') | Some('i') => 26,
            _ => 10,
        },
        'h' => 11,
        'j' => 12,
        'l' => match next {
            Some('h') => 24,
            _ => 13,
        },
        'm' => 14,
        'n' => match next {
            Some('h') => 25,
            _ => 15,
        },
        'p' => 16,
        'r' => 17,
        's' => match next {
            Some('c') => 28,
            _ => 18,
        },
        't' => 19,
        'v' => 20,
        'x' => 19,
        'z' => 22,
        _ => 0,
    }
}

fn first_phoneme_codes(word: &str) -> Vec<u8> {
    let chars: Vec<char> = word.chars().map(base_letter).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() && out.len() < 2 {
        let code = phoneme_code(&chars, i);
        // Dígrafos consomem duas letras em um único fonema.
        let pair: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        if ["ch", "lh", "nh", "qu", "gu", "sc"].contains(&pair.as_str()) {
            i += 2;
        } else {
            i += 1;
        }
        out.push(code);
    }
    out
}

/// Classe articulatória de 3 bits usada no packing.
fn classe_de(code: u8) -> u8 {
    match code {
        1..=5 => 1,                   // vogal
        6 | 7 | 8 | 10 | 16 | 19 => 2, // oclusiva
        9 | 18 | 20 | 22 | 26 | 28 => 3, // fricativa
        14 | 15 => 4,                 // nasal
        13 | 17 => 5,                 // líquida
        12 | 23 | 24 | 25 | 27 => 6,  // palatal
        _ => 0,                        // vazio / `h` silencioso
    }
}

/// Assinatura fonética `u8` do `Token7`.
///
/// Bits 0–2: classe do primeiro fonema; bits 3–5: classe do segundo;
/// bit 6: presença de nasal (`m`/`n`); bit 7: presença de dígrafo.
pub fn fonetica_u8(word: &str) -> u8 {
    let lower = word.to_lowercase();
    let codes = first_phoneme_codes(&lower);
    let mut bits = classe_de(codes.first().copied().unwrap_or(0))
        | (classe_de(codes.get(1).copied().unwrap_or(0)) << 3);
    if codes.iter().any(|&c| c == 14 || c == 15) {
        bits |= 1 << 6;
    }
    if ["ch", "lh", "nh", "qu", "gu", "sc"].iter().any(|d| lower.contains(d)) {
        bits |= 1 << 7;
    }
    bits
}
