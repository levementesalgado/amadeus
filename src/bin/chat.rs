//! Chat interativo com o AMADEUS, somente inferência.
//!
//! Mantém o histórico da conversa e gera a resposta a cada linha. **Nunca**
//! chama `train`, `save` ou qualquer caminho que altere pesos: o modelo é
//! carregado do GGUF e só é consultado.
//!
//! ```bash
//! cargo run --release --bin chat -- --modelo training/wikipedia_v11.gguf \
//!   --shards training/spills/v11
//! ```
//!
//! Comandos: `/sair`, `/limpar`, `/ajuda`.

use amadeus::amadeus_m::compiler::guess_class;
use amadeus::amadeus_m::hierarchical::compute_clause_depths;
use amadeus::amadeus_m::syntax::assign_dependencies;
use amadeus::amadeus_m::token7::{morph_from_class, Token7};
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use std::io::{BufRead, IsTerminal, Write};
use std::time::Instant;

/// Mesmo id reservado do `gerar`: `0` é terminador, não serve de OOV.
const LEX_UNK: u32 = u32::MAX - 1;

struct Cfg {
    modelo: String,
    shards: Option<String>,
    n: usize,
    seed: u64,
    temp: Option<f32>,
    explore: Option<f32>,
    ctx: f64,
    snn_fatorado: bool,
    sem_snn: bool,
    dois_fases: bool,
    restrito: bool,
    /// Modelo instruct do Ollama; `Some` liga o modo híbrido (AMADEUS
    /// recupera o contexto lexical e o instruct responde).
    instruct: Option<String>,
    historico: usize,
}

fn valor(args: &[String], i: &mut usize, nome: &str) -> String {
    if let Some(v) = args[*i].strip_prefix(&format!("{nome}=")) {
        return v.to_string();
    }
    *i += 1;
    args.get(*i).cloned().unwrap_or_else(|| {
        eprintln!("falta valor para {nome}");
        std::process::exit(2);
    })
}

fn parse_args() -> Cfg {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut cfg = Cfg {
        modelo: "training/wikipedia_grammar.gguf".into(),
        shards: None,
        n: 40,
        seed: 7,
        temp: None,
        explore: None,
        ctx: 0.0,
        snn_fatorado: false,
        sem_snn: false,
        dois_fases: false,
        restrito: false,
        instruct: std::env::var("AMADEUS_INSTRUCT").ok(),
        historico: 256,
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--modelo" => cfg.modelo = valor(&args, &mut i, "--modelo"),
            "--shards" => cfg.shards = Some(valor(&args, &mut i, "--shards")),
            "--n" => cfg.n = valor(&args, &mut i, "--n").parse().unwrap_or(40),
            "--seed" => cfg.seed = valor(&args, &mut i, "--seed").parse().unwrap_or(7),
            "--temp" => cfg.temp = valor(&args, &mut i, "--temp").parse().ok(),
            "--explore" => cfg.explore = valor(&args, &mut i, "--explore").parse().ok(),
            "--ctx" => cfg.ctx = valor(&args, &mut i, "--ctx").parse().unwrap_or(0.0),
            "--historico" => {
                cfg.historico = valor(&args, &mut i, "--historico").parse().unwrap_or(256)
            }
            "--snn-fatorado" => cfg.snn_fatorado = true,
            "--restrito" => cfg.restrito = true,
            "--instruct" => cfg.instruct = Some(valor(&args, &mut i, "--instruct")),
            "--sem-snn" => cfg.sem_snn = true,
            "--dois-fases" => cfg.dois_fases = true,
            "--ajuda" | "--help" | "-h" => {
                println!(
                    "uso: chat [--modelo PATH] [--shards DIR] [--n N] [--seed N]\n\
                     \x20     [--temp T] [--explore E] [--ctx W] [--snn-fatorado]\n\
                     \x20     [--sem-snn] [--dois-fases] [--restrito] [--historico N]\n\
                     \x20     [--instruct MODELO]   (híbrido: Ollama responde, AMADEUS dá contexto)"
                );
                std::process::exit(0);
            }
            outro => {
                eprintln!("flag desconhecida: {outro}");
                std::process::exit(2);
            }
        }
        i += 1;
    }
    cfg
}

