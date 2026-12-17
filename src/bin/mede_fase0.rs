//! Fase 0 — medir antes de mexer (PLANO_FASES.md).
//!
//! Mede qualidade em dados não vistos, sem alterar o gerador:
//! - split held-out **por artigo** (hash do nome do arquivo, determinístico)
//! - perplexidade por palavra de superfície: P(palavra) = P(lex) × P(morph|lex)
//! - baselines no mesmo held-out: interpolação linear ordem 1..3 (controle_ngram)
//!   e Kneser-Ney modificado 5-grama
//! - AMADEUS (HyperCube clause): PPL de lex e de palavra, com/sem cada dimensão
//!   de `pack8d` (ablação por desligar um bit da máscara)
//! - OOV / hapax de superfície e de lex; SNN top-1 vs classe majoritária em held-out
//! - fumaça: prompt dourado e top-1000 do corpus no léxico do GGUF
//!
//! ```bash
//! cargo run --release --bin mede_fase0 -- --max-train-tokens 500000
//! ```

use amadeus::amadeus_m::compiler::Compiler;
use amadeus::amadeus_m::corpus::is_ruido_numerico;
use amadeus::amadeus_m::hierarchical::compute_clause_depths;
use amadeus::amadeus_m::hypercube::{HyperCube, DIM_ALL, DIM_NAMES};
use amadeus::amadeus_m::syntax::assign_dependencies;
use amadeus::amadeus_m::token7::{Token7, CLASS_PONTUACAO};
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;
use std::time::Instant;

// ─── args───
struct Cfg {
    heldout_frac: f64,
    max_train_tokens: usize,
    ablate_tokens: usize,
    order: usize,
    no_ablate: bool,
    quick: bool,
}

fn arg_f64(nome: &str) -> Option<f64> {
    let args: Vec<String> = std::env::args().collect();
    let prefix = format!("{nome}=");
    for (i, a) in args.iter().enumerate() {
        if a == nome {
            return args.get(i + 1).and_then(|v| v.parse().ok());
        }
        if let Some(v) = a.strip_prefix(&prefix) {
            return v.parse().ok();
        }
    }
    None
}
fn arg_usize2(nome: &str) -> Option<usize> {
    let args: Vec<String> = std::env::args().collect();
    let prefix = format!("{nome}=");
    for (i, a) in args.iter().enumerate() {
        if a == nome {
            return args.get(i + 1).and_then(|v| v.parse().ok());
        }
        if let Some(v) = a.strip_prefix(&prefix) {
            return v.parse().ok();
        }
    }
    None
}
fn arg_flag(nome: &str) -> bool {
    std::env::args().any(|a| a == nome)
}
fn arg_str(nome: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    let prefix = format!("{nome}=");
    for (i, a) in args.iter().enumerate() {
        if a == nome {
            return args.get(i + 1).cloned();
        }
        if let Some(v) = a.strip_prefix(&prefix) {
            return Some(v.to_string());
        }
    }
    None
}

// ─── corpus helpers (mesma montagem de train_wikipedia) ───
fn strip_gutenberg(text: &str) -> String {
    for marker in ["*** START OF", "*** START OF THE PROJECT GUTENBERG"] {
        if let Some(i) = text.find(marker) {
            if let Some(j) = text[i..].find("***") {
                return text[i + j + 3..].to_string();
            }
        }
    }
    text.to_string()
}

fn is_portuguese(text: &str) -> bool {
    if text.is_empty() { return false; }
    let end = text.char_indices().nth(8000).map(|(i, _)| i).unwrap_or(text.len());
    let s = &text[..end];
    let low = s.to_lowercase();
    let n = s.split_whitespace().count().max(1) as f32;
    let pct = |arr: &[&str]| arr.iter().map(|w| low.matches(w).count()).sum::<usize>() as f32 / n;
    const PT_UNI: &[&str] = &[" não ", " uma ", " dos ", " das ", " pelo ", " pela ",
        " também ", " então ", " depois ", " porque ", " quando ", " muito ",
        " era ", " ela ", " seu ", " seus "];
    const FR: &[&str] = &[" le ", " la ", " les ", " des ", " est ", " une ", " dans ",
        " que ", " pour ", " qui ", " sur ", " avec ", " pas ", " plus ", " son ",
        " ses ", " cette ", " elle ", " nous ", " vous ", " mais ", " tout ",
        " bien ", " aux ", " ont ", " ete ", " tres "];
    const IT: &[&str] = &[" il ", " lo ", " gli ", " di ", " che ", " per ", " non ",
        " una ", " con ", " sono ", " questo ", " della ", " nel ", " alla ", " si ",
        " ma ", " come ", " piu ", " anche ", " degli ", " essere "];
    const EN: &[&str] = &[" the ", " of ", " and ", " to ", " in ", " is ", " that ",
        " it ", " for ", " with ", " as ", " was ", " on ", " be ", " at ", " by ",
        " this ", " have ", " from ", " or ", " an ", " they ", " which "];
    const PT_STOP: &[&str] = &[" de ", " que ", " e ", " a ", " o ", " os ", " as ",
        " um ", " uma ", " para ", " com ", " não ", " se ", " na ", " no ", " por ",
        " mas ", " foi ", " do ", " da ", " dos ", " das "];
    let unic = PT_UNI.iter().map(|w| low.matches(w).count()).sum::<usize>();
    if (pct(FR) > 0.03 || pct(IT) > 0.03 || pct(EN) > 0.05) && unic < 20 { return false; }
    unic >= 20 || (pct(PT_STOP) > 0.02
        && s.chars().filter(|c| "ãõáéíóúâêôçà".contains(*c)).count() as f32 / s.len() as f32 > 0.0015)
}

