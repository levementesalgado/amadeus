//! Cache de massa held-out para as Ordens 1, 2 e 3.
//!
//! Lê artigos já selecionados pelo orquestrador, compila somente formas
//! presentes no inventário persistido do GGUF e grava agregados por token
//! ouro em JSONL. Forma fora do inventário vira fronteira de segmento e
//! nunca cria id novo. O binário não estima parâmetro, não amostra texto
//! e não altera modelo, shards ou corpus.

use amadeus::amadeus_m::compiler::completar_features;
use amadeus::amadeus_m::hierarchical::compute_clause_depths;
use amadeus::amadeus_m::syntax::assign_dependencies;
use amadeus::amadeus_m::token7::{morph_from_class, Token7, CLASS_PONTUACAO};
use std::collections::HashMap;
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use serde_json::json;
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug)]
struct Cfg {
    modelo: String,
    shards: Option<String>,
    corpus_dir: PathBuf,
    artigos_lista: PathBuf,
    saida: PathBuf,
    max_tokens_artigo: usize,
}

fn uso() -> ! {
    eprintln!(
        "uso: mede_massa_heldout --modelo GGUF --shards DIR --corpus-dir DIR \
         --artigos-lista ARQUIVO --saida JSONL [--max-tokens-artigo N]"
    );
    std::process::exit(2);
}

fn parse_args() -> Cfg {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut modelo = None;
    let mut shards = None;
    let mut corpus_dir = None;
    let mut artigos_lista = None;
    let mut saida = None;
    let mut max_tokens_artigo = 1500usize;
    let mut i = 0usize;
    while i < args.len() {
        let nome = args[i].as_str();
        let valor = args.get(i + 1).cloned().unwrap_or_else(|| uso());
        match nome {
            "--modelo" => modelo = Some(valor),
            "--shards" => shards = Some(valor),
            "--corpus-dir" => corpus_dir = Some(PathBuf::from(valor)),
            "--artigos-lista" => artigos_lista = Some(PathBuf::from(valor)),
            "--saida" => saida = Some(PathBuf::from(valor)),
            "--max-tokens-artigo" => {
                max_tokens_artigo = valor.parse().unwrap_or_else(|_| uso());
                if max_tokens_artigo == 0 {
                    uso();
                }
            }
            _ => uso(),
        }
        i += 2;
    }
    Cfg {
        modelo: modelo.unwrap_or_else(|| uso()),
        shards,
        corpus_dir: corpus_dir.unwrap_or_else(|| uso()),
        artigos_lista: artigos_lista.unwrap_or_else(|| uso()),
        saida: saida.unwrap_or_else(|| uso()),
        max_tokens_artigo,
    }
}

/// Mesmo filtro de frase usado na estimação histórica das bandas.
fn frase_em_ingles(texto: &str) -> bool {
    let lower = texto.to_lowercase();
    let n = texto.split_whitespace().count().max(1) as f32;
    const EN: &[&str] = &[
        " the ", " of ", " and ", " to ", " in ", " is ", " that ", " it ", " for ", " with ",
        " as ", " was ", " on ", " be ", " at ", " by ", " this ", " have ", " from ", " or ",
        " an ", " they ", " which ", " are ", " will ", " not ", " but ", " can ",
    ];
    const PT: &[&str] = &[
        " de ", " que ", " e ", " a ", " o ", " os ", " as ", " um ", " uma ", " para ",
        " com ", " não ", " se ", " na ", " no ", " por ", " mas ", " foi ", " do ", " da ",
        " dos ", " das ", " uma ", " também ", " então ", " porque ", " quando ", " muito ",
        " era ", " ela ", " pelo ", " pela ",
    ];
    let en: usize = EN.iter().map(|w| lower.matches(w).count()).sum();
    let pt: usize = PT.iter().map(|w| lower.matches(w).count()).sum();
    if pt >= 2 {
        return false;
    }
    (en as f32 / n) > 0.06 && en >= 2
}

