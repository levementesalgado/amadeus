//! Mede a cobertura do `Compiler` isolado, sem tocar nos binários de treino.
//!
//! Responde quatro perguntas:
//!   1. De onde vem a raiz de cada palavra nova (exata, variante, inventário,
//!      opaca) e quantos `lex` distintos sobram em relação às formas.
//!   2. O round-trip `texto → bits → texto` fecha, por classe e por tempo?
//!   3. Palavras da mesma família morfológica compartilham `lex`?
//!   4. O `graph` aproxima formas da mesma raiz? (distância de Hamming)
//!
//! Uso:
//!   mede_compiler [caminho.txt]
//!
//! Sem argumento, usa o corpus embutido. Uma linha do arquivo é uma sentença.

use std::collections::{HashMap, HashSet};
use std::fs;

use amadeus::amadeus_m::compiler::{Compiler, RootSource};
use amadeus::amadeus_m::token7::{
    CLASS_ADJETIVO, CLASS_ARTIGO, CLASS_OUTRO, CLASS_PONTUACAO, CLASS_PREPOSICAO,
    CLASS_SUBSTANTIVO, CLASS_VERBO, Token7,
};

const CORPUS: &str = "\
O gato preto dorme tranquilamente no tapete.
A gata branca corre pela casa.
Os gatos pequenos brincam no jardim.
As gatas bonitas dormem na sala.
O menino alto comprou um livro novo.
A menina alta comprou uma flor amarela.
Os estudantes aprenderam a lição com facilidade.
As professoras ensinavam matemática na escola.
Falar português exige prática todos os dias.
Viver em uma cidade grande pode ser difícil.
Eu falo português todos os dias.
Tu falas muito rápido quando estás nervoso.
Ele fala com os amigos no telefone.
Nós falamos sobre o trabalho durante o almoço.
Eles falaram da viagem ontem à noite.
Ela falava baixo para não acordar a criança.
Amanhã falaremos com o diretor da empresa.
Eu vivo em uma cidade grande e movimentada.
Ele vive com a família no campo.
Nós vivemos juntos há muitos anos.
Eles viveram uma história difícil.
Ela vivia sozinha antes do casamento.
O computador processa os dados rapidamente.
A compilação transforma texto em símbolos.
O compilador reconhece a raiz e os afixos.
A tokenização separa as palavras da frase.
A morfologia estuda a estrutura das palavras.
A semântica investiga o significado dos termos.
O hipercubo guarda os contextos de treino.
Os shards reduzem o consumo de memória.
A inteligência artificial aprende com exemplos.
Infelizmente o sistema ainda comete erros.
Felizmente a equipe encontrou uma solução simples.
A felicidade depende de pequenas coisas.
O trabalhador construiu uma casa nova.
As trabalhadoras receberam o pagamento.
O livro está sobre a mesa da biblioteca.
Sem liberdade não existe criação verdadeira.
A ciência busca explicações claras e precisas.
O pesquisador escreveu um artigo importante.
As crianças brincavam no parque quando começou a chover.
Nós teremos mais tempo no próximo ano.
Eles partirão cedo para evitar o trânsito.
Ela dizia que o mundo poderia ser melhor.
O amor e a paz são valores universais.
A tecnologia muda a forma como vivemos.
Os dados mostram uma melhora significativa.
As máquinas aprendem padrões complexos.
O modelo gera palavras coerentes e originais.
A memória do sistema permanece estável.
O processo completo dura poucos milissegundos.
Cada palavra carrega informação morfológica.";

fn tokenize(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_alphabetic() || ch == '\'' {
            current.push(ch);
        } else if ch == '-' && !current.is_empty()
            && chars.peek().is_some_and(|c| c.is_alphanumeric())
        {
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
    if !current.is_empty() {
        words.push(current);
    }
    words
}

/// Normalização para comparar texto: minúsculas, espaço simples e sem espaço
/// antes de pontuação.
fn norm(s: &str) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if ch.is_whitespace() {
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
        } else if ".,;:!?…".contains(ch) {
            while out.ends_with(' ') {
                out.pop();
            }
            out.push(ch);
        } else {
            out.push(ch);
        }
    }
    out.trim().to_lowercase()
}

