//! Harness de medição da AMADEUS.
//!
//! Existe para que os números do artigo sejam reproduzíveis, e não para
//! substituir o `perf`. As regras que ele implementa vêm da seção 5 do
//! `artigo/AMADEUS-artigo.md`:
//!
//! - afinidade fixa (`--cpu`), para tirar o agendador da variância;
//! - repetições com média, desvio, p50 e p95 (não só média);
//! - RSS do processo antes e depois, lido de `/proc/self/status`;
//! - identificação da máquina (CPU, caches, governor) impressa junto;
//! - saída `chave=valor`, fácil de colar em planilha e de cruzar com
//!   `perf stat` rodando por fora.
//!
//! O harness mede a estrutura, não o modelo: as cargas sintéticas usam a
//! mesma `CtxTable` do CUBO. Se um modelo for passado, ele também mede a
//! geração real.
//!
//! Uso:
//! ```bash
//! cargo run --release --bin harness_medicao -- --reps 10 --iters 1000000
//! cargo run --release --bin harness_medicao -- --cpu 2 --reps 15 --tabela 2000000
//! taskset -c 2 perf stat -e cycles,instructions,L1-dcache-load-misses,LLC-load-misses \
//!   ./target/release/harness_medicao --reps 1 --iters 5000000
//! cargo run --release --bin harness_medicao -- --modelo modelo.gguf --reps 5
//! cargo run --release --bin harness_medicao -- \
//!   --modelo modelo.gguf --shards training/clause_shards \
//!   --sem-sintetico --so-pegada
//! ```
//!
//! Para `perf`, use `--reps 1` e `--iters` grande: uma execução longa e
//! contínua dá contadores melhores que dez curtas.

use amadeus::amadeus_m::ctx_table::CtxTable;
use amadeus::amadeus_m::shard::ShardStore;
use std::hint::black_box;
use std::time::Instant;

// ─── configuração ───

struct Cfg {
    reps: usize,
    iters: usize,
    tabela: usize,
    cpu: Option<usize>,
    modelo: Option<String>,
    shards: Option<String>,
    /// Só carregar o modelo e imprimir a pegada; não gera.
    so_pegada: bool,
    /// Não construir a tabela sintética (isola o RSS do modelo).
    sem_sintetico: bool,
}

fn parse_args() -> Cfg {
    let mut cfg = Cfg {
        reps: 10,
        iters: 1_000_000,
        tabela: 200_000,
        cpu: None,
        modelo: None,
        shards: None,
        so_pegada: false,
        sem_sintetico: false,
    };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut val = |nome: &str| {
            args.next().unwrap_or_else(|| {
                eprintln!("falta valor para {nome}");
                std::process::exit(2);
            })
        };
        match a.as_str() {
            "--reps" => cfg.reps = val("--reps").parse().unwrap_or(10),
            "--iters" => cfg.iters = val("--iters").parse().unwrap_or(1_000_000),
            "--tabela" => cfg.tabela = val("--tabela").parse().unwrap_or(200_000),
            "--cpu" => cfg.cpu = val("--cpu").parse().ok(),
            "--modelo" => cfg.modelo = Some(val("--modelo")),
            "--shards" => cfg.shards = Some(val("--shards")),
            "--so-pegada" => cfg.so_pegada = true,
            "--sem-sintetico" => cfg.sem_sintetico = true,
            "-h" | "--help" => {
                println!(
                    "harness_medicao [--reps N] [--iters N] [--tabela N] [--cpu ID] \
                     [--modelo caminho] [--shards diretório] [--so-pegada] [--sem-sintetico]"
                );
                std::process::exit(0);
            }
            outro => {
                eprintln!("argumento desconhecido: {outro}");
                std::process::exit(2);
            }
        }
    }
    if cfg.reps == 0 {
        cfg.reps = 1;
    }
    cfg
}

// ─── ambiente ───

fn pin_cpu(cpu: usize) -> bool {
    // SAFETY: CPU_SET/sched_setaffinity recebem um cpu_set_t inicializado
    // com zero. O chamado afeta só este processo.
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_SET(cpu, &mut set);
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set) == 0
    }
}

fn rss_kb() -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS"))
                .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse().ok()))
        })
        .unwrap_or(0)
}

fn read_trim(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn cpu_model() -> String {
    read_trim("/proc/cpuinfo")
        .unwrap_or_default()
        .lines()
        .find(|l| l.starts_with("model name"))
        .and_then(|l| l.split(':').nth(1))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "desconhecido".into())
}

