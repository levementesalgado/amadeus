use std::collections::HashMap;
use std::fs;
use std::path::Path;

use crate::amadeus_m::morph_vocab::AffixVocabulary;
use crate::amadeus_m::semantics::{
    FIGURA_ANTITESE, assinatura_semantica, figura_lexical, relacoes_de, Relacao, semantica_u16,
};
use crate::amadeus_m::phonetics::fonetica_u8;
use crate::amadeus_m::token7::{
    Token7, morph_from_class, morph_with_subtype,
    CLASS_SUBSTANTIVO, CLASS_VERBO, CLASS_ADJETIVO, CLASS_ARTIGO,
    CLASS_PREPOSICAO, CLASS_PONTUACAO, CLASS_OUTRO,
    SUBTYPE_PRONOME, SUBTYPE_NUMERAL, SUBTYPE_ADVERBIO, SUBTYPE_CONJUNCAO,
    SUBTYPE_INTERJEICAO, SUBTYPE_CRASE, SUBTYPE_CLITICO,
    SUB_MORPH_CONT,
    SYN_ROOT, SYN_SUJEITO,
};

// Máscaras do bitfield `morph`. A mesma ordem de `token7.rs`:
// classe(3) | gênero(1) | número(1) | tempo(3) | pessoa(3).
const M_CLASS:  u16 = 0x0007;
const M_GENDER: u16 = 0x0008;
const M_NUMBER: u16 = 0x0010;
const M_TENSE:  u16 = 0x00E0;
const M_PERSON: u16 = 0x0700;

// Tempo verbal, conforme ARCHITECTURE.md.
const T_PRESENTE: u8 = 0;
const T_IMPERFEITO: u8 = 1;
const T_FUTURO: u8 = 2;
const T_PRETERITO: u8 = 3;
const T_INFINITIVO: u8 = 4;

/// Origem da raiz de uma palavra nova, para medição de cobertura.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RootSource {
    /// O radical devolvido por `split` já era conhecido pelo compilador.
    Exact,
    /// Outra variante temática do radical já era conhecida (`bonit` → `bonito`).
    Variant,
    /// Radical encontrado no inventário morfológico embutido.
    Inventory,
    /// Nada reconhecido: a palavra inteira vira raiz opaca.
    Opaque,
}

fn pos_to_class(s: &str) -> u8 {
    match s.to_uppercase().as_str() {
        "ART" | "ARTIGO" => CLASS_ARTIGO,
        "SUBST" | "SUBSTANTIVO" => CLASS_SUBSTANTIVO,
        "ADJ" | "ADJETIVO" => CLASS_ADJETIVO,
        "VERB" | "VERBO" => CLASS_VERBO,
        "ADV" | "ADVERBIO" => CLASS_OUTRO,
        "PREP" | "PREPOSICAO" => CLASS_PREPOSICAO,
        "PRON" | "PRONOME" => CLASS_OUTRO,
        "CONJ" | "CONJUNCAO" => CLASS_OUTRO,
        _ => CLASS_OUTRO,
    }
}

fn old_bits_to_morph(bits_str: &str, class: u8) -> u16 {
    let bits = u128::from_str_radix(bits_str.trim().strip_prefix("0x").unwrap_or(bits_str.trim()), 16).unwrap_or(0);
    let gender = if bits & 0x20 != 0 { 1 } else { 0 };
    let number = if bits & 0x80 != 0 { 1 } else { 0 };
    let person = ((bits >> 8) & 0x03) as u8;
    let tense = ((bits >> 10) & 0x07) as u8;
    morph_from_class(class, gender, number, person, tense)
}

fn punct_from_str(s: &str) -> u8 {
    match s {
        "." => 1, "," => 2, ";" => 3, ":" => 4, "—" => 5, "-" => 5,
        "..." => 6, "?" => 7, "!" => 8, "(" => 9, ")" => 10,
        _ => 0,
    }
}

/// Completa um token de inferência com as mesmas dimensões que o
/// `Compiler::compile` grava no treino. Sem isso, tokens gerados com
/// `Token7::new` levam `graph/orth/phonetic/semantic/style` zerados e a
/// chave do CUBO nunca casa com os contextos treinados; a geração cai no
/// unigram e o modelo grande parece "sem lastro".
///
/// `graph` vem do mapa do modelo (`TripleGrammar.graph`); é o mesmo valor
/// que `Compiler::graph_for` usaria para ids presentes no GRAPH.
pub fn completar_features(t: &mut Token7, forma: &str, class: u8, graph: Option<u32>) {
    let lower = forma.to_lowercase();
    t.orth = orth_bits(forma);
    t.phonetic = fonetica_u8(&lower);
    t.semantic = semantica_u16(&lower);
    t.style = word_style(t.lex, class) | figura_lexical(&lower);
    t.punct = punct_from_str(forma);
    if let Some(g) = graph {
        t.graph = g ^ assinatura_semantica(&lower);
    }
}

fn word_style(id: u32, class: u8) -> u16 {
    if class == CLASS_PONTUACAO { return 0; }
    // 3 registros: 0=neutro, 1=formal, 2=informal
    match id.wrapping_mul(2654435761) % 3 {
        0 => 0,
        1 => 1,
        _ => 2,
    }
}

/// Capitalização + fonologia ortográfica, para o descompilador e para o
/// hipercubo (que empacota `orth` no bloco reservado).
/// Bit 0 = inicial maiúscula; bit 1 = tudo maiúsculo.
/// Bits 2-3 = tonicidade: 0 oxítona, 1 paroxítona, 2 proparoxítona,
/// 3 monossílabo tônico. Bits 4-5 = nº de sílabas (0=1, 1=2, 2=3,
/// 3=4 ou mais). Bits 6-7 = encontro vocálico: 0 nenhum, 1 ditongo,
/// 2 tritongo, 3 hiato.
fn orth_bits(word: &str) -> u8 {
    let mut chars = word.chars();
    let Some(first) = chars.next() else { return 0 };
    let mut bits = 0u8;
    if first.is_uppercase() { bits |= 0b01; }
    if word.chars().count() > 1 && word.chars().all(|c| !c.is_lowercase()) {
        bits |= 0b10;
    }
    let stress = stress_type(word);
    let syll = syllable_count(word).min(4);
    let meeting = meeting_type(word);
    bits |= stress << 2;
    bits |= ((syll - 1) as u8) << 4;
    bits |= meeting << 6;
    bits
}

const STRONG_VOWELS: &[char] = &[
    'a', 'e', 'o', 'á', 'é', 'ó', 'à', 'â', 'ê', 'ô', 'ã', 'õ', 'ä', 'ë', 'ö',
];
const WEAK_VOWELS: &[char] = &[
    'i', 'u', 'í', 'ú', 'î', 'û', 'y',
];

fn is_strong_vowel(ch: char) -> bool { STRONG_VOWELS.contains(&ch) }
fn is_weak_vowel(ch: char) -> bool { WEAK_VOWELS.contains(&ch) }
fn is_vowel(ch: char) -> bool { is_strong_vowel(ch) || is_weak_vowel(ch) }
fn is_accented(ch: char) -> bool {
    matches!(ch, 'á' | 'é' | 'í' | 'ó' | 'ú' | 'à' | 'â' | 'ê' | 'ô' | 'ã' | 'õ')
}

fn syllable_count(word: &str) -> usize {
    let mut count = 0usize;
    let mut prev_strong = false;
    let mut prev_any_vowel = false;
    for ch in word.to_lowercase().chars() {
        if is_strong_vowel(ch) {
            if prev_strong || !prev_any_vowel {
                count += 1;
            }
        } else if is_weak_vowel(ch) {
            if !prev_any_vowel {
                count += 1;
            }
        }
        prev_strong = is_strong_vowel(ch);
        prev_any_vowel = is_vowel(ch);
    }
    count.max(1)
}