fn class_name(c: u8) -> &'static str {
    match c {
        CLASS_SUBSTANTIVO => "SUBST",
        CLASS_VERBO => "VERBO",
        CLASS_ADJETIVO => "ADJ",
        CLASS_ARTIGO => "ART",
        CLASS_PREPOSICAO => "PREP",
        CLASS_PONTUACAO => "PONT",
        CLASS_OUTRO => "OUTRO",
        _ => "?",
    }
}

fn tense_name(t: u8) -> &'static str {
    match t {
        0 => "presente",
        1 => "imperfeito",
        2 => "futuro",
        3 => "pretérito",
        4 => "infinitivo",
        _ => "?",
    }
}

fn source_name(s: RootSource) -> &'static str {
    match s {
        RootSource::Exact => "exata",
        RootSource::Variant => "variante",
        RootSource::Inventory => "inventário",
        RootSource::Opaque => "opaca",
    }
}

fn pct(n: usize, d: usize) -> f64 {
    if d == 0 { 0.0 } else { 100.0 * n as f64 / d as f64 }
}

fn hamming(a: u32, b: u32) -> u32 {
    (a ^ b).count_ones()
}

fn stats(v: &[u32]) -> (f64, u32, u32) {
    if v.is_empty() {
        return (0.0, 0, 0);
    }
    let mean = v.iter().map(|&x| x as f64).sum::<f64>() / v.len() as f64;
    (mean, *v.iter().min().unwrap(), *v.iter().max().unwrap())
}