/// Texto → tokens usando o léxico do GGUF (mesmo espírito do `gerar`).
fn compilar(g: &TripleGrammar, texto: &str) -> Vec<Token7> {
    let mut tokens = Vec::new();
    for bruta in texto.split(|c: char| c.is_whitespace() || ",.!?;:'".contains(c)) {
        let palavra = bruta.trim();
        if palavra.is_empty() {
            continue;
        }
        let baixa = palavra.to_lowercase();
        match g.form_to_id.get(&baixa) {
            Some(&(id, morph)) => tokens.push(Token7::new(id, morph)),
            None => {
                let cls = guess_class(&baixa);
                tokens.push(Token7::new(LEX_UNK, morph_from_class(cls, 0, 0, 0, 0)));
            }
        }
    }
    assign_dependencies(&tokens)
}

/// Tokens → texto legível (pula terminador e markup residual).
fn decompilar(g: &TripleGrammar, tokens: &[Token7]) -> String {
    let mut partes: Vec<String> = Vec::new();
    for t in tokens {
        if t.lex == 0 {
            if !partes.is_empty() && partes.last().map(|p| p != ".").unwrap_or(true) {
                partes.push(".".into());
            }
            continue;
        }
        let forma = g
            .lex_forms
            .get(t.lex as usize)
            .filter(|f| !f.is_empty())
            .map(String::as_str)
            .unwrap_or("<unk>");
        if forma
            .chars()
            .all(|c| matches!(c, '{' | '}' | '|' | '=' | '[' | ']' | '<' | '>'))
        {
            continue;
        }
        partes.push(forma.to_string());
    }
    let mut s = String::new();
    for p in partes {
        if matches!(p.as_str(), "." | "," | "!" | "?" | ";" | ":") {
            s.push_str(&p);
        } else {
            if !s.is_empty() {
                s.push(' ');
            }
            s.push_str(&p);
        }
    }
    let mut chars = s.chars();
    match chars.next() {
        Some(c) => c.to_uppercase().collect::<String>() + chars.as_str(),
        None => s,
    }
}

/// Um bloco de geração no modo escolhido.
fn gerar_bloco(g: &mut TripleGrammar, entrada: &[Token7], n: usize, cfg: &Cfg) -> Vec<Token7> {
    if !cfg.sem_snn && g.snn.is_some() {
        g.generate_with_snn(entrada, n)
    } else if cfg.dois_fases {
        g.generate_two_phase(entrada, n)
    } else {
        g.generate(entrada, n)
    }
}

/// Palavras que o CUBO associa ao histórico atual (contexto para o instruct).
fn dica_amadeus(g: &mut TripleGrammar, entrada: &[Token7]) -> String {
    if entrada.is_empty() {
        return String::new();
    }
    let profundidades = compute_clause_depths(entrada);
    let dist = g.hier.clause.lex_dist(entrada, &profundidades, None, 0.0);
    let mut itens: Vec<(u32, f32)> = dist.into_iter().collect();
    itens.sort_by(|a, b| {
        b.1.partial_cmp(&a.1)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.0.cmp(&b.0))
    });
    itens.truncate(8);
    itens
        .iter()
        .filter_map(|(l, _)| g.lex_forms.get(*l as usize))
        .filter(|f| {
            !f.is_empty()
                && f.chars().any(|c| c.is_alphanumeric())
                && !f
                    .chars()
                    .all(|c| matches!(c, '{' | '}' | '|' | '=' | '[' | ']' | '<' | '>'))
        })
        .cloned()
        .collect::<Vec<_>>()
        .join(", ")
}

/// Chama o instruct do Ollama (`/api/chat`), com o contexto do AMADEUS e o
/// histórico da conversa. Não toca nos pesos de ninguém.
fn consultar_instruct(
    modelo: &str,
    conversa: &[(String, String)],
    linha: &str,
    dica: &str,
    temp: Option<f32>,
) -> Result<String, String> {
    use serde_json::json;
    let mut mensagens = vec![json!({
        "role": "system",
        "content": format!(
            "Você é um assistente em português. Responda curto e direto. \
             Contexto lexical recuperado pelo AMADEUS (palavras associadas ao histórico): {dica}"
        )
    })];
    for (papel, texto) in conversa {
        mensagens.push(json!({"role": papel, "content": texto}));
    }
    mensagens.push(json!({"role": "user", "content": linha}));

    let mut corpo = json!({"model": modelo, "messages": mensagens, "stream": false});
    if let Some(t) = temp {
        corpo["options"] = json!({"temperature": t});
    }
    let resp = ureq::post("http://localhost:11434/api/chat")
        .timeout(std::time::Duration::from_secs(600))
        .send_json(&corpo)
        .map_err(|e| format!("Ollama em localhost:11434: {e}"))?;
    let v: serde_json::Value = resp.into_json().map_err(|e| e.to_string())?;
    v.pointer("/message/content")
        .and_then(|c| c.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "resposta vazia do instruct".to_string())
}