/// Tonicidade ortográfica. Retorna 0 oxítona, 1 paroxítona,
/// 2 proparoxítona, 3 monossílabo tônico.
fn stress_type(word: &str) -> u8 {
    let lower = word.to_lowercase();
    let nsyl = syllable_count(&lower);
    if nsyl <= 1 { return 3; }

    // Palavra acentuada: posição da sílaba acentuada.
    let mut syl = 0usize;
    let mut prev_strong = false;
    let mut prev_any_vowel = false;
    let mut accent_syl: Option<usize> = None;
    for ch in lower.chars() {
        let is_strong = is_strong_vowel(ch);
        let is_weak = is_weak_vowel(ch);
        let starts = if is_strong {
            prev_strong || !prev_any_vowel
        } else if is_weak {
            !prev_any_vowel
        } else {
            false
        };
        if starts {
            syl += 1;
            if is_accented(ch) { accent_syl = Some(syl); }
        }
        prev_strong = is_strong;
        prev_any_vowel = is_vowel(ch);
    }
    if let Some(s) = accent_syl {
        return match nsyl - s {
            0 => 0,
            1 => 1,
            _ => 2,
        };
    }

    // Sem acento gráfico: regra das terminações.
    let oxitone_end = lower.ends_with('r') || lower.ends_with('s')
        || lower.ends_with('l') || lower.ends_with('m') || lower.ends_with('n')
        || lower.ends_with('z') || lower.ends_with('x')
        || lower.ends_with("ão") || lower.ends_with("ões")
        || lower.ends_with("au") || lower.ends_with("ei")
        || lower.ends_with("ou") || lower.ends_with("iu");
    if oxitone_end { 0 } else { 1 }
}

/// Encontro vocálico dominante: 0 nenhum, 1 ditongo, 2 tritongo, 3 hiato.
fn meeting_type(word: &str) -> u8 {
    let lower = word.to_lowercase();
    let mut run: Vec<char> = Vec::new();
    for ch in lower.chars() {
        if is_vowel(ch) {
            run.push(ch);
        } else {
            if let Some(t) = classify_run(&run) { return t; }
            run.clear();
        }
    }
    classify_run(&run).unwrap_or(0)
}

fn classify_run(run: &[char]) -> Option<u8> {
    if run.len() < 2 { return None; }
    let weak_count = run.iter().filter(|&&c| is_weak_vowel(c)).count();
    if run.len() >= 3
        && is_weak_vowel(run[0])
        && is_weak_vowel(run[run.len() - 1])
        && run[1..run.len() - 1].iter().all(|&c| is_strong_vowel(c))
        && weak_count <= 2
    {
        return Some(2);
    }
    if weak_count > 0 { Some(1) } else { Some(3) }
}

fn apply_orth(s: &str, orth: u8) -> String {
    if orth & 0b10 != 0 {
        return s.to_uppercase();
    }
    if orth & 0b01 != 0 {
        let mut it = s.chars();
        if let Some(first) = it.next() {
            return first.to_uppercase().collect::<String>() + it.as_str();
        }
    }
    s.to_string()
}

const PRONOMES: &[&str] = &[
    "eu", "tu", "você", "ele", "ela", "nós", "vós", "eles", "elas",
    "me", "te", "se", "lhe", "nos", "vos", "lhes", "este", "esta",
    "estes", "estas", "esse", "essa", "esses", "essas", "aquele",
    "aquela", "aqueles", "aquelas", "isto", "isso", "aquilo",
    "alguém", "alguem", "ninguém", "ninguem", "todos", "todas", "cada",
];
const NUMERAIS: &[&str] = &[
    "um", "dois", "três", "quatro", "cinco", "seis", "sete", "oito",
    "nove", "dez", "vinte", "trinta", "quarenta", "cinquenta",
    "sessenta", "setenta", "oitenta", "noventa", "cem", "mil",
    "primeiro", "segundo", "terceiro", "quarto", "quinto",
];
const ADVERBIOS: &[&str] = &[
    "agora", "hoje", "ontem", "amanhã", "antes", "depois", "cedo",
    "tarde", "muito", "pouco", "mais", "menos", "sempre", "nunca",
    "também", "apenas", "bem", "mal", "aqui", "ali", "onde",
    "quando", "como", "porque", "já", "ainda", "quase", "talvez",
    "certamente", "realmente", "possivelmente", "claramente",
];
const CONJUNCOES: &[&str] = &[
    "e", "ou", "mas", "porém", "entretanto", "contudo", "todavia",
    "porque", "pois", "que", "como", "se", "enquanto", "embora",
    "apesar", "porquanto", "visto", "portanto", "assim", "logo",
];
const INTERJEICOES: &[&str] = &[
    "ah", "oi", "olá", "opa", "nossa", "ai", "eita", "ih", "epa",
    "uau", "socorro", "adeus", "parabéns", "nossa", "oxe", "uai",
];

const CLITICOS: &[&str] = &[
    "me", "te", "se", "nos", "vos", "lhe", "lhes", "o", "a", "os", "as",
];

/// Subtipo para as classes gramaticais que o bitfield antigo colapsava
/// em CLASS_OUTRO. Só é aplicado a palavras fechadas/exceções listadas.
fn subtype_of(word: &str, class: u8) -> u8 {
    // Colocação pronominal: token hifenizado com clítico ("levantou-se" –
    // ênclise; "levantar-me-ei" – mesóclise). A ordem de superfície já é
    // preservada pelo token único; o subtipo marca o fenômeno no `morph`.
    if word.contains('-') {
        let has_clitic = word
            .split('-')
            .any(|part| !part.is_empty() && CLITICOS.contains(&part));
        if has_clitic { return SUBTYPE_CLITICO; }
    }
    if class == CLASS_PREPOSICAO {
        return if word == "à" || word == "às" { SUBTYPE_CRASE } else { 0 };
    }
    if class == CLASS_ARTIGO || class == CLASS_PONTUACAO {
        return 0;
    }
    if PRONOMES.contains(&word) { return SUBTYPE_PRONOME; }
    if NUMERAIS.contains(&word) { return SUBTYPE_NUMERAL; }
    if ADVERBIOS.contains(&word) || word.ends_with("mente") { return SUBTYPE_ADVERBIO; }
    if CONJUNCOES.contains(&word) { return SUBTYPE_CONJUNCAO; }
    if INTERJEICOES.contains(&word) { return SUBTYPE_INTERJEICAO; }
    0
}

