//! Inspeção do GGUF treinado. Characterization test: confirma o formato,
//! os tensores e as dimensões do artefato real antes de qualquer mudança.
//!
//! Os testes dependem de `training/wikipedia_grammar.gguf`, que não é
//! versionado (1,2 GB). Quando o artefato não existe, o teste retorna cedo
//! em vez de falhar: a suíte continua verde em clone limpo, e a
//! caracterização roda em quem tem o modelo treinado.

use amadeus::quant::gguf::parse_header;

const GGUF: &str = "training/wikipedia_grammar.gguf";
const BIN: &str = "training/wikipedia_grammar.bin";

fn header(path: &str) -> amadeus::quant::gguf::GgufHeader {
    let data = std::fs::read(path).expect("ler gguf");
    parse_header(&data).expect("parse header")
}

/// `true` se o artefato existe; caso contrário, o teste não se aplica.
fn tem_artefato() -> bool {
    if std::path::Path::new(GGUF).exists() {
        true
    } else {
        eprintln!("{GGUF} ausente; caracterização ignorada");
        false
    }
}

#[test]
fn gguf_treinado_tem_magic_e_versao_validos() {
    if !tem_artefato() {
        return;
    }
    let h = header(GGUF);
    assert_eq!(h.version, 3, "esperava GGUF v3");
    // 19 tensores do formato v5 + 3 visões fatoradas da Fase 2.
    assert_eq!(h.n_tensors, 22, "numero de tensores mudou");
}

#[test]
fn gguf_treinado_tem_os_tensores_esperados() {
    if !tem_artefato() {
        return;
    }
    let h = header(GGUF);
    let nomes: Vec<&str> = h.tensor_infos.iter().map(|t| t.name.as_str()).collect();

    // Nomes conferidos contra o artefato real. Note o sufixo `.data`, e que
    // T2/T3 ficam sob prefixo minusculo (`t2.`), diferente das structs Rust.
    for esperado in [
        "lexicon.forms",
        "lexicon.roots",
        "graph.data",
        "lex_to_class.data",
        "t2.head.data",
        "t2.gparent.data",
        "t2.class.data",
        "t3.exact.data",
        "t3.css.data",
        "t3.cs.data",
        "t3.cst.data",
        "t3.class.data",
        "cubo.clause.blob",
        "cubo.sentence.blob",
        "cubo.paragraph.blob",
        "cubo.text.blob",
        "snn.synapses_ih",
        "snn.synapses_ho",
        "snn.output_labels",
        "factored.lex.blob",
        "factored.cls.blob",
        "factored.mix.blob",
    ] {
        assert!(
            nomes.contains(&esperado),
            "tensor ausente: {esperado}\npresentes: {nomes:?}"
        );
    }
}

#[test]
fn graph_tem_centena_de_mil_entradas() {
    if !tem_artefato() {
        return;
    }
    let h = header(GGUF);
    let graph = h
        .tensor_infos
        .iter()
        .find(|t| t.name == "graph.data")
        .expect("graph.data");

    let numel: usize = graph.shape.iter().map(|&d| d as usize).product();
    // Pares (lex_id, assinatura) de u32. O tamanho depende do corpus: o modelo
    // de 1,19M de tokens tem 99301 entradas, o de 300k tem ~75k.
    assert!(
        numel >= 100_000,
        "GRAPH pequena demais: {numel} elementos (esperado >=100k para o menor modelo)"
    );
    assert_eq!(numel % 2, 0, "GRAPH deve ter pares");
}

#[test]
fn lexicon_tem_ordem_de_mil_palavras() {
    if !tem_artefato() {
        return;
    }
    let h = header(GGUF);
    let lex = h
        .tensor_infos
        .iter()
        .find(|t| t.name == "lexicon.forms")
        .expect("lexicon.forms");

    let rows = lex.shape[0] as usize;
    // Varia com o corpus: 1379 no modelo pequeno, 75741 no de 300k tokens.
    assert!(
        rows >= 1000,
        "léxico pequeno demais: {rows} formas (esperado >=1000)"
    );
}

#[test]
fn bin_e_gguf_foram_gravados_na_mesma_execucao() {
    if !tem_artefato() {
        return;
    }
    // O `.bin` guarda só as tabelas compactas; o `.gguf` carrega também
    // léxico, GRAPH, SNN e blobs fatorados. Por isso o GGUF é bem maior e a
    // razão entre os dois não é ~1. O invariante útil de sincronia é o
    // mtime: `train_wikipedia` grava os dois na mesma execução.
    let bin = std::fs::metadata(BIN).expect("bin");
    let gguf = std::fs::metadata(GGUF).expect("gguf");

    assert!(bin.len() > 0 && gguf.len() > bin.len(), "tamanhos suspeitos");
    let mtime_bin = bin.modified().expect("mtime bin");
    let mtime_gguf = gguf.modified().expect("mtime gguf");
    let delta = mtime_bin
        .duration_since(mtime_gguf)
        .or_else(|_| mtime_gguf.duration_since(mtime_bin))
        .expect("mtime");
    assert!(
        delta.as_secs() <= 600,
        "BIN e GGUF com {delta:?} de diferença sugerem execuções diferentes"
    );
}
