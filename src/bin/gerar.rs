//! Geração de texto pelo modelo AMADEUS carregado de GGUF.
//!
//! Fecha o caminho que faltava no pipeline: texto → `Token7` → CUBO →
//! `Token7` → texto, sem depender de um binário de treino. A compilação usa o
//! léxico persistido no próprio GGUF (`lex_forms`), não o `Compiler` com o
//! inventário do `underworld` — assim os ids batem com os do treino mesmo sem
//! o inventário presente.
//!
//! Uso:
//! ```bash
//! cargo run --release --bin gerar -- "o Brasil é um país"
//! cargo run --release --bin gerar -- --n 40 --temp 0.7 "a música brasileira"
//! cargo run --release --bin gerar -- --reps 5 --seed 7 "a história do Brasil"
//! cargo run --release --bin gerar -- --comparar "o futebol é um esporte"
//! cargo run --release --bin gerar -- --modelo outro.gguf --sem-snn "a arte"
//! ```
//!
//! Flags:
//! - `--modelo PATH` (padrão `training/wikipedia_grammar.gguf`)
//! - `--shards DIR`  (padrão: `<stem>_shards` ao lado do GGUF)
//! - `--n N`         tokens novos (padrão 30)
//! - `--reps N`      repetições do mesmo prompt (padrão 1)
//! - `--seed N`      semente da amostragem (padrão 7)
//! - `--temp T`      temperatura (padrão do modelo)
//! - `--explore E`   taxa de exploração (0 = desligada, para avaliação)
//! - `--sem-snn`     usa só a cascata, sem a SNN
//! - `--comparar`    imprime cascata e SNN lado a lado
//! - `--dois-fases`  geração em duas fases (classe→máscara→lex, Fase 2)
//! - `--verboso`     imprime os ids/morph por token

use amadeus::amadeus_m::compiler::guess_class;
use amadeus::amadeus_m::hierarchical::compute_clause_depths;
use amadeus::amadeus_m::morph_vocab::AffixVocabulary;
use amadeus::amadeus_m::syntax::assign_dependencies;
use amadeus::amadeus_m::token7::{Token7, morph_from_class, SUB_MORPH_CONT};
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use std::collections::HashMap;
use std::time::Instant;

/// Id reservado para `<unk>` de prompt (Fase 1). `0` é terminador/pontuação,
/// então não serve de placeholder sem encerrar a geração.
const LEX_UNK: u32 = u32::MAX - 1;

struct Cfg {
    modelo: String,
    shards: Option<String>,
    n: usize,
    reps: usize,
    seed: u64,
    temp: Option<f32>,
    explore: Option<f32>,
    sem_snn: bool,
    comparar: bool,
    dois_fases: bool,
    verboso: bool,
    prompt: String,
}

fn uso() -> ! {
    eprintln!(
        "uso: gerar [flags] \"texto do prompt\"\n\
         \n\
         flags: --modelo PATH  --shards DIR  --n N  --reps N  --seed N\n\
         \x20      --temp T  --explore E  --sem-snn  --comparar  --dois-fases  --verboso"
    );
    std::process::exit(2);
}

fn parse_args() -> Cfg {
    let mut cfg = Cfg {
        modelo: "training/wikipedia_grammar.gguf".into(),
        shards: None,
        n: 30,
        reps: 1,
        seed: 7,
        temp: None,
        explore: None,
        sem_snn: false,
        comparar: false,
        dois_fases: false,
        verboso: false,
        prompt: String::new(),
    };
    let mut partes: Vec<String> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |nome: &str| {
            args.next().unwrap_or_else(|| {
                eprintln!("falta valor para {nome}");
                std::process::exit(2);
            })
        };
        match a.as_str() {
            "--modelo" => cfg.modelo = val("--modelo"),
            "--shards" => cfg.shards = Some(val("--shards")),
            "--n" => cfg.n = val("--n").parse().unwrap_or(30),
            "--reps" => cfg.reps = val("--reps").parse().unwrap_or(1).max(1),
            "--seed" => cfg.seed = val("--seed").parse().unwrap_or(7),
            "--temp" => cfg.temp = val("--temp").parse().ok(),
            "--explore" => cfg.explore = val("--explore").parse().ok(),
            "--sem-snn" => cfg.sem_snn = true,
            "--comparar" => cfg.comparar = true,
            "--dois-fases" => cfg.dois_fases = true,
            "--verboso" => cfg.verboso = true,
            "-h" | "--help" => uso(),
            outra if outra.starts_with("--") => {
                eprintln!("flag desconhecida: {outra}");
                uso();
            }
            palavra => partes.push(palavra.to_string()),
        }
    }
    if partes.is_empty() {
        uso();
    }
    cfg.prompt = partes.join(" ");
    cfg
}