/// Classe provável a partir da terminação, usada quando a raiz é nova.
/// Visível para binários (ex.: `<unk>` com classe estimada, Fase 1).
pub fn guess_class(word: &str) -> u8 {
    const ARTIGOS: &[&str] = &["o", "a", "os", "as", "um", "uma", "uns", "umas"];
    const PREPS: &[&str] = &[
        "de", "do", "da", "dos", "das", "em", "no", "na", "nos", "nas",
        "por", "pelo", "pela", "com", "sem", "para", "sobre", "entre",
        "até", "desde", "contra", "após", "à", "às",
    ];
    if ARTIGOS.contains(&word) { return CLASS_ARTIGO; }
    if PREPS.contains(&word) { return CLASS_PREPOSICAO; }
    if PRONOMES.contains(&word) || NUMERAIS.contains(&word)
        || ADVERBIOS.contains(&word) || CONJUNCOES.contains(&word)
        || INTERJEICOES.contains(&word) { return CLASS_OUTRO; }

    if word.ends_with("mente") { return CLASS_OUTRO; }

    if word.ends_with("ção") || word.ends_with("ções")
        || word.ends_with("dade") || word.ends_with("dades")
        || word.ends_with("eza") || word.ends_with("ezas")
        || word.ends_with("ismo") || word.ends_with("ismos")
        || word.ends_with("mento") || word.ends_with("mentos")
        || word.ends_with("agem") || word.ends_with("agens")
        || word.ends_with("ência") || word.ends_with("ências")
        || word.ends_with("ância") || word.ends_with("âncias")
        || word.ends_with("eiro") || word.ends_with("eira")
        || word.ends_with("eiro") || word.ends_with("ista")
        || word.ends_with("ora") || word.ends_with("or")
    {
        return CLASS_SUBSTANTIVO;
    }

    if word.ends_with("oso") || word.ends_with("osa")
        || word.ends_with("osos") || word.ends_with("osas")
        || word.ends_with("ável") || word.ends_with("ível")
        || word.ends_with("áveis") || word.ends_with("íveis")
        || word.ends_with("ico") || word.ends_with("ica")
        || word.ends_with("al") || word.ends_with("ais")
    {
        return CLASS_ADJETIVO;
    }

    if word.ends_with("ando") || word.ends_with("endo") || word.ends_with("indo")
        || word.ends_with("ado") || word.ends_with("ada")
        || word.ends_with("ido") || word.ends_with("ida")
        || word.ends_with("ar") || word.ends_with("er") || word.ends_with("ir")
        || word.ends_with("ou") || word.ends_with("eu") || word.ends_with("iu")
        || word.ends_with("aram") || word.ends_with("eram") || word.ends_with("iram")
        || word.ends_with("ava") || word.ends_with("avam")
        || word.ends_with("ia") || word.ends_with("iam")
        || word.ends_with("ará") || word.ends_with("erá") || word.ends_with("irá")
    {
        return CLASS_VERBO;
    }

    if word.ends_with('a') || word.ends_with('o')
        || word.ends_with("as") || word.ends_with("os") || word.ends_with('s')
    {
        return CLASS_SUBSTANTIVO;
    }

    CLASS_OUTRO
}

/// Tempo, pessoa e número prováveis de uma forma verbal, pela terminação.
/// É heurística: irregularidades ficam para a tabela de exceções.
fn verb_features(word: &str) -> (u8, u8, u8) {
    // (sufixo, tempo, pessoa, número), do mais longo para o mais curto.
    const ENDINGS: &[(&str, u8, u8, u8)] = &[
        // Formas nominais primeiro: "correndo" não pode cair em "o".
        ("ando", T_PRESENTE, 0, 0), ("endo", T_PRESENTE, 0, 0), ("indo", T_PRESENTE, 0, 0),
        ("ados", T_PRETERITO, 0, 1), ("adas", T_PRETERITO, 0, 1),
        ("idos", T_PRETERITO, 0, 1), ("idas", T_PRETERITO, 0, 1),
        ("ado", T_PRETERITO, 0, 0), ("ada", T_PRETERITO, 0, 0),
        ("ido", T_PRETERITO, 0, 0), ("ida", T_PRETERITO, 0, 0),
        ("ar", T_INFINITIVO, 0, 0), ("er", T_INFINITIVO, 0, 0), ("ir", T_INFINITIVO, 0, 0),
        // Futuro do presente
        ("aremos", T_FUTURO, 0, 1), ("areis", T_FUTURO, 1, 1), ("arão", T_FUTURO, 2, 1),
        ("eremos", T_FUTURO, 0, 1), ("ereis", T_FUTURO, 1, 1), ("erão", T_FUTURO, 2, 1),
        ("iremos", T_FUTURO, 0, 1), ("ireis", T_FUTURO, 1, 1), ("irão", T_FUTURO, 2, 1),
        ("arei", T_FUTURO, 0, 0), ("ará", T_FUTURO, 2, 0),
        ("erei", T_FUTURO, 0, 0), ("erá", T_FUTURO, 2, 0),
        ("irei", T_FUTURO, 0, 0), ("irá", T_FUTURO, 2, 0),
        // Pretérito perfeito
        ("aram", T_PRETERITO, 2, 1), ("eram", T_PRETERITO, 2, 1), ("iram", T_PRETERITO, 2, 1),
        ("astes", T_PRETERITO, 1, 1), ("istes", T_PRETERITO, 1, 1),
        ("aste", T_PRETERITO, 1, 0), ("iste", T_PRETERITO, 1, 0),
        ("ou", T_PRETERITO, 2, 0), ("eu", T_PRETERITO, 2, 0), ("iu", T_PRETERITO, 2, 0),
        ("ei", T_PRETERITO, 0, 0),
        // Imperfeito
        ("ávamos", T_IMPERFEITO, 0, 1), ("áveis", T_IMPERFEITO, 1, 1), ("avam", T_IMPERFEITO, 2, 1),
        ("íamos", T_IMPERFEITO, 0, 1), ("íeis", T_IMPERFEITO, 1, 1), ("iam", T_IMPERFEITO, 2, 1),
        ("avas", T_IMPERFEITO, 1, 0),
        ("ias", T_IMPERFEITO, 1, 0), ("ava", T_IMPERFEITO, 2, 0), ("ia", T_IMPERFEITO, 2, 0),
        // Presente
        ("amos", T_PRESENTE, 0, 1), ("emos", T_PRESENTE, 0, 1), ("imos", T_PRESENTE, 0, 1),
        ("ais", T_PRESENTE, 1, 1), ("eis", T_PRESENTE, 1, 1), ("is", T_PRESENTE, 1, 1),
        ("am", T_PRESENTE, 2, 1), ("em", T_PRESENTE, 2, 1),
        ("as", T_PRESENTE, 1, 0), ("es", T_PRESENTE, 1, 0),
        ("o", T_PRESENTE, 0, 0), ("a", T_PRESENTE, 2, 0), ("e", T_PRESENTE, 2, 0),
    ];

    for &(suffix, tense, person, number) in ENDINGS {
        if word.ends_with(suffix) {
            return (tense, person, number);
        }
    }
    (T_PRESENTE, 0, 0)
}

/// Inflexão de substantivo/adjetivo a partir da raiz e dos bits.
fn noun_form(root: &str, gender: bool, plural: bool) -> String {
    let mut s = root.to_string();
    if let Some(last) = s.chars().last() {
        if last == 'o' && gender {
            s.pop();
            s.push('a');
        } else if last == 'a' && !gender {
            s.pop();
            s.push('o');
        }
    }
    if plural && !s.ends_with('s') {
        s.push('s');
    }
    s
}

