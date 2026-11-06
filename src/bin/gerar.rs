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
//! - `--sem-snn`     usa só a cascata, sem a SNN
//! - `--comparar`    imprime cascata e SNN lado a lado
//! - `--verboso`     imprime os ids/morph por token

use amadeus::amadeus_m::hierarchical::compute_clause_depths;
use amadeus::amadeus_m::syntax::assign_dependencies;
use amadeus::amadeus_m::token7::Token7;
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use std::collections::HashMap;
use std::time::Instant;

struct Cfg {
    modelo: String,
    shards: Option<String>,
    n: usize,
    reps: usize,
    seed: u64,
    temp: Option<f32>,
    sem_snn: bool,
    comparar: bool,
    verboso: bool,
    prompt: String,
}

fn uso() -> ! {
    eprintln!(
        "uso: gerar [flags] \"texto do prompt\"\n\
         \n\
         flags: --modelo PATH  --shards DIR  --n N  --reps N  --seed N\n\
         \x20      --temp T  --sem-snn  --comparar  --verboso"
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
        sem_snn: false,
        comparar: false,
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
            "--sem-snn" => cfg.sem_snn = true,
            "--comparar" => cfg.comparar = true,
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
/// Os ids vêm de `lex_forms`, então são os mesmos do treino. Isso importa: o
/// `Compiler` reconstrói ids na ordem em que vê as raízes e, sem o inventário
/// do `underworld`, produziria contextos diferentes dos aprendidos.
struct Lexico {
    forma_para_id: HashMap<String, u32>,
    classes: HashMap<u32, u8>,
}

impl Lexico {
    fn do_modelo(g: &TripleGrammar) -> Self {
        let mut forma_para_id = HashMap::new();
        for (id, forma) in g.lex_forms.iter().enumerate() {
            if !forma.is_empty() {
                forma_para_id.entry(forma.to_lowercase()).or_insert(id as u32);
            }
        }
        Self { forma_para_id, classes: g.lex_to_class.clone() }
    }

    /// Texto → tokens. Devolve também as palavras que o modelo não conhece.
    fn compilar(&self, texto: &str) -> (Vec<Token7>, Vec<String>) {
        let mut tokens = Vec::new();
        let mut desconhecidas = Vec::new();
        for bruta in texto.split(|c: char| c.is_whitespace() || ",.!?;:".contains(c)) {
            let palavra = bruta.trim();
            if palavra.is_empty() {
                continue;
            }
            match self.forma_para_id.get(&palavra.to_lowercase()) {
                Some(&id) => {
                    // A classe vai nos bits 0–2 de `morph`; o resto da flexão
                    // o `refine_token` preenche durante a geração.
                    let _classe = self.classes.get(&id).copied().unwrap_or(0);
                    tokens.push(Token7::new(id, 0));
                }
                None => desconhecidas.push(palavra.to_string()),
            }
        }
        (tokens, desconhecidas)
    }

    fn decompilar(g: &TripleGrammar, tokens: &[Token7]) -> String {
        let mut palavras = Vec::new();
        let mut terminou = false;
        for t in tokens {
            if t.lex == 0 {
                terminou = true;
                break;
            }
            let forma = g
                .lex_forms
                .get(t.lex as usize)
                .filter(|f| !f.is_empty())
                .map(String::as_str)
                .unwrap_or("?");
            palavras.push(forma);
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
        "▸ prompt compilado: {} tokens | n={} | seed={} | temp={:.2}",
        seed.len(),
        cfg.n,
        cfg.seed,
        g.temperature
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
