//! Filtro de document frequency no nível do pipeline.
//!
//! O treino conta o DF apenas nos documentos de treino e aplica o corte
//! antes de compilar. O held-out não entra na contagem nem no filtro. Estes
//! testes fixam essa separação e o corte `df >= 3` usado em produção.

use amadeus::amadeus_m::document_freq::{contar_df, filtrar_df};

#[test]
fn df_conta_apenas_documentos_de_treino() {
    let treino = ["casa rua rara", "casa rua", "casa outra"];
    let df = contar_df(treino.iter().copied());

    assert_eq!(df["casa"], 3, "aparece nos três documentos");
    assert_eq!(df["rua"], 2);
    assert_eq!(df["rara"], 1, "um único documento");
    assert_eq!(df["outra"], 1);
}

#[test]
fn filtro_do_treino_remove_cauda_do_heldout() {
    let treino = ["casa rua rara", "casa rua", "casa outra"];
    let df = contar_df(treino.iter().copied());

    // "rara" e "inedita" não têm suporte no treino; "casa" tem.
    let (saida, removidas) = filtrar_df("casa rara inedita", &df, 2);

    assert_eq!(removidas, 2, "rara e inedita ficam abaixo do corte");
    assert!(saida.contains("casa"), "palavra com suporte é preservada");
    assert!(!saida.contains("rara"));
    assert!(!saida.contains("inedita"));
}

#[test]
fn corte_de_producao_df_3_remove_tipos_de_dois_documentos() {
    let treino = ["alfa beta gama", "alfa beta", "alfa delta"];
    let df = contar_df(treino.iter().copied());

    let (com_corte_2, _) = filtrar_df("beta gama", &df, 2);
    assert!(com_corte_2.contains("beta"), "beta tem df=2 e sobrevive a 2");
    assert!(!com_corte_2.contains("gama"), "gama tem df=1");

    let (com_corte_3, removidas) = filtrar_df("beta gama", &df, 3);
    assert_eq!(removidas, 2, "com corte 3, beta (df=2) também sai");
    assert!(!com_corte_3.contains("beta"));
    assert!(!com_corte_3.contains("gama"));
}
