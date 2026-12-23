//! Consolidação offline dos shards clause da Ordem 3.
//!
//! Lê GGUF e diretório de shards originais sem alterá-los, soma pending,
//! todos os shards clause canônicos e table por chave e lexema, e escreve
//! diretório novo com um registro por chave. Particiona por hash da chave
//! em arquivos temporários para não manter todos os contextos em RAM.

use amadeus::amadeus_m::ctx_table::Candidate;
use amadeus::amadeus_m::shard::escrever_shard_registros;
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use serde_json::json;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

struct Cfg {
    modelo: String,
    shards: PathBuf,
    saida: PathBuf,
    buckets: usize,
}

fn uso() -> ! {
    eprintln!(
        "uso: consolida_shards_clause --modelo GGUF --shards DIR --saida DIR [--buckets N]"
    );
    std::process::exit(2);
}

fn parse_args() -> Cfg {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut modelo = None;
    let mut shards = None;
    let mut saida = None;
    let mut buckets = 128usize;
    let mut i = 0;
    while i < args.len() {
        let nome = args[i].as_str();
        let valor = args.get(i + 1).cloned().unwrap_or_else(|| uso());
        match nome {
            "--modelo" => modelo = Some(valor),
            "--shards" => shards = Some(PathBuf::from(valor)),
            "--saida" => saida = Some(PathBuf::from(valor)),
            "--buckets" => {
                buckets = valor.parse().unwrap_or_else(|_| uso());
                if buckets == 0 || buckets > 4096 {
                    uso();
                }
            }
            _ => uso(),
        }
        i += 2;
    }
    Cfg {
        modelo: modelo.unwrap_or_else(|| uso()),
        shards: shards.unwrap_or_else(|| uso()),
        saida: saida.unwrap_or_else(|| uso()),
        buckets,
    }
}

fn hash_chave(key: u64) -> u64 {
    let mut x = key.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

fn escrever_registro_bucket(
    writers: &mut [BufWriter<File>],
    key: u64,
    items: &[Candidate],
) -> std::io::Result<()> {
    let indice = (hash_chave(key) as usize) % writers.len();
    let w = &mut writers[indice];
    w.write_all(&key.to_le_bytes())?;
    w.write_all(&(items.len() as u32).to_le_bytes())?;
    for c in items {
        w.write_all(&c.lex.to_le_bytes())?;
        w.write_all(&c.count().to_le_bytes())?;
    }
    Ok(())
}

fn ler_exato(reader: &mut impl Read, buf: &mut [u8]) -> std::io::Result<bool> {
    let mut lidos = 0;
    while lidos < buf.len() {
        let n = reader.read(&mut buf[lidos..])?;
        if n == 0 {
            return Ok(lidos == 0);
        }
        lidos += n;
    }
    Ok(true)
}

fn bytes_dir_shards(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .filter(|e| e.path().extension().is_some_and(|x| x == "cuboshard"))
                .filter_map(|e| e.metadata().ok())
                .map(|m| m.len())
                .sum()
        })
        .unwrap_or(0)
}