/// Conjugação regular de 1ª/2ª/3ª conjugação. Usada só quando a forma
/// exata não está registrada no léxico. `inf_ending` é a terminação do
/// infinitivo quando a raiz não termina em `ar`/`er`/`ir` (ex.: `"fal"` + `"ar"`).
fn conjugate(infinitive: &str, inf_ending: Option<&str>, tense: u8, person: u8, plural: bool) -> String {
    let (stem, endings): (&str, &[&str; 6]) = if let Some(s) = infinitive.strip_suffix("ar") {
        (s, match tense {
            T_IMPERFEITO => &["ava", "avas", "ava", "ávamos", "áveis", "avam"],
            T_FUTURO => &["arei", "arás", "ará", "aremos", "areis", "arão"],
            T_PRETERITO => &["ei", "aste", "ou", "amos", "astes", "aram"],
            T_INFINITIVO => &["ar", "ar", "ar", "ar", "ar", "ar"],
            _ => &["o", "as", "a", "amos", "ais", "am"],
        })
    } else if let Some(s) = infinitive.strip_suffix("er") {
        (s, match tense {
            T_IMPERFEITO => &["ia", "ias", "ia", "íamos", "íeis", "iam"],
            T_FUTURO => &["erei", "erás", "erá", "eremos", "ereis", "erão"],
            T_PRETERITO => &["i", "iste", "eu", "emos", "istes", "eram"],
            T_INFINITIVO => &["er", "er", "er", "er", "er", "er"],
            _ => &["o", "es", "e", "emos", "eis", "em"],
        })
    } else if let Some(s) = infinitive.strip_suffix("ir") {
        (s, match tense {
            T_IMPERFEITO => &["ia", "ias", "ia", "íamos", "íeis", "iam"],
            T_FUTURO => &["irei", "irás", "irá", "iremos", "ireis", "irão"],
            T_PRETERITO => &["i", "iste", "iu", "imos", "istes", "iram"],
            T_INFINITIVO => &["ir", "ir", "ir", "ir", "ir", "ir"],
            _ => &["o", "es", "e", "imos", "is", "em"],
        })
    } else if let Some(ending) = inf_ending {
        if let Some(s) = infinitive.strip_suffix(ending) {
            // Determine conjugation from ending: "ar" -> 1st, "er" -> 2nd, "ir" -> 3rd
            let endings_by_tense = match ending {
                "ar" => match tense {
                    T_IMPERFEITO => &["ava", "avas", "ava", "ávamos", "áveis", "avam"],
                    T_FUTURO => &["arei", "arás", "ará", "aremos", "areis", "arão"],
                    T_PRETERITO => &["ei", "aste", "ou", "amos", "astes", "aram"],
                    T_INFINITIVO => &["ar", "ar", "ar", "ar", "ar", "ar"],
                    _ => &["o", "as", "a", "amos", "ais", "am"],
                },
                "er" => match tense {
                    T_IMPERFEITO => &["ia", "ias", "ia", "íamos", "íeis", "iam"],
                    T_FUTURO => &["erei", "erás", "erá", "eremos", "ereis", "erão"],
                    T_PRETERITO => &["i", "iste", "eu", "emos", "istes", "eram"],
                    T_INFINITIVO => &["er", "er", "er", "er", "er", "er"],
                    _ => &["o", "es", "e", "emos", "eis", "em"],
                },
                "ir" => match tense {
                    T_IMPERFEITO => &["ia", "ias", "ia", "íamos", "íeis", "iam"],
                    T_FUTURO => &["irei", "irás", "irá", "iremos", "ireis", "irão"],
                    T_PRETERITO => &["i", "iste", "iu", "imos", "istes", "iram"],
                    T_INFINITIVO => &["ir", "ir", "ir", "ir", "ir", "ir"],
                    _ => &["o", "es", "e", "imos", "is", "em"],
                },
                _ => return infinitive.to_string(),
            };
            (s, endings_by_tense)
        } else {
            return infinitive.to_string();
        }
    } else {
        return infinitive.to_string();
    };

    if tense == T_INFINITIVO {
        return infinitive.to_string();
    }
    let idx = (person.min(2) as usize) + if plural { 3 } else { 0 };
    format!("{stem}{}", endings[idx])
}

/// Descompilação: os bits viram uma forma. Primeiro tenta a forma registrada
/// que casa exatamente com `morph`; se não houver, sintetiza pela regra.
fn inflect(lemma: &str, morph: u16, inf_ending: Option<&str>) -> String {
    if lemma.is_empty() { return String::new(); }
    let class = (morph & M_CLASS) as u8;
    let gender = morph & M_GENDER != 0;
    let plural = morph & M_NUMBER != 0;
    let tense = ((morph & M_TENSE) >> 5) as u8;
    let person = ((morph & M_PERSON) >> 8) as u8;

    match class {
        CLASS_SUBSTANTIVO | CLASS_ADJETIVO => noun_form(lemma, gender, plural),
        CLASS_VERBO => conjugate(lemma, inf_ending, tense, person, plural),
        _ => lemma.to_string(),
    }
}

/// Formas candidatas de uma raiz: a exata, a troca de vogal temática
/// (`bonit` → `bonito`/`bonita`, `bonita` → `bonito`) e o tema sem a vogal.
/// Terminação de infinitivo (`ar`/`er`/`ir`) de uma palavra verbal,
/// quando a decomposição a separa do radical.
fn inf_ending_of<'a>(word: &'a str, split_root: &str, class: u8) -> Option<&'a str> {
    if class == CLASS_VERBO && word.starts_with(split_root) && word.len() > split_root.len() {
        let e = &word[split_root.len()..];
        if matches!(e, "ar" | "er" | "ir") {
            return Some(e);
        }
    }
    None
}

fn canonical_roots(root: &str) -> Vec<String> {
    let mut out = vec![root.to_string()];
    if let Some(last) = root.chars().last() {
        if matches!(last, 'a' | 'o' | 'e') {
            let stem = &root[..root.len() - last.len_utf8()];
            for v in ['a', 'o', 'e'] {
                let cand = format!("{stem}{v}");
                if !out.contains(&cand) {
                    out.push(cand);
                }
            }
            if stem.chars().count() >= 3 && !out.iter().any(|c| c == stem) {
                out.push(stem.to_string());
            }
        } else {
            for v in ['a', 'o', 'e'] {
                let cand = format!("{root}{v}");
                if !out.contains(&cand) {
                    out.push(cand);
                }
            }
        }
    }
    out
}

pub struct Compiler {
    pub lexicon: HashMap<String, (u32, u16, u8, u16)>, // form → (id, morph, class, style)
    pub phonetic_cache: HashMap<String, u8>, // form → fonética (determinística, mas persistida p/ não recalcular)
    pub semantic_cache: HashMap<String, u16>, // form → semântica (idem)
    pub roots: Vec<String>,
    /// raiz → id lexical. O `lex` do Token7 é a raiz, não a forma.
    pub root_to_id: HashMap<String, u32>,
    pub next_id: u32,
    pub graph: HashMap<u32, u32>, // lex → assinatura semântica (random indexing)
    /// Inventário de prefixos, sufixos e raízes usado na decomposição.
    pub affixes: AffixVocabulary,
    /// id → formas conhecidas (morph, forma), ordenadas.
    forms: HashMap<u32, Vec<(u16, String)>>,
    /// id → lema canônico (a raiz registrada).
    lemma: HashMap<u32, String>,
    /// id → terminação do infinitivo para verbos cuja raiz não a tem.
    verb_inf_ending: HashMap<u32, String>,
    /// Fallback subpalavra (Fase 5, item 2): palavra opaca com
    /// decomposição prefixo+raiz+sufixo vira *k* tokens (continuação =
    /// bit 15 do `morph`, `token7::SUB_MORPH_CONT`), em vez de uma raiz
    /// opaca única. Opt-in via `AMADEUS_SUBWORD=1`.
    pub subword_fallback: bool,
    base_path: String,
}

impl Compiler {
    pub fn new(underworld_path: &str) -> Self {
        let base = format!("{}/lingua/raizes", underworld_path);
        let mut c = Self {
            lexicon: HashMap::new(),
            roots: vec![String::new()],
            root_to_id: HashMap::new(),
            next_id: 1,
            graph: HashMap::new(),
            affixes: AffixVocabulary::new(),
            forms: HashMap::new(),
            lemma: HashMap::new(),
            verb_inf_ending: HashMap::new(),
            subword_fallback: std::env::var("AMADEUS_SUBWORD").is_ok_and(|v| v == "1"),
            phonetic_cache: HashMap::new(),
            semantic_cache: HashMap::new(),
            base_path: base,
        };

        for p in &[",", ".", "!", "?", ";", ":", "—", "-", "\"", "(", ")", "..."] {
            let morph = morph_from_class(CLASS_PONTUACAO, 0, 0, 0, 0);
            c.lexicon.insert(p.to_string(), (0, morph, CLASS_PONTUACAO, 0));
        }

        c.load_all();
        c.rebuild_indexes();
        c
    }