/// Mesma tokenização superficial do Compiler histórico.
fn tokenizar(texto: &str) -> Vec<String> {
    let mut palavras = Vec::with_capacity(texto.len() / 6 + 1);
    let mut atual = String::new();
    let mut chars = texto.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_alphanumeric()
            || (ch == '-'
                && !atual.is_empty()
                && chars.peek().is_some_and(|c| c.is_alphanumeric()))
        {
            atual.push(ch);
        } else {
            if !atual.is_empty() {
                palavras.push(std::mem::take(&mut atual));
            }
            if !ch.is_whitespace() {
                palavras.push(ch.to_string());
            }
        }
    }
    if !atual.is_empty() {
        palavras.push(atual);
    }
    palavras
}

fn eh_pontuacao_conhecida(forma: &str) -> bool {
    matches!(
        forma,
        "," | "." | "!" | "?" | ";" | ":" | "-" | "\"" | "(" | ")" | "..."
    )
}

fn caminho_artigo(corpus_dir: &Path, nome: &str) -> Option<PathBuf> {
    let direto = corpus_dir.join(nome);
    if direto.is_file() {
        return Some(direto);
    }
    let com_txt = corpus_dir.join(format!("{nome}.txt"));
    if com_txt.is_file() {
        return Some(com_txt);
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn fechar_segmento(
    grammar: &mut TripleGrammar,
    artigo: &str,
    soma_unigrama: f64,
    segmento: &mut Vec<Token7>,
    out: &mut BufWriter<File>,
    avaliados: &mut usize,
    alvos_lex_zero: &mut usize,
    segmentos: &mut usize,
) {
    if segmento.is_empty() {
        return;
    }
    *segmentos += 1;
    let com_deps = assign_dependencies(segmento);
    let depths = compute_clause_depths(&com_deps);
    // Mesma fronteira do treino hierárquico: nova cláusula depois de
    // pontuação com punct 1..4. O segmento held-out é uma frase sem o
    // terminador final removido pelo split, mas pode conter vírgula,
    // ponto e vírgula e dois pontos.
    let mut clause_starts = vec![0usize];
    for i in 1..com_deps.len() {
        let prev = &com_deps[i - 1];
        if prev.morph_class() == CLASS_PONTUACAO && (1..=4).contains(&prev.punct) {
            clause_starts.push(i);
        }
    }
    for i in 1..com_deps.len() {
        let alvo = com_deps[i].lex;
        if alvo == 0 {
            *alvos_lex_zero += 1;
        }
        let cache = grammar.hier.clause.cache_massa_token(
            &com_deps[..i],
            &depths[..i],
            alvo,
            soma_unigrama,
        );
        let ordens: Vec<serde_json::Value> = cache
            .ordens
            .iter()
            .map(|ordem| {
                json!([
                    ordem.oportunidade,
                    ordem.hit,
                    ordem.soma_contexto,
                    ordem.contagem_ouro,
                    ordem.candidatos,
                    ordem.total_por_faixa,
                    ordem.mantido_poda_1,
                    ordem.mantido_poda_2,
                    ordem.hit_somado,
                    ordem.soma_contexto_somado,
                    ordem.contagem_ouro_somado,
                    ordem.candidatos_somado,
                    ordem.total_por_faixa_somado,
                    ordem.mantido_poda_2_somado,
                    ordem.fontes,
                    ordem.fontes_shard,
                    ordem.primeiro_shard,
                    ordem.ouro_em_pending,
                    ordem.ouro_em_primeiro_shard,
                    ordem.ouro_so_fonte_posterior,
                    ordem.ouro_so_table,
                    ordem.table_tem_chave,
                    ordem.pending_tem_chave,
                    ordem.mantidos_limiares,
                    ordem.mantidos_limiares_somado
                ])
            })
            .collect();
        let clause_start = clause_starts.iter().copied().rfind(|&a| a <= i).unwrap_or(0);
        let distancia_fronteira = i - clause_start;
        let registro = json!({
            "tipo": "token",
            "artigo": artigo,
            "faixa_ouro": cache.faixa_ouro,
            "unigrama_ouro": cache.unigrama_ouro,
            "posicao_segmento": i,
            "tamanho_segmento": com_deps.len(),
            "inicio_clausula": clause_start,
            "distancia_fronteira": distancia_fronteira,
            "profundidade_alvo": depths.get(i).copied().unwrap_or(0),
            "profundidade_anterior": depths.get(i - 1).copied().unwrap_or(0),
            "classe_ouro": com_deps[i].morph_class(),
            "classe_anterior": com_deps[i - 1].morph_class(),
            "lex_ouro": alvo,
            "lex_anterior": com_deps[i - 1].lex,
            "ordens": ordens
        });
        writeln!(out, "{registro}").unwrap();
        *avaliados += 1;
    }
    segmento.clear();
}

fn main() {
    let cfg = parse_args();
    let inicio = Instant::now();
    let lista = std::fs::read_to_string(&cfg.artigos_lista).unwrap_or_else(|e| {
        eprintln!("erro ao ler lista de artigos: {e}");
        std::process::exit(1);
    });
    let artigos: Vec<String> = lista
        .lines()
        .map(str::trim)
        .filter(|linha| !linha.is_empty() && !linha.starts_with('#'))
        .map(str::to_string)
        .collect();
    if artigos.is_empty() {
        eprintln!("erro: lista de artigos vazia");
        std::process::exit(2);
    }

    let mut grammar = TripleGrammar::new(3);
    grammar.shard_dir = cfg.shards.clone();
    if let Err(e) = grammar.load_gguf(&cfg.modelo) {
        eprintln!("erro ao carregar modelo: {e}");
        std::process::exit(1);
    }
    let soma_unigrama = grammar.hier.clause.unigram_sum() as f64;
    let efetivos = grammar.hier.clause.parametros_massa_efetivos();
    let lambdas: Vec<[f64; 3]> = {
        let cache_vazio = grammar.hier.clause.cache_massa_token(&[], &[], 0, soma_unigrama);
        cache_vazio.lambdas_por_ordem_e_faixa
    };

    if let Some(parent) = cfg.saida.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent).unwrap_or_else(|e| {
            eprintln!("erro ao criar diretório de saída: {e}");
            std::process::exit(1);
        });
    }
    let arquivo = File::create(&cfg.saida).unwrap_or_else(|e| {
        eprintln!("erro ao criar saída: {e}");
        std::process::exit(1);
    });
    let mut out = BufWriter::new(arquivo);
    let (lex_distintos, hash24_distintos, lex_em_colisao, pares_colisao) = {
        let mut por_hash: HashMap<u32, Vec<u32>> = HashMap::new();
        for &lex in grammar.hier.clause.unigram.keys() {
            let hash24 = (lex ^ (lex >> 16)) & 0xFFFFFF;
            por_hash.entry(hash24).or_default().push(lex);
        }
        let mut em_colisao = 0usize;
        let mut pares = 0usize;
        for grupo in por_hash.values() {
            if grupo.len() > 1 {
                em_colisao += grupo.len();
                pares += grupo.len() * (grupo.len() - 1) / 2;
            }
        }
        (
            grammar.hier.clause.unigram.len(),
            por_hash.len(),
            em_colisao,
            pares,
        )
    };
    let metadata = json!({
        "tipo": "metadata",
        "versao_cache": 3,
        "limiares_poda_cache": [0.0, 0.5, 0.9999, 2.0],
        "modelo": cfg.modelo,
        "shards": cfg.shards,
        "corpus_dir": cfg.corpus_dir.to_string_lossy(),
        "artigos_solicitados": artigos.len(),
        "max_tokens_artigo": cfg.max_tokens_artigo,
        "ordem_clause": grammar.hier.clause.order,
        "dim_mask_clause": grammar.hier.clause.dim_mask,
        "parametros_padrao_clause": {
            "peso_unigrama": efetivos.unigram_weight,
            "support_minimo": efetivos.min_support,
            "poda_minima": efetivos.min_cand_count
        },
        "total_lex": grammar.hier.clause.total_lex,
        "soma_unigrama": soma_unigrama,
        "lambdas_por_ordem_e_faixa": lambdas,
        "graph_incluido": false,
        "shards_clause": grammar.hier.clause.shards.as_ref().map(|s| s.len()).unwrap_or(0),
        "contextos_shard_clause": grammar.hier.clause.shards.as_ref().map(|s| s.total_contexts()).unwrap_or(0),
        "contextos_table_clause": grammar.hier.clause.table.len(),
        "contextos_pending_clause": grammar.hier.clause.pending.len(),
        "lex_distintos_unigrama": lex_distintos,
        "hash24_distintos": hash24_distintos,
        "lex_em_colisao_hash24": lex_em_colisao,
        "pares_colisao_hash24": pares_colisao,
        "oov": "fronteira_de_segmento_sem_criar_id"
    });
    writeln!(out, "{metadata}").unwrap();

    let mut total_avaliados = 0usize;
    let mut total_oov = 0usize;
    let mut total_brutos = 0usize;

    for artigo in &artigos {
        let caminho = caminho_artigo(&cfg.corpus_dir, artigo).unwrap_or_else(|| {
            eprintln!("erro: artigo não encontrado no corpus: {artigo}");
            std::process::exit(1);
        });
        let texto = std::fs::read_to_string(&caminho).unwrap_or_else(|e| {
            eprintln!("erro ao ler artigo {artigo}: {e}");
            std::process::exit(1);
        });
        let mut frases = 0usize;
        let mut frases_ingles = 0usize;
        let mut tokens_brutos = 0usize;
        let mut tokens_conhecidos = 0usize;
        let mut tokens_oov = 0usize;
        let mut segmentos = 0usize;
        let mut avaliados = 0usize;
        let mut alvos_lex_zero = 0usize;
        let mut restantes = cfg.max_tokens_artigo;

        for frase in texto.split(['.', '!', '?']) {
            if restantes == 0 {
                break;
            }
            if frase.trim().len() <= 10 {
                continue;
            }
            if frase_em_ingles(frase) {
                frases_ingles += 1;
                continue;
            }
            frases += 1;
            let formas = tokenizar(frase);
            let formas = &formas[..formas.len().min(restantes)];
            restantes -= formas.len();
            tokens_brutos += formas.len();

            let mut segmento: Vec<Token7> = Vec::new();
            for forma in formas {
                let baixa = forma.to_lowercase();
                let resolvido = grammar.form_to_id.get(&baixa).copied().or_else(|| {
                    if eh_pontuacao_conhecida(&baixa) {
                        Some((0, morph_from_class(CLASS_PONTUACAO, 0, 0, 0, 0)))
                    } else {
                        None
                    }
                });
                match resolvido {
                    Some((lex, morph)) => {
                        tokens_conhecidos += 1;
                        let mut token = Token7::new(lex, morph);
                        let classe = token.morph_class();
                        let graph = grammar.graph.get(&lex).copied();
                        completar_features(&mut token, forma, classe, graph);
                        segmento.push(token);
                    }
                    None => {
                        tokens_oov += 1;
                        fechar_segmento(
                            &mut grammar,
                            artigo,
                            soma_unigrama,
                            &mut segmento,
                            &mut out,
                            &mut avaliados,
                            &mut alvos_lex_zero,
                            &mut segmentos,
                        );
                    }
                }
            }
            fechar_segmento(
                &mut grammar,
                artigo,
                soma_unigrama,
                &mut segmento,
                &mut out,
                &mut avaliados,
                &mut alvos_lex_zero,
                &mut segmentos,
            );
        }

        total_avaliados += avaliados;
        total_oov += tokens_oov;
        total_brutos += tokens_brutos;
        let resumo = json!({
            "tipo": "artigo",
            "artigo": artigo,
            "arquivo": caminho.file_name().map(|n| n.to_string_lossy().into_owned()),
            "frases": frases,
            "frases_ingles_descartadas": frases_ingles,
            "tokens_brutos": tokens_brutos,
            "tokens_conhecidos": tokens_conhecidos,
            "tokens_oov": tokens_oov,
            "segmentos": segmentos,
            "tokens_avaliados": avaliados,
            "alvos_lex_zero": alvos_lex_zero,
            "teto_atingido": restantes == 0
        });
        writeln!(out, "{resumo}").unwrap();
    }

    let fim = json!({
        "tipo": "fim",
        "artigos": artigos.len(),
        "tokens_brutos": total_brutos,
        "tokens_oov": total_oov,
        "tokens_avaliados": total_avaliados,
        "segundos": inicio.elapsed().as_secs_f64()
    });
    writeln!(out, "{fim}").unwrap();
    out.flush().unwrap();
    println!(
        "cache held-out: {} artigos, {} tokens avaliados, {} OOV, {:.2}s",
        artigos.len(),
        total_avaliados,
        total_oov,
        inicio.elapsed().as_secs_f64()
    );
}