fn main() {
    let cfg = parse_args();
    let inicio = Instant::now();
    let entrada_canonica = cfg.shards.canonicalize().unwrap_or_else(|e| {
        eprintln!("erro nos shards de entrada: {e}");
        std::process::exit(1);
    });
    if cfg.saida.exists() {
        let vazia = std::fs::read_dir(&cfg.saida)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if !vazia {
            eprintln!("erro: saída já existe e não está vazia: {}", cfg.saida.display());
            std::process::exit(1);
        }
        if cfg.saida.canonicalize().ok().as_ref() == Some(&entrada_canonica) {
            eprintln!("erro: saída igual à entrada");
            std::process::exit(1);
        }
    } else if let Err(e) = std::fs::create_dir_all(&cfg.saida) {
        eprintln!("erro ao criar saída: {e}");
        std::process::exit(1);
    }
    if cfg.saida.canonicalize().ok().as_ref() == Some(&entrada_canonica) {
        eprintln!("erro: saída igual à entrada");
        std::process::exit(1);
    }

    let bytes_antes = bytes_dir_shards(&cfg.shards);
    let mut grammar = TripleGrammar::new(3);
    grammar.shard_dir = Some(cfg.shards.to_string_lossy().into_owned());
    if let Err(e) = grammar.load_gguf(&cfg.modelo) {
        eprintln!("erro ao carregar modelo: {e}");
        std::process::exit(1);
    }
    let clause = &mut grammar.hier.clause;
    let total_lex = clause.total_lex;
    let contextos_table = clause.table.len();
    let candidatos_table = clause.table.candidate_count();
    let contextos_pending = clause.pending.len();
    let candidatos_pending = clause.pending.candidate_count();
    let contextos_shards = clause.shards.as_ref().map(|s| s.total_contexts()).unwrap_or(0);
    let arquivos_shards = clause.shards.as_ref().map(|s| s.len()).unwrap_or(0);
    let indice_ram_antes = clause.shards.as_ref().map(|s| s.index_bytes()).unwrap_or(0);

    let tmp = cfg.saida.join(".tmp-buckets");
    if let Err(e) = std::fs::create_dir_all(&tmp) {
        eprintln!("erro ao criar temporário: {e}");
        std::process::exit(1);
    }
    let mut writers: Vec<BufWriter<File>> = Vec::with_capacity(cfg.buckets);
    for i in 0..cfg.buckets {
        let path = tmp.join(format!("bucket-{i:04}.bin"));
        match File::create(&path) {
            Ok(file) => writers.push(BufWriter::with_capacity(1 << 20, file)),
            Err(e) => {
                eprintln!("erro ao criar bucket: {e}");
                std::process::exit(1);
            }
        }
    }

    let mut registros_antes = 0usize;
    let mut candidatos_antes = 0usize;
    let mut erro: Option<std::io::Error> = None;
    {
        let mut registrar = |key: u64, items: &[Candidate]| {
            if erro.is_some() {
                return;
            }
            registros_antes += 1;
            candidatos_antes += items.len();
            if let Err(e) = escrever_registro_bucket(&mut writers, key, items) {
                erro = Some(e);
            }
        };
        for (key, items, _) in clause.pending.iter() {
            registrar(key, items);
        }
        if let Some(store) = clause.shards.as_mut() {
            store.para_cada_registro(|key, items, _| registrar(key, items));
        }
        for (key, items, _) in clause.table.iter() {
            registrar(key, items);
        }
    }
    for writer in &mut writers {
        if let Err(e) = writer.flush() {
            erro.get_or_insert(e);
        }
    }
    drop(writers);
    if let Some(e) = erro {
        eprintln!("erro ao particionar fontes: {e}");
        std::process::exit(1);
    }
    let segundos_particao = inicio.elapsed().as_secs_f64();

    let mut contextos_depois = 0usize;
    let mut candidatos_depois = 0usize;
    let mut arquivos_depois = 0usize;
    for i in 0..cfg.buckets {
        let bucket_path = tmp.join(format!("bucket-{i:04}.bin"));
        let file = File::open(&bucket_path).unwrap_or_else(|e| {
            eprintln!("erro ao abrir bucket: {e}");
            std::process::exit(1);
        });
        let mut reader = BufReader::with_capacity(1 << 20, file);
        let mut agregado: HashMap<u64, HashMap<u32, f64>> = HashMap::new();
        loop {
            let mut key_bytes = [0u8; 8];
            match ler_exato(&mut reader, &mut key_bytes) {
                Ok(true) => {}
                Ok(false) => break,
                Err(e) => {
                    eprintln!("erro ao ler bucket: {e}");
                    std::process::exit(1);
                }
            }
            let key = u64::from_le_bytes(key_bytes);
            let mut n_bytes = [0u8; 4];
            if !ler_exato(&mut reader, &mut n_bytes).unwrap_or(false) {
                eprintln!("bucket truncado");
                std::process::exit(1);
            }
            let n = u32::from_le_bytes(n_bytes) as usize;
            let entrada = agregado.entry(key).or_default();
            for _ in 0..n {
                let mut lex_bytes = [0u8; 4];
                let mut cnt_bytes = [0u8; 4];
                if !ler_exato(&mut reader, &mut lex_bytes).unwrap_or(false)
                    || !ler_exato(&mut reader, &mut cnt_bytes).unwrap_or(false)
                {
                    eprintln!("bucket truncado em candidato");
                    std::process::exit(1);
                }
                let lex = u32::from_le_bytes(lex_bytes);
                let cnt = f32::from_le_bytes(cnt_bytes) as f64;
                *entrada.entry(lex).or_insert(0.0) += cnt;
            }
        }
        let mut registros: Vec<(u64, Vec<Candidate>)> = agregado
            .into_iter()
            .map(|(key, candidatos)| {
                let mut pares: Vec<(u32, f64)> = candidatos.into_iter().collect();
                pares.sort_unstable_by_key(|&(lex, _)| lex);
                let items = pares
                    .into_iter()
                    .map(|(lex, cnt)| Candidate::new(lex, cnt as f32))
                    .collect::<Vec<_>>();
                (key, items)
            })
            .collect();
        registros.sort_unstable_by_key(|&(key, _)| key);
        contextos_depois += registros.len();
        candidatos_depois += registros.iter().map(|(_, items)| items.len()).sum::<usize>();
        if !registros.is_empty() {
            let path = cfg.saida.join(format!("{arquivos_depois:05}.cuboshard"));
            if let Err(e) = escrever_shard_registros(&path, &registros, total_lex) {
                eprintln!("erro ao escrever shard consolidado: {e}");
                std::process::exit(1);
            }
            arquivos_depois += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let bytes_depois = bytes_dir_shards(&cfg.saida);
    let resumo = json!({
        "modelo": cfg.modelo,
        "shards_entrada": cfg.shards.to_string_lossy(),
        "saida": cfg.saida.to_string_lossy(),
        "buckets": cfg.buckets,
        "fontes": {
            "arquivos_shards": arquivos_shards,
            "contextos_shards": contextos_shards,
            "contextos_table": contextos_table,
            "candidatos_table": candidatos_table,
            "contextos_pending": contextos_pending,
            "candidatos_pending": candidatos_pending,
            "registros_total": registros_antes,
            "candidatos_total": candidatos_antes,
            "bytes_shards": bytes_antes,
            "indice_ram_bytes": indice_ram_antes
        },
        "consolidado": {
            "arquivos": arquivos_depois,
            "contextos": contextos_depois,
            "candidatos": candidatos_depois,
            "bytes_shards": bytes_depois
        },
        "segundos_particao": segundos_particao,
        "segundos_total": inicio.elapsed().as_secs_f64(),
        "total_lex": total_lex
    });
    println!("{}", serde_json::to_string_pretty(&resumo).unwrap());
}
