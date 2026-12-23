//! Opções clause compartilhadas por `gerar` e `chat`.
//!
//! Promoção camada 2: soma de fontes e truncamento de fronteira são
//! o padrão em `gerar` e `chat`. Peso de unigrama 0,10, support 500,
//! poda 2 e escalas lambda 1, 1 e 1 continuam históricos; parâmetros
//! da finalista e consolidação recomendada ficam para camadas
//! posteriores. Flags são aplicadas na ordem da linha de comando;
//! uma flag explícita posterior vence `--legado-clause`, e
//! `--legado-clause` posterior restaura o preset histórico.

use crate::amadeus_m::hypercube::{
    HyperCube, MIN_CAND_PADRAO, MIN_SUPPORT_PADRAO, ParametrosMassa, UNIGRAM_WEIGHT_PADRAO,
};

#[derive(Debug, Clone, PartialEq)]
pub struct OpcoesClause {
    pub soma_duplicatas_contexto: bool,
    pub trunca_fronteira_clausula: bool,
    pub parametros_massa: ParametrosMassa,
    pub escala_lambda_ordem1: f32,
    pub escala_lambda_ordem2: f32,
    pub escala_lambda_ordens3a9: f32,
    pub origem_soma: &'static str,
    pub origem_truncamento: &'static str,
    pub origem_peso_unigrama: &'static str,
    pub origem_support: &'static str,
    pub origem_poda: &'static str,
    pub origem_escalas_lambda: &'static str,
}

impl Default for OpcoesClause {
    fn default() -> Self {
        Self {
            soma_duplicatas_contexto: true,
            trunca_fronteira_clausula: true,
            parametros_massa: ParametrosMassa::default(),
            escala_lambda_ordem1: 1.0,
            escala_lambda_ordem2: 1.0,
            escala_lambda_ordens3a9: 1.0,
            origem_soma: "padrao",
            origem_truncamento: "padrao",
            origem_peso_unigrama: "padrao_ou_ambiente",
            origem_support: "padrao_ou_ambiente",
            origem_poda: "padrao_ou_ambiente",
            origem_escalas_lambda: "padrao",
        }
    }
}

impl OpcoesClause {
    pub fn ligar_soma(&mut self) {
        self.soma_duplicatas_contexto = true;
        self.origem_soma = "flag_explicita";
    }

    pub fn desligar_soma(&mut self) {
        self.soma_duplicatas_contexto = false;
        self.origem_soma = "flag_reversao";
    }

    pub fn ligar_truncamento(&mut self) {
        self.trunca_fronteira_clausula = true;
        self.origem_truncamento = "flag_explicita";
    }

    pub fn desligar_truncamento(&mut self) {
        self.trunca_fronteira_clausula = false;
        self.origem_truncamento = "flag_reversao";
    }

    pub fn definir_peso_unigrama(&mut self, valor: f32) {
        self.parametros_massa.unigram_weight = Some(valor);
        self.origem_peso_unigrama = "flag_explicita";
    }

    pub fn definir_support_minimo(&mut self, valor: f32) {
        self.parametros_massa.min_support = Some(valor);
        self.origem_support = "flag_explicita";
    }

    pub fn definir_poda_minima(&mut self, valor: f32) {
        self.parametros_massa.min_cand_count = Some(valor);
        self.origem_poda = "flag_explicita";
    }

    pub fn definir_escala_lambda_ordem1(&mut self, valor: f32) {
        self.escala_lambda_ordem1 = valor;
        self.origem_escalas_lambda = "flag_explicita";
    }

    pub fn definir_escala_lambda_ordem2(&mut self, valor: f32) {
        self.escala_lambda_ordem2 = valor;
        self.origem_escalas_lambda = "flag_explicita";
    }

    pub fn definir_escala_lambda_ordens3a9(&mut self, valor: f32) {
        self.escala_lambda_ordens3a9 = valor;
        self.origem_escalas_lambda = "flag_explicita";
    }

    /// Preset histórico completo. Em diretório consolidado com
    /// marcador, ele não recria leitura parcial: pending e table já
    /// estão embutidos nos shards e reversão fiel exige diretório
    /// legado. O loader e o diagnóstico avisam esse caso.
    pub fn aplicar_legado(&mut self) {
        self.soma_duplicatas_contexto = false;
        self.trunca_fronteira_clausula = false;
        self.parametros_massa = ParametrosMassa {
            unigram_weight: Some(UNIGRAM_WEIGHT_PADRAO),
            min_support: Some(MIN_SUPPORT_PADRAO),
            min_cand_count: Some(MIN_CAND_PADRAO),
        };
        self.escala_lambda_ordem1 = 1.0;
        self.escala_lambda_ordem2 = 1.0;
        self.escala_lambda_ordens3a9 = 1.0;
        self.origem_soma = "preset_legado";
        self.origem_truncamento = "preset_legado";
        self.origem_peso_unigrama = "preset_legado";
        self.origem_support = "preset_legado";
        self.origem_poda = "preset_legado";
        self.origem_escalas_lambda = "preset_legado";
    }