fn cache_info() -> String {
    let base = "/sys/devices/system/cpu/cpu0/cache";
    let Ok(entries) = std::fs::read_dir(base) else {
        return "caches: indisponível".into();
    };
    let mut caches: Vec<(u32, String)> = Vec::new();
    for e in entries.flatten() {
        let p = e.path();
        let level = read_trim(&format!("{}/level", p.display())).unwrap_or_default();
        let kind = read_trim(&format!("{}/type", p.display())).unwrap_or_default();
        let size = read_trim(&format!("{}/size", p.display())).unwrap_or_default();
        if let Ok(l) = level.parse::<u32>() {
            caches.push((l, format!("L{l}-{kind} {size}")));
        }
    }
    caches.sort();
    caches
        .into_iter()
        .map(|(_, s)| s)
        .collect::<Vec<_>>()
        .join(" | ")
}

fn governor() -> String {
    read_trim("/sys/devices/system/cpu/cpu0/cpufreq/scaling_governor")
        .unwrap_or_else(|| "indisponível".into())
}

// ─── estatística ───

struct Stats {
    n: usize,
    media: f64,
    desvio: f64,
    p50: f64,
    p95: f64,
    min: f64,
    max: f64,
}

fn stats(mut v: Vec<f64>) -> Stats {
    let n = v.len();
    if n == 0 {
        return Stats { n: 0, media: 0.0, desvio: 0.0, p50: 0.0, p95: 0.0, min: 0.0, max: 0.0 };
    }
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let media = v.iter().sum::<f64>() / n as f64;
    let var = v.iter().map(|x| (x - media).powi(2)).sum::<f64>() / n as f64;
    let p = |q: f64| {
        let i = ((n - 1) as f64 * q).round() as usize;
        v[i.min(n - 1)]
    };
    Stats {
        n,
        media,
        desvio: var.sqrt(),
        p50: p(0.50),
        p95: p(0.95),
        min: v[0],
        max: v[n - 1],
    }
}

fn report(nome: &str, ns_por_op: Vec<f64>, ops: usize, extra: &str) {
    let s = stats(ns_por_op);
    let thr = 1e9 / s.media.max(1e-9);
    println!(
        "carga={nome} reps={} ops_por_rep={ops} ns_media={:.1} ns_desvio={:.1} ns_p50={:.1} ns_p95={:.1} ns_min={:.1} ns_max={:.1} ops_s={:.0}{}",
        s.n, s.media, s.desvio, s.p50, s.p95, s.min, s.max, thr, extra
    );
}

// ─── cargas ───

/// Preenche a tabela com `n` contextos de ~3 candidatos cada.
fn construir_tabela(n: usize) -> CtxTable {
    let mut t = CtxTable::with_capacity(n);
    for i in 0..n {
        let key = 0xA5A5_0000_0000_0000u64 ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        // Candidatos derivados de i, para que a distribuição não seja trivial
        // (sempre o mesmo lex) nem patológica (cada contexto com 100 lexemas).
        let base = (i as u32).wrapping_mul(7) % 4_000;
        t.add(key, base, 1.0);
        t.add(key, (base + 13) % 4_000, 2.0);
        if i % 3 == 0 {
            t.add(key, (base + 29) % 4_000, 1.0);
        }
    }
    t
}

fn carga_insercao(cfg: &Cfg) {
    let n = cfg.tabela;
    let mut tempos = Vec::with_capacity(cfg.reps);
    let mut bytes = 0usize;
    let mut indice = 0usize;
    let rss0 = rss_kb();
    for _ in 0..cfg.reps {
        let t0 = Instant::now();
        let t = construir_tabela(n);
        tempos.push(t0.elapsed().as_nanos() as f64 / n as f64);
        bytes = t.memory_bytes() / n;
        indice = t.index_bytes() / n;
        black_box(&t);
        drop(t);
    }
    let rss1 = rss_kb();
    report(
        "ctx_table_insercao",
        tempos,
        n,
        &format!(" bytes_por_entrada={bytes} bytes_indice_por_entrada={indice} rss_kb_antes={rss0} rss_kb_depois={rss1}"),
    );
}

