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
//! - `--dois-fases`  geração em duas fases (classe→máscara→lex, Fase 2);
//!                   exige `--sem-snn`, senão é ignorado com aviso
//! - `--verboso`     imprime os ids/morph por token
//! - `--diagnostico-mecanismo` massa, entropia, suporte e explore opt-in
//! - superfície lex/morph corrigida é o padrão de emissão;
//!   `--superficie-lex-morph` volta à superfície atual sem reparo e
//!   `--sem-superficie-corrigida` ou `--emissao-historica` revertem
//!   para `lex_forms[lex]`
//! - `--explore-gramatical-ponderado` explore T2/T3 por contagem
//! - `--mistura-t2-multi-hop` mistura distribuições no T2 multi-hop
//! - `--reset-geracao` reseta estado e RNG por repetição
//! - Ordem 7 opt-in: `--coerencia-reranqueio`,
//!   `--coerencia-portao-numero`, `--coerencia-entidades` e
//!   `--coerencia-parada-natural`, desligados por padrão
//! - `--hier-shards` religa shards sentence, paragraph e text
//! - `--temp-cubo`, `--temp-t2`, `--temp-t3`, `--temp-coesao`
//! - `--explore-cubo`, `--explore-t2`, `--explore-t3`, `--explore-snn`
//! - soma, truncamento e finalista clause são o padrão: peso 0,10,
//!   support 100, poda 0,9999 e escalas lambda 1, 2 e 2
//! - `--peso-unigrama`, `--support-minimo`, `--poda-minima` e
//!   `--escala-lambda-*` ajustam valores na ordem das flags;
//!   `--sem-soma-duplicatas-contexto`, `--sem-trunca-fronteira-clausula`
//!   e `--legado-clause` revertem para o comportamento histórico

use amadeus::amadeus_m::compiler::guess_class;
use amadeus::amadeus_m::hierarchical::compute_clause_depths;
use amadeus::amadeus_m::morph_vocab::AffixVocabulary;
use amadeus::amadeus_m::syntax::assign_dependencies;
use amadeus::amadeus_m::token7::{Token7, morph_from_class, SUB_MORPH_CONT};
use amadeus::amadeus_m::clause_config::OpcoesClause;
use amadeus::amadeus_m::portao_config::OpcoesPortaoDigito;
use amadeus::amadeus_m::surface_config::OpcoesSuperficie;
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
    /// Segue gerando além do fim de frase (lex 0) até `n` tokens novos,
    /// concatenando sentenças. Sem isso a geração para no primeiro ponto.
    continuar: bool,
    /// Amostragem nucleus (Fase 7). 0 = desligada.
    top_p: f32,
    /// Peso do contexto no modo SNN (`--ctx`). 0 = coesão pura.
    ctx: f64,
    /// Usa o cubo fatorado como contexto no modo SNN (`--snn-fatorado`).
    snn_fatorado: bool,
    /// Decodificação restrita ao suporte de ordem 2 (`--restrito`).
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
    coerencia_parada_natural: bool,
    coerencia_sequencia_frase: bool,
    sem_bandas_lambda: bool,
    memoria_enxuta: bool,
    prompt: String,
}

#[derive(Clone, Copy)]
enum Modo {
    Cascata,
    Snn,
    DuasFases,
}

fn gerar_bloco(g: &mut TripleGrammar, modo: Modo, seed: &[Token7], n: usize) -> Vec<Token7> {
    match modo {
        Modo::Snn => g.generate_with_snn(seed, n),
        Modo::DuasFases => g.generate_two_phase(seed, n),
        Modo::Cascata => g.generate(seed, n),
    }
}