    pub fn validar(&self) -> Result<(), String> {
        self.parametros_massa.validar()?;
        for (nome, valor) in [
            ("escala lambda ordem 1", self.escala_lambda_ordem1),
            ("escala lambda ordem 2", self.escala_lambda_ordem2),
            ("escala lambda ordens 3 a 9", self.escala_lambda_ordens3a9),
        ] {
            if !valor.is_finite() || valor <= 0.0 {
                return Err(format!("{nome} inválida: {valor}"));
            }
        }
        Ok(())
    }

    pub fn aplicar(&self, cube: &mut HyperCube) -> Result<(), String> {
        self.validar()?;
        cube.soma_duplicatas_contexto = self.soma_duplicatas_contexto;
        cube.trunca_fronteira_clausula = self.trunca_fronteira_clausula;
        cube.aplicar_parametros_massa(self.parametros_massa)?;
        cube.aplicar_escala_lambda(
            self.escala_lambda_ordem1,
            self.escala_lambda_ordem2,
            self.escala_lambda_ordens3a9,
        )
    }

    pub fn diagnostico(&self, cube: &HyperCube) -> String {
        let efetivos = cube.parametros_massa_efetivos();
        let origem_fontes = if cube.clause_consolidado() {
            "marcador_consolidado"
        } else {
            "legado_sem_marcador"
        };
        format!(
            "clause: fontes={} soma_duplicatas={} ({}) truncamento={} ({}) peso_unigrama={:.6} ({}) support_minimo={:.6} ({}) poda_minima={:.6} ({}) escalas_lambda={:.6},{:.6},{:.6} ({})",
            origem_fontes,
            self.soma_duplicatas_contexto,
            self.origem_soma,
            self.trunca_fronteira_clausula,
            self.origem_truncamento,
            efetivos.unigram_weight.unwrap_or_default(),
            self.origem_peso_unigrama,
            efetivos.min_support.unwrap_or_default(),
            self.origem_support,
            efetivos.min_cand_count.unwrap_or_default(),
            self.origem_poda,
            self.escala_lambda_ordem1,
            self.escala_lambda_ordem2,
            self.escala_lambda_ordens3a9,
            self.origem_escalas_lambda,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padrao_promove_soma_e_truncamento_sem_finalista() {
        let opcoes = OpcoesClause::default();
        assert!(opcoes.soma_duplicatas_contexto);
        assert!(opcoes.trunca_fronteira_clausula);
        assert_eq!(opcoes.origem_soma, "padrao");
        assert_eq!(opcoes.origem_truncamento, "padrao");
        // Parâmetros da finalista não entram nesta camada.
        assert_eq!(opcoes.parametros_massa, ParametrosMassa::default());
        assert_eq!(opcoes.escala_lambda_ordem1, 1.0);
        assert_eq!(opcoes.escala_lambda_ordem2, 1.0);
        assert_eq!(opcoes.escala_lambda_ordens3a9, 1.0);
    }

    #[test]
    fn legado_e_flag_posterior_respeitam_ordem() {
        let mut opcoes = OpcoesClause::default();
        opcoes.ligar_soma();
        opcoes.definir_support_minimo(100.0);
        opcoes.aplicar_legado();
        assert!(!opcoes.soma_duplicatas_contexto);
        assert_eq!(opcoes.parametros_massa.min_support, Some(500.0));
        assert_eq!(opcoes.origem_soma, "preset_legado");

        opcoes.ligar_soma();
        opcoes.definir_poda_minima(0.9999);
        assert!(opcoes.soma_duplicatas_contexto);
        assert_eq!(opcoes.parametros_massa.min_cand_count, Some(0.9999));
        assert_eq!(opcoes.origem_soma, "flag_explicita");

        opcoes.desligar_soma();
        opcoes.desligar_truncamento();
        assert!(!opcoes.soma_duplicatas_contexto);
        assert!(!opcoes.trunca_fronteira_clausula);
        assert_eq!(opcoes.origem_soma, "flag_reversao");
    }
}
