//! Relações semânticas e figuras de linguagem para o português.
//!
//! A estrutura é propositalmente pequena e declarativa: pares entre palavras,
//! tipo de relação e (para figuras) uma máscara de bits que pode ser ORada em
//! `Token7.style` (bits 3..=7; bits 0..=1 continuam sendo o registro
//! neutro/formal/informal). Nada aqui muda o layout de 8 campos do `Token7`
//! nem os formatos v2 de GGUF/shard.

/// Bit de `style` para cada figura. Bits 3..=7 ficam livres no `u8` que o
/// hipercubo empacota (`SH_STYLE`).
pub const FIGURA_METAFORA: u16 = 1 << 3;
pub const FIGURA_METONIMIA: u16 = 1 << 4;
pub const FIGURA_HIPERBOLE: u16 = 1 << 5;
pub const FIGURA_IRONIA: u16 = 1 << 6;
pub const FIGURA_ANTITESE: u16 = 1 << 7;

/// Relação semântica entre duas palavras.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relacao {
    Sinonimo,
    Antonimo,
    Homonimo,
    Paronimo,
    Polissemia,
    Denotacao,
    Conotacao,
}

impl Relacao {
    pub fn tag(self) -> u8 {
        match self {
            Relacao::Sinonimo => 1,
            Relacao::Antonimo => 2,
            Relacao::Homonimo => 3,
            Relacao::Paronimo => 4,
            Relacao::Polissemia => 5,
            Relacao::Denotacao => 6,
            Relacao::Conotacao => 7,
        }
    }
}

/// Par semântico: `(palavra_a, palavra_b, relação)`. A relação é simétrica
/// para a consulta usada no `graph` (antônimos aproximam a assinatura, mas
/// com o bit da relação ligado).
pub const PARES: &[(&str, &str, Relacao)] = &[
    // Sinônimos — mesmos sentidos aproximados.
    ("grande", "enorme", Relacao::Sinonimo),
    ("feliz", "alegre", Relacao::Sinonimo),
    ("rápido", "veloz", Relacao::Sinonimo),
    ("difícil", "complicado", Relacao::Sinonimo),
    ("iniciar", "começar", Relacao::Sinonimo),
    ("comprar", "adquirir", Relacao::Sinonimo),
    ("bom", "ótimo", Relacao::Sinonimo),
    // Antônimos — sentidos opostos (detecta antítese no mesmo contexto).
    ("grande", "pequeno", Relacao::Antonimo),
    ("bom", "mau", Relacao::Antonimo),
    ("claro", "escuro", Relacao::Antonimo),
    ("rico", "pobre", Relacao::Antonimo),
    ("quente", "frio", Relacao::Antonimo),
    ("novo", "velho", Relacao::Antonimo),
    ("difícil", "fácil", Relacao::Antonimo),
    // Parônimos — formas parecidas, sentidos distintos.
    ("cessão", "sessão", Relacao::Paronimo),
    ("censo", "senso", Relacao::Paronimo),
    ("infligir", "infringir", Relacao::Paronimo),
    ("deferir", "diferir", Relacao::Paronimo),
    // Polissemia — uma forma, vários sentidos.
    ("banco", "banco", Relacao::Polissemia),
    ("manga", "manga", Relacao::Polissemia),
    ("ponto", "ponto", Relacao::Polissemia),
    ("cabeça", "cabeça", Relacao::Polissemia),
    // Homônimos — mesma forma, lexemas distintos por sentido.
    ("manga", "manga", Relacao::Homonimo),
];

/// Potencial lexical de figura de linguagem. A presença aqui **não** afirma
/// que a sentença usa a figura; só torna o lexema candidato a recebê-la.
pub const FIGURAS_LEXICAIS: &[(&str, u16)] = &[
    ("coração", FIGURA_METAFORA),
    ("luz", FIGURA_METAFORA),
    ("tempo", FIGURA_METAFORA),
    ("mão", FIGURA_METONIMIA),
    ("rua", FIGURA_METONIMIA),
    ("mil", FIGURA_HIPERBOLE),
    ("milhão", FIGURA_HIPERBOLE),
    ("ótimo", FIGURA_IRONIA),
    ("perfeito", FIGURA_IRONIA),
    ("genial", FIGURA_IRONIA),
];

/// Consulta reversa de pares: devolve `(outra_palavra, relação)` para `word`.
pub fn relacoes_de(word: &str) -> Vec<(String, Relacao)> {
    let mut out = Vec::new();
    for &(a, b, rel) in PARES {
        if a == word {
            out.push((b.to_string(), rel));
        } else if b == word {
            out.push((a.to_string(), rel));
        }
    }
    out
}

/// Máscara de figura lexical potencial de uma palavra (0 = nenhuma).
pub fn figura_lexical(word: &str) -> u16 {
    let mut flags = 0u16;
    for &(w, f) in FIGURAS_LEXICAIS {
        if w == word { flags |= f & 0xFF; }
    }
    flags
}

/// Assinatura semântica 32-bit a partir das relações de `word`.
///
/// Cada vizinho contribui com um hash FNV-1a do seu nome, rotacionado pela
/// tag da relação. Palavras com relações iguais compartilham bits; antônimos
/// compartilham *menos* (o bit da tag inverte a rotação) — aproximação
/// barata de "opostos aproximam, sinônimos colam".
pub fn assinatura_semantica(word: &str) -> u32 {
    let mut sig = 0u32;
    for (other, rel) in relacoes_de(word) {
        let mut h = 2166136261u32;
        for b in other.bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(16777619);
        }
        let rot = (rel.tag() as u32 * 3) % 31;
        sig ^= h.rotate_left(rot);
    }
    sig
}

const SENTIDOS: &[(&str, u8)] = &[
    ("banco", 4), ("manga", 2), ("ponto", 4), ("cabeça", 3),
];
const POLARIDADE_POSITIVA: &[&str] = &["luz", "feliz", "bom", "ótimo", "alegre"];
const POLARIDADE_NEGATIVA: &[&str] = &["mau", "pobre", "morte", "guerra", "triste"];

/// Assinatura semântica compacta `u16` para o CUBO.
///
/// Bits 0–6: relações presentes (1 por tipo, na ordem de `Relacao`).
/// Bits 7–9: nº de sentidos (0=1, 1=2, 2=3, 3=4+).
/// Bits 10–13: contagem de vizinhos, saturada em 15.
/// Bits 14–15: polaridade conotativa (0 neutro, 1 positiva, 2 negativa,
/// 3 mista — usada aqui para “desconhecida”).
pub fn semantica_u16(word: &str) -> u16 {
    let rels = relacoes_de(word);
    let mut bits = 0u16;
    for (_, rel) in &rels {
        bits |= 1 << (rel.tag() - 1);
    }
    let senses = SENTIDOS.iter().find(|&&(w, _)| w == word).map(|&(_, n)| n).unwrap_or(1);
    let sense_cat = match senses { 0 | 1 => 0u16, 2 => 1, 3 => 2, _ => 3 };
    bits |= sense_cat << 7;
    let n = rels.len().min(15) as u16;
    bits |= n << 10;
    let pol = if POLARIDADE_POSITIVA.contains(&word) { 1u16 }
        else if POLARIDADE_NEGATIVA.contains(&word) { 2u16 } else { 3u16 };
    bits |= pol << 14;
    bits
}