/// Capitaliza só a primeira letra, preservando o resto.
fn capitalizar(s: &str) -> String {
    let mut chars = s.chars();
    match chars.next() {
        Some(p) => p.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Compilador mínimo sobre o léxico do GGUF.
///
/// Os ids vêm de `form_to_id` (Fase 1: todas as formas; GGUF antigo cai no
/// fallback `lex_forms`), então batem com os do treino sem o inventário do
/// `underworld`. OOV vira `<unk>` (`LEX_UNK`) com classe por `guess_class`
/// (Fase 1), não descarte silencioso — contexto nunca encolhe em silêncio.
struct Lexico {
    forma_para_id: HashMap<String, u32>,
    forma_para_morph: HashMap<String, u16>,
    classes: HashMap<u32, u8>,
    /// Inventário morfológico para o fallback subpalavra (Fase 5, item 2).
    /// `Some` só quando `AMADEUS_SUBWORD=1`; no treino, as partes já
    /// viraram formas no GGUF, então o prompt as encontra aqui.
    affixes: Option<AffixVocabulary>,
}

impl Lexico {
    fn do_modelo(g: &TripleGrammar) -> Self {
        let mut forma_para_id = HashMap::new();
        let mut forma_para_morph = HashMap::new();
        if !g.form_to_id.is_empty() {
            for (forma, &(id, morph)) in &g.form_to_id {
                forma_para_id.entry(forma.to_lowercase()).or_insert(id);
                forma_para_morph.entry(forma.to_lowercase()).or_insert(morph);
            }
        } else {
            for (id, forma) in g.lex_forms.iter().enumerate() {
                if !forma.is_empty() {
                    forma_para_id.entry(forma.to_lowercase()).or_insert(id as u32);
                    forma_para_morph.entry(forma.to_lowercase()).or_insert(0);
                }
            }
        }
        Self {
            forma_para_id,
            forma_para_morph,
            classes: g.lex_to_class.clone(),
            affixes: std::env::var("AMADEUS_SUBWORD").is_ok_and(|v| v == "1")
                .then(AffixVocabulary::new),
        }
    }

    /// Texto → tokens. OOV vira `<unk>` com classe estimada; a lista de
    /// desconhecidas serve só para relatório.
    fn compilar(&self, texto: &str) -> (Vec<Token7>, Vec<String>) {
        let mut tokens = Vec::new();
        let mut desconhecidas = Vec::new();
        // `'` é separador também no prompt (Fase 1), como no `Compiler`.
        for bruta in texto.split(|c: char| c.is_whitespace() || ",.!?;:'".contains(c)) {
            let palavra = bruta.trim();
            if palavra.is_empty() {
                continue;
            }
            let baixa = palavra.to_lowercase();
            match self.forma_para_id.get(&baixa) {
                Some(&id) => {
                    let morph = self.forma_para_morph.get(&baixa).copied().unwrap_or(0);
                    tokens.push(Token7::new(id, morph));
                }
                None => {
                    // Fallback subpalavra (Fase 5, item 2): OOV que se
                    // divide em prefixo+raiz+sufixo com todas as partes
                    // conhecidas no GGUF vira k tokens (continuação = bit
                    // 15 do morph), espelhando o `Compiler` no treino.
                    if let Some(affixes) = &self.affixes {
                        let (pref, split_root, suff) = affixes.split(&baixa);
                        if pref.is_some() || suff.is_some() {
                            let mut parts: Vec<String> = Vec::new();
                            if let Some(p) = pref { parts.push(p); }
                            parts.push(split_root);
                            if let Some(s) = suff { parts.push(s); }
                            if parts.iter().all(|p| self.forma_para_id.contains_key(p)) {
                                for (i, part) in parts.iter().enumerate() {
                                    let id = *self.forma_para_id.get(part).unwrap();
                                    let mut morph = self.forma_para_morph.get(part).copied().unwrap_or(0);
                                    if i > 0 { morph |= SUB_MORPH_CONT; }
                                    tokens.push(Token7::new(id, morph));
                                }
                                continue;
                            }
                        }
                    }
                    // Fallback prefixal (Fase 5, item 2, mecânico): OOV cujo
                    // prefixo mais longo conhecido (≥3 chars) existe no
                    // léxico vira o token da raiz em vez de `<unk>`. Sem
                    // inventário pelas 521 raízes, o prefixo acerta
                    // composição ("antinatural"→"natural") e derivação
                    // prefixal. Completo (palavra→k tokens) é arquitetural.
                    let mut resgatado: Option<(u32, u16)> = None;
                    let chars: Vec<char> = baixa.chars().collect();
                    for end in (3..chars.len()).rev() {
                        let pref: String = chars[..end].iter().collect();
                        if let Some(&id) = self.forma_para_id.get(&pref) {
                            let morph = self.forma_para_morph.get(&pref).copied().unwrap_or(0);
                            resgatado = Some((id, morph));
                            break;
                        }
                    }
                    if let Some((id, morph)) = resgatado {
                        tokens.push(Token7::new(id, morph));
                    } else {
                        desconhecidas.push(palavra.to_string());
                        let cls = guess_class(&baixa);
                        let morph = morph_from_class(cls, 0, 0, 0, 0);
                        tokens.push(Token7::new(LEX_UNK, morph));
                    }
                }
            }
        }
        (tokens, desconhecidas)
    }

    fn decompilar(g: &TripleGrammar, tokens: &[Token7]) -> String {
        let mut palavras: Vec<String> = Vec::new();
        let mut terminou = false;
        for t in tokens {
            if t.lex == 0 {
                terminou = true;
                break;
            }
            if t.lex == LEX_UNK {
                palavras.push("<unk>".to_string());
                continue;
            }
            let forma = g
                .lex_forms
                .get(t.lex as usize)
                .filter(|f| !f.is_empty())
                .map(String::as_str)
                .unwrap_or("?");
            // Continuação de sublema gruda na palavra anterior (Fase 5, item 2).
            if t.is_continuation() {
                if let Some(last) = palavras.last_mut() { last.push_str(forma); }
                else { palavras.push(forma.to_string()); }
            } else {
                palavras.push(forma.to_string());
            }
        }
        if palavras.is_empty() {
            return String::new();
        }
        let mut out = capitalizar(&palavras.join(" "));
        if terminou {
            out.push('.');
        }
        out
    }
}

fn main() {
    let cfg = parse_args();

    println!("▸ carregando {}", cfg.modelo);
    let mut g = TripleGrammar::new(3);
    g.shard_dir = cfg.shards.clone();
    let t0 = Instant::now();
    if let Err(e) = g.load_gguf(&cfg.modelo) {
        eprintln!("erro ao carregar modelo: {e}");
        std::process::exit(1);
    }
    if let Some(t) = cfg.temp {
        g.temperature = t;
    }
    if let Some(e) = cfg.explore {
        g.exploration_rate = e;
    }
    g.rng = fastrand::Rng::with_seed(cfg.seed);
    g.hier.seed(cfg.seed);

    let ctx_shard = g
        .hier
        .clause
        .shards
        .as_ref()
        .map(|s| s.total_contexts())
        .unwrap_or(0);
    println!(
        "  {} formas | clause: {} ctx em RAM + {} em shard | snn: {} | {:.2}s",
        g.lex_forms.iter().filter(|f| !f.is_empty()).count(),
        g.hier.clause.table.len(),
        ctx_shard,
        if g.snn.is_some() { "sim" } else { "não" },
        t0.elapsed().as_secs_f64()
    );

    let lexico = Lexico::do_modelo(&g);
    let (seed, desconhecidas) = lexico.compilar(&cfg.prompt);
    if !desconhecidas.is_empty() {
        eprintln!(
            "  aviso: {} palavra(s) fora do léxico: {}",
            desconhecidas.len(),
            desconhecidas.join(", ")
        );
    }
    if seed.is_empty() {
        eprintln!(
            "erro: nenhuma palavra do prompt está no léxico do modelo ({} formas)",
            lexico.forma_para_id.len()
        );
        std::process::exit(1);
    }

    // O mesmo pipeline que a geração usa: a semente também precisa de
    // dependências, senão os primeiros tokens saem sem contexto sintático.
    let seed = assign_dependencies(&seed);
    let _ = compute_clause_depths(&seed);

    if cfg.verboso {
        let ids: Vec<String> = seed
            .iter()
            .map(|t| {
                let lex = t.lex;
                let morph = t.morph;
                format!("{lex}:{morph:04x}")
            })
            .collect();
        println!("  semente: {}", ids.join(" "));
    }
    println!(
        "▸ prompt compilado: {} tokens | n={} | seed={} | temp={:.2} | explore={:.2}",
        seed.len(),
        cfg.n,
        cfg.seed,
        g.temperature,
        g.exploration_rate
    );

    let usar_snn = !cfg.sem_snn && g.snn.is_some();
    let mut tempos = Vec::with_capacity(cfg.reps);

    for rep in 0..cfg.reps {
        // Varia a semente por repetição, mantendo a primeira igual ao `--seed`.

        let inicio = Instant::now();
        let saida = if cfg.comparar {
            let cascata = g.generate(&seed, cfg.n);
            let snn = if g.snn.is_some() {
                g.generate_with_snn(&seed, cfg.n)
            } else {
                Vec::new()
            };
            println!();
            println!("[{rep}] cascata: {}", Lexico::decompilar(&g, &cascata));
            if !snn.is_empty() {
                println!("[{rep}] snn:     {}", Lexico::decompilar(&g, &snn));
            }
            None
        } else if usar_snn {
            Some(g.generate_with_snn(&seed, cfg.n))
        } else if cfg.dois_fases {
            Some(g.generate_two_phase(&seed, cfg.n))
        } else {
            Some(g.generate(&seed, cfg.n))
        };
        tempos.push(inicio.elapsed().as_secs_f64());

        if let Some(out) = saida {
            let novos = out.len().saturating_sub(seed.len());
            println!();
            println!("[{rep}] {}", Lexico::decompilar(&g, &out));
            if cfg.verboso {
                println!("      {} tokens novos", novos);
            }
        }
    }

    let total: f64 = tempos.iter().sum();
    let tokens = cfg.reps * cfg.n;
    println!();
    println!(
        "▸ {} token(s) em {:.2}s ({:.1} tok/s)",
        tokens,
        total,
        tokens as f64 / total.max(1e-9)
    );
}
