use crate::amadeus_m::token7::{
    Token7, CLASS_SUBSTANTIVO, CLASS_VERBO, CLASS_ADJETIVO, CLASS_ARTIGO,
    CLASS_PREPOSICAO, CLASS_PONTUACAO,
    SUBTYPE_PRONOME, SUBTYPE_NUMERAL, SUBTYPE_ADVERBIO, SUBTYPE_CONJUNCAO,
    SUBTYPE_INTERJEICAO, SUBTYPE_CRASE,
    SYN_ROOT, SYN_SUJEITO, SYN_OD, SYN_OI, SYN_ADV, SYN_ADN, SYN_PREP, SYN_PRED,
    SYN_PRON, SYN_CONJ, SYN_VOCATIVO, SYN_CRASE, SYN_COMPLEMENTO_NOMINAL,
    SYN_APOSTO, SYN_AGENTE_PASSIVA, SYN_CLITICO,
};

pub fn assign_dependencies(tokens: &[Token7]) -> Vec<Token7> {
    if tokens.is_empty() { return Vec::new(); }

    let mut out: Vec<Token7> = tokens.to_vec();
    let len = out.len();

    let root_idx = find_root(&out);

    for i in 0..len {
        if i == root_idx {
            out[i].syn_off = 0;
            out[i].syn_func = SYN_ROOT;
            continue;
        }
        let cls = out[i].morph_class();
        match cls {
            CLASS_SUBSTANTIVO => assign_noun(&mut out, i, root_idx),
            CLASS_VERBO => assign_verb(&mut out, i, root_idx),
            CLASS_ADJETIVO => assign_adj(&mut out, i, root_idx),
            CLASS_ARTIGO => assign_art(&mut out, i, root_idx),
            CLASS_PREPOSICAO => assign_prep(&mut out, i, root_idx),
            CLASS_PONTUACAO => { out[i].syn_off = 0; out[i].syn_func = 0; }
            _ => assign_other(&mut out, i, root_idx),
        }
    }

    out
}

fn find_root(tokens: &[Token7]) -> usize {
    for (i, t) in tokens.iter().enumerate() {
        if t.morph_class() == CLASS_VERBO { return i; }
    }
    0
}

fn nearest_head(tokens: &[Token7], from: usize, target_class: u8) -> Option<i16> {
    let mut best: Option<(i16, i16)> = None;
    for (j, t) in tokens.iter().enumerate() {
        if t.morph_class() == target_class && j != from {
            let dist = (j as i32 - from as i32) as i16;
            let abs = dist.wrapping_abs();
            if best.map_or(true, |(_, b)| abs < b) {
                best = Some((dist, abs));
            }
        }
    }
    best.map(|(d, _)| d)
}

fn assign_noun(out: &mut [Token7], i: usize, root_idx: usize) {
    // Aposto: substantivo imediatamente após vírgula, emendado a outro.
    if is_appositive(out, i) {
        out[i].syn_off = (i as i32 - root_idx as i32) as i16;
        out[i].syn_func = SYN_APOSTO;
        return;
    }

    let has_prep = i > 0 && out[i-1].morph_class() == CLASS_PREPOSICAO;

    // Agente da passiva: padrão "Verbo (particípio) + por + substantivo"
    // ("foi escrito por Maria"). Heurística estrutural — preposição após
    // verbo, sem acesso à grafia "por" nesta camada.
    if has_prep && i >= 2 && out[i-2].morph_class() == CLASS_VERBO {
        out[i].syn_off = (i as i32 - root_idx as i32) as i16;
        out[i].syn_func = SYN_AGENTE_PASSIVA;
        return;
    }

    if i < root_idx {
        // Left of verb → likely subject
        out[i].syn_off = (i as i32 - root_idx as i32) as i16;
        out[i].syn_func = if has_prep { SYN_OI } else { SYN_SUJEITO };
    } else {
        // À direita: preposição sobre sujeito predicativo ou complemento de
        // um termo nominal anterior é complemento nominal.
        if has_prep && has_nominal_head(&out[..i]) {
            out[i].syn_off = (i as i32 - root_idx as i32) as i16;
            out[i].syn_func = SYN_COMPLEMENTO_NOMINAL;
        } else {
            out[i].syn_off = (i as i32 - root_idx as i32) as i16;
            out[i].syn_func = if has_prep { SYN_OI } else { SYN_OD };
        }
    }
}

fn is_appositive(out: &[Token7], i: usize) -> bool {
    // `Maria, a professora, chegou`: núcleo após vírgula, precedido por outro
    // substantivo/pronome e não separado por pontuação terminante.
    if i == 0 { return false; }
    if out[i - 1].morph_class() != CLASS_PONTUACAO || out[i - 1].punct != 2 {
        return false;
    }
    if i < 2 { return false; }
    let before = out[i - 2].morph_class();
    matches!(before, CLASS_SUBSTANTIVO | CLASS_ARTIGO)
}