fn article_hash(name: &str, seed: u64) -> u64 {
    // Determinístico por nome: DefaultHasher é salted por processo em versões
    // antigas, mas SipHash com chaves fixas? Para reprodutibilidade entre
    // execuções, usar hash simples de FNV-1a sobre (seed, name).
    let mut h: u64 = 1469598103934665603 ^ seed;
    for b in name.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

fn sentences_of(text: &str) -> Vec<&str> {
    text.split(|c| c == '.' || c == '!' || c == '?')
        .filter(|s| s.trim().len() > 10)
        .collect()
}

fn surface_word(raw: &str) -> String {
    raw.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()
}

// ─── baseline linear (controle_ngram) ───
struct NGramLinear {
    tabela: Vec<HashMap<Vec<u32>, HashMap<u32, f64>>>,
    unigram: HashMap<u32, f64>,
    total: f64,
    lambda: Vec<f64>,
}
impl NGramLinear {
    fn new(ordem: usize) -> Self {
        let mut lambda = vec![0.0; ordem];
        let mut acc = 0.0;
        for (i, l) in lambda.iter_mut().enumerate() {
            *l = 1.0 / (i as f64 + 2.0);
            acc += *l;
        }
        for l in lambda.iter_mut() { *l /= acc; }
        Self { tabela: (0..ordem).map(|_| HashMap::new()).collect(), unigram: HashMap::new(), total: 0.0, lambda }
    }
    fn treinar(&mut self, seqs: &[Vec<u32>]) {
        for seq in seqs {
            for &t in seq { *self.unigram.entry(t).or_insert(0.0) += 1.0; self.total += 1.0; }
            for i in 1..seq.len() {
                for n in 1..=self.lambda.len() {
                    if i < n { break; }
                    let ctx = &seq[i - n..i];
                    *self.tabela[n - 1].entry(ctx.to_vec()).or_default().entry(seq[i]).or_insert(0.0) += 1.0;
                }
            }
        }
    }
    fn p(&self, ctx: &[u32], alvo: u32) -> f64 {
        let mut p = self.lambda.last().copied().unwrap_or(1.0) * self.unigram.get(&alvo).copied().unwrap_or(0.0) / self.total.max(1.0);
        for n in (1..self.lambda.len()).rev() {
            if ctx.len() < n { continue; }
            let c = &ctx[ctx.len() - n..];
            if let Some(cnts) = self.tabela[n - 1].get(c) {
                let tot: f64 = cnts.values().sum();
                if let Some(&cnt) = cnts.get(&alvo) {
                    p = self.lambda[n - 1] * (cnt / tot) + (1.0 - self.lambda[n - 1]) * p;
                } else {
                    p = (1.0 - self.lambda[n - 1]) * p;
                }
            }
        }
        p.max(1e-12)
    }
    fn perplexidade(&self, seqs: &[Vec<u32>]) -> (f64, usize) {
        let mut ll = 0.0; let mut n = 0;
        for seq in seqs {
            for i in 1..seq.len() { ll += self.p(&seq[..i], seq[i]).ln(); n += 1; }
        }
        if n == 0 { return (f64::INFINITY, 0); }
        ((-ll / n as f64).exp(), n)
    }
    fn perplexidade_iv(&self, seqs: &[Vec<u32>]) -> (f64, usize) {
        // Só alvos in-vocab (id != 0 = <unk>): comparação justa entre modelos
        let mut ll = 0.0; let mut n = 0;
        for seq in seqs {
            for i in 1..seq.len() {
                let tgt = seq[i];
                if tgt == 0 { continue; }
                ll += self.p(&seq[..i], tgt).ln(); n += 1;
            }
        }
        if n == 0 { return (f64::INFINITY, 0); }
        ((-ll / n as f64).exp(), n)
    }
}

// ─── Kneser-Ney modificado 5-grama ───
struct KN5 {
    // tabelas[n-1][ctx (n-1 tokens)][ alvo ] = contagem
    tabela: Vec<HashMap<Vec<u32>, HashMap<u32, f64>>>,
    unigram: HashMap<u32, f64>,
    total: f64,
    // contínuo: contexto é o da esquerda. N1+(• w •) = nº de contextos distintos
    cont: HashMap<u32, f64>, // por alvo
    cont_total: f64,
    discount: f64,
}
impl KN5 {
    fn new(ordem: usize) -> Self {
        Self {
            tabela: (0..ordem).map(|_| HashMap::new()).collect(),
            unigram: HashMap::new(),
            total: 0.0,
            cont: HashMap::new(),
            cont_total: 0.0,
            discount: 0.75,
        }
    }
    fn treinar(&mut self, seqs: &[Vec<u32>]) {
        for seq in seqs {
            for &t in seq { *self.unigram.entry(t).or_insert(0.0) += 1.0; self.total += 1.0; }
            for i in 1..seq.len() {
                let target = seq[i];
                for n in 1..=self.tabela.len() {
                    // n = ordem (1..5); ctx = seq[i-(n-1)..i]
                    let ctx_len = n - 1;
                    if i < ctx_len { continue; }
                    let ctx = seq[i - ctx_len..i].to_vec();
                    *self.tabela[n - 1].entry(ctx).or_default().entry(target).or_insert(0.0) += 1.0;
                }
                // contador contínuo: contextos distintos unitários à esquerda (bigrams)
                // N1+(•w•) conta nº de palavras distintas que precedem w.
                // Aqui: cada par (prev, target) conta 1 uma vez por tipo.
                // Construído sob demanda via HashSet por alvo.
            }
        }
        // contagem contínua: nº de tipos de predecessor distinto por alvo
        let mut seen: HashMap<u32, HashSet<u32>> = HashMap::new();
        for seq in seqs {
            for w in seq.windows(2) {
                seen.entry(w[1]).or_default().insert(w[0]);
            }
        }
        for (w, set) in seen {
            self.cont.insert(w, set.len() as f64);
        }
        self.cont_total = self.cont.values().sum();
        if self.cont_total <= 0.0 { self.cont_total = 1.0; }
    }
    fn p_unigram_cont(&self, alvo: u32) -> f64 {
        let c = self.cont.get(&alvo).copied().unwrap_or(0.0);
        (c / self.cont_total).max(1e-12)
    }
    fn p(&self, hist: &[u32], alvo: u32) -> f64 {
        // ordem máxima 5 => contexto até 4
        self.p_rec(hist, alvo, 5)
    }
    fn p_rec(&self, hist: &[u32], alvo: u32, order: usize) -> f64 {
        if order == 0 || hist.is_empty() {
            return self.p_unigram_cont(alvo);
        }
        let ctx_len = order - 1;
        if hist.len() < ctx_len {
            return self.p_rec(hist, alvo, order - 1);
        }
        let ctx = &hist[hist.len() - ctx_len..];
        let table = &self.tabela[order - 1];
        if let Some(cnts) = table.get(ctx) {
            let tot: f64 = cnts.values().sum();
            if tot <= 0.0 { return self.p_rec(hist, alvo, order - 1); }
            let c = cnts.get(&alvo).copied().unwrap_or(0.0);
            let n1 = cnts.len() as f64;
            let disc = c.max(0.0) - self.discount;
            let discounted = if disc > 0.0 { disc / tot } else { 0.0 };
            let lambda = self.discount * n1 / tot;
            let backoff = self.p_rec(hist, alvo, order - 1);
            let p = discounted + lambda * backoff;
            return p.max(1e-12);
        }
        self.p_rec(hist, alvo, order - 1)
    }
    fn perplexidade(&self, seqs: &[Vec<u32>]) -> (f64, usize) {
        let mut ll = 0.0; let mut n = 0;
        for seq in seqs {
            for i in 1..seq.len() { ll += self.p(&seq[..i], seq[i]).ln(); n += 1; }
        }
        if n == 0 { return (f64::INFINITY, 0); }
        ((-ll / n as f64).exp(), n)
    }
    fn perplexidade_iv(&self, seqs: &[Vec<u32>]) -> (f64, usize) {
        let mut ll = 0.0; let mut n = 0;
        for seq in seqs {
            for i in 1..seq.len() {
                let tgt = seq[i];
                if tgt == 0 { continue; }
                ll += self.p(&seq[..i], tgt).ln(); n += 1;
            }
        }
        if n == 0 { return (f64::INFINITY, 0); }
        ((-ll / n as f64).exp(), n)
    }
}

fn train_hypercube_precomputed(seqs: &[(Vec<Token7>, Vec<u8>)], order: usize, dim_mask: u32) -> HyperCube {
    let mut hc = HyperCube::new(order).with_dim_mask(dim_mask);
    for (toks, depths) in seqs { hc.train(toks, depths); }
    hc
}

fn eval_amadeus_precomputed(hc: &mut HyperCube, held: &[(Vec<Token7>, Vec<u8>)]) -> (f64, usize, f64) {
    if std::env::var("AMADEUS_KN_CONT").is_ok_and(|v| v == "1") { hc.compute_continuation(); }
    if std::env::var("AMADEUS_KN_MOD").is_ok_and(|v| v == "1") { hc.compute_kn_discounts(); }
    let mut ll = 0.0; let mut n = 0;
    for (toks, depths) in held {
        let (l, c) = hc.seq_logprob(toks, depths);
        ll += l; n += c;
    }
    let ppl = if n == 0 { f64::INFINITY } else { (-ll / n as f64).exp() };
    (ppl, n, ll)
}

fn eval_amadeus_iv(hc: &mut HyperCube, held: &[(Vec<Token7>, Vec<u8>)], train_lex_set: &HashSet<u32>) -> (f64, usize) {
    if std::env::var("AMADEUS_KN_CONT").is_ok_and(|v| v == "1") { hc.compute_continuation(); }
    if std::env::var("AMADEUS_KN_MOD").is_ok_and(|v| v == "1") { hc.compute_kn_discounts(); }
    let sum_uni = hc.unigram_sum();
    let mut ll = 0.0; let mut n = 0;
    for (toks, depths) in held {
        for i in 1..toks.len() {
            let lex = toks[i].lex;
            if !train_lex_set.contains(&lex) { continue; }
            let p = hc.prob_lex_fast_with_sum(&toks[..i], &depths[..i], lex, sum_uni).max(1e-12);
            ll += p.ln(); n += 1;
        }
    }
    let ppl = if n == 0 { f64::INFINITY } else { (-ll / n as f64).exp() };
    (ppl, n)
}

/// PPL_IV por palavra reconstruída (Fase 6, item 2): mesma
/// `prob_lex_fast_with_sum`, mas o denominador é nº de palavras (token
/// não-continuação, não-pontuação), não nº de tokens. É a comparação
/// justa entre tokenizações 1:1 e com subpalavra (k tokens).
fn eval_amadeus_iv_words(hc: &mut HyperCube, held: &[(Vec<Token7>, Vec<u8>)], train_lex_set: &HashSet<u32>) -> (f64, usize) {
    if std::env::var("AMADEUS_KN_CONT").is_ok_and(|v| v == "1") { hc.compute_continuation(); }
    if std::env::var("AMADEUS_KN_MOD").is_ok_and(|v| v == "1") { hc.compute_kn_discounts(); }
    let sum_uni = hc.unigram_sum();
    let mut ll = 0.0; let mut n_words = 0;
    for (toks, depths) in held {
        for i in 1..toks.len() {
            let lex = toks[i].lex;
            if !train_lex_set.contains(&lex) { continue; }
            let p = hc.prob_lex_fast_with_sum(&toks[..i], &depths[..i], lex, sum_uni).max(1e-12);
            ll += p.ln();
            if !toks[i].is_continuation() && toks[i].morph_class() != CLASS_PONTUACAO {
                n_words += 1;
            }
        }
    }
    let ppl = if n_words == 0 { f64::INFINITY } else { (-ll / n_words as f64).exp() };
    (ppl, n_words)
}

/// PPL_IV estratificada por faixa de contagem do alvo no train
/// (frequente ≥100, médio 10–99, raro 1–9; mesma prob_lex do eval IV).
/// Serve para ver onde o lambda em held-out ajuda — não troca os pesos por
/// faixa (ver `docs/FASE1_RESULTADOS.md` §7).
fn eval_amadeus_iv_by_band(
    hc: &mut HyperCube,
    held: &[(Vec<Token7>, Vec<u8>)],
    train_lex_set: &HashSet<u32>,
    lex_counts: &HashMap<u32, usize>,
) -> ((f64, usize), (f64, usize), (f64, usize)) {
    let sum_uni = hc.unigram_sum();
    let (mut ll_f, mut n_f, mut ll_m, mut n_m, mut ll_r, mut n_r) = (0.0, 0usize, 0.0, 0usize, 0.0, 0usize);
    for (toks, depths) in held {
        for i in 1..toks.len() {
            let lex = toks[i].lex;
            if !train_lex_set.contains(&lex) { continue; }
            let p = hc.prob_lex_fast_with_sum(&toks[..i], &depths[..i], lex, sum_uni).max(1e-12);
            let lp = p.ln();
            let c = lex_counts.get(&lex).copied().unwrap_or(0);
            if c >= 100 { ll_f += lp; n_f += 1; }
            else if c >= 10 { ll_m += lp; n_m += 1; }
            else { ll_r += lp; n_r += 1; }
        }
    }
    let ppl = |ll: f64, n: usize| if n == 0 { f64::INFINITY } else { (-ll / n as f64).exp() };
    ((ppl(ll_f, n_f), n_f), (ppl(ll_m, n_m), n_m), (ppl(ll_r, n_r), n_r))
}

fn main() {
    let cfg = Cfg {
        heldout_frac: arg_f64("--heldout-frac").unwrap_or(0.1),
        max_train_tokens: arg_usize2("--max-train-tokens").unwrap_or(300_000),
        ablate_tokens: arg_usize2("--ablate-tokens").unwrap_or(60_000),
        order: arg_usize2("--order").unwrap_or(9),
        no_ablate: arg_flag("--no-ablate"),
        quick: arg_flag("--quick"),
    };
    let _ = &cfg; // evita unused warning quando --quick é só atalho
    println!("═══ FASE 0 — medir antes de mexer ═══");
    println!("heldout-frac={} | max-train-tokens={} | ablate-tokens={} | order={}", cfg.heldout_frac, cfg.max_train_tokens, cfg.ablate_tokens, cfg.order);

    // ── 1. Carrega e divide por artigo ──
    let wiki_dir = arg_str("--wiki-dir").unwrap_or_else(|| "training/wikipedia".to_string());
    let gguf_path = arg_str("--gguf").unwrap_or_else(|| "training/wikipedia_grammar.gguf".to_string());
    println!("wiki={} | gguf={}", wiki_dir, gguf_path);
    let mut articles: Vec<(String, String)> = Vec::new();
    if Path::new(&wiki_dir).exists() {
        for e in fs::read_dir(wiki_dir).unwrap().flatten() {
            let p = e.path();
            if p.extension().map(|x| x == "txt").unwrap_or(false) {
                if let Ok(c) = fs::read_to_string(&p) {
                    let name = p.file_stem().and_then(|s| s.to_str()).unwrap_or("?").to_string();
                    let cleaned = strip_gutenberg(&c);
                    if cleaned.len() > 100 && is_portuguese(&cleaned) {
                        articles.push((name, cleaned));
                    }
                }
            }
        }
    }
    articles.sort_by(|a, b| a.0.cmp(&b.0));
    println!("artigos (após filtro PT): {} | total chars: {}", articles.len(), articles.iter().map(|(_, t)| t.len()).sum::<usize>());

    let seed: u64 = 42;
    let threshold = (cfg.heldout_frac * 1000.0) as u64;
    let mut train_arts: Vec<(String, String)> = Vec::new();
    let mut held_arts: Vec<(String, String)> = Vec::new();
    for (n, t) in articles {
        if article_hash(&n, seed) % 1000 < threshold {
            held_arts.push((n, t));
        } else {
            train_arts.push((n, t));
        }
    }
    println!("train: {} artigos | heldout: {} artigos (por artigo, sem vazamento de frase)",
        train_arts.len(), held_arts.len());

    // Fase 7: mesmo filtro de document frequency do treino (`AMADEUS_MIN_DF`),
    // só nos artigos de treino. O held-out fica com o texto original — é
    // exatamente a comparação "v9 vs v8" no clone controlado da Fase 0.
    let min_df = amadeus::amadeus_m::document_freq::min_df_do_ambiente();
    if min_df > 1 {
        use amadeus::amadeus_m::document_freq::{contar_df, filtrar_df};
        let df = contar_df(train_arts.iter().map(|(_, t)| t.as_str()));
        let tipos = df.values().filter(|&&c| c < min_df).count();
        let mut ocorr = 0usize;
        for (_, t) in train_arts.iter_mut() {
            let (novo, n) = filtrar_df(t, &df, min_df);
            *t = novo;
            ocorr += n;
        }
        println!(
            "  filtro df≥{min_df}: {tipos} de {} tipos removidos, {ocorr} ocorrências",
            df.len()
        );
    }

    // Sentenças
    // sentences_of por artigo; achatar mantendo ordem
    let filtro_ruido = std::env::var("AMADEUS_FILTRO_RUIDO").is_ok_and(|v| v == "1");
    let train_sent_strs: Vec<String> = train_arts
        .iter()
        .flat_map(|(_, t)| sentences_of(t).into_iter().map(|s| s.to_string()))
        .filter(|s| !(filtro_ruido && is_ruido_numerico(s)))
        .collect();
    if filtro_ruido {
        let brutas: usize = train_arts.iter().map(|(_, t)| sentences_of(t).len()).sum();
        println!(
            "  filtro ruído numérico/markup: {} de {} frases de treino descartadas",
            brutas - train_sent_strs.len(),
            brutas
        );
    }
    let held_sent_strs: Vec<String> = held_arts.iter().flat_map(|(_, t)| sentences_of(t).into_iter().map(|s| s.to_string())).collect();
    println!("frases train: {} | heldout: {}", train_sent_strs.len(), held_sent_strs.len());

    // ── 2. Superfície: vocabulário só no train ──
    let mut vocab: HashMap<String, u32> = HashMap::new();
    let mut inv: Vec<String> = Vec::new();
    let mut train_counts: HashMap<String, usize> = HashMap::new();
    vocab.insert("<unk>".to_string(), 0);
    inv.push("<unk>".to_string());

    let surf_of = |s: &str| -> Vec<String> {
        s.split_whitespace().map(|w| surface_word(w)).filter(|w| !w.is_empty()).collect()
    };

    let mut train_surf_seq: Vec<Vec<u32>> = Vec::new();
    let mut train_surf_tokens = 0usize;
    for sent in &train_sent_strs {
        let words = surf_of(sent);
        let mut seq = Vec::new();
        for w in words {
            *train_counts.entry(w.clone()).or_insert(0) += 1;
            train_surf_tokens += 1;
            if let Some(&id) = vocab.get(&w) { seq.push(id); }
            else {
                let id = vocab.len() as u32;
                vocab.insert(w.clone(), id);
                inv.push(w);
                seq.push(id);
            }
        }
        if seq.len() >= 2 { train_surf_seq.push(seq); }
        if cfg.max_train_tokens > 0 && train_surf_tokens >= cfg.max_train_tokens { break; }
    }
    println!("train superfície: {} tokens | vocab: {} tipos", train_surf_tokens, vocab.len());

    // heldout superfície (UNK para OOV)
    let mut held_surf_seq: Vec<Vec<u32>> = Vec::new();
    let mut held_tokens = 0usize;
    let mut held_oov = 0usize;
    for sent in &held_sent_strs {
        let words = surf_of(sent);
        let mut seq = Vec::new();
        for w in words {
            held_tokens += 1;
            if let Some(&id) = vocab.get(&w) { seq.push(id); }
            else { held_oov += 1; seq.push(0); }
        }
        if seq.len() >= 2 { held_surf_seq.push(seq); }
        if cfg.quick && held_surf_seq.len() >= 2000 { break; }
    }
    let hapax = train_counts.values().filter(|&&c| c == 1).count();
    let oov_rate = if held_tokens > 0 { held_oov as f64 / held_tokens as f64 } else { 0.0 };
    println!("heldout superfície: {} tokens | OOV: {} ({:.2}%) | hapax: {} tipos ({:.2}% dos tipos)",
        held_tokens, held_oov, oov_rate * 100.0, hapax, hapax as f64 / vocab.len() as f64 * 100.0);

    // ── 3. Baselines de superfície no mesmo heldout ──
    let t0 = Instant::now();
    let mut lin = NGramLinear::new(3);
    lin.treinar(&train_surf_seq);
    let (ppl_lin, n_lin) = lin.perplexidade(&held_surf_seq);
    let (ppl_lin_iv, n_lin_iv) = lin.perplexidade_iv(&held_surf_seq);
    println!("baseline linear ordem≤3: PPL={:.2} (n={}, {:.1}s)", ppl_lin, n_lin, t0.elapsed().as_secs_f64());
    println!("  baseline linear (IV, sem OOV): PPL={:.2} (n={})", ppl_lin_iv, n_lin_iv);

    let t0 = Instant::now();
    let mut kn = KN5::new(5);
    kn.treinar(&train_surf_seq);
    let (ppl_kn, n_kn) = kn.perplexidade(&held_surf_seq);
    let (ppl_kn_iv, n_kn_iv) = kn.perplexidade_iv(&held_surf_seq);
    println!("baseline Kneser-Ney 5-grama (D=0.75): PPL={:.2} (n={}, {:.1}s)", ppl_kn, n_kn, t0.elapsed().as_secs_f64());
    println!("  baseline KN (IV): PPL={:.2} (n={})", ppl_kn_iv, n_kn_iv);

    // unigram puro para comparação
    {
        let mut ll = 0.0; let mut n = 0;
        let mut ll_iv = 0.0; let mut n_iv = 0;
        for seq in &held_surf_seq {
            for i in 1..seq.len() {
                let p = lin.unigram.get(&seq[i]).copied().unwrap_or(0.0) / lin.total.max(1.0);
                ll += p.max(1e-12).ln(); n += 1;
                if seq[i] != 0 { ll_iv += p.max(1e-12).ln(); n_iv += 1; }
            }
        }
        let ppl = if n == 0 { f64::INFINITY } else { (-ll / n as f64).exp() };
        let ppl_iv = if n_iv == 0 { f64::INFINITY } else { (-ll_iv / n_iv as f64).exp() };
        println!("baseline unigram (superfície): PPL={:.2} (n={}) | IV: {:.2} (n={})", ppl, n, ppl_iv, n_iv);
    }

    // ── 4. AMADEUS: compila train / heldout ──
    println!("▸ AMADEUS — compilando com Compiler (léxico por raiz)...");
    let t0 = Instant::now();
    let mut compiler = Compiler::new("underworld");
    let mut train_toks: Vec<Vec<Token7>> = Vec::new();
    let mut toks_budget = 0usize;
    for sent in &train_sent_strs {
        let toks = compiler.compile(sent);
        if toks.len() >= 2 {
            toks_budget += toks.len();
            train_toks.push(toks);
        }
        if cfg.max_train_tokens > 0 && toks_budget >= cfg.max_train_tokens { break; }
    }
    println!("train AMADEUS: {} frases | {} tokens | léxico: {} formas | {:.1}s",
        train_toks.len(), toks_budget, compiler.lexicon.len(), t0.elapsed().as_secs_f64());

    // snapshot para OOV de lex
    let train_lex_set: HashSet<u32> = train_toks.iter().flat_map(|s| s.iter().map(|t| t.lex)).collect();
    let lex_forms_snapshot: HashSet<String> = compiler.lexicon.keys().cloned().collect();

    let mut held_toks: Vec<Vec<Token7>> = Vec::new();
    let mut held_lex_oov = 0usize;
    let mut held_lex_total = 0usize;
    for sent in &held_sent_strs {
        let toks = compiler.compile(sent);
        if toks.len() >= 2 {
            for t in &toks {
                held_lex_total += 1;
                if !train_lex_set.contains(&t.lex) { held_lex_oov += 1; }
            }
            held_toks.push(toks);
        }
        if cfg.quick && held_toks.len() >= 2000 { break; }
    }
    println!("heldout AMADEUS: {} frases | {} tokens | OOV_lex: {} ({:.2}%)",
        held_toks.len(), held_lex_total, held_lex_oov,
        if held_lex_total > 0 { held_lex_oov as f64 / held_lex_total as f64 * 100.0 } else { 0.0 });
    println!("  formas no léxico após train (snapshot): {} | após heldout: {}", lex_forms_snapshot.len(), compiler.lexicon.len());

    // P(morph|lex) no train
    let mut morph_counts: HashMap<u32, HashMap<u16, f64>> = HashMap::new();
    for seq in &train_toks {
        for t in seq { *morph_counts.entry(t.lex).or_default().entry(t.morph).or_insert(0.0) += 1.0; }
    }
    // avaliações P(word) = P(lex)*P(morph|lex) usam este mapa
    let morph_p = |lex: u32, morph: u16| -> f64 {
        if let Some(m) = morph_counts.get(&lex) {
            let tot: f64 = m.values().sum();
            if tot > 0.0 { return m.get(&morph).copied().unwrap_or(0.0) / tot; }
        }
        0.0
    };

    // pré-calcula deps/depths uma vez (ablação reaproveita)
    let train_ps: Vec<(Vec<Token7>, Vec<u8>)> = train_toks.iter().map(|t| {
        let w = assign_dependencies(t);
        let d = compute_clause_depths(&w);
        (w, d)
    }).collect();
    let held_ps: Vec<(Vec<Token7>, Vec<u8>)> = held_toks.iter().map(|t| {
        let w = assign_dependencies(t);
        let d = compute_clause_depths(&w);
        (w, d)
    }).collect();

    // ── 5. HyperCube base + ablações ──
    println!("▸ HyperCube clause (order={}) — treino + heldout PPL...", cfg.order);
    let t0 = Instant::now();
    let mut base = train_hypercube_precomputed(&train_ps, cfg.order, DIM_ALL);
    let (ppl_base, n_base, _) = eval_amadeus_precomputed(&mut base, &held_ps);
    let (ppl_base_iv, n_base_iv) = eval_amadeus_iv(&mut base, &held_ps, &train_lex_set);
    let (ppl_base_iv_words, n_base_iv_words) = eval_amadeus_iv_words(&mut base, &held_ps, &train_lex_set);
    // PPL_word a partir de P(lex) e P(morph|lex)
    let (ppl_word_base, _, n_word) = {
        let sum_uni = base.unigram_sum();
        let mut ll = 0.0; let mut n = 0;
        for (toks, depths) in &held_ps {
            for i in 1..toks.len() {
                let lex = toks[i].lex;
                if !train_lex_set.contains(&lex) { continue; }
                let p_lex = base.prob_lex_fast_with_sum(&toks[..i], &depths[..i], lex, sum_uni).max(1e-12);
                let p_morph = morph_p(lex, toks[i].morph).max(1e-12);
                ll += (p_lex * p_morph).ln();
                n += 1;
            }
        }
        let ppl = if n == 0 { f64::INFINITY } else { (-ll / n as f64).exp() };
        (ppl, ll, n)
    };
    let lam_sum: f32 = base.lambda.iter().sum();
    let has_subnormal = base.lambda.iter().any(|&l| l > 0.0 && l < 1e-6);
    println!("AMADEUS base (todas dimensões): PPL_lex={:.2} (n={}) | PPL_lex_IV={:.2} (n={}) | PPL_palavra(IV)={:.2} (n={}) | PPL_palavra_reconstruida_IV={:.2} (n_palavras={}) | {:.1}s",
        ppl_base, n_base, ppl_base_iv, n_base_iv, ppl_word_base, n_word, ppl_base_iv_words, n_base_iv_words, t0.elapsed().as_secs_f64());
    println!("  lambdas (ordem 1..{}): {:?}", cfg.order, base.lambda.iter().map(|l| format!("{:.4}", l)).collect::<Vec<_>>().join(" "));
    println!("  soma lambdas={:.6} | subnormal(<1e-6): {}", lam_sum, has_subnormal);

    // Lambdas fora do treino online (Fase 1): congela e estima em held-out.
    {
        println!("▸ Lambdas em held-out (Fase 1: congelado → em_train_lambdas_heldout)...");
        let mut frozen = HyperCube::new(cfg.order).with_dim_mask(DIM_ALL);
        frozen.freeze_lambda = true;
        for (toks, depths) in &train_ps { frozen.train(toks, depths); }
        let (ppl_pre, _, _) = eval_amadeus_precomputed(&mut frozen, &held_ps);
        let (ppl_pre_iv, _) = eval_amadeus_iv(&mut frozen, &held_ps, &train_lex_set);
        println!("  congelado (geométrico): PPL={:.2} | IV={:.2} lambdas {:?}", ppl_pre, ppl_pre_iv,
            frozen.lambda.iter().map(|l| format!("{:.4}", l)).collect::<Vec<_>>().join(" "));
        frozen.em_train_lambdas_heldout(&held_ps[..held_ps.len().min(3000.max(100))], 3);
        let (ppl_post, _, _) = eval_amadeus_precomputed(&mut frozen, &held_ps);
        let (ppl_post_iv, _) = eval_amadeus_iv(&mut frozen, &held_ps, &train_lex_set);
        println!("  held-out (3 iters): PPL={:.2} | IV={:.2} lambdas {:?}", ppl_post, ppl_post_iv,
            frozen.lambda.iter().map(|l| format!("{:.4}", l)).collect::<Vec<_>>().join(" "));
        // Estratificação por faixa de contagem (medição, não pesos por faixa).
        let mut lex_counts: HashMap<u32, usize> = HashMap::new();
        for (toks, _) in &train_ps { for t in toks { *lex_counts.entry(t.lex).or_insert(0) += 1; } }
        let ((pf, nf), (pm, nm), (pr, nr)) = eval_amadeus_iv_by_band(&mut frozen, &held_ps, &train_lex_set, &lex_counts);
        println!("  IV por faixa (com lambdas held-out): freq(≥100) PPL={:.2} (n={}) | med(10-99) PPL={:.2} (n={}) | rara(1-9) PPL={:.2} (n={})",
            pf, nf, pm, nm, pr, nr);
        // Pesos por faixa (modelo): estima 3 vetores e re-avalia.
        frozen.em_train_lambdas_heldout_by_band(&held_ps[..held_ps.len().min(3000.max(100))], 3);
        if let Some(bands) = &frozen.lambdas_by_band {
            for (name, b) in [("freq", &bands[0]), ("med", &bands[1]), ("rara", &bands[2])] {
                let s: f32 = b.iter().sum();
                println!("  lambdas por faixa {} (soma {:.6}): {:?}", name, s,
                    b.iter().map(|l| format!("{:.4}", l)).collect::<Vec<_>>().join(" "));
            }
            let (ppl_band, _, _) = eval_amadeus_precomputed(&mut frozen, &held_ps);
            let (ppl_band_iv, _) = eval_amadeus_iv(&mut frozen, &held_ps, &train_lex_set);
            println!("  por faixa (estimado em held-out): PPL={:.2} | IV={:.2} (vs global held-out IV={:.2})",
                ppl_band, ppl_band_iv, ppl_post_iv);
            let ((bf, bnf), (bm, bnm), (br, bnr)) = eval_amadeus_iv_by_band(&mut frozen, &held_ps, &train_lex_set, &lex_counts);
            println!("  IV por faixa (pesos por faixa): freq PPL={:.2} (n={}) | med PPL={:.2} (n={}) | rara PPL={:.2} (n={})",
                bf, bnf, bm, bnm, br, bnr);
        }
    }

    // Contexto fatorado (Fase 2): visões lex(4) + cls(9) + mix(4)
    {
        println!("▸ Contexto fatorado (Fase 2: lex4 + cls9 + mix4, pesos iguais)...");
        let mut factored = amadeus::amadeus_m::factored::FactoredCube::new();
        let t0 = Instant::now();
        for (toks, depths) in &train_ps { factored.train(toks, depths); }
        if std::env::var("AMADEUS_KN_MOD").is_ok_and(|v| v == "1") {
            for v in factored.views.iter_mut() { v.compute_kn_discounts(); }
            for (i, v) in factored.views.iter().enumerate() {
                if let Some(d) = v.kn_discounts { println!("  KN-MOD visão {} (ord{}): D1={:.3} D2={:.3} D3+={:.3}", factored.names[i], v.order, d[0], d[1], d[2]); }
            }
        }
        let mut ll = 0.0; let mut n = 0;
        let mut ll_iv = 0.0; let mut n_iv = 0;
        for (toks, depths) in &held_ps {
            for i in 1..toks.len() {
                let p = factored.prob_lex(&toks[..i], &depths[..i], toks[i].lex).max(1e-12);
                ll += p.ln(); n += 1;
                if train_lex_set.contains(&toks[i].lex) { ll_iv += p.ln(); n_iv += 1; }
            }
        }
        let ppl = if n == 0 { f64::INFINITY } else { (-ll / n as f64).exp() };
        let ppl_iv = if n_iv == 0 { f64::INFINITY } else { (-ll_iv / n_iv as f64).exp() };
        println!("  fatorado: PPL={:.2} (n={}) | IV={:.2} (n={}) ({:.1}s) visões {:?} pesos {:?}",
            ppl, n, ppl_iv, n_iv, t0.elapsed().as_secs_f64(), factored.names, factored.weights);
        // Pesos por visão (M-step em held-out; tratado §6.1).
        factored.em_train_weights_heldout(&held_ps[..held_ps.len().min(3000.max(100))], 5);
        let mut ll2 = 0.0; let mut n2 = 0;
        let mut ll2_iv = 0.0; let mut n2_iv = 0;
        for (toks, depths) in &held_ps {
            for i in 1..toks.len() {
                let p = factored.prob_lex(&toks[..i], &depths[..i], toks[i].lex).max(1e-12);
                ll2 += p.ln(); n2 += 1;
                if train_lex_set.contains(&toks[i].lex) { ll2_iv += p.ln(); n2_iv += 1; }
            }
        }
        let ppl2 = if n2 == 0 { f64::INFINITY } else { (-ll2 / n2 as f64).exp() };
        let ppl2_iv = if n2_iv == 0 { f64::INFINITY } else { (-ll2_iv / n2_iv as f64).exp() };
        println!("  fatorado pesos/visão (5 iters held-out): PPL={:.2} | IV={:.2} pesos {:?}", ppl2, ppl2_iv, factored.weights);
    }

    // Tokenização (Fase 2, item 4): fração de raízes opacas e redução
    {
        let mut by_id: HashMap<u32, usize> = HashMap::new();
        for (_, &(id, _, _, _)) in &compiler.lexicon {
            *by_id.entry(id).or_insert(0) += 1;
        }
        let n_lex = by_id.len();
        let n_formas = compiler.lexicon.len();
        let opacas = by_id.values().filter(|&&c| c == 1).count();
        let red = if n_formas > 0 { 1.0 - (n_lex as f64 / n_formas as f64) } else { 0.0 };
        println!("▸ Tokenização: formas={} lex={} | raízes opacas (1 forma) {}/{} ({:.1}%) | redução {:.1}%",
            n_formas, n_lex, opacas, n_lex, opacas as f64 / n_lex.max(1) as f64 * 100.0, red * 100.0);
    }

    if !cfg.no_ablate {
        // Ablações com orçamento menor (--ablate-tokens) por tempo; o base usa o
        // orçamento completo. Para delta_IV justo, retreina também o base no
        // mesmo orçamento e reporta os dois.
        let mut budget = 0usize;
        let mut ablate_cut = train_ps.len();
        for (i, (toks, _)) in train_ps.iter().enumerate() {
            budget += toks.len();
            if budget >= cfg.ablate_tokens { ablate_cut = i + 1; break; }
        }
        let train_ablate = &train_ps[..ablate_cut];
        let toks_ablate: usize = train_ablate.iter().map(|(t, _)| t.len()).sum();
        println!("▸ Ablação: desligar 1 dimensão de cada vez (treino repetido, ~{} tokens) ...", toks_ablate);
        let t0 = Instant::now();
        let mut base_small = train_hypercube_precomputed(train_ablate, cfg.order, DIM_ALL);
        let (ppl_small, _, _) = eval_amadeus_precomputed(&mut base_small, &held_ps);
        let (ppl_small_iv, _) = eval_amadeus_iv(&mut base_small, &held_ps, &train_lex_set);
        println!("  base (mesmo orçamento): PPL={:.2} | IV={:.2} ({:.1}s)", ppl_small, ppl_small_iv, t0.elapsed().as_secs_f64());
        for dim in 0..11u32 {
            let mask = DIM_ALL & !(1u32 << dim);
            let t0 = Instant::now();
            let mut hc = train_hypercube_precomputed(train_ablate, cfg.order, mask);
            let (ppl_lex, n, _) = eval_amadeus_precomputed(&mut hc, &held_ps);
            let (ppl_lex_iv, n_iv) = eval_amadeus_iv(&mut hc, &held_ps, &train_lex_set);
            let delta_iv = ppl_lex_iv - ppl_small_iv;
            println!("  -{}: PPL_lex={:.2} (n={}) | IV={:.2} (n={}) delta_IV={:+.2} ({:.1}s)",
                DIM_NAMES[dim as usize], ppl_lex, n, ppl_lex_iv, n_iv, delta_iv, t0.elapsed().as_secs_f64());
        }
    } else {
        println!("  (ablation pulada: --no-ablate)");
    }

    // ── 6. SNN top-1 vs majoritária em heldout ──
    println!("▸ SNN — heldout top-1 vs classe majoritária...");
    {
        let mut g = TripleGrammar::new(3);
        if g.load_gguf(&gguf_path).is_ok() {
            if let (Some(net), Some(enc)) = (&mut g.snn, &g.snn_enc) {
                let mut rng = fastrand::Rng::with_seed(7);
                let mut correct = 0usize;
                let mut total = 0usize;
                let mut class_counts: HashMap<u8, usize> = HashMap::new();
                for (toks, _) in &held_ps {
                    for t in toks {
                        if t.lex == 0 { continue; }
                        let target = t.morph_class();
                        *class_counts.entry(target).or_insert(0) += 1;
                        let scores = amadeus::amadeus_m::snn::infer_snn(net, enc, t.morph, t.syn_func, t.style, &mut rng);
                        let pred = scores.first().map(|(c, _)| *c as u8).unwrap_or(0);
                        if pred == target { correct += 1; }
                        total += 1;
                    }
                }
                let top1 = if total > 0 { correct as f64 / total as f64 } else { 0.0 };
                let maj = class_counts.values().max().copied().unwrap_or(0);
                let maj_acc = if total > 0 { maj as f64 / total as f64 } else { 0.0 };
                let dist_str = class_counts.iter().map(|(c, n)| format!("{}:{}", c, n)).collect::<Vec<_>>().join(", ");
                println!("  SNN heldout: n={} top-1={:.2}% | classe majoritária={:.2}% (dist: {})",
                    total, top1 * 100.0, maj_acc * 100.0, dist_str);
            } else {
                println!("  (GGUF sem SNN; treino em 93% não é comparável)");
            }
        } else {
            println!("  (GGUF não carregou; SNN não medida)");
        }
    }

    // ── 7. Fumaça: prompt dourado + top-1000 no GGUF ──
    println!("▸ Fumaça — prompt dourado e cobertura do GGUF...");
    {
        let prompt = "o Brasil é um país grande";
        let mut g = TripleGrammar::new(3);
        match g.load_gguf(&gguf_path) {
            Ok(_) => {
                let forms: HashSet<String> = g.lex_forms.iter().filter(|f| !f.is_empty()).map(|f| f.to_lowercase()).collect();
                let all_forms: HashSet<String> = g.form_to_id.keys().map(|f| f.to_lowercase()).collect();
                let words: Vec<String> = prompt.split_whitespace().map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase()).collect();
                let mut ok = 0; let mut miss: Vec<String> = Vec::new();
                for w in &words { if forms.contains(w) { ok += 1; } else { miss.push(w.clone()); } }
                let mut ok_all = 0; let mut miss_all: Vec<String> = Vec::new();
                for w in &words { if all_forms.contains(w) { ok_all += 1; } else { miss_all.push(w.clone()); } }
                println!("  prompt {:?}: {} / {} no GGUF lex_forms ({} formas) | fora: {:?} | lexicon.all: {} / {} | fora: {:?}",
                    prompt, ok, words.len(), forms.len(), miss, ok_all, words.len(), miss_all);

                // top-1000 do train superfície
                let mut sorted: Vec<(&String, &usize)> = train_counts.iter().collect();
                sorted.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
                let top1000: Vec<String> = sorted.iter().take(1000).map(|(w, _)| (*w).clone()).collect();
                let mut coberto = 0usize;
                let mut faltando: Vec<String> = Vec::new();
                for w in &top1000 { if forms.contains(w) { coberto += 1; } else if faltando.len() < 20 { faltando.push(w.clone()); } }
                let mut coberto_all = 0usize;
                let mut faltando_all: Vec<String> = Vec::new();
                for w in &top1000 { if all_forms.contains(w) { coberto_all += 1; } else if faltando_all.len() < 20 { faltando_all.push(w.clone()); } }
                println!("  top-1000 train: {} / 1000 no GGUF lex_forms | exemplos fora (≤20): {:?} | lexicon.all: {} / 1000 | fora (≤20): {:?}",
                    coberto, faltando, coberto_all, faltando_all);
                // class marginal baseline já impresso acima
            }
            Err(e) => println!("  (GGUF não carregou: {})", e),
        }
    }

    println!("═══ FASE 0: medição concluída (ver PLANO_FASES.md) ═══");
}
