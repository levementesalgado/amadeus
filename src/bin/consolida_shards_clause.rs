//! Consolidação offline dos shards clause da Ordem 3.
//!
//! Lê GGUF e diretório de shards originais sem alterá-los, soma pending,
//! todos os shards clause canônicos e table por chave e lexema, e escreve
//! diretório novo com um registro por chave. Particiona por hash da chave
//! em arquivos temporários para não manter todos os contextos em RAM.
//! Ao final escreve `consolidado-clause.json`, marcador que impede o
//! loader de somar pending e table já embutidos. Modos somente leitura
//! verificam marcador e adotam consolidado antigo sem marcador somente
//! com prova contra o diretório legado.

use amadeus::amadeus_m::ctx_table::Candidate;
use amadeus::amadeus_m::ctx_table::merge_sorted;
use amadeus::amadeus_m::shard::{
    AdocaoConsolidadoAntigo, MANIFESTO_CONSOLIDADO_SCHEMA, MANIFESTO_CONSOLIDADO_VERSAO,
    ManifestoConsolidado, ShardStore, agora_iso8601_utc, escrever_manifesto_consolidado,
    escrever_shard_registros, gravar_cache_validacao, ler_manifesto_consolidado, sha256_arquivo,
};
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use serde_json::json;
use std::fs::File;
use std::io::{BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::collections::HashSet;
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Modo {
    Consolidar,
    Verificar,
    AdotarAntigo,
}

struct Cfg {
    modo: Modo,
    modelo: String,
    shards: PathBuf,
    saida: Option<PathBuf>,
    legado: Option<PathBuf>,
    buckets: usize,
    amostra_chaves: usize,
    ferramenta_commit: Option<String>,
}

fn uso() -> ! {
    eprintln!(
        "uso:\n  consolida_shards_clause --migrar --modelo GGUF --shards DIR_LEGADO --saida DIR_NOVO [--buckets N] [--ferramenta-commit SHA]\n  consolida_shards_clause --verificar --modelo GGUF --shards DIR_CONSOLIDADO\n  consolida_shards_clause --adotar-consolidado-antigo --modelo GGUF --shards DIR_CANDIDATO --legado DIR_LEGADO [--amostra-chaves N] [--ferramenta-commit SHA]\n\nmigração escreve diretório novo, preserva o legado, escreve o manifesto por último e verifica o resultado antes de anunciar sucesso"
    );
    std::process::exit(2);
}

fn ferramenta(commit: &Option<String>) -> String {
    match commit
        .clone()
        .or_else(|| std::env::var("AMADEUS_COMMIT").ok())
        .filter(|v| !v.trim().is_empty())
    {
        Some(commit) => format!("consolida_shards_clause@{commit}"),
        None => "consolida_shards_clause@commit-desconhecido".into(),
    }
}

fn parse_args() -> Cfg {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut modo = Modo::Consolidar;
    let mut modelo = None;
    let mut shards = None;
    let mut saida = None;
    let mut legado = None;
    let mut buckets = 128usize;
    let mut amostra_chaves = 10_000usize;
    let mut ferramenta_commit = None;
    let mut i = 0;
    while i < args.len() {
        let nome = args[i].as_str();
        match nome {
            "--migrar" => {
                modo = Modo::Consolidar;
                i += 1;
                continue;
            }
            "--verificar" => {
                modo = Modo::Verificar;
                i += 1;
                continue;
            }
            "--adotar-consolidado-antigo" => {
                modo = Modo::AdotarAntigo;
                i += 1;
                continue;
            }
            _ => {}
        }
        let valor = args.get(i + 1).cloned().unwrap_or_else(|| uso());
        match nome {
            "--modelo" => modelo = Some(valor),
            "--shards" => shards = Some(PathBuf::from(valor)),
            "--saida" => saida = Some(PathBuf::from(valor)),
            "--legado" => legado = Some(PathBuf::from(valor)),
            "--ferramenta-commit" => ferramenta_commit = Some(valor),
            "--buckets" => {
                buckets = valor.parse().unwrap_or_else(|_| uso());
                if buckets == 0 || buckets > 4096 {
                    uso();
                }
            }
            "--amostra-chaves" => {
                amostra_chaves = valor.parse().unwrap_or_else(|_| uso());
                if amostra_chaves == 0 {
                    uso();
                }
            }
            _ => uso(),
        }
        i += 2;
    }
    if modo == Modo::Consolidar && saida.is_none() {
        uso();
    }
    if modo == Modo::AdotarAntigo && legado.is_none() {
        uso();
    }
    Cfg {
        modo,
        modelo: modelo.unwrap_or_else(|| uso()),
        shards: shards.unwrap_or_else(|| uso()),
        saida,
        legado,
        buckets,
        amostra_chaves,
        ferramenta_commit,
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

fn sair_erro(contexto: &str, erro: impl std::fmt::Display) -> ! {
    eprintln!("erro {contexto}: {erro}");
    std::process::exit(1);
}

fn verificar_dir(modelo: &str, shards: &Path) -> serde_json::Value {
    let manifesto = match ler_manifesto_consolidado(shards) {
        Ok(Some(manifesto)) => manifesto,
        Ok(None) => sair_erro(
            "na verificação",
            "diretório sem consolidado-clause.json; ausência de marcador significa legado, não consolidado verificável",
        ),
        Err(e) => sair_erro("na verificação", e),
    };
    if let Err(e) = manifesto.validar_modelo(Path::new(modelo)) {
        sair_erro("na verificação", e);
    }
    let _ = gravar_cache_validacao(shards, Path::new(modelo), &manifesto.modelo_sha256);
    let mut store = ShardStore::open_dir(shards)
        .unwrap_or_else(|e| sair_erro("ao abrir shards", e));
    if let Err(e) = manifesto.validar_diretorio(shards) {
        sair_erro("na verificação", e);
    }
    if let Err(e) = manifesto.validar_store(&store) {
        sair_erro("na verificação", e);
    }
    let mut chaves: HashSet<u64> = HashSet::with_capacity(manifesto.contextos);
    let mut registros = 0usize;
    let mut candidatos = 0usize;
    let mut duplicadas = 0usize;
    store.para_cada_registro(|key, items, _| {
        registros += 1;
        candidatos += items.len();
        if !chaves.insert(key) {
            duplicadas += 1;
        }
    });
    if duplicadas > 0 || registros != manifesto.contextos || candidatos != manifesto.candidatos {
        sair_erro(
            "na verificação",
            format!(
                "registros={registros} candidatos={candidatos} chaves_duplicadas={duplicadas}; manifesto contextos={} candidatos={}",
                manifesto.contextos, manifesto.candidatos
            ),
        );
    }
    json!({
        "verificado": true,
        "shards": shards.to_string_lossy(),
        "modelo": modelo,
        "modelo_sha256": manifesto.modelo_sha256,
        "contextos": registros,
        "candidatos": candidatos,
        "bytes_shards": manifesto.bytes_shards,
        "chaves_duplicadas": duplicadas,
    })
}

fn verificar(cfg: &Cfg) {
    println!(
        "{}",
        serde_json::to_string_pretty(&verificar_dir(&cfg.modelo, &cfg.shards)).unwrap()
    );
}

fn adotar_antigo(cfg: &Cfg) {
    let legado = cfg.legado.as_ref().unwrap();
    match ler_manifesto_consolidado(&cfg.shards) {
        Ok(None) => {}
        Ok(Some(_)) => sair_erro(
            "na adoção",
            "diretório já tem consolidado-clause.json; use --verificar",
        ),
        Err(e) => sair_erro("na adoção", e),
    }
    match ler_manifesto_consolidado(legado) {
        Ok(None) => {}
        Ok(Some(_)) => sair_erro(
            "na adoção",
            "diretório --legado tem marcador de consolidado; prova exige legado sem marcador",
        ),
        Err(e) => sair_erro("na adoção", e),
    }
    if cfg.shards.canonicalize().ok() == legado.canonicalize().ok() {
        sair_erro("na adoção", "candidato e legado são o mesmo diretório");
    }

    let mut candidato = ShardStore::open_dir(&cfg.shards)
        .unwrap_or_else(|e| sair_erro("ao abrir candidato", e));
    let contextos_candidato = candidato.total_contexts();
    let candidatos_candidato = candidato.total_candidates_header();
    let bytes_candidato = candidato.bytes_on_disk();
    let arquivos_candidato = candidato.arquivos();
    if contextos_candidato == 0 {
        sair_erro("na adoção", "candidato sem contextos clause");
    }
    let passo = (contextos_candidato / cfg.amostra_chaves).max(1);
    let mut amostra: Vec<(u64, Vec<Candidate>)> = Vec::new();
    let mut indice = 0usize;
    let mut chaves_candidato: HashSet<u64> = HashSet::with_capacity(contextos_candidato);
    let mut duplicadas = 0usize;
    candidato.para_cada_registro(|key, items, _| {
        if !chaves_candidato.insert(key) {
            duplicadas += 1;
        }
        if indice.is_multiple_of(passo) && amostra.len() < cfg.amostra_chaves {
            amostra.push((key, items.to_vec()));
        }
        indice += 1;
    });
    if duplicadas > 0 {
        sair_erro(
            "na adoção",
            format!("candidato tem {duplicadas} chaves duplicadas; não é consolidado íntegro"),
        );
    }

    let mut grammar = TripleGrammar::new(3);
    grammar.shard_dir = Some(legado.to_string_lossy().into_owned());
    if let Err(e) = grammar.load_gguf(&cfg.modelo) {
        sair_erro("ao carregar modelo e legado", e);
    }
    if grammar.hier.clause.clause_consolidado() {
        sair_erro("na adoção", "legado carregou como consolidado");
    }
    let mut chaves_legado: HashSet<u64> = HashSet::new();
    for (key, _, _) in grammar.hier.clause.pending.iter() {
        chaves_legado.insert(key);
    }
    if let Some(store) = grammar.hier.clause.shards.as_mut() {
        store.para_cada_registro(|key, _, _| {
            chaves_legado.insert(key);
        });
    }
    for (key, _, _) in grammar.hier.clause.table.iter() {
        chaves_legado.insert(key);
    }
    if chaves_legado.len() != contextos_candidato {
        sair_erro(
            "na adoção",
            format!(
                "contextos únicos do legado={} diferem do candidato={}",
                chaves_legado.len(),
                contextos_candidato
            ),
        );
    }
    if chaves_legado != chaves_candidato {
        sair_erro("na adoção", "conjunto de chaves do candidato difere do legado");
    }

    let mut candidatos_conferidos = 0usize;
    for (key, esperado_candidato) in &amostra {
        let mut esperado: Vec<Candidate> = Vec::new();
        if let Some(view) = grammar.hier.clause.pending.get(*key) {
            esperado.extend_from_slice(view.items);
        }
        if let Some(store) = grammar.hier.clause.shards.as_mut() {
            for (_indice, items, _sum) in store.fontes_chave(*key) {
                merge_sorted(&mut esperado, &items, 1.0);
            }
        }
        if let Some(view) = grammar.hier.clause.table.get(*key) {
            let items = view.items.to_vec();
            merge_sorted(&mut esperado, &items, 1.0);
        }
        if esperado.len() != esperado_candidato.len() {
            sair_erro(
                "na adoção",
                format!(
                    "chave {key}: candidato tem {} candidatos, soma do legado tem {}",
                    esperado_candidato.len(),
                    esperado.len()
                ),
            );
        }
        for (obtido, esperado) in esperado_candidato.iter().zip(esperado.iter()) {
            let tolerancia = 0.002 + esperado.count() * 0.001;
            let lex_obtido = obtido.lex;
            let lex_esperado = esperado.lex;
            if lex_obtido != lex_esperado
                || (obtido.count() - esperado.count()).abs() > tolerancia
            {
                sair_erro(
                    "na adoção",
                    format!(
                        "chave {key} lex {}: candidato={} soma_legado={} tolerancia={}",
                        lex_obtido,
                        obtido.count(),
                        esperado.count(),
                        tolerancia
                    ),
                );
            }
            candidatos_conferidos += 1;
        }
    }

    let modelo_sha256 = sha256_arquivo(Path::new(&cfg.modelo))
        .unwrap_or_else(|e| sair_erro("ao hashear modelo", e));
    let manifesto = ManifestoConsolidado {
        schema: MANIFESTO_CONSOLIDADO_SCHEMA.into(),
        versao: MANIFESTO_CONSOLIDADO_VERSAO,
        inclui_pending: true,
        inclui_table: true,
        buckets: None,
        contextos: contextos_candidato,
        candidatos: candidatos_candidato,
        bytes_shards: bytes_candidato,
        arquivos: arquivos_candidato,
        modelo_sha256,
        ferramenta: ferramenta(&cfg.ferramenta_commit),
        criado_em: agora_iso8601_utc(),
        adocao: Some(AdocaoConsolidadoAntigo {
            legado_contextos_unicos: chaves_legado.len(),
            amostra_chaves: amostra.len(),
            amostra_candidatos_conferidos: candidatos_conferidos,
            prova: "conjunto completo de chaves igual ao legado e amostra determinística de distribuições igual à soma pending+shards+table dentro da requantização".into(),
        }),
    };
    let caminho = escrever_manifesto_consolidado(&cfg.shards, &manifesto)
        .unwrap_or_else(|e| sair_erro("ao escrever manifesto", e));
    let verificacao = verificar_dir(&cfg.modelo, &cfg.shards);
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "adotado": true,
            "manifesto": caminho.to_string_lossy(),
            "contextos": contextos_candidato,
            "candidatos": candidatos_candidato,
            "amostra_chaves": amostra.len(),
            "amostra_candidatos_conferidos": candidatos_conferidos,
            "verificacao_pos_adocao": verificacao,
            "legado_preservado": legado.to_string_lossy(),
            "reversao": "apontar --shards para o diretório legado; adoção só adicionou o manifesto ao candidato",
        }))
        .unwrap()
    );
}