fn main() {
    let cfg = parse_args();

    println!("▸ carregando {}", cfg.modelo);
    let t0 = Instant::now();
    let mut g = TripleGrammar::new(3);
    g.shard_dir = cfg.shards.clone();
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
    g.snn_ctx_weight = cfg.ctx;
    g.snn_factored = cfg.snn_fatorado;
    g.restrito = cfg.restrito;
    g.rng = fastrand::Rng::with_seed(cfg.seed);
    g.hier.seed(cfg.seed);
    println!(
        "▸ pronto em {:.1}s ({} formas, snn: {}). /ajuda para comandos.",
        t0.elapsed().as_secs_f64(),
        g.form_to_id.len(),
        if g.snn.is_some() { "sim" } else { "não" }
    );

    let stdin = std::io::stdin();
    let interativo = stdin.is_terminal();
    let mut historico: Vec<Token7> = Vec::new();
    // Modo híbrido: histórico de mensagens para o instruct.
    let mut conversa: Vec<(String, String)> = Vec::new();
    loop {
        if interativo {
            print!("> ");
            let _ = std::io::stdout().flush();
        }
        let mut linha = String::new();
        match stdin.lock().read_line(&mut linha) {
            Ok(0) | Err(_) => break, // EOF: a GUI fechou o pipe
            Ok(_) => {}
        }
        let linha = linha.trim();
        match linha {
            "" => continue,
            "/sair" | "/exit" | "/quit" => break,
            "/ajuda" | "/help" => {
                println!("  /limpar  apaga o histórico\n  /sair    encerra");
                continue;
            }
            "/limpar" => {
                historico.clear();
                println!("  (histórico limpo)");
                continue;
            }
            _ => {}
        }

        let mut entrada = historico.clone();
        entrada.extend(compilar(&g, linha));
        if entrada.is_empty() {
            println!("  (nada do texto está no léxico do modelo)");
            continue;
        }
        // Modo híbrido: AMADEUS recupera o contexto lexical; o instruct
        // responde. Sem geração AMADEUS neste turno.
        if let Some(instruct) = cfg.instruct.as_deref() {
            let dica = dica_amadeus(&mut g, &entrada);
            let t = Instant::now();
            match consultar_instruct(instruct, &conversa, linha, &dica, cfg.temp) {
                Ok(resposta) => {
                    println!("{resposta}");
                    conversa.push(("user".into(), linha.to_string()));
                    conversa.push(("assistant".into(), resposta));
                    if conversa.len() > 12 {
                        conversa.drain(..2);
                    }
                }
                Err(e) => println!("  (instruct indisponível: {e})"),
            }
            eprintln!(
                "  [{:.1}s, híbrido: {instruct} | contexto AMADEUS: {}]",
                t.elapsed().as_secs_f64(),
                if dica.is_empty() { "-" } else { &dica }
            );
            historico = entrada;
            if historico.len() > cfg.historico {
                let corte = historico.len() - cfg.historico;
                historico.drain(..corte);
            }
            let _ = std::io::stdout().flush();
            continue;
        }
        let t = Instant::now();
        let mut saida = gerar_bloco(&mut g, &entrada, cfg.n, &cfg);
        // Como o `gerar --continuar`: a geração para no primeiro lex 0; retoma
        // com o histórico atual até completar os n tokens novos.
        let mut voltas = 0;
        while saida.len().saturating_sub(entrada.len()) < cfg.n && voltas < 12 {
            let falta = cfg.n - saida.len().saturating_sub(entrada.len());
            let antes = saida.len();
            let mut proximo = gerar_bloco(&mut g, &saida, falta, &cfg);
            if proximo.len() <= antes {
                // Fronteira: injeta o ponto para a próxima volta não repetir.
                proximo.push(Token7::new(0, 0));
            }
            saida = proximo;
            voltas += 1;
        }
        let novos = &saida[entrada.len().min(saida.len())..];
        let texto = decompilar(&g, novos);
        if texto.is_empty() {
            println!("  (sem resposta)");
        } else {
            println!("{texto}");
        }
        eprintln!("  [{:.1}s, {} tokens]", t.elapsed().as_secs_f64(), novos.len());
        historico = saida;
        if historico.len() > cfg.historico {
            let corte = historico.len() - cfg.historico;
            historico.drain(..corte);
        }
        let _ = std::io::stdout().flush();
    }
}