fn uso() -> ! {
    eprintln!(
        "uso: gerar [flags] \"texto do prompt\"\n\
         \n\
         flags: --modelo PATH  --shards DIR  --n N  --reps N  --seed N\n\
         \x20      --temp T  --explore E  --sem-snn  --comparar  --dois-fases\n\
         \x20      --continuar  --top-p P  --ctx W  --snn-fatorado  --restrito  --verboso\n\
         \x20      --diagnostico-mecanismo  --superficie-lex-morph[-corrigida]\n\
         \x20      --sem-superficie-corrigida  --emissao-historica\n\
         \x20      --explore-gramatical-ponderado  --mistura-t2-multi-hop\n\
         \x20      --reset-geracao  --hier-shards\n\
         \x20      --temp-cubo T  --temp-t2 T  --temp-t3 T  --temp-coesao T\n\
         \x20      --explore-cubo E  --explore-t2 E  --explore-t3 E  --explore-snn E\n\
         \x20      --peso-unigrama W  --support-minimo S  --poda-minima C\n\
         \x20      --soma-duplicatas-contexto --sem-soma-duplicatas-contexto\n\
         \x20      --trunca-fronteira-clausula --sem-trunca-fronteira-clausula\n\
         \x20      --legado-clause\n\
         \x20      --coerencia-reranqueio --coerencia-portao-numero\n\
         \x20      --coerencia-entidades --coerencia-parada-natural\n         \x20      --coerencia-sequencia-frase\n\
         \x20      --coerencia-portao-digito --coerencia-portao-digito-excecao\n\
         \x20      --sem-coerencia-portao-digito --sem-portao-digito\n\
         \n\
         --ctx W: peso do contexto no modo SNN (0 a 1; 1 = só contexto)\n\
         \x20        dentro do suporte coeso. 0 = coesão pura (padrão).\n\
         --snn-fatorado: usa o cubo fatorado como contexto no modo SNN\n\
         \x20        (peso 1), em vez do CUBO clause do --ctx.\n\
         --restrito: só aceita transições existentes no contexto de ordem 2"
    );
    std::process::exit(2);
}