fn main() {
    let cfg = parse_args();
    match cfg.modo {
        Modo::Verificar => {
            verificar(&cfg);
            return;
        }
        Modo::AdotarAntigo => {
            adotar_antigo(&cfg);
            return;
        }
        Modo::Consolidar => {}
    }
    let saida = cfg.saida.clone().unwrap();
    match ler_manifesto_consolidado(&cfg.shards) {
        Ok(None) => {}
        Ok(Some(_)) => {
            eprintln!("erro: entrada já é consolidado com marcador; reconsolidar somaria pending e table de novo");
            std::process::exit(1);
        }
        Err(e) => {
            eprintln!("erro no manifesto da entrada: {e}");
            std::process::exit(1);
        }
    }
    let inicio = Instant::now();
    let entrada_canonica = cfg.shards.canonicalize().unwrap_or_else(|e| {
        eprintln!("erro nos shards de entrada: {e}");
        std::process::exit(1);
    });
    if saida.exists() {
        let vazia = std::fs::read_dir(&saida)
            .map(|mut entries| entries.next().is_none())
            .unwrap_or(false);
        if !vazia {
            eprintln!("erro: saída já existe e não está vazia: {}", saida.display());
            std::process::exit(1);
        }
        if saida.canonicalize().ok().as_ref() == Some(&entrada_canonica) {
            eprintln!("erro: saída igual à entrada");
            std::process::exit(1);
        }
    } else if let Err(e) = std::fs::create_dir_all(&saida) {
        eprintln!("erro ao criar saída: {e}");
        std::process::exit(1);
    }
    if saida.canonicalize().ok().as_ref() == Some(&entrada_canonica) {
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

    let tmp = saida.join(".tmp-buckets");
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
    drop(grammar);

    let mut contextos_depois = 0usize;
    let mut candidatos_depois = 0usize;
    let mut arquivos_depois = 0usize;
    for i in 0..cfg.buckets {
        let bucket_path = tmp.join(format!("bucket-{i:04}.bin"));
        let file = File::open(&bucket_path).unwrap_or_else(|e| {
            eprintln!("erro ao abrir bucket: {e}");
            std::process::exit(1);
        });
        let mut bytes = Vec::new();
        if let Err(e) = std::io::Read::read_to_end(&mut BufReader::with_capacity(1 << 20, file), &mut bytes) {
            eprintln!("erro ao ler bucket: {e}");
            std::process::exit(1);
        }
        let mut pares: Vec<(u64, u32, f64)> = Vec::new();
        let mut off = 0usize;
        while off < bytes.len() {
            if off + 12 > bytes.len() {
                eprintln!("bucket truncado");
                std::process::exit(1);
            }
            let key = u64::from_le_bytes(bytes[off..off + 8].try_into().unwrap());
            let n = u32::from_le_bytes(bytes[off + 8..off + 12].try_into().unwrap()) as usize;
            off += 12;
            if off + n * 8 > bytes.len() {
                eprintln!("bucket truncado em candidato");
                std::process::exit(1);
            }
            for _ in 0..n {
                let lex = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                let cnt = f32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap()) as f64;
                pares.push((key, lex, cnt));
                off += 8;
            }
        }
        drop(bytes);
        pares.sort_unstable_by_key(|&(key, lex, _)| (key, lex));
        let mut agregados: Vec<(u64, Vec<(u32, f64)>)> = Vec::new();
        for (key, lex, cnt) in pares {
            if agregados.last().map(|(k, _)| *k) != Some(key) {
                agregados.push((key, Vec::new()));
            }
            let items = &mut agregados.last_mut().unwrap().1;
            if let Some(ultimo) = items.last_mut().filter(|(l, _)| *l == lex) {
                ultimo.1 += cnt;
            } else {
                items.push((lex, cnt));
            }
        }
        let registros: Vec<(u64, Vec<Candidate>)> = agregados
            .into_iter()
            .map(|(key, items)| {
                (
                    key,
                    items
                        .into_iter()
                        .map(|(lex, cnt)| Candidate::new(lex, cnt as f32))
                        .collect(),
                )
            })
            .collect();
        contextos_depois += registros.len();
        candidatos_depois += registros.iter().map(|(_, items)| items.len()).sum::<usize>();
        if !registros.is_empty() {
            let path = saida.join(format!("{arquivos_depois:05}.cuboshard"));
            if let Err(e) = escrever_shard_registros(&path, &registros, total_lex) {
                eprintln!("erro ao escrever shard consolidado: {e}");
                std::process::exit(1);
            }
            arquivos_depois += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&tmp);
    let bytes_depois = bytes_dir_shards(&saida);
    let modelo_sha256 = sha256_arquivo(Path::new(&cfg.modelo)).unwrap_or_else(|e| {
        eprintln!("erro ao hashear modelo: {e}");
        std::process::exit(1);
    });
    let lista_arquivos_depois = ShardStore::open_dir(&saida)
        .map(|store| store.arquivos())
        .unwrap_or_else(|e| {
            eprintln!("erro ao reler shards consolidados para manifesto: {e}");
            std::process::exit(1);
        });
    let manifesto = ManifestoConsolidado {
        schema: MANIFESTO_CONSOLIDADO_SCHEMA.into(),
        versao: MANIFESTO_CONSOLIDADO_VERSAO,
        inclui_pending: true,
        inclui_table: true,
        buckets: Some(cfg.buckets),
        contextos: contextos_depois,
        candidatos: candidatos_depois,
        bytes_shards: bytes_depois,
        arquivos: lista_arquivos_depois,
        modelo_sha256: modelo_sha256.clone(),
        ferramenta: ferramenta(&cfg.ferramenta_commit),
        criado_em: agora_iso8601_utc(),
        adocao: None,
    };
    let caminho_manifesto = escrever_manifesto_consolidado(&saida, &manifesto)
        .unwrap_or_else(|e| {
            eprintln!("erro ao escrever manifesto consolidado: {e}");
            std::process::exit(1);
        });
    let verificacao = verificar_dir(&cfg.modelo, &saida);
    let resumo = json!({
        "modelo": cfg.modelo,
        "shards_entrada": cfg.shards.to_string_lossy(),
        "saida": saida.to_string_lossy(),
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
            "manifesto": caminho_manifesto.to_string_lossy(),
            "modelo_sha256": modelo_sha256,
            "arquivos": arquivos_depois,
            "contextos": contextos_depois,
            "candidatos": candidatos_depois,
            "bytes_shards": bytes_depois
        },
        "verificacao_pos_migracao": verificacao,
        "legado_preservado": cfg.shards.to_string_lossy(),
        "reversao": "apontar --shards para o diretório legado preservado; migração não sobrescreve a entrada",
        "segundos_particao": segundos_particao,
        "segundos_total": inicio.elapsed().as_secs_f64(),
        "total_lex": total_lex
    });
    println!("{}", serde_json::to_string_pretty(&resumo).unwrap());
}