fn carga_lookup(cfg: &Cfg, t: &CtxTable, n: usize) {
    let reps = cfg.reps;
    let iters = cfg.iters;

    // Chaves válidas, geradas uma vez. `quente` repete um conjunto pequeno
    // (cabe em cache); `frio` percorre a tabela inteira em ordem embaralhada.
    let mut rng = fastrand::Rng::with_seed(42);
    let quente_n = 4_096.min(n);
    let mut quente: Vec<u64> = (0..quente_n)
        .map(|i| 0xA5A5_0000_0000_0000u64 ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .collect();
    let mut frio: Vec<u64> = (0..n)
        .map(|i| 0xA5A5_0000_0000_0000u64 ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .collect();
    rng.shuffle(&mut quente);
    rng.shuffle(&mut frio);

    let mut tempos_quente = Vec::with_capacity(reps);
    for _ in 0..reps {
        let t0 = Instant::now();
        let mut acc = 0.0f32;
        for i in 0..iters {
            if let Some(v) = t.get(quente[i % quente.len()]) {
                acc += v.sum;
            }
        }
        black_box(acc);
        tempos_quente.push(t0.elapsed().as_nanos() as f64 / iters as f64);
    }
    report("ctx_table_lookup_quente", tempos_quente, iters, "");

    let mut tempos_frio = Vec::with_capacity(reps);
    for _ in 0..reps {
        let t0 = Instant::now();
        let mut acc = 0.0f32;
        for i in 0..iters {
            if let Some(v) = t.get(frio[i % frio.len()]) {
                acc += v.sum;
            }
        }
        black_box(acc);
        tempos_frio.push(t0.elapsed().as_nanos() as f64 / iters as f64);
    }
    report("ctx_table_lookup_frio", tempos_frio, iters, "");

    // Consulta negativa: mede o custo de descobrir que o contexto não existe.
    let ausentes: Vec<u64> = (0..4096u64)
        .map(|i| 0xDEAD_0000_0000_0000u64 ^ i.wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .collect();
    let mut tempos_miss = Vec::with_capacity(reps);
    for _ in 0..reps {
        let t0 = Instant::now();
        let mut acc = 0usize;
        for i in 0..iters {
            if t.get(ausentes[i % ausentes.len()]).is_none() {
                acc += 1;
            }
        }
        black_box(acc);
        tempos_miss.push(t0.elapsed().as_nanos() as f64 / iters as f64);
    }
    report("ctx_table_lookup_ausente", tempos_miss, iters, "");
}

fn carga_shard(cfg: &Cfg, t: &CtxTable, n: usize) {
    let dir = std::env::temp_dir().join(format!("amadeus_harness_{}", std::process::id()));
    let Ok(mut store) = ShardStore::open(&dir) else {
        eprintln!("shard: não foi possível criar {dir:?}");
        return;
    };
    let t0 = Instant::now();
    if let Err(e) = store.flush(t, 1.0) {
        eprintln!("shard: flush falhou: {e}");
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let tempo_flush = t0.elapsed().as_secs_f64();
    let disco = store.bytes_on_disk();
    let indice = store.index_bytes();

    let mut rng = fastrand::Rng::with_seed(7);
    let mut chaves: Vec<u64> = (0..n)
        .map(|i| 0xA5A5_0000_0000_0000u64 ^ (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
        .collect();
    rng.shuffle(&mut chaves);

    let mut tempos = Vec::with_capacity(cfg.reps);
    for _ in 0..cfg.reps {
        let t0 = Instant::now();
        let mut acc = 0.0f32;
        for i in 0..cfg.iters {
            if let Some(v) = store.get_key(chaves[i % chaves.len()]) {
                acc += v.sum;
            }
        }
        black_box(acc);
        tempos.push(t0.elapsed().as_nanos() as f64 / cfg.iters as f64);
    }
    report(
        "shard_lookup",
        tempos,
        cfg.iters,
        &format!(
            " flush_s={tempo_flush:.3} disco_bytes={disco} indice_bytes={indice} contextos={}",
            store.total_contexts()
        ),
    );

    let _ = std::fs::remove_dir_all(&dir);
}

fn pegada_cubo(nome: &str, c: &amadeus::amadeus_m::hypercube::HyperCube) {
    let n = c.table.len();
    let mem = c.table.memory_bytes();
    let idx = c.table.index_bytes();
    let por = if n > 0 { mem / n } else { 0 };
    let por_idx = if n > 0 { idx / n } else { 0 };
    println!(
        "cubo nivel={nome} contextos={n} memoria_bytes={mem} indice_bytes={idx} bytes_por_entrada={por} bytes_indice_por_entrada={por_idx}"
    );
    if let Some(s) = c.shards.as_ref() {
        println!(
            "cubo nivel={nome} shards={} contextos_shard={} disco_bytes={} indice_shard_bytes={}",
            s.len(),
            s.total_contexts(),
            s.bytes_on_disk(),
            s.index_bytes()
        );
    }
}

fn carga_geracao(cfg: &Cfg, modelo: &str) {
    use amadeus::amadeus_m::hierarchical::compute_clause_depths;
    use amadeus::amadeus_m::syntax::assign_dependencies;
    use amadeus::amadeus_m::token7::Token7;
    use amadeus::amadeus_m::triple_grammar::TripleGrammar;

    let mut g = TripleGrammar::new(3);
    if let Some(d) = &cfg.shards {
        g.shard_dir = Some(d.clone());
    }
    let t0 = Instant::now();
    let loaded = if modelo.ends_with(".gguf") {
        g.load_gguf(modelo)
    } else {
        g.load(modelo)
    };
    if let Err(e) = loaded {
        eprintln!("modelo: falha ao carregar {modelo}: {e}");
        return;
    }
    let load_s = t0.elapsed().as_secs_f64();
    eprintln!("modelo: load_s={:.3} rss_kb={}", load_s, rss_kb());

    // Pegada por nível. Com shard, `table` fica vazia e o custo é o índice
    // compacto em RAM mais as páginas do mmap (que o RSS só mostra conforme
    // são tocadas).
    pegada_cubo("clause", &g.hier.clause);
    pegada_cubo("sentence", &g.hier.sentence);
    pegada_cubo("paragraph", &g.hier.paragraph);
    pegada_cubo("text", &g.hier.text);
    let mem: usize = [&g.hier.clause, &g.hier.sentence, &g.hier.paragraph, &g.hier.text]
        .iter()
        .map(|c| c.table.memory_bytes())
        .sum();
    let idx: usize = [&g.hier.clause, &g.hier.sentence, &g.hier.paragraph, &g.hier.text]
        .iter()
        .map(|c| c.table.index_bytes())
        .sum();
    let ctx: usize = [&g.hier.clause, &g.hier.sentence, &g.hier.paragraph, &g.hier.text]
        .iter()
        .map(|c| c.table.len())
        .sum();
    let idx_shard: usize = [&g.hier.clause, &g.hier.sentence, &g.hier.paragraph, &g.hier.text]
        .iter()
        .filter_map(|c| c.shards.as_ref())
        .map(|s| s.index_bytes())
        .sum();
    println!(
        "cubo_total contextos={ctx} memoria_bytes={mem} indice_bytes={idx} indice_shard_bytes={idx_shard} load_s={load_s:.3} rss_kb={}",
        rss_kb()
    );

    if cfg.so_pegada {
        return;
    }

    // Semente com lexemas reais do modelo, para a geração não parar no
    // primeiro token por falta de contexto.
    let semente: Vec<Token7> = g
        .lex_forms
        .iter()
        .enumerate()
        .filter(|(_, f)| !f.is_empty())
        .take(4)
        .map(|(i, _)| Token7::new(i as u32, 0))
        .collect();
    let deps = assign_dependencies(&semente);
    let _ = compute_clause_depths(&deps);

    let mut tempos = Vec::with_capacity(cfg.reps);
    let mut saida_total = 0usize;
    for _ in 0..cfg.reps {
        let t0 = Instant::now();
        let saida = g.generate(&deps, cfg.iters);
        let dt = t0.elapsed().as_secs_f64();
        saida_total = saida.len().saturating_sub(deps.len());
        black_box(&saida);
        tempos.push(dt * 1e9 / saida_total.max(1) as f64);
    }
    let ms_medio = tempos.iter().sum::<f64>() / tempos.len().max(1) as f64 / 1e6;
    report(
        "geracao",
        tempos,
        saida_total,
        &format!(" tokens_por_rep={saida_total} ms_por_token={ms_medio:.3}"),
    );
}

fn main() {
    let cfg = parse_args();

    println!(
        "maquina cpu=\"{}\" caches=\"{}\" governor={} threads={}",
        cpu_model(),
        cache_info(),
        governor(),
        std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)
    );
    if let Some(cpu) = cfg.cpu {
        if pin_cpu(cpu) {
            println!("afinidade cpu={cpu}");
        } else {
            eprintln!("afinidade: não foi possível fixar no cpu {cpu}");
        }
    }

    let rss0 = rss_kb();
    if !cfg.sem_sintetico {
        let t0 = Instant::now();
        let tabela = construir_tabela(cfg.tabela);
        let build_s = t0.elapsed().as_secs_f64();
        println!(
            "tabela n={} bytes_por_entrada={} indice_bytes_por_entrada={} build_s={:.3} rss_kb_0={rss0} rss_kb_1={}",
            cfg.tabela,
            tabela.memory_bytes() / cfg.tabela.max(1),
            tabela.index_bytes() / cfg.tabela.max(1),
            build_s,
            rss_kb()
        );

        carga_insercao(&cfg);
        carga_lookup(&cfg, &tabela, cfg.tabela);
        carga_shard(&cfg, &tabela, cfg.tabela);
    }

    if let Some(modelo) = &cfg.modelo {
        carga_geracao(&cfg, modelo);
    }

    println!("fim rss_kb={}", rss_kb());
}