fn parse_parametro(nome: &str, texto: &str) -> f32 {
    texto.parse::<f32>().unwrap_or_else(|_| {
        eprintln!("valor inválido para {nome}: {texto}");
        std::process::exit(2);
    })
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
        continuar: false,
        top_p: 0.0,
        ctx: 0.0,
        snn_fatorado: false,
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
        coerencia_parada_natural: false,
        coerencia_sequencia_frase: false,
        sem_bandas_lambda: false,
        memoria_enxuta: false,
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
            "--continuar" => cfg.continuar = true,
            "--top-p" => cfg.top_p = val("--top-p").parse().unwrap_or(0.0),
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
            "--coerencia-parada-natural" => cfg.coerencia_parada_natural = true,
            "--sem-bandas-lambda" => cfg.sem_bandas_lambda = true,
            "--memoria-enxuta" => cfg.memoria_enxuta = true,
            "--coerencia-sequencia-frase" => {
                cfg.coerencia_sequencia_frase = true;
                cfg.reps = 16;
                cfg.temp = Some(0.7);
                cfg.explore = Some(0.0);
                cfg.ctx = 0.75;
            }
            "--soma-duplicatas-contexto" => cfg.clause.ligar_soma(),
            "--sem-soma-duplicatas-contexto" => cfg.clause.desligar_soma(),
            "--trunca-fronteira-clausula" => cfg.clause.ligar_truncamento(),
            "--sem-trunca-fronteira-clausula" => cfg.clause.desligar_truncamento(),
            "--legado-clause" => cfg.clause.aplicar_legado(),
            "--escala-lambda-ordem1" => cfg.clause.definir_escala_lambda_ordem1(parse_parametro("--escala-lambda-ordem1", &val("--escala-lambda-ordem1"))),
            "--escala-lambda-ordem2" => cfg.clause.definir_escala_lambda_ordem2(parse_parametro("--escala-lambda-ordem2", &val("--escala-lambda-ordem2"))),
            "--escala-lambda-ordens3a9" => cfg.clause.definir_escala_lambda_ordens3a9(parse_parametro("--escala-lambda-ordens3a9", &val("--escala-lambda-ordens3a9"))),
            "--temp-cubo" => cfg.temp_cubo = val("--temp-cubo").parse().ok(),
            "--temp-t2" => cfg.temp_t2 = val("--temp-t2").parse().ok(),
            "--temp-t3" => cfg.temp_t3 = val("--temp-t3").parse().ok(),
            "--temp-coesao" => cfg.temp_coesao = val("--temp-coesao").parse().ok(),
            "--explore-cubo" => cfg.explore_cubo = val("--explore-cubo").parse().ok(),
            "--explore-t2" => cfg.explore_t2 = val("--explore-t2").parse().ok(),
            "--explore-t3" => cfg.explore_t3 = val("--explore-t3").parse().ok(),
            "--explore-snn" => cfg.explore_snn = val("--explore-snn").parse().ok(),
            "--peso-unigrama" => cfg.clause.definir_peso_unigrama(parse_parametro("--peso-unigrama", &val("--peso-unigrama"))),
            "--support-minimo" => cfg.clause.definir_support_minimo(parse_parametro("--support-minimo", &val("--support-minimo"))),
            "--poda-minima" => cfg.clause.definir_poda_minima(parse_parametro("--poda-minima", &val("--poda-minima"))),
            "--ctx" => {
                cfg.ctx = val("--ctx").parse::<f64>().unwrap_or(0.0).clamp(0.0, 1.0)
            }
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
    if let Err(e) = cfg.clause.validar() {
        eprintln!("parâmetro de massa inválido: {e}");
        std::process::exit(2);
    }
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
            // Determinístico: `form_to_id` é HashMap, então iterar e usar
            // `.or_insert` escolhia "Brasil" ou "brasil" conforme o layout
            // da memória — o mesmo `--seed` dava gerações diferentes.
            // Duas passadas: 1ª só formas já minúsculas; 2ª o resto
            // (preenche lacunas). Empate entre maiúsculas → menor id.
            let mut resto: Vec<(String, u32, u16)> = Vec::new();
            for (forma, &(id, morph)) in &g.form_to_id {
                let chave = forma.to_lowercase();
                if forma.chars().all(|c| !c.is_uppercase()) {
                    forma_para_id.entry(chave.clone()).or_insert(id);
                    forma_para_morph.entry(chave).or_insert(morph);
                } else {
                    resto.push((chave, id, morph));
                }
            }
            resto.sort_unstable_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
            for (chave, id, morph) in resto {
                forma_para_id.entry(chave.clone()).or_insert(id);
                forma_para_morph.entry(chave).or_insert(morph);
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
    fn compilar(&self, texto: &str) -> (Vec<Token7>, Vec<String>, Vec<(String, String)>) {
        let mut tokens = Vec::new();
        let mut desconhecidas = Vec::new();
        // (palavra original, prefixo usado) dos resgates prefixais.
        let mut resgatadas: Vec<(String, String)> = Vec::new();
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
                    // léxico vira o token da raiz em vez de `<unk>`. É um
                    // paliativo: o prefixo pode não ser a raiz morfológica
                    // (o resgate é reportado ao chamador). Completo
                    // (palavra→k tokens) é arquitetural.
                    let mut resgatado: Option<(u32, u16, String)> = None;
                    let chars: Vec<char> = baixa.chars().collect();
                    for end in (3..chars.len()).rev() {
                        let pref: String = chars[..end].iter().collect();
                        if let Some(&id) = self.forma_para_id.get(&pref) {
                            let morph = self.forma_para_morph.get(&pref).copied().unwrap_or(0);
                            resgatado = Some((id, morph, pref));
                            break;
                        }
                    }
                    if let Some((id, morph, pref)) = resgatado {
                        resgatadas.push((baixa.clone(), pref));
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
        (tokens, desconhecidas, resgatadas)
    }

fn decompilar_desde(g: &mut TripleGrammar, tokens: &[Token7], inicio_contagem: usize) -> String {
        let mut palavras: Vec<String> = Vec::new();
        // Fim de sentença interno (lex 0) vira ponto e a próxima palavra
        // começa outra frase (Fase 7: `--continuar` encadeia sentenças;
        // antes o primeiro 0 truncava a saída). `fim_frase` guarda o
        // índice absoluto da palavra que termina a frase.
        let mut fim_frase: Vec<usize> = Vec::new();
        for (indice, t) in tokens.iter().enumerate() {
            if t.lex == 0 {
                if !palavras.is_empty() {
                    let idx = palavras.len() - 1;
                    if fim_frase.last() != Some(&idx) {
                        fim_frase.push(idx);
                    }
                }
                continue;
            }
            let forma_owned;
            let forma = if t.lex == LEX_UNK {
                "<unk>"
            } else if indice >= inicio_contagem && g.realizacao_lex_morph {
                forma_owned = g.realizar_forma(t.lex, t.morph);
                if forma_owned.is_empty() { "?" } else { forma_owned.as_str() }
            } else {
                g.lex_forms
                    .get(t.lex as usize)
                    .filter(|f| !f.is_empty())
                    .map(String::as_str)
                    .unwrap_or("?")
            };
            // Fase 7: markup residual (`{`, `}`, `|`, `=`) não é texto.
            if e_markup_residual(forma) {
                continue;
            }
            // Continuação de sublema gruda na palavra anterior (Fase 5,
            // item 2). Fase 7: só cola se a concatenação existir como
            // forma no GGUF (`form_to_id`); senão separa — evita
            // "sem lastro" tipo "interceptariamtreat".
            if t.is_continuation() && !palavras.is_empty() {
                let prev = palavras.last().unwrap();
                let cand = format!("{prev}{forma}");
                let ok = g.form_to_id.contains_key(&cand)
                    || g.form_to_id.contains_key(&cand.to_lowercase());
                if ok {
                    *palavras.last_mut().unwrap() = cand;
                } else {
                    palavras.push(forma.to_string());
                }
            } else {
                palavras.push(forma.to_string());
            }
        }
        if palavras.is_empty() {
            return String::new();
        }
        let mut out = String::new();
        for (i, p) in palavras.iter().enumerate() {
            if i > 0 {
                out.push(' ');
            }
            // Primeira palavra de cada frase é capitalizada.
            if i == 0 || fim_frase.contains(&(i - 1)) {
                out.push_str(&capitalizar(p));
            } else {
                out.push_str(p);
            }
            if fim_frase.contains(&i) {
                out.push('.');
            }
        }
        // A geração termina com `lex 0` depois do último token: fecha a frase.
        if !out.ends_with('.') {
            out.push('.');
        }
        out
    }
}

/// Formas que são só markup residual de wikitexto (`{`, `}`, `|`, `=`,
/// `[`, `]`, `<`, `>`): não devem aparecer no texto gerado. Só descarta o
/// token inteiro quando **todos** os caracteres são markup; pontuação
/// normal e palavras com markup no meio continuam.
fn e_markup_residual(forma: &str) -> bool {
    !forma.is_empty()
        && forma
            .chars()
            .all(|c| matches!(c, '{' | '}' | '|' | '=' | '[' | ']' | '<' | '>'))
}

/// Diagnóstico de bigramas (`AMADEUS_DIAG=1`).
///
/// Responde a uma pergunta diferente da taxa de acerto: os bigramas de
/// **lexema** que a geração produz existem no corpus? A tabela do CUBO pode
/// errar por composição de chave (morph/punct), mas se o par de palavras nem
/// aparece no corpus a causa é a sequência gerada, não a chave.
///
/// Variáveis: `AMADEUS_DIAG_CORPUS` (padrão `training/wikipedia_resampled`),
/// `AMADEUS_DIAG_ARQUIVOS` (padrão 300).
fn diagnostico_bigramas(g: &TripleGrammar, lexico: &Lexico, seqs: &[Vec<Token7>], offset: usize) {
    use std::collections::HashSet;

    let corpus = std::env::var("AMADEUS_DIAG_CORPUS")
        .unwrap_or_else(|_| "training/wikipedia_resampled".into());
    let arquivos: usize = std::env::var("AMADEUS_DIAG_ARQUIVOS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(300);

    let mut pares: HashSet<(u32, u32)> = HashSet::new();
    // Controle do instrumento: bigramas de linhas do próprio corpus devem
    // estar no conjunto quase sempre; se não estiverem, a medição está
    // errada (tokenização, filtro ou corpus diferente).
    let mut amostra: Vec<Vec<u32>> = Vec::new();
    let mut lidos = 0usize;
    if let Ok(dir) = std::fs::read_dir(&corpus) {
        for entry in dir.flatten().take(arquivos) {
            let p = entry.path();
            if p.extension().map(|e| e != "txt").unwrap_or(true) {
                continue;
            }
            let Ok(txt) = std::fs::read_to_string(&p) else { continue };
            lidos += 1;
            for linha in txt.lines() {
                // Mesmo tokenizador da geração (inclui fallback de
                // subpalavra), senão palavras partidas em `classific` +
                // `ação` no treino nunca casariam com a forma inteira.
                let (tokens, _, _) = lexico.compilar(linha);
                let ids: Vec<u32> = tokens.iter().map(|t| t.lex).collect();
                for par in ids.windows(2) {
                    pares.insert((par[0], par[1]));
                }
                if amostra.len() < 300 && ids.len() >= 2 {
                    amostra.push(ids);
                }
            }
        }
    }

    // Buckets de posição: 1, 2, 3, 4..10, 11+.
    let mut tot = [0usize; 5];
    let mut hit = [0usize; 5];
    let mut faltando: Vec<(u32, u32)> = Vec::new();
    let mut exemplo: Vec<String> = Vec::new();
    for seq in seqs {
        for i in offset..seq.len() {
            if i == 0 {
                continue;
            }
            let a = seq[i - 1].lex;
            let b = seq[i].lex;
            if a == 0 || b == 0 || a == LEX_UNK || b == LEX_UNK {
                continue;
            }
            let pos = i - offset + 1;
            let bucket = match pos {
                1 => 0,
                2 => 1,
                3 => 2,
                4..=10 => 3,
                _ => 4,
            };
            tot[bucket] += 1;
            if pares.contains(&(a, b)) {
                hit[bucket] += 1;
            } else if faltando.len() < 40 {
                faltando.push((a, b));
                if exemplo.len() < 8 {
                    let fa = |l: u32| {
                        g.lex_forms
                            .get(l as usize)
                            .filter(|f| !f.is_empty())
                            .cloned()
                            .unwrap_or_else(|| "?".into())
                    };
                    exemplo.push(format!("{} {}", fa(a), fa(b)));
                }
            }
        }
    }

    let mut c_tot = 0usize;
    let mut c_hit = 0usize;
    for ids in &amostra {
        for par in ids.windows(2) {
            c_tot += 1;
            if pares.contains(&(par[0], par[1])) {
                c_hit += 1;
            }
        }
    }

    let soma: usize = tot.iter().sum();
    let acertos: usize = hit.iter().sum();
    println!();
    println!(
        "▸ diag bigramas: {} sequência(s), corpus {} ({} arquivos, {} pares)",
        seqs.len(),
        corpus,
        lidos,
        pares.len()
    );
    println!(
        "  bigramas gerados no corpus: {acertos}/{soma} ({:.1}%)",
        acertos as f64 / soma.max(1) as f64 * 100.0
    );
    println!(
        "  controle (linhas do corpus): {c_hit}/{c_tot} ({:.1}%)",
        c_hit as f64 / c_tot.max(1) as f64 * 100.0
    );
    let nomes = ["1", "2", "3", "4-10", "11+"];
    for (k, nome) in nomes.iter().enumerate() {
        println!(
            "  posição {nome}: {}/{} ({:.1}%)",
            hit[k],
            tot[k],
            hit[k] as f64 / tot[k].max(1) as f64 * 100.0
        );
    }
    if !exemplo.is_empty() {
        println!("  exemplos fora do corpus: {}", exemplo.join(" | "));
    }
    if g.snn_passos > 0 {
        println!(
            "  modo SNN: lexema final manteve a previsão do CUBO em {}/{} ({:.1}%)",
            g.snn_mantidos,
            g.snn_passos,
            g.snn_mantidos as f64 / g.snn_passos as f64 * 100.0
        );
    }
    // Morfologia dos tokens vs a canônica da forma no léxico. A chave do
    // CUBO usa MORPH: se o T2 amostra flexão diferente da do Compiler no
    // treino, o contexto deixa de casar mesmo com o lexema certo.
    let mut m_ok = 0usize;
    let mut m_tot = 0usize;
    for seq in seqs {
        for t in seq {
            if t.lex == 0 || t.lex == LEX_UNK {
                continue;
            }
            let Some(forma) = g.lex_forms.get(t.lex as usize) else { continue };
            let Some(&(_, canon)) = g.form_to_id.get(&forma.to_lowercase()) else { continue };
            m_tot += 1;
            if (t.morph & !SUB_MORPH_CONT) == (canon & !SUB_MORPH_CONT) {
                m_ok += 1;
            }
        }
    }
    if m_tot > 0 {
        println!(
            "  morph canônico: {m_ok}/{m_tot} ({:.1}%)",
            m_ok as f64 / m_tot as f64 * 100.0
        );
    }
}

fn escore_sequencia_frase(prompt: &str, texto: &str) -> f64 {
    const FUNC: &[&str] = &["a","o","e","de","da","do","das","dos","em","no","na","nos","nas","por","pelo","pela","para","com","sem","que","se","como","mais","muito","já","foi","são","ser","está","estão","ao","aos","à","às","um","uma","uns","umas"];
    let palavras = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let prompt_ws = palavras(prompt);
    let conteudo_prompt: std::collections::HashSet<_> = prompt_ws.iter().filter(|w| !FUNC.contains(&w.as_str())).cloned().collect();
    let ws = palavras(texto);
    if ws.is_empty() { return f64::NEG_INFINITY; }
    let conjunto: std::collections::HashSet<_> = ws.iter().cloned().collect();
    let retencao = if conteudo_prompt.is_empty() { 0.0 } else { conteudo_prompt.intersection(&conjunto).count() as f64 / conteudo_prompt.len() as f64 };
    let sobreposicao = retencao;
    let distinct = conjunto.len() as f64 / ws.len() as f64;
    let frases = texto.matches(['.', '!', '?']).count().max(1) as f64;
    let func = ws.iter().filter(|w| FUNC.contains(&w.as_str())).count() as f64 / ws.len() as f64;
    3.0 * retencao + 2.0 * sobreposicao + distinct - 0.2 * (frases - 3.0).abs() - (func - 0.35).abs()
}

fn main() {
    let cfg = parse_args();

    println!("▸ carregando {}", cfg.modelo);
    let mut g = TripleGrammar::new(3);
    g.shard_dir = cfg.shards.clone();
    g.hier_shards_opt_in = cfg.hier_shards;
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
    g.hier.clause.top_p = cfg.top_p;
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
    if cfg.sem_bandas_lambda {
        g.hier.clause.lambdas_by_band = None;
        if let Some(f) = g.factored.as_mut() {
            for v in f.views.iter_mut() { v.lambdas_by_band = None; }
        }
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
    let (seed, desconhecidas, resgatadas) = lexico.compilar(&cfg.prompt);
    if !desconhecidas.is_empty() {
        eprintln!(
            "  aviso: {} palavra(s) fora do léxico: {}",
            desconhecidas.len(),
            desconhecidas.join(", ")
        );
    }
    if !resgatadas.is_empty() {
        let lista: Vec<String> = resgatadas
            .iter()
            .take(8)
            .map(|(w, p)| format!("{w}→{p}"))
            .collect();
        eprintln!(
            "  aviso: {} palavra(s) resgatadas por prefixo (raiz aproximada): {}{}",
            resgatadas.len(),
            lista.join(", "),
            if resgatadas.len() > 8 { "…" } else { "" }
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
    g.coerencia_prompt_lex = seed.iter().map(|t| t.lex).filter(|&lex| lex != 0).collect();
    g.coerencia_prompt_tem_numero = cfg
        .prompt
        .split_whitespace()
        .any(|w| TripleGrammar::forma_numerica(w.trim_matches(|c: char| !c.is_alphanumeric() && c != '.' && c != ',')));
    g.coerencia_prompt_pede_numero = TripleGrammar::prompt_pede_numero(&cfg.prompt);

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

    if cfg.memoria_enxuta {
        g.factored_deferred = None;
    }
    let usar_snn = !cfg.sem_snn && g.snn.is_some();
    // `--dois-fases` só é alcançado sem SNN; avisar em vez de ignorar calado.
    if cfg.dois_fases && usar_snn {
        eprintln!("  aviso: --dois-fases é ignorado com a SNN ativa; use --sem-snn junto");
    }
    let modo = if usar_snn {
        Modo::Snn
    } else if cfg.dois_fases {
        Modo::DuasFases
    } else {
        Modo::Cascata
    };
    let mut tempos = Vec::with_capacity(cfg.reps);
    // Sequências completas (semente + gerado) para o diagnóstico opcional
    // de bigramas (`AMADEUS_DIAG=1`).
    let mut seqs: Vec<Vec<Token7>> = Vec::new();
    let mut candidatos_frase: Vec<String> = Vec::new();

    for rep in 0..cfg.reps {
        if cfg.reset_geracao {
            g.reset_estado_geracao(Some(cfg.seed.wrapping_add(rep as u64)));
        }

        let inicio = Instant::now();
        let saida = if cfg.comparar {
            let cascata = g.generate(&seed, cfg.n);
            let snn = if g.snn.is_some() {
                g.generate_with_snn(&seed, cfg.n)
            } else {
                Vec::new()
            };
            println!();
            println!("[{rep}] cascata: {}", Lexico::decompilar_desde(&mut g, &cascata, seed.len()));
            if !snn.is_empty() {
                println!("[{rep}] snn:     {}", Lexico::decompilar_desde(&mut g, &snn, seed.len()));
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

        let mut saida = saida;
        // `--continuar`: a geração para no primeiro `lex == 0` (ponto).
        // Retoma com o histórico atual (sentença seguinte) até completar
        // `n` tokens novos. Sem isso, prompts como "o Brasil é um país
        // grande" rendem poucas palavras.
        if cfg.coerencia_parada_natural {
            // Ordem 7: sem retomada. Se a primeira frase natural veio
            // antes de 15 tokens novos, retoma só até esse piso e para
            // no fim de frase seguinte.
            if let Some(mut out) = saida.take() {
                let mut voltas = 0;
                while out.len().saturating_sub(seed.len()) < 15.min(cfg.n) && voltas < 12 {
                    let falta = cfg.n - out.len().saturating_sub(seed.len());
                    let antes = out.len();
                    out = gerar_bloco(&mut g, modo, &out, falta);
                    voltas += 1;
                    if out.len() <= antes {
                        break;
                    }
                }
                saida = Some(out);
            }
        } else if cfg.continuar {
            if let Some(mut out) = saida.take() {
                let mut voltas = 0;
                while out.len().saturating_sub(seed.len()) < cfg.n && voltas < 12 {
                    let falta = cfg.n - out.len().saturating_sub(seed.len());
                    let antes = out.len();
                    out = gerar_bloco(&mut g, modo, &out, falta);
                    voltas += 1;
                    if out.len() <= antes {
                        // O sampler de parágrafo devolveu 0 (fim de texto):
                        // sem um token de fronteira a próxima chamada
                        // repetiria o mesmo 0. Injeta o ponto e segue.
                        out.push(Token7::new(
                            0,
                            morph_from_class(
                                amadeus::amadeus_m::token7::CLASS_PONTUACAO,
                                0,
                                0,
                                0,
                                0,
                            ),
                        ));
                    }
                }
                saida = Some(out);
            }
        }

        if let Some(out) = saida {
            let novos = out.len().saturating_sub(seed.len());
            seqs.push(out.clone());
            let texto = Lexico::decompilar_desde(&mut g, &out, seed.len());
            if cfg.coerencia_sequencia_frase {
                candidatos_frase.push(texto);
            } else {
                println!();
                println!("[{rep}] {texto}");
            }
            if cfg.verboso {
                println!("      {} tokens novos", novos);
            }
            // Densidade e "lastro" (Fase 7): tokens por palavra e
            // distribuição da contagem unigram das palavras geradas.
            let mut palavras = 0usize;
            let (mut freq, mut med, mut rara, mut zero) = (0usize, 0usize, 0usize, 0usize);
            let mut soma_cnt = 0.0f64;
            for t in out.iter().skip(seed.len()) {
                if t.is_continuation()
                    || t.morph_class() == amadeus::amadeus_m::token7::CLASS_PONTUACAO
                    || t.lex == 0
                {
                    continue;
                }
                palavras += 1;
                let c = g.hier.clause.unigram.get(&t.lex).copied().unwrap_or(0.0) as f64;
                soma_cnt += c;
                if c >= 100.0 { freq += 1; }
                else if c >= 10.0 { med += 1; }
                else if c > 0.0 { rara += 1; }
                else { zero += 1; }
            }
            if palavras > 0 && !cfg.coerencia_sequencia_frase {
                println!(
                    "      {novos} tokens / {palavras} palavras = {:.2} tok/palavra | lastro: freq {freq} | med {med} | rara {rara} | fora {zero} | cnt médio {:.1}",
                    novos as f64 / palavras as f64,
                    soma_cnt / palavras as f64
                );
            }
        }
    }

    if cfg.coerencia_sequencia_frase {
        if let Some((idx, texto)) = candidatos_frase.iter().enumerate().max_by(|a, b| {
            escore_sequencia_frase(&cfg.prompt, a.1).partial_cmp(&escore_sequencia_frase(&cfg.prompt, b.1)).unwrap_or(std::cmp::Ordering::Equal)
        }) {
            println!();
            println!("[0] {texto}");
            println!("      reranqueio frase: candidato {idx}/{} | escore {:.3}", candidatos_frase.len(), escore_sequencia_frase(&cfg.prompt, texto));
        }
    }

    if std::env::var("AMADEUS_DIAG").is_ok_and(|v| v != "0") {
        diagnostico_bigramas(&g, &lexico, &seqs, seed.len());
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
    if cfg.superficie.lex_morph {
        let total_superficie = g.superficie_acertos + g.superficie_fallbacks + g.superficie_reparos;
        println!(
            "▸ superfície lex+morph: acertos {}/{} ({:.1}%) | fallbacks {} | reparos {}",
            g.superficie_acertos,
            total_superficie,
            if total_superficie > 0 {
                g.superficie_acertos as f64 / total_superficie as f64 * 100.0
            } else {
                0.0
            },
            g.superficie_fallbacks,
            g.superficie_reparos
        );
    }
    if cfg.coerencia_reranqueio || cfg.coerencia_portao_numero || cfg.coerencia_entidades || cfg.portao_digito.total || cfg.portao_digito.excecao {
        println!(
            "▸ coerência Ordem 7: reranqueios {} | números bloqueados {} | entidades escolhidas {}",
            g.coerencia_reranqueios, g.coerencia_numeros_bloqueados, g.coerencia_entidades_escolhidas
        );
    }
    if cfg.diagnostico_mecanismo {
        let d = &g.diagnostico;
        let n = d.amostras_massa.max(1) as f64;
        let ordens: Vec<String> = d
            .soma_fracoes_ordem
            .iter()
            .enumerate()
            .map(|(i, soma)| format!("ordem{}={:.6}", i + 1, soma / n))
            .collect();
        println!(
            "▸ diagnóstico mecanismo: amostras={} {} unigrama={:.6} graph={:.6} podada_rel={:.6} entropia_bits={:.4} suporte_medio={:.1} candidato_suporte={}/{} prob_candidato_media={:.6}",
            d.amostras_massa,
            ordens.join(" "),
            d.soma_fracao_unigrama / n,
            d.soma_fracao_graph / n,
            d.soma_fracao_podada_relativa / n,
            d.soma_entropia_bits / n,
            d.soma_suporte as f64 / n,
            d.candidato_no_suporte,
            d.candidato_total,
            if d.candidato_total > 0 {
                d.soma_prob_candidato / d.candidato_total as f64
            } else {
                0.0
            }
        );
        println!("▸ {}", cfg.clause.diagnostico(&g.hier.clause));
        println!("▸ {}", cfg.superficie.diagnostico());
        println!("▸ {}", cfg.portao_digito.diagnostico());
        println!(
            "▸ explore por etapa: cubo={}/{} t2={}/{} t3={}/{} snn={}/{} fatorado={}/{}",
            g.hier.clause.explore_disparos,
            g.hier.clause.explore_tentativas,
            d.explore_t2_disparos,
            d.explore_t2_tentativas,
            d.explore_t3_disparos,
            d.explore_t3_tentativas,
            d.explore_snn_disparos,
            d.explore_snn_tentativas,
            g.factored.as_ref().map(|f| f.explore_disparos).unwrap_or(0),
            g.factored.as_ref().map(|f| f.explore_tentativas).unwrap_or(0)
        );
    }
    let (lk, ht) = (g.hier.clause.lookups, g.hier.clause.hits);
    if lk > 0 {
        println!(
            "▸ contexto: {ht}/{lk} consultas acertaram ({:.2}%); o resto caiu no unigram",
            ht as f64 / lk as f64 * 100.0
        );
        let por_ordem: Vec<String> = (1..g.hier.clause.lookups_ordem.len())
            .filter(|&n| g.hier.clause.lookups_ordem[n] > 0)
            .map(|n| {
                let l = g.hier.clause.lookups_ordem[n];
                let h = g.hier.clause.hits_ordem[n];
                format!("n={n}: {h}/{l} ({:.1}%)", h as f64 / l as f64 * 100.0)
            })
            .collect();
        if !por_ordem.is_empty() {
            println!("▸ por ordem: {}", por_ordem.join(" | "));
        }
    }
}

#[cfg(test)]
mod testes_markup {
    use super::e_markup_residual;

    #[test]
    fn markup_puro_e_descartado() {
        for f in ["{", "}", "|", "=", "{|}", "[]", "<>"] {
            assert!(e_markup_residual(f), "{f} deveria ser markup");
        }
    }

    #[test]
    fn texto_e_pontuacao_passam() {
        for f in ["casa", "<unk>", ".", ",", "a=b", "«", "»", "0"] {
            assert!(!e_markup_residual(f), "{f} não deveria ser markup");
        }
    }
}
