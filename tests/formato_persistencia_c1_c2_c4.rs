//! Caracterização e migração de formato e persistência: C1, C2 e C4.
//!
//! C1: shapes divergentes da v5, formato v6 com shapes verdadeiros,
//! leitura legada preservada por padrão e recuperação opt-in.
//! C2: shards de sentence, paragraph e text só religam por opt-in.
//! C4: semântica atual de duplicata de contexto por fonte, sem somar
//! fontes que hoje não somam.

use amadeus::amadeus_m::compact::chave;
use amadeus::amadeus_m::ctx_table::Candidate;
use amadeus::amadeus_m::dual_loader::DualGgufLoader;
use amadeus::amadeus_m::hypercube::{pack8d, HyperCube};
use amadeus::amadeus_m::shard::ShardStore;
use amadeus::amadeus_m::token7::Token7;
use amadeus::amadeus_m::triple_grammar::TripleGrammar;
use amadeus::quant::gguf::{parse_header, GgufKv, GgufTensorInfo, GgufValue, GgufWriter};
use amadeus::quant::QuantType;
use std::collections::HashMap;
use std::path::PathBuf;

fn temp_dir(nome: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!(
        "amadeus_formato_{nome}_{}_{nanos}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn lexicon_fixture() -> HashMap<String, (u32, u16, u8, u16)> {
    HashMap::from([
        ("o".to_string(), (1, 10, 1, 7)),
        ("casa".to_string(), (2, 20, 2, 8)),
        ("corre".to_string(), (3, 30, 3, 9)),
    ])
}

fn roots_fixture() -> Vec<String> {
    vec!["casa".to_string(), String::new(), "corre".to_string()]
}

/// GGUF legado montado à mão, com os layouts e shapes da v5:
/// `lexicon.forms` com registro de 30 bytes e shape [3, 8],
/// `lexicon.roots` com 3 ids gravados e shape [2], e `t2.class.data`
/// com registro de 16 bytes e shape de 5 colunas.
fn escreve_legado(path: &PathBuf, version: u32, t2_records: &[(u32, u32, u32, f32)]) {
    let mut forms = Vec::new();
    for (id, morph, cls, sty) in [(1u32, 10u16, 1u32, 7u32), (2, 20, 2, 8), (3, 30, 3, 9)] {
        forms.extend_from_slice(&id.to_le_bytes());
        forms.extend_from_slice(&morph.to_le_bytes());
        forms.extend_from_slice(&cls.to_le_bytes());
        forms.extend_from_slice(&sty.to_le_bytes());
        forms.extend_from_slice(&[0u8; 16]);
    }
    assert_eq!(forms.len(), 90, "três registros legados de 30 bytes");

    let mut roots = Vec::new();
    for id in [2u32, 0, 3] {
        roots.extend_from_slice(&id.to_le_bytes());
    }

    let mut graph = Vec::new();
    graph.extend_from_slice(&2u32.to_le_bytes());
    graph.extend_from_slice(&0x1234u32.to_le_bytes());

    let mut lex_to_class = Vec::new();
    for (id, cls) in [(1u32, 1u32), (2, 2), (3, 3)] {
        lex_to_class.extend_from_slice(&id.to_le_bytes());
        lex_to_class.extend_from_slice(&cls.to_le_bytes());
    }

    let mut t2 = Vec::new();
    for &(c, m2, s2, v) in t2_records {
        t2.extend_from_slice(&c.to_le_bytes());
        t2.extend_from_slice(&m2.to_le_bytes());
        t2.extend_from_slice(&s2.to_le_bytes());
        t2.extend_from_slice(&v.to_le_bytes());
    }
    // Shape legado: numel é tamanho dividido por 4, com 5 colunas.
    let t2_numel = (t2.len() / 4) as u64;
    let t2_shape = if t2.is_empty() {
        vec![0]
    } else {
        vec![t2_numel / 5, 5]
    };

    // Blob de CUBO vazio: versão, zero contextos, zero unigramas, total,
    // um lambda e flag de bandas desligada.
    let mut blob = Vec::new();
    for v in [2u32, 0, 0] {
        blob.extend_from_slice(&v.to_le_bytes());
    }
    blob.extend_from_slice(&0.0f32.to_le_bytes());
    blob.extend_from_slice(&1u32.to_le_bytes());
    blob.extend_from_slice(&1.0f32.to_le_bytes());
    blob.extend_from_slice(&0u32.to_le_bytes());

    let sections: Vec<(&str, Vec<u64>, Vec<u8>)> = vec![
        ("lexicon.forms", vec![3, 8], forms),
        ("lexicon.roots", vec![2], roots),
        ("graph.data", vec![1, 2], graph),
        ("lex_to_class.data", vec![3, 2], lex_to_class),
        ("t2.class.data", t2_shape, t2),
        ("cubo.clause.blob", vec![(blob.len() / 4) as u64], blob),
    ];

    let mut infos = Vec::new();
    let mut data = Vec::new();
    for (name, shape, bytes) in &sections {
        while data.len() % 4 != 0 {
            data.push(0);
        }
        infos.push(GgufTensorInfo {
            name: name.to_string(),
            n_dims: shape.len() as u32,
            shape: shape.clone(),
            quant_type: QuantType::F32,
            offset: data.len() as u64,
        });
        data.extend_from_slice(bytes);
    }

    let kv = vec![
        GgufKv {
            key: "general.architecture".into(),
            value: GgufValue::String("amadeus".into()),
        },
        GgufKv {
            key: "amadeus.format_version".into(),
            value: GgufValue::U32(version),
        },
        GgufKv {
            key: "amadeus.lexicon.forms".into(),
            value: GgufValue::String("\no\ncasa\ncorre".into()),
        },
        GgufKv {
            key: "amadeus.lexicon.all".into(),
            value: GgufValue::String("o\t1\t10\ncasa\t2\t20\ncorre\t3\t30".into()),
        },
    ];

    let mut writer = GgufWriter::new();
    writer.write_header(3, infos.len() as u64, kv.len() as u64, &kv, &infos);
    writer.write_raw(&data);
    std::fs::write(path, writer.finish()).unwrap();
}

fn t2_seis_registros() -> Vec<(u32, u32, u32, f32)> {
    (1..=6u32)
        .map(|c| (c, 10 + c, 20 + c, c as f32))
        .collect()
}

#[test]
fn c1_legado_v5_caracteriza_shapes_e_truncagem() {
    let dir = temp_dir("legado");
    let path = dir.join("legado.gguf");
    escreve_legado(&path, 5, &t2_seis_registros());

    let data = std::fs::read(&path).unwrap();
    let header = parse_header(&data).unwrap();
    let info = |name: &str| {
        header
            .tensor_infos
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .clone()
    };
    // O shape promete mais ou menos bytes do que a seção física tem.
    assert_eq!(info("lexicon.forms").shape, vec![3, 8]);
    assert_eq!(info("lexicon.roots").shape, vec![2]);
    assert_eq!(info("t2.class.data").shape, vec![4, 5]);

    // Leitura padrão preserva a semântica histórica: dos 6 registros de
    // t2.class, o shape de 5 colunas deixa ler 80 dos 96 bytes, ou seja
    // 5 registros. O último registro gravado não entra.
    let mut loaded = TripleGrammar::new(3);
    loaded.load_gguf(path.to_str().unwrap()).unwrap();
    assert_eq!(loaded.agreement_class.len(), 5);
    assert!(loaded.agreement_class.contains_key(&1));
    assert!(
        !loaded.agreement_class.contains_key(&6),
        "registro final legado não pode entrar sem opt-in"
    );

    // Recuperação opt-in lê a faixa física e o registro final volta.
    let mut recovered = TripleGrammar::new(3);
    recovered.recuperar_t2_class_legado = true;
    recovered.load_gguf(path.to_str().unwrap()).unwrap();
    assert_eq!(recovered.agreement_class.len(), 6);
    assert_eq!(
        recovered.agreement_class[&6][&(16, 26)],
        6.0,
        "registro recuperado precisa vir inteiro"
    );

    // dual_loader lê o stride legado de 30 bytes e as formas reais do KV.
    let dual = DualGgufLoader::new(path.to_str().unwrap(), None)
        .load()
        .unwrap();
    assert_eq!(dual.lexicon["o"], (1, 10, 1, 7));
    assert_eq!(dual.lexicon["casa"], (2, 20, 2, 8));
    assert_eq!(dual.lexicon["corre"], (3, 30, 3, 9));
    assert!(
        !dual.lexicon.keys().any(|k| k.starts_with("form_")),
        "forma real não pode virar chave sintética quando há KV"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c1_legado_um_registro_e_vazio_na_recuperacao() {
    let dir = temp_dir("legadoum");

    // Um registro só: shape legado [0, 5] dimensiona zero bytes e a
    // leitura padrão perde o único registro. O opt-in recupera.
    let path = dir.join("um.gguf");
    escreve_legado(&path, 5, &[(1, 11, 21, 2.0)]);
    let mut padrao = TripleGrammar::new(3);
    padrao.load_gguf(path.to_str().unwrap()).unwrap();
    assert!(padrao.agreement_class.is_empty());
    let mut recovered = TripleGrammar::new(3);
    recovered.recuperar_t2_class_legado = true;
    recovered.load_gguf(path.to_str().unwrap()).unwrap();
    assert_eq!(recovered.agreement_class[&1][&(11, 21)], 2.0);

    // Seção vazia compartilha offset com a próxima. A recuperação não
    // pode ler bytes da seção seguinte como registro fantasma.
    let path = dir.join("vazio.gguf");
    escreve_legado(&path, 5, &[]);
    let mut recovered = TripleGrammar::new(3);
    recovered.recuperar_t2_class_legado = true;
    recovered.load_gguf(path.to_str().unwrap()).unwrap();
    assert!(recovered.agreement_class.is_empty());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c1_v6_shapes_descrevem_bytes_e_roundtrip_completo() {
    let dir = temp_dir("v6");
    let path = dir.join("novo.gguf");

    let mut grammar = TripleGrammar::new(3);
    for c in 1..=6u8 {
        grammar.agreement_class.insert(
            c,
            HashMap::from([((10 + c as u16, 20 + c as u16), c as f32)]),
        );
    }
    grammar
        .save_gguf(path.to_str().unwrap(), &lexicon_fixture(), &roots_fixture())
        .unwrap();

    let data = std::fs::read(&path).unwrap();
    let header = parse_header(&data).unwrap();
    let version = header
        .kv_pairs
        .iter()
        .find(|kv| kv.key == "amadeus.format_version")
        .map(|kv| &kv.value);
    assert_eq!(version, Some(&GgufValue::U32(6)));

    // Nas três seções corrigidas, numel vezes 4 é a extensão física até o
    // próximo tensor, sem padding escondido.
    let mut offsets: Vec<u64> = header.tensor_infos.iter().map(|t| t.offset).collect();
    offsets.sort_unstable();
    for name in ["lexicon.forms", "lexicon.roots", "t2.class.data"] {
        let info = header
            .tensor_infos
            .iter()
            .find(|t| t.name == name)
            .unwrap();
        let numel: u64 = info.shape.iter().product();
        let next = offsets
            .iter()
            .copied()
            .find(|&off| off > info.offset)
            .expect("seção corrigida não é a última");
        assert_eq!(
            numel * 4,
            next - info.offset,
            "shape de {name} precisa descrever os bytes gravados"
        );
    }
    let shape = |name: &str| {
        header
            .tensor_infos
            .iter()
            .find(|t| t.name == name)
            .unwrap()
            .shape
            .clone()
    };
    assert_eq!(shape("lexicon.forms"), vec![3, 8]);
    assert_eq!(shape("lexicon.roots"), vec![3]);
    assert_eq!(shape("t2.class.data"), vec![6, 4]);

    // Roundtrip completo, incluindo o registro que a v5 truncava.
    let mut loaded = TripleGrammar::new(3);
    loaded.load_gguf(path.to_str().unwrap()).unwrap();
    assert_eq!(loaded.agreement_class.len(), 6);
    assert_eq!(loaded.agreement_class[&6][&(16, 26)], 6.0);

    // dual_loader lê o stride v6 de 32 bytes e as formas reais.
    let dual = DualGgufLoader::new(path.to_str().unwrap(), None)
        .load()
        .unwrap();
    assert_eq!(dual.lexicon["o"], (1, 10, 1, 7));
    assert_eq!(dual.lexicon["casa"], (2, 20, 2, 8));
    assert_eq!(dual.lexicon["corre"], (3, 30, 3, 9));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c1_versao_futura_e_erro_claro() {
    let dir = temp_dir("futura");
    let path = dir.join("futura.gguf");
    escreve_legado(&path, 7, &t2_seis_registros());

    let mut loaded = TripleGrammar::new(3);
    let err = loaded.load_gguf(path.to_str().unwrap()).unwrap_err();
    assert!(
        err.to_string().contains("mais novo"),
        "erro precisa nomear a incompatibilidade: {err}"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c2_shards_hierarquicos_so_religam_por_opt_in() {
    let dir = temp_dir("hier");
    let shards = dir.join("shards");
    let path = dir.join("modelo.gguf");

    // Treino pequeno com spill nos quatro níveis, mesmo diretório.
    let mut grammar = TripleGrammar::new(3);
    grammar.hier.clause.enable_spill(&shards).unwrap();
    grammar
        .hier
        .sentence
        .enable_spill_prefixado(&shards, "sentence")
        .unwrap();
    grammar
        .hier
        .paragraph
        .enable_spill_prefixado(&shards, "paragraph")
        .unwrap();
    grammar
        .hier
        .text
        .enable_spill_prefixado(&shards, "text")
        .unwrap();

    let seq: Vec<Token7> = [10u32, 11, 12, 13, 14]
        .iter()
        .map(|&lex| Token7::new(lex, 0))
        .collect();
    let depths = vec![0u8; seq.len()];
    for cube in [
        &mut grammar.hier.clause,
        &mut grammar.hier.sentence,
        &mut grammar.hier.paragraph,
        &mut grammar.hier.text,
    ] {
        cube.spill_threshold = 1;
        cube.train(&seq, &depths);
        cube.flush_pending().unwrap();
        assert!(cube.shards.is_some(), "treino precisa descarregar shard");
    }
    for nome in [
        "00000.cuboshard",
        "sentence_00000.cuboshard",
        "paragraph_00000.cuboshard",
        "text_00000.cuboshard",
    ] {
        assert!(shards.join(nome).exists(), "shard ausente: {nome}");
    }

    grammar
        .save_gguf(path.to_str().unwrap(), &lexicon_fixture(), &roots_fixture())
        .unwrap();

    let history = &seq[..4];
    let hit = |cube: &mut HyperCube| {
        cube.candidatos_exatos(history, &[0, 0, 0, 0])
            .iter()
            .any(|&(lex, _)| lex == 14)
    };

    // Padrão histórico: só clause religa. Os outros níveis veem só o
    // blob, que ficou sem os contextos descarregados.
    let mut padrao = TripleGrammar::new(3);
    padrao.shard_dir = Some(shards.to_str().unwrap().to_string());
    padrao.load_gguf(path.to_str().unwrap()).unwrap();
    assert!(padrao.hier.clause.shards.is_some());
    assert!(hit(&mut padrao.hier.clause), "clause precisa acertar");
    assert!(padrao.hier.sentence.shards.is_none());
    assert!(padrao.hier.paragraph.shards.is_none());
    assert!(padrao.hier.text.shards.is_none());
    assert!(!hit(&mut padrao.hier.sentence));
    assert!(!hit(&mut padrao.hier.paragraph));
    assert!(!hit(&mut padrao.hier.text));

    // Opt-in depois do load religa os quatro níveis e o lookup acerta.
    let counts = padrao.attach_hier_shards(&shards).unwrap();
    assert!(
        counts.iter().all(|&n| n > 0),
        "quatro níveis precisam anexar contextos: {counts:?}"
    );
    assert!(hit(&mut padrao.hier.sentence));
    assert!(hit(&mut padrao.hier.paragraph));
    assert!(hit(&mut padrao.hier.text));

    // Opt-in antes do load tem o mesmo efeito, sem chamada extra.
    let mut opt_in = TripleGrammar::new(3);
    opt_in.shard_dir = Some(shards.to_str().unwrap().to_string());
    opt_in.hier_shards_opt_in = true;
    opt_in.load_gguf(path.to_str().unwrap()).unwrap();
    assert!(opt_in.hier.sentence.shards.is_some());
    assert!(opt_in.hier.paragraph.shards.is_some());
    assert!(opt_in.hier.text.shards.is_some());
    assert!(hit(&mut opt_in.hier.sentence));

    let _ = std::fs::remove_dir_all(&dir);
}

fn approx(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.05
}

#[test]
fn c4_lookup_pending_soma_com_table_sem_shards() {
    let token = Token7::new(42, 0);
    let ctx = [pack8d(&token, 0)];
    let key = chave(&ctx);

    let mut cube = HyperCube::new(3);
    cube.table.add(key, 10, 2.0);
    cube.pending.add(key, 10, 3.0);
    cube.pending.add(key, 11, 1.0);

    let view = cube.lookup_ctx(&ctx).expect("contexto presente");
    assert!(
        approx(view.get(10).unwrap(), 5.0),
        "pending soma com table sem shards: {:?}",
        view.get(10)
    );
    assert!(approx(view.get(11).unwrap(), 1.0));
}

#[test]
fn c4_lookup_primeiro_shard_vence_e_table_fica_fora_com_store() {
    let dir = temp_dir("c4shard");
    let token = Token7::new(42, 0);
    let ctx = [pack8d(&token, 0)];
    let key = chave(&ctx);

    let mut cube = HyperCube::new(3);
    cube.enable_spill(&dir).unwrap();
    cube.pending.add(key, 10, 3.0);
    cube.flush_pending().unwrap();
    cube.pending.add(key, 10, 4.0);
    cube.flush_pending().unwrap();
    cube.table.add(key, 10, 100.0);

    // Sem pending, o primeiro shard vence inteiro. Não soma o segundo
    // shard nem a table do blob.
    let view = cube.lookup_ctx(&ctx).expect("contexto presente");
    assert!(
        approx(view.get(10).unwrap(), 3.0),
        "primeiro shard precisa vencer sem soma: {:?}",
        view.get(10)
    );

    // Com pending, soma pending com o primeiro shard. A table continua
    // fora enquanto há store de shards.
    cube.pending.add(key, 10, 1.0);
    let view = cube.lookup_ctx(&ctx).expect("contexto presente");
    assert!(
        approx(view.get(10).unwrap(), 4.0),
        "pending soma só com o primeiro shard: {:?}",
        view.get(10)
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c4_blob_grava_so_pending_quando_duplica_table() {
    let dir = temp_dir("c4blob");
    let path = dir.join("modelo.gguf");

    let mut grammar = TripleGrammar::new(3);
    grammar.hier.clause.table.add(111, 2, 3.0);
    grammar.hier.clause.pending.add(111, 3, 1.0);
    grammar
        .save_gguf(path.to_str().unwrap(), &lexicon_fixture(), &roots_fixture())
        .unwrap();

    // O blob declara um contexto só. Antes gravava dois registros para a
    // mesma chave e o leitor mantinha o último, que era o do pending.
    let data = std::fs::read(&path).unwrap();
    let header = parse_header(&data).unwrap();
    let info = header
        .tensor_infos
        .iter()
        .find(|t| t.name == "cubo.clause.blob")
        .unwrap();
    let start = (header.data_offset + info.offset) as usize;
    let n_ctx = u32::from_le_bytes(data[start + 4..start + 8].try_into().unwrap());
    assert_eq!(n_ctx, 1, "duplicata table e pending grava um registro");

    // A tabela carregada é a mesma de antes da dedup: vence o pending.
    let mut loaded = TripleGrammar::new(3);
    loaded.load_gguf(path.to_str().unwrap()).unwrap();
    let view = loaded.hier.clause.table.get(111).expect("contexto presente");
    assert_eq!(view.items.len(), 1);
    let lex_vencedor = view.items[0].lex;
    assert_eq!(lex_vencedor, 3);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c4_flat_duplicado_soma_no_load() {
    let dir = temp_dir("c4flat");
    let path = dir.join("legado.gguf");
    // Cinco registros cabem inteiros no shape legado [4, 5]. A mesma
    // chave aparece duas vezes e o leitor flat soma.
    let records = vec![
        (1, 11, 21, 2.0),
        (1, 11, 21, 3.0),
        (2, 12, 22, 1.0),
        (3, 13, 23, 1.0),
        (4, 14, 24, 1.0),
    ];
    escreve_legado(&path, 5, &records);

    let mut loaded = TripleGrammar::new(3);
    loaded.load_gguf(path.to_str().unwrap()).unwrap();
    assert_eq!(loaded.agreement_class[&1][&(11, 21)], 5.0);
    assert_eq!(loaded.agreement_class_totals[&1], 5.0);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn c4_shard_com_chave_duplicada_devolve_um_registro_sem_somar() {
    let dir = temp_dir("c4dupshard");
    // Shard v3 montado à mão com a mesma chave duas vezes. A escrita
    // normal nunca produz isso, porque a tabela em RAM tem chave única.
    // A leitura devolve um dos registros, nunca a soma dos dois.
    let mut data = Vec::new();
    data.extend_from_slice(b"AMDSHRD3");
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&2u32.to_le_bytes());
    data.extend_from_slice(&5.0f32.to_le_bytes());
    for (sum, lex) in [(2.0f32, 10u32), (3.0, 11)] {
        data.extend_from_slice(&42u64.to_le_bytes());
        data.extend_from_slice(&sum.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        let cand = Candidate::new(lex, sum);
        data.extend_from_slice(&cand.lex.to_le_bytes());
        data.extend_from_slice(&cand.cnt.to_le_bytes());
    }
    std::fs::write(dir.join("00000.cuboshard"), data).unwrap();

    let mut store = ShardStore::open_dir(&dir).unwrap();
    let view = store.get_key(42).expect("chave presente");
    assert_eq!(view.items.len(), 1, "um registro só, sem fusão");
    assert!(
        view.items[0].lex == 10 || view.items[0].lex == 11,
        "registro devolvido precisa ser um dos gravados"
    );
    assert!(
        approx(view.sum, 2.0) || approx(view.sum, 3.0),
        "soma devolvida não pode ser a soma dos registros: {}",
        view.sum
    );

    let _ = std::fs::remove_dir_all(&dir);
}
