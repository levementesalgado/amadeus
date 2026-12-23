//! Opções de emissão compartilhadas por `gerar` e `chat`.
//!
//! Promoção da superfície corrigida: realização lex/morph com reparo
//! determinístico de morph é o padrão de emissão. Flags são aplicadas
//! na ordem da linha de comando; a última flag de superfície vence.
//! `--superficie-lex-morph` volta à superfície atual da Ordem 6, par
//! exato ou fallback. `--sem-superficie-corrigida` e o alias
//! `--emissao-historica` revertem para `lex_forms[lex]`.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpcoesSuperficie {
    pub lex_morph: bool,
    pub corrigida: bool,
    pub origem: &'static str,
}

impl Default for OpcoesSuperficie {
    fn default() -> Self {
        Self {
            lex_morph: true,
            corrigida: true,
            origem: "padrao_corrigida",
        }
    }
}

impl OpcoesSuperficie {
    pub fn ligar_atual(&mut self) {
        self.lex_morph = true;
        self.corrigida = false;
        self.origem = "flag_superficie_atual";
    }

    pub fn ligar_corrigida(&mut self) {
        self.lex_morph = true;
        self.corrigida = true;
        self.origem = "flag_explicita_corrigida";
    }

    pub fn reverter_historica(&mut self) {
        self.lex_morph = false;
        self.corrigida = false;
        self.origem = "flag_reversao_historica";
    }

    pub fn diagnostico(&self) -> String {
        format!(
            "superficie: lex_morph={} corrigida={} ({})",
            self.lex_morph, self.corrigida, self.origem
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padrao_e_superficie_corrigida() {
        let opcoes = OpcoesSuperficie::default();
        assert!(opcoes.lex_morph);
        assert!(opcoes.corrigida);
        assert_eq!(opcoes.origem, "padrao_corrigida");
    }

    #[test]
    fn reversoes_e_ordem_das_flags() {
        let mut opcoes = OpcoesSuperficie::default();
        opcoes.ligar_atual();
        assert!(opcoes.lex_morph);
        assert!(!opcoes.corrigida);

        opcoes.reverter_historica();
        assert!(!opcoes.lex_morph);
        assert!(!opcoes.corrigida);

        opcoes.ligar_corrigida();
        assert!(opcoes.lex_morph);
        assert!(opcoes.corrigida);
    }
}