fn has_nominal_head(tokens: &[Token7]) -> bool {
    // Há substantivo/pronome antes da preposição (possível núcleo do
    // complemento nominal).
    tokens.iter().any(|t| {
        t.morph_class() == CLASS_SUBSTANTIVO || t.morph_subtype() == SUBTYPE_PRONOME
    })
}

fn assign_verb(out: &mut [Token7], i: usize, root_idx: usize) {
    out[i].syn_off = (i as i32 - root_idx as i32) as i16;
    out[i].syn_func = SYN_PRED;
}

fn assign_adj(out: &mut [Token7], i: usize, _root_idx: usize) {
    // Adjunto adnominal: depends on nearest noun
    if let Some(dist) = nearest_head(out, i, CLASS_SUBSTANTIVO) {
        out[i].syn_off = dist;
        out[i].syn_func = SYN_ADN;
    } else if let Some(dist) = nearest_head(out, i, CLASS_VERBO) {
        out[i].syn_off = dist;
        out[i].syn_func = SYN_PRED;
    }
}

fn assign_art(out: &mut [Token7], i: usize, _root_idx: usize) {
    // Artigo depends on the next noun
    let mut head = i + 1;
    while head < out.len() && out[head].morph_class() != CLASS_SUBSTANTIVO {
        head += 1;
    }
    if head < out.len() {
        out[i].syn_off = (i as i32 - head as i32) as i16;
    } else {
        out[i].syn_off = 0;
    }
    out[i].syn_func = SYN_ADN;
}

fn assign_prep(out: &mut [Token7], i: usize, _root_idx: usize) {
    // Crase (= preposição `a` + artigo `a`) ganha função própria e ajuda a
    // distinguir "à noite" de uma simples regência.
    if out[i].morph_subtype() == SUBTYPE_CRASE {
        out[i].syn_off = (i as i32 - _root_idx as i32) as i16;
        out[i].syn_func = SYN_CRASE;
        return;
    }
    // Preposição depende do próximo substantivo
    let mut head = i + 1;
    while head < out.len() && out[head].morph_class() != CLASS_SUBSTANTIVO {
        head += 1;
    }
    if head < out.len() {
        out[i].syn_off = (i as i32 - head as i32) as i16;
    } else {
        out[i].syn_off = 0;
    }
    out[i].syn_func = SYN_PREP;
}

fn assign_other(out: &mut [Token7], i: usize, root_idx: usize) {
    // Subtipos das classes gramaticais colapsadas em CLASS_OUTRO.
    match out[i].morph_subtype() {
        SUBTYPE_PRONOME => {
            out[i].syn_off = (i as i32 - root_idx as i32) as i16;
            // Clítico: adjacente ao verbo raiz (próclise à esquerda,
            // ênclise à direita). A mesóclise fica marcada no subtipo
            // SUBTYPE_CLITICO do token verbal hifenizado.
            let adjacent = (i as i32 - root_idx as i32).abs() == 1;
            if adjacent && out[root_idx].morph_class() == CLASS_VERBO {
                out[i].syn_func = SYN_CLITICO;
            } else {
                out[i].syn_func = SYN_PRON;
            }
        }
        SUBTYPE_NUMERAL => {
            if let Some(dist) = nearest_head(out, i, CLASS_SUBSTANTIVO) {
                out[i].syn_off = dist;
                out[i].syn_func = SYN_ADN;
            } else if let Some(dist) = nearest_head(out, i, CLASS_VERBO) {
                out[i].syn_off = dist;
                out[i].syn_func = SYN_ADV;
            }
        }
        SUBTYPE_CONJUNCAO => {
            out[i].syn_off = (i as i32 - root_idx as i32) as i16;
            out[i].syn_func = SYN_CONJ;
        }
        SUBTYPE_INTERJEICAO => {
            out[i].syn_off = (i as i32 - root_idx as i32) as i16;
            out[i].syn_func = SYN_VOCATIVO;
        }
        SUBTYPE_ADVERBIO => {
            out[i].syn_off = (i as i32 - root_idx as i32) as i16;
            out[i].syn_func = SYN_ADV;
        }
        _ => {
            if let Some(dist) = nearest_head(out, i, CLASS_VERBO) {
                out[i].syn_off = dist;
                out[i].syn_func = SYN_ADV;
            } else {
                out[i].syn_off = (i as i32 - root_idx as i32) as i16;
                out[i].syn_func = SYN_ADV;
            }
        }
    }
}
