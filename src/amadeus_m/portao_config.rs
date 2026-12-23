//! Opções do portão de dígito compartilhadas por `gerar` e `chat`.
//!
//! Promoção da Ordem 8: bloqueio ampliado com exceção do prompt é o
//! padrão. Flags são aplicadas na ordem da linha de comando; a última
//! flag de portão vence. `--coerencia-portao-digito` preserva o
//! bloqueio total opt-in. `--sem-coerencia-portao-digito` e o alias
//! `--sem-portao-digito` revertem para geração sem portão, padrão
//! anterior à promoção.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpcoesPortaoDigito {
    pub total: bool,
    pub excecao: bool,
    pub origem: &'static str,
}

impl Default for OpcoesPortaoDigito {
    fn default() -> Self {
        Self {
            total: false,
            excecao: true,
            origem: "padrao_excecao",
        }
    }
}

impl OpcoesPortaoDigito {
    pub fn ligar_total(&mut self) {
        self.total = true;
        self.excecao = false;
        self.origem = "flag_bloqueio_total";
    }

    pub fn ligar_excecao(&mut self) {
        self.total = false;
        self.excecao = true;
        self.origem = "flag_explicita_excecao";
    }

    pub fn reverter_sem_portao(&mut self) {
        self.total = false;
        self.excecao = false;
        self.origem = "flag_reversao_sem_portao";
    }

    pub fn diagnostico(&self) -> String {
        format!(
            "portao_digito: total={} excecao={} ({})",
            self.total, self.excecao, self.origem
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padrao_e_portao_com_excecao() {
        let opcoes = OpcoesPortaoDigito::default();
        assert!(!opcoes.total);
        assert!(opcoes.excecao);
        assert_eq!(opcoes.origem, "padrao_excecao");
    }

    #[test]
    fn reversao_total_e_ordem_das_flags() {
        let mut opcoes = OpcoesPortaoDigito::default();
        opcoes.reverter_sem_portao();
        assert!(!opcoes.total);
        assert!(!opcoes.excecao);

        opcoes.ligar_total();
        assert!(opcoes.total);
        assert!(!opcoes.excecao);

        opcoes.ligar_excecao();
        assert!(!opcoes.total);
        assert!(opcoes.excecao);
    }
}