fn main() {
    let input = std::env::args().nth(1);
    let corpus = match &input {
        Some(path) => fs::read_to_string(path).unwrap_or_else(|e| {
            eprintln!("não consegui ler {path}: {e}");
            std::process::exit(1);
        }),
        None => CORPUS.to_string(),
    };
    let sentences: Vec<&str> = corpus
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();

    let mut c = Compiler::new("underworld");
    let lexico_inicial = c.lexicon.len();
    let raizes_iniciais = c.root_to_id.len();

    println!("╔══════════════════════════════════════════════════════════════╗");
    println!("║        COMPILER ISOLADO — COBERTURA E ROUND-TRIP             ║");
    println!("╚══════════════════════════════════════════════════════════════╝");
    println!();
    println!("corpus: {} sentenças", sentences.len());
    println!(
        "estado inicial: léxico={} formas | raízes={} | inventário: {} prefixos, {} sufixos, {} raízes",
        lexico_inicial,
        raizes_iniciais,
        c.affixes.prefix_to_id.len(),
        c.affixes.suffix_to_id.len(),
        c.affixes.root_to_id.len(),
    );

    // ── 1. Cobertura de raiz, por palavra distinta e por ocorrência ──────────
    let mut seen: HashSet<String> = HashSet::new();
    let mut occurrences: HashMap<String, usize> = HashMap::new();
    let mut source_of: HashMap<String, RootSource> = HashMap::new();
    let mut examples: HashMap<&'static str, Vec<(String, String)>> = HashMap::new();
    let mut word_lex: HashMap<String, u32> = HashMap::new();
    let mut total_words = 0usize;

    for sent in &sentences {
        for raw in tokenize(sent) {
            if !raw.chars().any(|ch| ch.is_alphabetic()) {
                continue;
            }
            total_words += 1;
            let lower = raw.to_lowercase();
            *occurrences.entry(lower.clone()).or_insert(0) += 1;
            if !seen.insert(lower.clone()) {
                continue;
            }
            let src = c.classify_root(&lower);
            source_of.insert(lower.clone(), src);
            let (prefix, root, suffix) = c.affixes.split(&lower);
            let decomposed = format!(
                "{}|{}|{}",
                prefix.as_deref().unwrap_or("∅"),
                root,
                suffix.as_deref().unwrap_or("∅")
            );
            examples
                .entry(source_name(src))
                .or_default()
                .push((lower.clone(), decomposed));

            let toks = c.compile(&lower);
            if let Some(t) = toks.first() {
                word_lex.insert(lower.clone(), t.lex);
            }
        }
    }

    let distinct_words = seen.len();
    let mut by_word: HashMap<&'static str, usize> = HashMap::new();
    let mut by_token: HashMap<&'static str, usize> = HashMap::new();
    for (w, src) in &source_of {
        *by_word.entry(source_name(*src)).or_insert(0) += 1;
        *by_token.entry(source_name(*src)).or_insert(0) += occurrences[w];
    }

    println!();
    println!("── 1. ORIGEM DA RAIZ ─────────────────────────────────────────");
    println!(
        "{:<12} {:>8} {:>8} {:>10} {:>10}",
        "origem", "palavras", "% pal.", "ocorr.", "% ocorr."
    );
    for name in ["exata", "variante", "inventário", "opaca"] {
        let w = *by_word.get(name).unwrap_or(&0);
        let t = *by_token.get(name).unwrap_or(&0);
        println!(
            "{:<12} {:>8} {:>7.1}% {:>10} {:>9.1}%",
            name,
            w,
            pct(w, distinct_words),
            t,
            pct(t, total_words)
        );
    }
    println!(
        "total: {} palavras distintas | {} ocorrências de palavra",
        distinct_words, total_words
    );

    for name in ["exata", "variante", "inventário", "opaca"] {
        if let Some(ex) = examples.get(name) {
            let amostra: Vec<String> = ex
                .iter()
                .take(8)
                .map(|(w, d)| format!("{w} [{d}]"))
                .collect();
            println!("  {name}: {}", amostra.join(", "));
        }
    }

    // ── 2. Identidade: formas vs raízes ─────────────────────────────────────
    let lex_distintos: HashSet<u32> = word_lex.values().copied().collect();
    let formas_registradas = c.lexicon.values().filter(|v| v.0 != 0).count();
    let raizes_registradas = c.root_to_id.len();
    let reducao = if distinct_words > 0 {
        100.0 * (1.0 - lex_distintos.len() as f64 / distinct_words as f64)
    } else {
        0.0
    };

    println!();
    println!("── 2. IDENTIDADE (lex = raiz) ────────────────────────────────");
    println!("palavras distintas ................ {}", distinct_words);
    println!("lex distintos usados .............. {}", lex_distintos.len());
    println!("redução de IDs (forma → raiz) ..... {:.1}%", reducao);
    println!("formas registradas no léxico ...... {}", formas_registradas);
    println!("raízes registradas ................ {}", raizes_registradas);
    println!(
        "formas por raiz ................... {:.2}",
        if raizes_registradas == 0 {
            0.0
        } else {
            formas_registradas as f64 / raizes_registradas as f64
        }
    );

    let mut por_classe: HashMap<u8, usize> = HashMap::new();
    for t in word_lex.values().filter_map(|id| c.lexicon.values().find(|v| v.0 == *id)) {
        *por_classe.entry(t.2).or_insert(0) += 1;
    }

    // ── 3. Round-trip ───────────────────────────────────────────────────────
    let mut cls_total: HashMap<u8, usize> = HashMap::new();
    let mut cls_fail: HashMap<u8, usize> = HashMap::new();
    let mut tense_total: HashMap<u8, usize> = HashMap::new();
    let mut tense_fail: HashMap<u8, usize> = HashMap::new();
    let mut falhas_token: Vec<String> = Vec::new();
    let mut falhas_sentenca: Vec<(String, String)> = Vec::new();
    let mut sentencas_ok = 0usize;
    let mut tokens_ok = 0usize;
    let mut tokens_alpha = 0usize;

    for sent in &sentences {
        let surfaces = tokenize(sent);
        let toks = c.compile(sent);
        let rebuilt = c.decompile(&toks);
        if norm(&rebuilt) == norm(sent) {
            sentencas_ok += 1;
        } else if falhas_sentenca.len() < 10 {
            falhas_sentenca.push((sent.to_string(), rebuilt.clone()));
        }

        for (raw, t) in surfaces.iter().zip(toks.iter()) {
            if !raw.chars().any(|ch| ch.is_alphabetic()) {
                continue;
            }
            tokens_alpha += 1;
            let cls = t.morph_class();
            *cls_total.entry(cls).or_insert(0) += 1;
            let tense = t.morph_tense();
            if cls == CLASS_VERBO {
                *tense_total.entry(tense).or_insert(0) += 1;
            }

            let back = c.decompile(&[Token7 { ..*t }]);
            let ok = norm(&back) == norm(raw);
            if ok {
                tokens_ok += 1;
            } else {
                *cls_fail.entry(cls).or_insert(0) += 1;
                if cls == CLASS_VERBO {
                    *tense_fail.entry(tense).or_insert(0) += 1;
                }
                if falhas_token.len() < 40 {
                    falhas_token.push(format!(
                        "{:<18} → {:<18} [{} {} lex={} morph=0x{:04X}]",
                        raw,
                        back,
                        class_name(cls),
                        tense_name(tense),
                        t.lex,
                        t.morph
                    ));
                }
            }
        }
    }

    println!();
    println!("── 3. ROUND-TRIP (compile → decompile) ───────────────────────");
    println!(
        "sentenças idênticas ............... {}/{} ({:.1}%)",
        sentencas_ok,
        sentences.len(),
        pct(sentencas_ok, sentences.len())
    );
    println!(
        "tokens idênticos .................. {}/{} ({:.1}%)",
        tokens_ok,
        tokens_alpha,
        pct(tokens_ok, tokens_alpha)
    );
    println!();
    println!("{:<10} {:>9} {:>8} {:>10}", "classe", "tokens", "falhas", "% ok");
    let mut classes: Vec<u8> = cls_total.keys().copied().collect();
    classes.sort();
    for cls in classes {
        let total = cls_total[&cls];
        let fail = *cls_fail.get(&cls).unwrap_or(&0);
        println!(
            "{:<10} {:>9} {:>8} {:>9.1}%",
            class_name(cls),
            total,
            fail,
            pct(total - fail, total)
        );
    }
    if !tense_total.is_empty() {
        println!();
        println!("{:<12} {:>9} {:>8} {:>10}", "tempo verbal", "tokens", "falhas", "% ok");
        let mut tenses: Vec<u8> = tense_total.keys().copied().collect();
        tenses.sort();
        for t in tenses {
            let total = tense_total[&t];
            let fail = *tense_fail.get(&t).unwrap_or(&0);
            println!(
                "{:<12} {:>9} {:>8} {:>9.1}%",
                tense_name(t),
                total,
                fail,
                pct(total - fail, total)
            );
        }
    }
    if !falhas_token.is_empty() {
        println!();
        println!("primeiras falhas de token:");
        for f in &falhas_token {
            println!("  {f}");
        }
    }
    if !falhas_sentenca.is_empty() {
        println!();
        println!("primeiras falhas de sentença:");
        for (orig, back) in &falhas_sentenca {
            println!("  - {orig}");
            println!("    {back}");
        }
    }

    // ── 4. Vizinhança morfológica ──────────────────────────────────────────
    println!();
    println!("── 4. VIZINHANÇA MORFOLÓGICA (graph / Hamming) ───────────────");

    let families: &[(&str, &[&str])] = &[
        ("casa", &["casa", "casas", "casinha", "casar", "casamento"]),
        ("gato", &["gato", "gata", "gatos", "gatas"]),
        ("bonito", &["bonito", "bonita", "bonitos", "bonitas"]),
        (
            "falar",
            &[
                "falar", "falo", "fala", "falamos", "falando", "falou", "falava", "falarei",
            ],
        ),
        (
            "viver",
            &[
                "viver", "vivo", "vive", "vivemos", "vivendo", "viveu", "vivia", "viverei",
            ],
        ),
        ("feliz", &["feliz", "felizes", "felizmente", "infeliz"]),
        (
            "claro",
            &["claro", "clara", "claros", "claras", "claramente", "esclarecer"],
        ),
        (
            "rápido",
            &["rápido", "rápida", "rápidos", "rápidas", "rapidamente"],
        ),
    ];

    let mut same_pairs_all: Vec<u32> = Vec::new();
    let mut diff_pairs_all: Vec<u32> = Vec::new();


    for (name, words) in families {
        let mut rows: Vec<(String, u32, u16, u32)> = Vec::new();
        for w in *words {
            let t = c.compile(w)[0];
            rows.push((w.to_string(), t.lex, t.morph, t.graph));
        }
        let lexes: HashSet<u32> = rows.iter().map(|r| r.1).collect();
        let mut same: Vec<u32> = Vec::new();
        let mut diff: Vec<u32> = Vec::new();
        for i in 0..rows.len() {
            for j in (i + 1)..rows.len() {
                let d = hamming(rows[i].3, rows[j].3);
                if rows[i].1 == rows[j].1 {
                    same.push(d);
                } else {
                    diff.push(d);
                }
            }
        }
        same_pairs_all.extend(&same);
        diff_pairs_all.extend(&diff);

        let (sm, smin, smax) = stats(&same);
        let (dm, dmin, dmax) = stats(&diff);
        println!();
        println!(
            "{}: {} raiz(es) para {} formas | mesma raiz: {} pares, Hamming {:.2} [{}..{}] | raízes diferentes: {} pares, Hamming {:.2} [{}..{}]",
            name,
            lexes.len(),
            rows.len(),
            same.len(),
            sm,
            smin,
            smax,
            diff.len(),
            dm,
            dmin,
            dmax
        );
        let mut groups: HashMap<u32, Vec<String>> = HashMap::new();
        for (w, lex, _, _) in &rows {
            groups.entry(*lex).or_default().push(w.clone());
        }
        let mut ids: Vec<u32> = groups.keys().copied().collect();
        ids.sort();
        for id in ids {
            println!("  lex {:>4}: {}", id, groups[&id].join(", "));
        }
    }

    // Pares do corpus inteiro: mesma raiz vs raízes diferentes.
    let mut graphs: Vec<(u32, u32)> = Vec::new();
    for (w, lex) in &word_lex {
        let t = c.compile(w)[0];
        graphs.push((*lex, t.graph));
    }
    let mut same_all: Vec<u32> = Vec::new();
    let mut diff_all: Vec<u32> = Vec::new();
    for i in 0..graphs.len() {
        for j in (i + 1)..graphs.len() {
            let d = hamming(graphs[i].1, graphs[j].1);
            if graphs[i].0 == graphs[j].0 {
                same_all.push(d);
            } else {
                diff_all.push(d);
            }
        }
    }
    let (sm, smin, smax) = stats(&same_all);
    let (dm, dmin, dmax) = stats(&diff_all);
    println!();
    println!("corpus inteiro ({} palavras com graph):", graphs.len());
    println!(
        "  mesma raiz ....... {} pares, Hamming médio {:.2} [{}..{}]",
        same_all.len(),
        sm,
        smin,
        smax
    );
    println!(
        "  raízes diferentes  {} pares, Hamming médio {:.2} [{}..{}]",
        diff_all.len(),
        dm,
        dmin,
        dmax
    );
    if !same_all.is_empty() && dm > 0.0 {
        println!("  separação ........ {:.2}x", dm / sm.max(0.001));
    }

    // Resumo final enxuto.
    println!();
    println!("── RESUMO ────────────────────────────────────────────────────");
    let conta = |name: &str| *by_word.get(name).unwrap_or(&0);
    println!(
        "raiz exata {:.1}% | variante {:.1}% | inventário {:.1}% | opaca {:.1}%",
        pct(conta("exata"), distinct_words),
        pct(conta("variante"), distinct_words),
        pct(conta("inventário"), distinct_words),
        pct(conta("opaca"), distinct_words),
    );
    println!(
        "lex/forma {}/{} ({:.1}% de redução) | round-trip tokens {:.1}% | sentenças {:.1}%",
        lex_distintos.len(),
        distinct_words,
        reducao,
        pct(tokens_ok, tokens_alpha),
        pct(sentencas_ok, sentences.len()),
    );
    let _ = por_classe;
}