    fn load_all(&mut self) {
        let files = [
            "substantivos.txt", "verbos.txt", "adjetivos.txt",
            "adverbios.txt", "pronomes.txt", "preposicoes.txt",
            "artigos.txt", "conjuncoes.txt",
        ];
        for fname in &files { self.load_roots(fname); }

        let exc_path = format!("{}/excecoes.txt", self.base_path);
        if Path::new(&exc_path).exists() {
            if let Ok(content) = fs::read_to_string(&exc_path) {
                for line in content.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') { continue; }
                    let parts: Vec<&str> = line.splitn(4, ',').collect();
                    if parts.len() < 4 { continue; }
                    let form = parts[1].trim().to_lowercase();
                    let root_id: u32 = self.root_to_id.get(&form).copied().or_else(|| self.lexicon.get(&form).map(|v| v.0)).unwrap_or_else(|| self.next_id);
                    let bits_str = parts[3].trim();
                    let class = self
                        .lexicon
                        .get(&form)
                        .map(|v| v.2)
                        .unwrap_or_else(|| guess_class(&form));
                    let morph = old_bits_to_morph(bits_str, class);
                    let style = word_style(root_id, class);
                    if self.root_to_id.get(&form).is_none() && self.lexicon.get(&form).is_none() {
                        self.roots.push(form.clone());
                        self.root_to_id.insert(form.clone(), root_id);
                        self.lemma.insert(root_id, form.clone());
                        self.next_id += 1;
                    }
                    self.register_form(form, root_id, morph, class, style);
                }
            }
        }
    }

    fn load_roots(&mut self, fname: &str) {
        let path = format!("{}/{}", self.base_path, fname);
        if !Path::new(&path).exists() { return; }
        if let Ok(content) = fs::read_to_string(&path) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') { continue; }
                let parts: Vec<&str> = line.splitn(4, ',').collect();
                if parts.len() < 4 { continue; }
                let raiz = parts[1].trim().to_lowercase();
                let class = pos_to_class(parts[2].trim());
                let bits_str = parts[3].trim();
                let morph = old_bits_to_morph(bits_str, class);
                // O id do arquivo é IGNORADO: os 8 arquivos reusavam 1–5,
                // colidindo `ser`/`casa`/`o`/`de`/`e` no mesmo lexema
                // (diagnosticado na re-medição pós-14M: "o"/"grande" fora
                // do `lex_forms` por perderem o canônico de ids 1–2).
                // Ids são sequenciais e únicos por raiz.
                let id = self.next_id;
                self.roots.push(raiz.clone());
                let style = word_style(id, class);
                if !self.lexicon.contains_key(&raiz) {
                    self.lexicon.insert(raiz.clone(), (id, morph, class, style));
                }
                self.root_to_id.insert(raiz.clone(), id);
                self.lemma.insert(id, raiz);
                self.next_id += 1;
            }
        }
    }

    /// Reconstrói índices derivados (`root_to_id`, `forms`, `lemma`) a partir
    /// de `roots` e `lexicon`. Usado após carregar um estado salvo.
    pub fn rebuild_indexes(&mut self) {
        self.root_to_id.clear();
        self.forms.clear();
        self.lemma.clear();

        for (id, root) in self.roots.iter().enumerate() {
            if !root.is_empty() {
                self.root_to_id.entry(root.clone()).or_insert(id as u32);
                self.lemma.entry(id as u32).or_insert_with(|| root.clone());
            }
        }

        let mut pairs: Vec<(String, u32, u16)> = self
            .lexicon
            .iter()
            .map(|(form, &(id, morph, _, _))| (form.clone(), id, morph))
            .collect();
        pairs.sort();

        for (form, id, morph) in pairs {
            if id == 0 { continue; }
            self.forms.entry(id).or_default().push((morph, form.clone()));
            self.lemma.entry(id).or_insert(form);
        }
        for v in self.forms.values_mut() {
            v.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        }
    }

    /// Registra uma forma de superfície para um id de raiz.
    fn register_form(&mut self, form: String, id: u32, morph: u16, class: u8, style: u16) {
        if let Some(&(old_id, old_morph, old_class, old_style)) = self.lexicon.get(&form) {
            if old_id == id && old_morph == morph && old_class == class && old_style == style {
                return;
            }
        }
        self.lexicon.insert(form.clone(), (id, morph, class, style));
        if id == 0 { return; }

        let v = self.forms.entry(id).or_default();
        if !v.iter().any(|(m, f)| *m == morph && f == &form) {
            v.push((morph, form.clone()));
            v.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        }
        self.lemma.entry(id).or_insert(form);
    }

        /// Cria (ou reusa) o id de uma raiz e registra a raiz como forma.
    fn register_root(&mut self, root: &str, class: u8, inf_ending: Option<&str>) -> (u32, u16) {
        if let Some(&id) = self.root_to_id.get(root) {
            let style = self.lexicon.get(root).map(|v| v.3).unwrap_or(0);
            if class == CLASS_VERBO {
                self.note_inf_ending(id, root, inf_ending);
            }
            return (id, style);
        }
        let id = self.next_id;
        self.next_id += 1;
        if id as usize >= self.roots.len() {
            self.roots.resize(id as usize + 1, String::new());
        }
        self.roots[id as usize] = root.to_string();
        self.root_to_id.insert(root.to_string(), id);

        let tense = if class == CLASS_VERBO { T_INFINITIVO } else { 0 };
        let morph = morph_from_class(class, 0, 0, 0, tense);
        let style = word_style(id, class);
        if class == CLASS_VERBO {
            self.note_inf_ending(id, root, inf_ending);
            // Nunca registra a raiz truncada como se fosse a forma do
            // infinitivo ("fal" não é "falar"). Se a terminação é conhecida,
            // registra a forma cheia; sem ela, registra só quando a raiz
            // já termina em ar/er/ir.
            if let Some(ending) = inf_ending {
                if root.ends_with(ending) {
                    self.register_form(root.to_string(), id, morph, class, style);
                } else {
                    self.register_form(format!("{root}{ending}"), id, morph, class, style);
                }
            } else if root.ends_with("ar") || root.ends_with("er") || root.ends_with("ir") {
                self.register_form(root.to_string(), id, morph, class, style);
            }
        } else {
            self.register_form(root.to_string(), id, morph, class, style);
        }
        (id, style)
    }

    /// Anota a terminação do infinitivo de um id verbal, se ainda não conhecida.
    fn note_inf_ending(&mut self, id: u32, root: &str, ending: Option<&str>) {
        if let Some(ending) = ending {
            if matches!(ending, "ar" | "er" | "ir") && !root.ends_with(ending) {
                self.verb_inf_ending
                    .entry(id)
                    .or_insert_with(|| ending.to_string());
            }
        }
    }

    /// Resolve a raiz de uma palavra nova. Devolve `(id, style, class, raiz)`.
    ///
    /// A identidade é da raiz, não da forma: `bonito`, `bonita` e `bonitas`
    /// compartilham `lex` e se distinguem em `morph`/`graph`.
    fn resolve_root(&mut self, word: &str, split_root: &str) -> (u32, u16, u8, String) {
        let candidates = canonical_roots(split_root);
        let class = guess_class(word);
        let inf_ending = inf_ending_of(word, split_root, class);

        // 1. Raiz já registrada (exata ou variante temática).
        for cand in &candidates {
            if let Some(&id) = self.root_to_id.get(cand) {
                if class == CLASS_VERBO {
                    self.note_inf_ending(id, cand, inf_ending);
                }
                let (old_class, style) = self
                    .lexicon
                    .get(cand)
                    .map(|v| (v.2, v.3))
                    .unwrap_or_else(|| (guess_class(word), 0));
                return (id, style, old_class, cand.clone());
            }
            if let Some(&(id, _, old_class, style)) = self.lexicon.get(cand) {
                self.root_to_id.insert(cand.clone(), id);
                if class == CLASS_VERBO {
                    self.note_inf_ending(id, cand, inf_ending);
                }
                return (id, style, old_class, cand.clone());
            }
        }

        // 2. Raiz do inventário morfológico, ainda sem id: registra agora.
        for cand in &candidates {
            if self.affixes.root_to_id.contains_key(cand) {
                let (id, style) = self.register_root(cand, class, inf_ending);
                return (id, style, class, cand.clone());
            }
        }

        // 3. Sem raiz reconhecível: a palavra inteira é a raiz (opaca).
        let (id, style) = self.register_root(word, class, inf_ending);
        (id, style, class, word.to_string())
    }

    /// De onde veio a raiz de uma palavra **nova**, sem alterar o estado.
    ///
    /// Espelha a ordem de `resolve_root`; serve para medir cobertura. Uma
    /// palavra já presente no léxico não passa por decomposição e não é
    /// classificada aqui.
    pub fn classify_root(&self, word: &str) -> RootSource {
        let lower = word.to_lowercase();
        let (_, split_root, _) = self.affixes.split(&lower);
        let candidates = canonical_roots(&split_root);

        for (i, cand) in candidates.iter().enumerate() {
            if self.root_to_id.contains_key(cand) || self.lexicon.contains_key(cand) {
                return if i == 0 { RootSource::Exact } else { RootSource::Variant };
            }
        }
        for cand in &candidates {
            if self.affixes.root_to_id.contains_key(cand) {
                return RootSource::Inventory;
            }
        }
        RootSource::Opaque
    }

    fn graph_for(&self, id: u32, word: &str) -> u32 {
        let base = self
            .graph
            .get(&id)
            .copied()
            .unwrap_or_else(|| self.affixes.word_embedding(word));
        // Assinatura semântica (relações) sobrepõe-se ao embedding
        // morfológico/estatístico: entra no `graph` do token e, portanto,
        // na chave do CUBO (`pack8d`) sem mudar o layout do Token7.
        base ^ assinatura_semantica(word)
    }

    pub fn compile(&mut self, text: &str) -> Vec<Token7> {
        let mut tokens = Vec::new();
        let mut word_list: Vec<String> = Vec::new();
        for w in self.tokenize(text) {
            let orth = orth_bits(&w);
            let lower = w.to_lowercase();

            if let Some(&(id, morph, class, style)) = self.lexicon.get(&lower) {
                // Uma ocorrência posterior pode revelar a terminação do
                // infinitivo (ex.: "falar" depois de "falo").
                if class == CLASS_VERBO {
                    for ending in ["ar", "er", "ir"] {
                        if lower.ends_with(ending) {
                            let stem = &lower[..lower.len() - 2];
                            if self.root_to_id.get(stem) == Some(&id) {
                                self.verb_inf_ending
                                    .entry(id)
                                    .or_insert_with(|| ending.to_string());
                            }
                            break;
                        }
                    }
                }
                let punct = if class == CLASS_PONTUACAO { punct_from_str(&w) } else { 0 };
                let g = self.graph_for(id, &lower);
                let mut t = Token7::new(id, morph)
                    .with_punct(punct)
                    .with_graph(g)
                    .with_style(style | figura_lexical(&lower));
                t.orth = orth;
                let ph = *self.phonetic_cache.entry(lower.clone()).or_insert_with(|| fonetica_u8(&lower));
                let se = *self.semantic_cache.entry(lower.clone()).or_insert_with(|| semantica_u16(&lower));
                t.phonetic = ph;
                t.semantic = se;
                tokens.push(t);
                word_list.push(lower.clone());
                continue;
            }

            // Fallback subpalavra (Fase 5, item 2): palavra opaca cuja
            // decomposição tem prefixo ou sufixo vira k tokens (um por
            // parte). Opt-in AMADEUS_SUBWORD=1; cada parte vira sua
            // própria raiz registrada, então o cubo aprende contextos de
            // sublemas frequentes em vez de hapax opacos.
            if self.subword_fallback && self.classify_root(&lower) == RootSource::Opaque {
                let (pref, split_root, suff) = self.affixes.split(&lower);
                if pref.is_some() || suff.is_some() {
                    let class = guess_class(&lower);
                    let inf_ending = inf_ending_of(&lower, &split_root, class);
                    let mut parts: Vec<String> = Vec::new();
                    if let Some(p) = pref { parts.push(p); }
                    parts.push(split_root);
                    if let Some(s) = suff { parts.push(s); }
                    for (i, part) in parts.iter().enumerate() {
                        let (pid, pstyle) = self.register_root(part, class, inf_ending.as_deref());
                        let pbase = self.lexicon.get(part).map(|v| v.1)
                            .unwrap_or_else(|| morph_from_class(class, 0, 0, 0, 0));
                        let mut pmorph = derive_morph(part, class, pbase);
                        if i > 0 { pmorph |= SUB_MORPH_CONT; }
                        let pstyle_fig = pstyle | figura_lexical(part);
                        self.register_form(part.clone(), pid, pmorph, class, pstyle_fig);
                        let g = self.graph_for(pid, part);
                        let mut t = Token7::new(pid, pmorph).with_graph(g).with_style(pstyle_fig);
                        t.orth = orth;
                        t.phonetic = *self.phonetic_cache.entry(part.clone()).or_insert_with(|| fonetica_u8(part));
                        t.semantic = *self.semantic_cache.entry(part.clone()).or_insert_with(|| semantica_u16(part));
                        tokens.push(t);
                        word_list.push(if i == 0 { lower.clone() } else { String::new() });
                    }
                    continue;
                }
            }

            // Palavra nova: decompõe em prefixo + raiz + sufixo. Só aceita a
            // decomposição se a raiz for conhecida (inventário ou variante);
            // caso contrário, registra a palavra inteira como raiz opaca.
            let (_, split_root, _) = self.affixes.split(&lower);
            let (mut id, mut style, class, root) = self.resolve_root(&lower, &split_root);

            let base = self
                .lexicon
                .get(&root)
                .map(|v| v.1)
                .unwrap_or_else(|| morph_from_class(class, 0, 0, 0, 0));
            let mut morph = derive_morph(&lower, class, base);

            // Invariante de descompilação: `(id, morph)` aponta para uma única
            // forma. Se outra forma já ocupa esse par, esta palavra vira sua
            // própria raiz (separa "o"/"e", "do"/"de", "como"/"com",
            // "ele"/"ela", "gato"/"gata" colididos no mesmo morph etc.).
            let collides = self
                .forms
                .get(&id)
                .map(|v| v.iter().any(|(m, f)| *m == morph && f != &lower))
                .unwrap_or(false);
            if collides {
                let inf_e = inf_ending_of(&lower, &split_root, class);
                let (nid, nstyle) = self.register_root(&lower, class, inf_e);
                let base2 = self
                    .lexicon
                    .get(&lower)
                    .map(|v| v.1)
                    .unwrap_or_else(|| morph_from_class(class, 0, 0, 0, 0));
                id = nid;
                style = nstyle;
                morph = derive_morph(&lower, class, base2);
            }
            let style_with_figure = style | figura_lexical(&lower);
            self.register_form(lower.clone(), id, morph, class, style_with_figure);

            let g = self.graph_for(id, &lower);
            let mut t = Token7::new(id, morph)
                .with_graph(g)
                .with_style(style_with_figure);
            t.orth = orth;
            let ph = *self.phonetic_cache.entry(lower.clone()).or_insert_with(|| fonetica_u8(&lower));
            let se = *self.semantic_cache.entry(lower.clone()).or_insert_with(|| semantica_u16(&lower));
            t.phonetic = ph;
            t.semantic = se;
            tokens.push(t);
            word_list.push(lower.clone());
        }
        // Detecção contextual de antítese: antônimos na mesma janela
        // (até 6 tokens) recebem o bit FIGURA_ANTITESE no `style`.
        for i in 0..tokens.len() {
            for j in i + 1..(i + 7).min(tokens.len()) {
                let a = &word_list[i];
                let b = &word_list[j];
                if a.is_empty() || b.is_empty() { continue; }
                let antonym = relacoes_de(a)
                    .iter()
                    .any(|(w, r)| *r == Relacao::Antonimo && w == b);
                if antonym {
                    tokens[i].style |= FIGURA_ANTITESE;
                    tokens[j].style |= FIGURA_ANTITESE;
                }
            }
        }
        tokens
    }

    pub fn decompile(&self, tokens: &[Token7]) -> String {
        let mut out = String::new();
        for t in tokens {
            if t.morph_class() == CLASS_PONTUACAO {
                let ch = match t.punct {
                    1 => ".", 2 => ",", 3 => ";", 4 => ":", 5 => "—", 6 => "...",
                    7 => "?", 8 => "!", _ => "",
                };
                if t.punct == 5 {
                    // O travessão é separado por espaços: "lá — mais".
                    if !out.is_empty() && !out.ends_with(' ') { out.push(' '); }
                }
                if !ch.is_empty() {
                    out.push_str(ch);
                } else if t.lex != 0 {
                    out.push_str(&self.surface(t.lex, t.morph));
                }
            } else {
                // Continuação de sublema gruda na palavra anterior, sem espaço.
                if !t.is_continuation() && !out.is_empty() && !out.ends_with(' ') { out.push(' '); }
                out.push_str(&apply_orth(&self.surface(t.lex, t.morph), t.orth));
            }
        }
        out
    }

    /// Forma de superfície a partir de `(lex, morph)`, de forma determinística.
    fn surface(&self, id: u32, morph: u16) -> String {
        if let Some(v) = self.forms.get(&id) {
            if let Some((_, f)) = v.iter().find(|(m, _)| *m == morph) {
                return f.clone();
            }
            let mask = M_CLASS | M_GENDER | M_NUMBER | M_TENSE | M_PERSON;
            if let Some((_, f)) = v.iter().find(|(m, _)| (*m & mask) == (morph & mask)) {
                return f.clone();
            }
        }
        let lemma = self
            .lemma
            .get(&id)
            .cloned()
            .or_else(|| self.roots.get(id as usize).cloned())
            .unwrap_or_default();
        if lemma.is_empty() {
            return format!("[{id}]");
        }
        let inf_ending = self.verb_inf_ending.get(&id).map(|s| s.as_str());
        inflect(&lemma, morph, inf_ending)
    }

    fn tokenize(&self, text: &str) -> Vec<String> {
        // `mem::take` em vez de `clone` + `clear`: um realloc a menos por token.
        let mut words = Vec::with_capacity(text.len() / 6 + 1);
        let mut current = String::new();
        let mut chars = text.chars().peekable();
        while let Some(ch) = chars.next() {
            // `'` é separador (Fase 1), não parte do token: "sha'are" vira
            // "sha" + "'" + "are" em vez de um léxico próprio.
            // Dígitos agrupam ("2010" é um token): com só `is_alphabetic`
            // cada dígito virava um token e números nunca entravam no
            // léxico (37/1000 top-1000 ausentes em `lexicon.all`).
            if ch.is_alphanumeric() {
                current.push(ch);
            } else if ch == '-' && !current.is_empty()
                && chars.peek().is_some_and(|c| c.is_alphanumeric())
            {
                // Palavras grafadas com hífen ("guarda-chuva", "e-mail",
                // "levantou-se") formam um único token.
                current.push(ch);
            } else {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
                if !ch.is_whitespace() {
                    words.push(ch.to_string());
                }
            }
        }
        if !current.is_empty() { words.push(current); }
        words
    }

    pub fn save_state(&self, path: &str) -> std::io::Result<()> {
        let mut data = Vec::new();
        data.extend_from_slice(&self.next_id.to_le_bytes());
        let n_roots = self.roots.len() as u32;
        data.extend_from_slice(&n_roots.to_le_bytes());
        for root in &self.roots {
            let bytes = root.as_bytes();
            data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(bytes);
        }
        let n_lex = self.lexicon.len() as u32;
        data.extend_from_slice(&n_lex.to_le_bytes());
        for (form, &(id, morph, class, style)) in &self.lexicon {
            let bytes = form.as_bytes();
            data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(bytes);
            data.extend_from_slice(&id.to_le_bytes());
            data.extend_from_slice(&morph.to_le_bytes());
            data.extend_from_slice(&class.to_le_bytes());
            data.extend_from_slice(&style.to_le_bytes());
        }
        // graph
        let n_graph = self.graph.len() as u32;
        data.extend_from_slice(&n_graph.to_le_bytes());
        for (&k, &v) in &self.graph {
            data.extend_from_slice(&k.to_le_bytes());
            data.extend_from_slice(&v.to_le_bytes());
        }
        // verb_inf_ending (appended at end: files without it still load)
        let n_inf = self.verb_inf_ending.len() as u32;
        data.extend_from_slice(&n_inf.to_le_bytes());
        for (&k, v) in &self.verb_inf_ending {
            let bytes = v.as_bytes();
            data.extend_from_slice(&k.to_le_bytes());
            data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(bytes);
        }
        // phonetic/semantic cache (appended last: files without it still load;
        // values are deterministic from the form, so absence just recomputes).
        let n_ph = self.phonetic_cache.len() as u32;
        data.extend_from_slice(&n_ph.to_le_bytes());
        let mut ph_keys: Vec<&String> = self.phonetic_cache.keys().collect();
        ph_keys.sort();
        for form in ph_keys {
            let v = self.phonetic_cache[form];
            let bytes = form.as_bytes();
            data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(bytes);
            data.extend_from_slice(&v.to_le_bytes());
        }
        let n_se = self.semantic_cache.len() as u32;
        data.extend_from_slice(&n_se.to_le_bytes());
        let mut se_keys: Vec<&String> = self.semantic_cache.keys().collect();
        se_keys.sort();
        for form in se_keys {
            let v = self.semantic_cache[form];
            let bytes = form.as_bytes();
            data.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(bytes);
            data.extend_from_slice(&v.to_le_bytes());
        }
        fs::write(path, &data)
    }

    pub fn load_state(&mut self, path: &str) -> std::io::Result<()> {
        let data = fs::read(path)?;
        let mut off = 0;
        self.next_id = u32::from_le_bytes(data[off..off+4].try_into().unwrap());
        off += 4;
        let n_roots = u32::from_le_bytes(data[off..off+4].try_into().unwrap()) as usize;
        off += 4;
        self.roots.clear();
        for _ in 0..n_roots {
            let len = u32::from_le_bytes(data[off..off+4].try_into().unwrap()) as usize;
            off += 4;
            let s = String::from_utf8(data[off..off+len].to_vec()).unwrap_or_default();
            off += len;
            self.roots.push(s);
        }
        let n_lex = u32::from_le_bytes(data[off..off+4].try_into().unwrap()) as usize;
        off += 4;
        self.lexicon.clear();
        for _ in 0..n_lex {
            let len = u32::from_le_bytes(data[off..off+4].try_into().unwrap()) as usize;
            off += 4;
            let form = String::from_utf8(data[off..off+len].to_vec()).unwrap_or_default();
            off += len;
            let id = u32::from_le_bytes(data[off..off+4].try_into().unwrap());
            off += 4;
            let morph = u16::from_le_bytes(data[off..off+2].try_into().unwrap());
            off += 2;
            let class = u8::from_le_bytes(data[off..off+1].try_into().unwrap());
            off += 1;
            let style = if off + 2 <= data.len() {
                u16::from_le_bytes(data[off..off+2].try_into().unwrap_or([0;2]))
            } else { 0 };
            off += 2;
            self.lexicon.insert(form, (id, morph, class, style));
        }
        // graph
        self.graph.clear();
        if off + 4 <= data.len() {
            let n_graph = u32::from_le_bytes(data[off..off+4].try_into().unwrap_or([0;4])) as usize;
            off += 4;
            for _ in 0..n_graph {
                if off + 8 > data.len() { break; }
                let k = u32::from_le_bytes(data[off..off+4].try_into().unwrap()); off += 4;
                let v = u32::from_le_bytes(data[off..off+4].try_into().unwrap()); off += 4;
                self.graph.insert(k, v);
            }
        }
        // verb_inf_ending (present only in newer files)
        self.verb_inf_ending.clear();
        if off + 4 <= data.len() {
            let n_inf = u32::from_le_bytes(data[off..off + 4].try_into().unwrap_or([0; 4])) as usize;
            off += 4;
            for _ in 0..n_inf {
                if off + 8 > data.len() { break; }
                let k = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()); off += 4;
                let len = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize;
                off += 4;
                let v = String::from_utf8(data[off..off + len].to_vec()).unwrap_or_default();
                off += len;
                self.verb_inf_ending.insert(k, v);
            }
        }
        // phonetic_cache (optional trailing block)
        self.phonetic_cache.clear();
        if off + 4 <= data.len() {
            let n_ph = u32::from_le_bytes(data[off..off + 4].try_into().unwrap_or([0; 4])) as usize;
            off += 4;
            for _ in 0..n_ph {
                if off + 5 > data.len() { break; }
                let len = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize;
                off += 4;
                let form = String::from_utf8(data.get(off..off + len).unwrap_or(&[]).to_vec()).unwrap_or_default();
                off += len;
                let v = u8::from_le_bytes(data[off..off + 1].try_into().unwrap_or([0]));
                off += 1;
                if !form.is_empty() { self.phonetic_cache.insert(form, v); }
            }
        }
        // semantic_cache (optional trailing block)
        self.semantic_cache.clear();
        if off + 4 <= data.len() {
            let n_se = u32::from_le_bytes(data[off..off + 4].try_into().unwrap_or([0; 4])) as usize;
            off += 4;
            for _ in 0..n_se {
                if off + 6 > data.len() { break; }
                let len = u32::from_le_bytes(data[off..off + 4].try_into().unwrap()) as usize;
                off += 4;
                let form = String::from_utf8(data.get(off..off + len).unwrap_or(&[]).to_vec()).unwrap_or_default();
                off += len;
                let v = u16::from_le_bytes(data[off..off + 2].try_into().unwrap_or([0; 2]));
                off += 2;
                if !form.is_empty() { self.semantic_cache.insert(form, v); }
            }
        }
        self.rebuild_indexes();
        Ok(())
    }

    /// Constrói assinaturas semânticas via random indexing.
    /// Cada lex ganha um u32 onde bits similares = contextos similares.
    pub fn build_graph(&mut self, tokens: &[Token7], window: usize) {
        let mut rng = fastrand::Rng::with_seed(42);
        let mut base: HashMap<u32, u32> = HashMap::new();
        for t in tokens {
            base.entry(t.lex).or_insert_with(|| rng.u32(..));
        }
        let mut sig: HashMap<u32, u32> = base.clone();
        for i in 0..tokens.len() {
            let lex = tokens[i].lex;
            if lex == 0 { continue; }
            let start = if i > window { i - window } else { 0 };
            let end = (i + window + 1).min(tokens.len());
            for j in start..end {
                if i == j { continue; }
                let ctx = tokens[j].lex;
                if ctx == 0 { continue; }
                let offset = if j < i { (i - j) as u32 } else { (j - i) as u32 };
                if let Some(g) = sig.get_mut(&lex) {
                    if let Some(&b) = base.get(&ctx) {
                        *g ^= b.rotate_left(offset);
                    }
                }
            }
        }
        // Cobertura morfológica para o que não apareceu nos tokens.
        for (form, &(id, _, _, _)) in &self.lexicon {
            if id == 0 { continue; }
            let e = self.affixes.word_embedding(form);
            sig.entry(id).or_insert(e);
        }
        self.graph = sig;
    }
}

