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
use amadeus::amadeus_m::clause_config::OpcoesClause;
use amadeus::amadeus_m::portao_config::OpcoesPortaoDigito;
use amadeus::amadeus_m::surface_config::OpcoesSuperficie;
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
    diagnostico_mecanismo: bool,
    superficie: OpcoesSuperficie,
    explore_gramatical_ponderado: bool,
    mistura_t2_multi_hop: bool,
    reset_geracao: bool,
    hier_shards: bool,
    temp_cubo: Option<f32>,
    temp_t2: Option<f32>,
    temp_t3: Option<f32>,
    temp_coesao: Option<f32>,
    explore_cubo: Option<f32>,
    explore_t2: Option<f32>,
    explore_t3: Option<f32>,
    explore_snn: Option<f32>,
    clause: OpcoesClause,
    coerencia_reranqueio: bool,
    coerencia_portao_numero: bool,
    portao_digito: OpcoesPortaoDigito,
    coerencia_entidades: bool,
    coerencia_feixe_curto: bool,
    coerencia_estado_entidades: bool,
    representacao_clause_inteira: bool,
    representacao_entidade_inteira: bool,
    representacao_mistura_fatorado: bool,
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

fn parse_parametro(nome: &str, texto: &str) -> f32 {
    texto.parse::<f32>().unwrap_or_else(|_| {
        eprintln!("valor inválido para {nome}: {texto}");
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
        diagnostico_mecanismo: false,
        superficie: OpcoesSuperficie::default(),
        explore_gramatical_ponderado: false,
        mistura_t2_multi_hop: false,
        reset_geracao: false,
        hier_shards: false,
        temp_cubo: None,
        temp_t2: None,
        temp_t3: None,
        temp_coesao: None,
        explore_cubo: None,
        explore_t2: None,
        explore_t3: None,
        explore_snn: None,
        clause: OpcoesClause::default(),
        coerencia_reranqueio: false,
        coerencia_portao_numero: false,
        portao_digito: OpcoesPortaoDigito::default(),
        coerencia_entidades: false,
        coerencia_feixe_curto: false,
        coerencia_estado_entidades: false,
        representacao_clause_inteira: false,
        representacao_entidade_inteira: false,
        representacao_mistura_fatorado: false,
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
            "--diagnostico-mecanismo" => cfg.diagnostico_mecanismo = true,
            "--superficie-lex-morph" => cfg.superficie.ligar_atual(),
            "--superficie-lex-morph-corrigida" => cfg.superficie.ligar_corrigida(),
            "--sem-superficie-corrigida" | "--emissao-historica" => cfg.superficie.reverter_historica(),
            "--explore-gramatical-ponderado" => cfg.explore_gramatical_ponderado = true,
            "--mistura-t2-multi-hop" => cfg.mistura_t2_multi_hop = true,
            "--reset-geracao" => cfg.reset_geracao = true,
            "--hier-shards" => cfg.hier_shards = true,
            "--coerencia-reranqueio" => cfg.coerencia_reranqueio = true,
            "--coerencia-portao-numero" => cfg.coerencia_portao_numero = true,
            "--coerencia-portao-digito" => cfg.portao_digito.ligar_total(),
            "--coerencia-portao-digito-excecao" => cfg.portao_digito.ligar_excecao(),
            "--sem-coerencia-portao-digito" | "--sem-portao-digito" => cfg.portao_digito.reverter_sem_portao(),
            "--coerencia-entidades" => cfg.coerencia_entidades = true,
            "--coerencia-feixe-curto" => cfg.coerencia_feixe_curto = true,
            "--coerencia-estado-entidades" => cfg.coerencia_estado_entidades = true,
            "--representacao-clause-inteira" => cfg.representacao_clause_inteira = true,
            "--representacao-entidade-inteira" => cfg.representacao_entidade_inteira = true,
            "--representacao-mistura-fatorado" => cfg.representacao_mistura_fatorado = true,
            "--soma-duplicatas-contexto" => cfg.clause.ligar_soma(),
            "--sem-soma-duplicatas-contexto" => cfg.clause.desligar_soma(),
            "--trunca-fronteira-clausula" => cfg.clause.ligar_truncamento(),
            "--sem-trunca-fronteira-clausula" => cfg.clause.desligar_truncamento(),
            "--legado-clause" => cfg.clause.aplicar_legado(),
            "--escala-lambda-ordem1" => cfg.clause.definir_escala_lambda_ordem1(parse_parametro("--escala-lambda-ordem1", &valor(&args, &mut i, "--escala-lambda-ordem1"))),
            "--escala-lambda-ordem2" => cfg.clause.definir_escala_lambda_ordem2(parse_parametro("--escala-lambda-ordem2", &valor(&args, &mut i, "--escala-lambda-ordem2"))),
            "--escala-lambda-ordens3a9" => cfg.clause.definir_escala_lambda_ordens3a9(parse_parametro("--escala-lambda-ordens3a9", &valor(&args, &mut i, "--escala-lambda-ordens3a9"))),
            "--temp-cubo" => cfg.temp_cubo = valor(&args, &mut i, "--temp-cubo").parse().ok(),
            "--temp-t2" => cfg.temp_t2 = valor(&args, &mut i, "--temp-t2").parse().ok(),
            "--temp-t3" => cfg.temp_t3 = valor(&args, &mut i, "--temp-t3").parse().ok(),
            "--temp-coesao" => cfg.temp_coesao = valor(&args, &mut i, "--temp-coesao").parse().ok(),
            "--explore-cubo" => cfg.explore_cubo = valor(&args, &mut i, "--explore-cubo").parse().ok(),
            "--explore-t2" => cfg.explore_t2 = valor(&args, &mut i, "--explore-t2").parse().ok(),
            "--explore-t3" => cfg.explore_t3 = valor(&args, &mut i, "--explore-t3").parse().ok(),
            "--explore-snn" => cfg.explore_snn = valor(&args, &mut i, "--explore-snn").parse().ok(),
            "--peso-unigrama" => cfg.clause.definir_peso_unigrama(parse_parametro("--peso-unigrama", &valor(&args, &mut i, "--peso-unigrama"))),
            "--support-minimo" => cfg.clause.definir_support_minimo(parse_parametro("--support-minimo", &valor(&args, &mut i, "--support-minimo"))),
            "--poda-minima" => cfg.clause.definir_poda_minima(parse_parametro("--poda-minima", &valor(&args, &mut i, "--poda-minima"))),
            "--instruct" => cfg.instruct = Some(valor(&args, &mut i, "--instruct")),
            "--sem-snn" => cfg.sem_snn = true,
            "--dois-fases" => cfg.dois_fases = true,
            "--ajuda" | "--help" | "-h" => {
                println!(
                    "uso: chat [--modelo PATH] [--shards DIR] [--n N] [--seed N]\n\
                     \x20     [--temp T] [--explore E] [--ctx W] [--snn-fatorado]\n\
                     \x20     [--sem-snn] [--dois-fases] [--restrito] [--historico N]\n\
                     \x20     [--diagnostico-mecanismo] [--superficie-lex-morph[-corrigida]]\n\
                     \x20     [--sem-superficie-corrigida] [--emissao-historica]\n\
                     \x20     [--explore-gramatical-ponderado] [--mistura-t2-multi-hop]\n\
                     \x20     [--reset-geracao] [--hier-shards]\n\
                     \x20     [--temp-cubo T] [--temp-t2 T] [--temp-t3 T] [--temp-coesao T]\n\
                     \x20     [--explore-cubo E] [--explore-t2 E] [--explore-t3 E] [--explore-snn E]\n\
                     \x20     [--peso-unigrama W] [--support-minimo S] [--poda-minima C]\n\
                     \x20     [--soma-duplicatas-contexto] [--sem-soma-duplicatas-contexto]\n\
                     \x20     [--trunca-fronteira-clausula] [--sem-trunca-fronteira-clausula]\n\
                     \x20     [--legado-clause]\n\
                     \x20     [--coerencia-reranqueio] [--coerencia-portao-numero]\n\
                     \x20     [--coerencia-entidades] [--coerencia-portao-digito]\n\
                     \x20     [--coerencia-portao-digito-excecao] [--sem-portao-digito]\n\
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
    if let Err(e) = cfg.clause.validar() {
        eprintln!("parâmetro de massa inválido: {e}");
        std::process::exit(2);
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
fn decompilar(g: &mut TripleGrammar, tokens: &[Token7]) -> String {
    let mut partes: Vec<String> = Vec::new();
    for t in tokens {
        if t.lex == 0 {
            if !partes.is_empty() && partes.last().map(|p| p != ".").unwrap_or(true) {
                partes.push(".".into());
            }
            continue;
        }
        let forma_owned;
        let forma = if g.realizacao_lex_morph {
            forma_owned = g.realizar_forma(t.lex, t.morph);
            if forma_owned.is_empty() { "<unk>" } else { forma_owned.as_str() }
        } else {
            g.lex_forms
                .get(t.lex as usize)
                .filter(|f| !f.is_empty())
                .map(String::as_str)
                .unwrap_or("<unk>")
        };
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
    g.coerencia_prompt_lex = entrada.iter().map(|t| t.lex).filter(|&lex| lex != 0).collect();
    g.coerencia_prompt_tem_numero = entrada.iter().any(|t| {
        g.lex_forms
            .get(t.lex as usize)
            .map(|f| TripleGrammar::forma_numerica(f))
            .unwrap_or(false)
    });
    let texto_prompt: Vec<String> = entrada
        .iter()
        .filter_map(|t| g.lex_forms.get(t.lex as usize).cloned())
        .collect();
    g.coerencia_prompt_pede_numero =
        TripleGrammar::prompt_pede_numero(&texto_prompt.join(" "));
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
    g.hier_shards_opt_in = cfg.hier_shards;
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
    g.diagnostico_mecanismo = cfg.diagnostico_mecanismo;
    g.realizacao_lex_morph = cfg.superficie.lex_morph;
    g.superficie_corrigida = cfg.superficie.corrigida;
    g.coerencia_reranqueio = cfg.coerencia_reranqueio;
    g.coerencia_portao_numero = cfg.coerencia_portao_numero;
    g.coerencia_portao_digito = cfg.portao_digito.total;
    g.coerencia_portao_digito_excecao = cfg.portao_digito.excecao;
    g.coerencia_entidades = cfg.coerencia_entidades;
    g.coerencia_feixe_curto = cfg.coerencia_feixe_curto;
    g.coerencia_estado_entidades = cfg.coerencia_estado_entidades;
    g.representacao_clause_inteira = cfg.representacao_clause_inteira;
    g.representacao_entidade_inteira = cfg.representacao_entidade_inteira;
    g.representacao_mistura_fatorado = cfg.representacao_mistura_fatorado;
    g.explore_gramatical_ponderado = cfg.explore_gramatical_ponderado;
    g.mistura_t2_multi_hop = cfg.mistura_t2_multi_hop;
    g.temp_cubo = cfg.temp_cubo;
    g.temp_t2 = cfg.temp_t2;
    g.temp_t3 = cfg.temp_t3;
    g.temp_coesao = cfg.temp_coesao;
    g.explore_cubo = cfg.explore_cubo;
    g.explore_t2 = cfg.explore_t2;
    g.explore_t3 = cfg.explore_t3;
    g.explore_snn = cfg.explore_snn;

    g.hier.clause.lex_pontuacao_fronteira = g
        .form_to_id
        .iter()
        .filter(|(forma, _)| matches!(forma.as_str(), "." | "," | ";" | ":"))
        .map(|(_, &(id, _))| id)
        .collect();
    if let Err(e) = cfg.clause.aplicar(&mut g.hier.clause) {
        eprintln!("opção clause inválida: {e}");
        std::process::exit(2);
    }
    g.parametros_massa = cfg.clause.parametros_massa;
    if g.hier.clause.clause_consolidado()
        && (cfg.clause.origem_soma == "preset_legado"
            || cfg.clause.origem_truncamento == "preset_legado")
    {
        eprintln!(
            "  aviso: --legado-clause sobre consolidado com marcador não recria leitura parcial; reversão fiel exige diretório legado"
        );
    }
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
    let mut turno: u64 = 0;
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
                if cfg.reset_geracao {
                    g.reset_estado_geracao(Some(cfg.seed));
                    turno = 0;
                }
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
        if cfg.reset_geracao {
            g.reset_estado_geracao(Some(cfg.seed.wrapping_add(turno)));
        }
        turno += 1;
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
        let texto = decompilar(&mut g, novos);
        if texto.is_empty() {
            println!("  (sem resposta)");
        } else {
            println!("{texto}");
        }
        eprintln!("  [{:.1}s, {} tokens]", t.elapsed().as_secs_f64(), novos.len());
        if cfg.superficie.lex_morph {
            eprintln!(
                "  [superfície lex+morph: acertos {} | fallbacks {} | reparos {}]",
                g.superficie_acertos, g.superficie_fallbacks, g.superficie_reparos
            );
        }
        if cfg.diagnostico_mecanismo {
            let d = &g.diagnostico;
            eprintln!("  [{}]", cfg.clause.diagnostico(&g.hier.clause));
            eprintln!("  [{}]", cfg.superficie.diagnostico());
            eprintln!("  [{}]", cfg.portao_digito.diagnostico());
            eprintln!(
                "  [diagnóstico: amostras_massa {} | explore cubo {}/{} t2 {}/{} t3 {}/{} snn {}/{}]",
                d.amostras_massa,
                g.hier.clause.explore_disparos,
                g.hier.clause.explore_tentativas,
                d.explore_t2_disparos,
                d.explore_t2_tentativas,
                d.explore_t3_disparos,
                d.explore_t3_tentativas,
                d.explore_snn_disparos,
                d.explore_snn_tentativas
            );
        }
        historico = saida;
        if historico.len() > cfg.historico {
            let corte = historico.len() - cfg.historico;
            historico.drain(..corte);
        }
        let _ = std::io::stdout().flush();
    }
}
