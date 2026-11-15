//! Taxa de acerto de contexto do CUBO `clause`.
//!
//! Mede, em n-gramas do corpus, quantas consultas encontram contexto na
//! tabela carregada (blob + shards). É a sanidade da chave: se a máscara
//! do treino não for reproduzível na inferência, a taxa despenca.
//!
//! ```bash
//! cargo run --release --bin mede_contexto -- \
//!   --modelo training/wikipedia_v11.gguf \
//!   --shards training/spills/v11
//! ```
//!
//! Flags:
//! - `--modelo PATH`   GGUF (padrão `training/wikipedia_v11.gguf`)
//! - `--shards DIR`    diretório de shards (padrão `training/spills/v11`)
//! - `--corpus DIR`    diretório de `.txt` (padrão `training/wikipedia_resampled`)
//! - `--arquivos N`    arquivos lidos (padrão 30)
//! - `--linhas N`      linhas por arquivo (padrão 8)
//!
//! O número é **em amostra** quando o corpus é o de treino. Ele verifica
//! compatibilidade de chave, não generalização.

use amadeus::amadeus_m::hierarchical::compute_clause_depths;
use amadeus::amadeus_m::hypercube::pack8d_masked;
use amadeus::amadeus_m::syntax::assign_dependencies;
use amadeus::amadeus_m::token7::Token7;
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use std::path::Path;

fn arg(nome: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == nome)
        .and_then(|i| args.get(i + 1).cloned())
}

fn arg_usize(nome: &str, default: usize) -> usize {
    arg(nome)
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn conta(g: &mut TripleGrammar, seq: &[Token7]) -> ([usize; 4], [usize; 4]) {
    let dep = assign_dependencies(seq);
    let depths = compute_clause_depths(&dep);
    let mask = g.hier.clause.dim_mask;
    let mut total = [0usize; 4];
    let mut hits = [0usize; 4];
    for i in 1..dep.len() {
        for n in 1..=3.min(i) {
            let ctx: Vec<u128> = (i - n..i)
                .map(|j| pack8d_masked(&dep[j], depths[j], mask))
                .collect();
            total[n] += 1;
            if g.hier.clause.lookup_ctx(&ctx).is_some() {
                hits[n] += 1;
            }
        }
    }
    (total, hits)
}

fn main() {
    let modelo = arg("--modelo").unwrap_or_else(|| "training/wikipedia_v11.gguf".into());
    let shards = arg("--shards").unwrap_or_else(|| "training/spills/v11".into());
    let corpus = arg("--corpus").unwrap_or_else(|| "training/wikipedia_resampled".into());
    let arquivos = arg_usize("--arquivos", 30);
    let linhas = arg_usize("--linhas", 8);

    if !Path::new(&modelo).exists() {
        eprintln!("modelo ausente: {modelo}");
        std::process::exit(1);
    }

    let mut g = TripleGrammar::new(3);
    if Path::new(&shards).is_dir() {
        g.shard_dir = Some(shards.clone());
    }
    if let Err(e) = g.load_gguf(&modelo) {
        eprintln!("erro ao carregar {modelo}: {e}");
        std::process::exit(1);
    }
    println!("modelo: {modelo}");
    println!(
        "dim_mask: 0x{:03x} | clause: {} ctx em RAM + {} em shard",
        g.hier.clause.dim_mask,
        g.hier.clause.table.len(),
        g.hier
            .clause
            .shards
            .as_ref()
            .map(|s| s.total_contexts())
            .unwrap_or(0)
    );

    let mut total = [0usize; 4];
    let mut hits = [0usize; 4];
    let mut usados = 0usize;
    let mut pulados = 0usize;
    let dir = match std::fs::read_dir(&corpus) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("corpus inacessível {corpus}: {e}");
            std::process::exit(1);
        }
    };
    for entry in dir.flatten().take(arquivos) {
        let p = entry.path();
        if p.extension().map(|e| e != "txt").unwrap_or(true) {
            continue;
        }
        let Ok(txt) = std::fs::read_to_string(&p) else {
            continue;
        };
        usados += 1;
        for linha in txt.lines().take(linhas) {
            let mut seq: Vec<Token7> = Vec::new();
            for w in linha.split_whitespace() {
                let lower: String = w
                    .to_lowercase()
                    .chars()
                    .filter(|c| c.is_alphabetic())
                    .collect();
                if lower.is_empty() {
                    continue;
                }
                if let Some(&(id, m)) = g.form_to_id.get(&lower) {
                    seq.push(Token7::new(id, m));
                }
            }
            if seq.len() < 3 {
                pulados += 1;
                continue;
            }
            for t in &mut seq {
                g.completar_token(t);
            }
            let (t, h) = conta(&mut g, &seq);
            for n in 1..=3 {
                total[n] += t[n];
                hits[n] += h[n];
            }
        }
    }

    println!("corpus: {corpus} | arquivos usados: {usados} | linhas curtas: {pulados}");
    let soma: usize = (1..=3).map(|n| total[n]).sum();
    let acertos: usize = (1..=3).map(|n| hits[n]).sum();
    println!(
        "total: {acertos}/{soma} ({:.1}%)",
        acertos as f64 / soma.max(1) as f64 * 100.0
    );
    for n in 1..=3 {
        println!(
            "  n={n}: {}/{} ({:.1}%)",
            hits[n],
            total[n],
            hits[n] as f64 / total[n].max(1) as f64 * 100.0
        );
    }
}