/// Inflexão a partir da classe e da forma, preservando o que já se sabe da
/// raiz (gênero de substantivos, por exemplo).
/// Gênero provável pela vogal final, ignorando o `s` de plural.
/// Sem vogal final reconhecível, preserva o gênero já conhecido da raiz.
fn gender_from_form(word: &str, base_gender: bool) -> bool {
    let singular = if word.len() > 1 && word.ends_with('s') {
        &word[..word.len() - 1]
    } else {
        word
    };
    if singular.ends_with('a') {
        true
    } else if singular.ends_with('o') {
        false
    } else {
        base_gender
    }
}

fn derive_morph(word: &str, class: u8, base: u16) -> u16 {
    let base_gender = base & M_GENDER != 0;
    let morph = match class {
        CLASS_VERBO => {
            let (tense, person, number) = verb_features(word);
            morph_from_class(class, 0, number, person, tense)
        }
        CLASS_SUBSTANTIVO | CLASS_ADJETIVO | CLASS_ARTIGO | CLASS_PREPOSICAO => {
            let number = if word.ends_with('s') { 1 } else { 0 };
            let gender = gender_from_form(word, base_gender);
            morph_from_class(class, gender as u8, number, 0, 0)
        }
        _ => {
            let number = if word.ends_with('s') { 1 } else { 0 };
            let gender = gender_from_form(word, base_gender);
            morph_from_class(class, gender as u8, number, 0, 0)
        }
    };
    morph_with_subtype(morph, subtype_of(word, class))
}

// Keep old constants for backward compat — they map to new values
pub const POS_ARTIGO: u8 = CLASS_ARTIGO;
pub const POS_SUBSTANTIVO: u8 = CLASS_SUBSTANTIVO;
pub const POS_ADJETIVO: u8 = CLASS_ADJETIVO;
pub const POS_VERBO: u8 = CLASS_VERBO;
pub const POS_ADVERBIO: u8 = CLASS_OUTRO;
pub const POS_PREPOSICAO: u8 = CLASS_PREPOSICAO;
pub const POS_PRONOME: u8 = CLASS_OUTRO;
pub const POS_CONJUNCAO: u8 = CLASS_OUTRO;
pub const POS_PONTUACAO: u8 = CLASS_PONTUACAO;
pub const SYN_NUC: u8 = SYN_ROOT;
pub const SYN_S: u8 = SYN_SUJEITO;

#[cfg(test)]
mod subword_tests {
    use super::*;

    /// Palavra opaca decomponível (prefixo/sufixo conhecidos) com
    /// `AMADEUS_SUBWORD=1` vira k>1 tokens, com continuação colada no
    /// decompile; sem a flag, vira um único token opaco.
    #[test]
    fn opaca_decomponivel_vira_k_tokens_e_regruda() {
        // "internacionalização" = "inter" + "nacional" + "ização"-ish:
        // prefixo conhecido e sufixo conhecido, raiz opaca.
        let texto = "a internacionalização é grande";
        let mut c = Compiler::new("underworld");
        c.subword_fallback = true;
        let toks = c.compile(texto);
        let n_maioria = toks.len();
        let n_cont = toks.iter().filter(|t| t.is_continuation()).count();
        assert!(n_cont >= 1, "sem continuação: {:?}", toks.iter().map(|t| t.lex).collect::<Vec<_>>());
        let out = c.decompile(&toks);
        assert!(out.contains("internacionalização"), "não regrudou: {out}");

        let mut c2 = Compiler::new("underworld");
        c2.subword_fallback = false;
        let toks2 = c2.compile(texto);
        assert!(toks2.len() < n_maioria, "fallback desligado não reduz tokens");
        assert!(toks2.iter().all(|t| !t.is_continuation()));
    }
}
