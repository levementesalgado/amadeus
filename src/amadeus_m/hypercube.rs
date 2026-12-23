use std::collections::{HashMap, HashSet};
use crate::amadeus_m::compact::{chave, CtxKey, FxHashMap};
use crate::amadeus_m::ctx_table::{merge_sorted, Candidate, CandsView, CtxTable};
use crate::amadeus_m::token7::{Token7, CLASS_PONTUACAO};

// ─── 8D packing: cada token de histórico → u128 ───
//
// Bits baixos (u64): LEX_HASH(16) | MORPH(16) | SYN_BIN(4) | SYN_FUNC(4) |
// PUNCT(4) | STYLE(8) | CLAUSE(4) | ORTH(8) (fonologia ortográfica)
// Bits altos (u64): GRAPH(32) | PHONETIC(8) | SEMANTIC(16) | LEX_HI(8)
//
// PHONETIC/SEMANTIC ocupam bits que já existiam no `u128` de contexto: as
// categorias fonéticas e semânticas de cada lexema tornam o contexto mais
// específico sem aumentar o tamanho da chave (128 bits).
//
// LEX_HI (Fase 1, mitigação barata): 8 bits livres do u128 guardam os bits
// 16..24 do lex_hash, reduzindo colisões de 1/65536 para 1/16M sem mover
// os demais campos. Fatoração completa do contexto só na Fase 2.

const SH_LEX:    usize = 0;
const SH_MORPH:  usize = 16;
const SH_SYN_BIN: usize = 32;
const SH_SYN_FUNC: usize = 36;
const SH_PUNCT:  usize = 40;
const SH_STYLE:  usize = 44;
const SH_CLAUSE: usize = 52;
const SH_ORTH:   usize = 56;
const SH_GRAPH:  usize = 64;
const SH_PHONETIC: usize = 96;
const SH_SEMANTIC: usize = 104;
const SH_LEX_HI: usize = 120; // bits 16..24 do lex_hash (Fase 1)

/// Limiar de similaridade Hamming para o spread por GRAPH (Fase 1).
/// Com 32 bits aleatórios, `>0.5` aceita ~43% dos pares aleatórios
/// (nível do acaso). `0.75` exige ≤8 bits diferentes (≈5% ao acaso).
pub const HAMMING_THRESHOLD: f32 = 0.75;

/// Contagem mínima de candidato para entrar na distribuição (Fase 1).
/// Candidatos com `cnt < MIN_CAND_COUNT` são podados: hapax de contexto
/// único polui a amostragem. Ajustável por `AMADEUS_MIN_CAND`.
pub const MIN_CAND_PADRAO: f32 = 2.0;
pub const MIN_SUPPORT_PADRAO: f32 = 500.0;
pub const UNIGRAM_WEIGHT_PADRAO: f32 = 0.10;

fn parametro_ambiente(nome: &str, padrao: f32, minimo: f32, minimo_exclusivo: bool) -> f32 {
    std::env::var(nome)
        .ok()
        .and_then(|v| v.parse::<f32>().ok())
        .filter(|v| v.is_finite() && if minimo_exclusivo { *v > minimo } else { *v >= minimo })
        .unwrap_or(padrao)
}

pub fn min_cand_count() -> f32 {
    parametro_ambiente("AMADEUS_MIN_CAND", MIN_CAND_PADRAO, 0.0, false)
}

/// Suporte mínimo para uma ordem entrar com peso cheio (backoff).
/// `support = min(1, sum/MIN_SUPPORT)`; ordens de contexto único ficam
/// com peso reduzido. Varredura escalar no uniformizado (Fase 4B):
/// IV 695 (3) → 653 (8) → 604 (100) → 601 (200) → 606 (500);
/// por faixa IV 966 (3) → 717 (100) → 634 (500, rara 125k).
/// Default 500: melhor retorno na métrica de produção (por faixa);
/// base/fatorado ficam no ruído entre 100 e 500.
pub fn min_support() -> f32 {
    parametro_ambiente("AMADEUS_MIN_SUPPORT", MIN_SUPPORT_PADRAO, 0.0, true)
}

pub fn unigram_weight_ambiente() -> f32 {
    parametro_ambiente("AMADEUS_UNIGRAM_WEIGHT", UNIGRAM_WEIGHT_PADRAO, 0.0, false)
}

/// Parâmetros opt-in da Ordem 1 para a contabilidade de massa do CUBO.
/// `None` preserva o valor efetivo atual de cada cubo, incluindo ambiente
/// válido lido na construção. Valor informado precisa ser finito, com peso
/// de unigrama e poda não negativos e support positivo.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParametrosMassa {
    pub unigram_weight: Option<f32>,
    pub min_support: Option<f32>,
    pub min_cand_count: Option<f32>,
}

impl ParametrosMassa {
    pub fn validar(&self) -> Result<(), String> {
        if let Some(v) = self.unigram_weight
            && (!v.is_finite() || v < 0.0)
        {
            return Err(format!("peso de unigrama inválido: {v}"));
        }
        if let Some(v) = self.min_support
            && (!v.is_finite() || v <= 0.0)
        {
            return Err(format!("support mínimo inválido: {v}"));
        }
        if let Some(v) = self.min_cand_count
            && (!v.is_finite() || v < 0.0)
        {
            return Err(format!("poda mínima inválida: {v}"));
        }
        Ok(())
    }
}

pub fn pack8d(t: &Token7, clause_depth: u8) -> u128 {
    pack8d_masked(t, clause_depth, DIM_ALL)
}

/// Máscara de dimensões mantidas no contexto (ablação Fase 0).
/// Bit 1 = mantém a dimensão, 0 = zera o campo (contexto fatorado parcial).
pub const DIM_LEX: u32 = 1 << 0;
pub const DIM_MORPH: u32 = 1 << 1;
pub const DIM_SYN_BIN: u32 = 1 << 2;
pub const DIM_SYN_FUNC: u32 = 1 << 3;
pub const DIM_PUNCT: u32 = 1 << 4;
pub const DIM_STYLE: u32 = 1 << 5;
pub const DIM_CLAUSE: u32 = 1 << 6;
pub const DIM_ORTH: u32 = 1 << 7;
pub const DIM_GRAPH: u32 = 1 << 8;
pub const DIM_PHONETIC: u32 = 1 << 9;
pub const DIM_SEMANTIC: u32 = 1 << 10;
pub const DIM_ALL: u32 = (1 << 11) - 1;

pub const DIM_NAMES: [&str; 11] = [
    "lex", "morph", "syn_bin", "syn_func", "punct", "style", "clause", "orth",
    "graph", "phonetic", "semantic",
];

pub fn pack8d_masked(t: &Token7, clause_depth: u8, mask: u32) -> u128 {
    // lex_hash de 24 bits (Fase 1): 16 bits baixos + 8 bits altos no campo livre.
    let lex_full = (t.lex ^ (t.lex >> 16)) as u128 & 0xFFFFFF;
    let lex_hash = if mask & DIM_LEX != 0 { lex_full & 0xFFFF } else { 0 };
    let lex_hi = if mask & DIM_LEX != 0 { (lex_full >> 16) & 0xFF } else { 0 };
    let morph = if mask & DIM_MORPH != 0 { t.morph as u128 } else { 0 };
    let syn_bin = if mask & DIM_SYN_BIN != 0 { syn_bin(t.syn_off) as u128 } else { 0 };
    let syn_func = if mask & DIM_SYN_FUNC != 0 { t.syn_func as u128 } else { 0 };
    let punct = if mask & DIM_PUNCT != 0 { t.punct as u128 } else { 0 };
    let style = if mask & DIM_STYLE != 0 { t.style as u128 } else { 0 };
    let clause = if mask & DIM_CLAUSE != 0 { clause_depth as u128 } else { 0 };
    let orth = if mask & DIM_ORTH != 0 { t.orth as u128 } else { 0 };
    let graph = if mask & DIM_GRAPH != 0 { t.graph as u128 } else { 0 };
    let phonetic = if mask & DIM_PHONETIC != 0 { t.phonetic as u128 } else { 0 };
    let semantic = if mask & DIM_SEMANTIC != 0 { t.semantic as u128 } else { 0 };
    (lex_hash << SH_LEX)
        | (morph << SH_MORPH)
        | (syn_bin << SH_SYN_BIN)
        | (syn_func << SH_SYN_FUNC)
        | (punct << SH_PUNCT)
        | (style << SH_STYLE)
        | (clause << SH_CLAUSE)
        | (orth << SH_ORTH)
        | (graph << SH_GRAPH)
        | (phonetic << SH_PHONETIC)
        | (semantic << SH_SEMANTIC)
        | (lex_hi << SH_LEX_HI)
}

fn syn_bin(off: i16) -> u8 {
    if off == 0 { 0 }
    else if off >= -1 { 1 }
    else if off >= -3 { 2 }
    else if off >= -7 { 3 }
    else { 4 }
}

// ─── HyperCube ───

pub struct HyperCube {
    pub order: usize,
    // Dois níveis: índice quente de u32 + arena de candidatos. Ver
    // `ctx_table.rs`. Substitui o `FxHashMap<CtxKey, Cands>` (182 B/entrada).
    pub table: CtxTable,
    // unigram
    pub unigram: FxHashMap<u32, f32>,
    pub total_lex: f32,
    // pesos de interpolação fixos
    pub lambda: Vec<f32>,
    pub unigram_weight: f32,
    /// Support mínimo efetivo deste cubo. Padrão histórico 500, salvo
    /// ambiente válido na construção ou parâmetro opt-in explícito.
    pub min_support: f32,
    /// Contagem mínima efetiva de candidato. Padrão histórico 2, salvo
    /// ambiente válido na construção ou parâmetro opt-in explícito.
    pub min_cand_count: f32,
    /// Descontos KN modificados (Chen & Goodman 1998): `[D1, D2, D3+]`
    /// para contagens 1, 2, ≥3, estimados dos histogramas do próprio cubo
    /// (`compute_kn_discounts`). Quando `Some`, substitui o desconto único
    /// `kn_discount` em `prob_lex_fast_with_sum` e `dist_raw`.
    pub kn_discounts: Option<[f32; 3]>,
    /// Contagens de continuação (KN, Kneser & Ney 1995): nº de contextos
    /// distintos por lex em `table+pending` (shards não varridos — limitação
    /// documentada). Vazio até `compute_continuation()` ser chamado.
    pub cont: HashMap<u32, f32>,
    pub cont_total: f32,
    /// Pesos de interpolação **por faixa de contagem do alvo** (freq ≥100,
    /// med 10–99, rara 1–9 — mesmas faixas do reporte em `mede_fase0`).
    /// `None` = vetor global `lambda` (comportamento atual). Cada vetor
    /// soma 1 e segue o mesmo piso Dirichlet do EM único.
    pub lambdas_by_band: Option<[Vec<f32>; 3]>,
    /// Store em disco quando a tabela é grande demais para RAM. Ver `shard.rs`.
    /// Quando presente, `sample_*` lê daqui e `table` fica vazia.
    pub shards: Option<crate::amadeus_m::shard::ShardStore>,
    /// Se true, `train()` faz flush periódico em vez de crescer em RAM.
    pub spill_enabled: bool,
    /// Contextos acumulados desde o último flush (modo spill).
    pub pending: CtxTable,
    /// Diagnóstico de inferência: quantas consultas e quantas acertaram
    /// algum contexto (blob, shard ou tabela). O `gerar` usa para medir
    /// se o artefato realmente aplica o CUBO ou cai no unigram.
    pub lookups: u64,
    pub hits: u64,
    /// Contadores por ordem de contexto (`ctx.len()`): índice 0 não usado.
    /// Permitem ver se a geração acerta ordem 1 e perde nas ordens maiores,
    /// ou se erra já na ordem 1.
    pub lookups_ordem: Vec<u64>,
    pub hits_ordem: Vec<u64>,
    /// Contadores de explore da amostragem do CUBO. Só diagnóstico;
    /// incrementar não consome RNG nem muda a distribuição.
    pub explore_tentativas: u64,
    pub explore_disparos: u64,
    /// Reuso do buffer de merge entre `pending` e shard. Evita alocar por consulta.
    scratch: Vec<Candidate>,
    /// A cada quantos contextos acumulados acontece o flush.
    pub spill_threshold: usize,
    /// Dimensões mantidas no contexto (ablação Fase 0). DIM_ALL = todas.
    pub dim_mask: u32,
    /// Desconto absoluto KN (Fase 2, item 3). `0.0` = Jelinek-Mercer
    /// (interpolação atual); `>0` aplica `max(cnt-D, eps)` aos candidatos.
    pub kn_discount: f32,
    /// Se true, `train()` não estima lambdas (Fase 1: lambdas fora do
    /// treino online, estimados em held-out). Padrão false (EM em-amostra).
    pub freeze_lambda: bool,
    /// Amostragem nucleus (top-p) na geração (Fase 7). `0.0` = desligada;
    /// `0.9` corta a cauda de candidatos raros antes de amostrar. Só geração
    /// e só via `sample_lex_modulated`; não afeta PPL.
    pub top_p: f32,
    /// Ordem 2 opt-in: soma duplicatas da mesma chave entre pending,
    /// todos os shards e table. Desligado preserva primeiro acerto
    /// histórico. Só deve ser ligado no cubo clause pelos binários.
    pub soma_duplicatas_contexto: bool,
    /// Ordem 3 opt-in: ignora ordens cujo contexto atravessa fronteira de
    /// cláusula. Desligado preserva histórico. Só deve ser ligado no clause.
    pub trunca_fronteira_clausula: bool,
    /// Lexemas de pontuacao de fronteira conhecidos pelo binario. Tokens
    /// gerados podem ter morph amostrado incompativel e punct zerado;
    /// sem esta lista a flag de truncamento nao enxergaria a fronteira.
    pub lex_pontuacao_fronteira: HashSet<u32>,
    /// Marcador de diretório clause consolidado anexado. Quando presente,
    /// os shards já embutem pending e table do GGUF de origem; a consulta
    /// não soma essas fontes de novo. Ausência é legado.
    pub manifesto_consolidado: Option<crate::amadeus_m::shard::ManifestoConsolidado>,
}

/// Diagnóstico de massa da distribuição crua do CUBO, antes da
/// temperatura. As frações de ordem, unigrama e GRAPH somam 1 dentro da
/// tolerância de ponto flutuante documentada nos testes (1e-9 em f64
/// para os componentes agregados; a distribuição em si continua f32).
/// `fracao_podada_relativa` é massa estimada excluída pela poda sobre
/// massa total mais podada, portanto não entra na soma principal.
#[derive(Debug, Clone, Default)]
pub struct DiagnosticoMassa {
    pub fracoes_ordem: Vec<f64>,
    pub fracao_unigrama: f64,
    pub fracao_graph: f64,
    pub fracao_podada_relativa: f64,
    pub massa_bruta: f64,
    pub entropia_bits: f64,
    pub suporte: usize,
    pub candidato_no_suporte: Option<bool>,
    pub prob_candidato: Option<f64>,
}

/// Cache de uma ordem para a varredura da Ordem 1.
///
/// Guarda somente agregados suficientes para recalcular, sem nova
/// consulta ao cubo, a probabilidade do token ouro e as massas da
/// distribuição clause sem GRAPH para poda 0, 1 ou 2. As somas por
/// faixa usam a faixa de frequência do candidato, porque o lambda da
/// distribuição de geração depende do candidato. `mantido_poda_1` e
/// `mantido_poda_2` somam contagens de candidatos com contagem maior ou
/// igual ao limiar indicado. `total_por_faixa` corresponde a poda 0.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OrdemMassaCache {
    pub oportunidade: bool,
    pub hit: bool,
    pub soma_contexto: f64,
    pub contagem_ouro: f64,
    pub candidatos: usize,
    pub total_por_faixa: [f64; 3],
    pub mantido_poda_1: [f64; 3],
    pub mantido_poda_2: [f64; 3],
    /// Agregados contrafactuais somando todas as fontes da mesma chave.
    pub hit_somado: bool,
    pub soma_contexto_somado: f64,
    pub contagem_ouro_somado: f64,
    pub candidatos_somado: usize,
    pub total_por_faixa_somado: [f64; 3],
    pub mantido_poda_2_somado: [f64; 3],
    /// Mantidos por limiar [0, 0.5, 0.9999, 2] e faixa, cache v3.
    pub mantidos_limiares: [[f64; 3]; 4],
    pub mantidos_limiares_somado: [[f64; 3]; 4],
    /// Fontes com a chave: pending, shards e table.
    pub fontes: usize,
    pub fontes_shard: usize,
    pub primeiro_shard: Option<usize>,
    pub ouro_em_pending: bool,
    pub ouro_em_primeiro_shard: bool,
    pub ouro_so_fonte_posterior: bool,
    pub ouro_so_table: bool,
    pub table_tem_chave: bool,
    pub pending_tem_chave: bool,
}

/// Cache de um token ouro para a varredura da Ordem 1.
///
/// `lambdas_por_ordem_e_faixa[n][faixa]` é o lambda efetivo da ordem
/// `n + 1` para candidato da faixa indicada. O cache não inclui GRAPH,
/// temperatura, KN nem continuação KN. Ele descreve a distribuição
/// clause crua sem modulação, que é o estimando primário pré-registrado.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TokenMassaCache {
    pub faixa_ouro: usize,
    pub unigrama_ouro: f64,
    pub total_lex: f64,
    pub soma_unigrama: f64,
    pub lambdas_por_ordem_e_faixa: Vec<[f64; 3]>,
    pub ordens: Vec<OrdemMassaCache>,
}

impl HyperCube {
    pub fn new(order: usize) -> Self {
        let lambda: Vec<f32> = (0..order).map(|i| 0.5_f32.powi(i as i32 + 1)).collect();
        let sum_l: f32 = lambda.iter().sum();
        let lambda: Vec<f32> = lambda.into_iter().map(|l| l / sum_l).collect();
        // Peso do unigram puro. A ordem-1 do CUBO já é um unigram
        // (backoff de 1 token), com peso aprendido pelo EM. O unigram
        // explícito é uma segunda fonte redundante que semeja palavra rara
        // no meio da frase. 0.10 é defensável como piso; menor é melhor
        // se o modelo tem ordem-2 com suporte. Ajustável por
        // AMADEUS_UNIGRAM_WEIGHT para medir sem recompilar.
        let unigram_weight = unigram_weight_ambiente();
        Self {
            order,
            table: CtxTable::new(),
            unigram: FxHashMap::default(),
            total_lex: 0.0,
            lambda,
            unigram_weight,
            min_support: min_support(),
            min_cand_count: min_cand_count(),
            kn_discounts: None,
            cont: HashMap::new(),
            cont_total: 0.0,
            lambdas_by_band: None,
            shards: None,
            spill_enabled: false,
            pending: CtxTable::new(),
            lookups: 0,
            hits: 0,
            lookups_ordem: vec![0u64; order + 1],
            hits_ordem: vec![0u64; order + 1],
            explore_tentativas: 0,
            explore_disparos: 0,
            scratch: Vec::new(),
            spill_threshold: std::env::var("AMADEUS_SPILL_THRESHOLD").ok().and_then(|v| v.parse().ok()).unwrap_or(2_000_000),
            dim_mask: DIM_ALL,
            kn_discount: std::env::var("AMADEUS_KN_DISCOUNT").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0),
            top_p: 0.0,
            soma_duplicatas_contexto: false,
            trunca_fronteira_clausula: false,
            lex_pontuacao_fronteira: HashSet::new(),
            manifesto_consolidado: None,
            freeze_lambda: std::env::var("AMADEUS_FREEZE_LAMBDA").is_ok_and(|v| v == "1"),
        }
    }

    /// Fixa a máscara de ablação (Fase 0): dimensões zeradas não entram
    /// no contexto. Sem isso não há como medir a contribuição de cada
    /// dimensão de `pack8d` sem recompilar.
    pub fn with_dim_mask(mut self, mask: u32) -> Self {
        self.dim_mask = mask;
        self
    }

    /// Aplica parâmetros opt-in de massa somente neste cubo. Campos `None`
    /// não alteram o valor efetivo atual. Não consome RNG nem toca tabelas.
    pub fn aplicar_parametros_massa(&mut self, parametros: ParametrosMassa) -> Result<(), String> {
        parametros.validar()?;
        if let Some(v) = parametros.unigram_weight { self.unigram_weight = v; }
        if let Some(v) = parametros.min_support { self.min_support = v; }
        if let Some(v) = parametros.min_cand_count { self.min_cand_count = v; }
        Ok(())
    }

    pub fn parametros_massa_efetivos(&self) -> ParametrosMassa {
        ParametrosMassa {
            unigram_weight: Some(self.unigram_weight),
            min_support: Some(self.min_support),
            min_cand_count: Some(self.min_cand_count),
        }
    }

    pub fn clause_consolidado(&self) -> bool {
        self.manifesto_consolidado.is_some()
    }

    fn lambda_faixa(&self, n: usize, faixa: usize) -> f32 {
        if let Some(bands) = &self.lambdas_by_band
            && let Some(v) = bands[faixa.min(2)].get(n).copied()
        {
            return v;
        }
        self.lambda.get(n).copied().unwrap_or(0.0)
    }

    /// Fotografa os agregados de contexto de um token ouro.
    ///
    /// A consulta usa a chave exata de cada ordem, do contexto mais
    /// curto ao mais longo, e não altera tabelas nem parâmetros. Os
    /// contadores de lookup podem avançar, como nas demais consultas de
    /// diagnóstico. Nenhum RNG é consumido.
    pub fn cache_massa_token(
        &mut self,
        history: &[Token7],
        clause_depths: &[u8],
        target: u32,
        soma_unigrama: f64,
    ) -> TokenMassaCache {
        let mask = self.dim_mask;
        let unigrama_ouro = self.unigram.get(&target).copied().unwrap_or(0.0) as f64;
        let faixa_ouro = Self::band_of(unigrama_ouro as f32);
        let lambdas_por_ordem_e_faixa = (0..self.order)
            .map(|n| {
                [
                    self.lambda_faixa(n, 0) as f64,
                    self.lambda_faixa(n, 1) as f64,
                    self.lambda_faixa(n, 2) as f64,
                ]
            })
            .collect();
        let mut ordens = Vec::with_capacity(self.order);
        for n in 1..=self.order {
            let mut ordem = OrdemMassaCache {
                oportunidade: history.len() >= n,
                ..Default::default()
            };
            if ordem.oportunidade {
                let ctx: Vec<u128> = (history.len() - n..history.len())
                    .map(|j| {
                        pack8d_masked(
                            &history[j],
                            clause_depths.get(j).copied().unwrap_or(0),
                            mask,
                        )
                    })
                    .collect();
                // Cache sempre fotografa baseline histórico e contrafactual
                // somado, mesmo se a flag de geração estiver ligada.
                let soma_ligada = self.soma_duplicatas_contexto;
                self.soma_duplicatas_contexto = false;
                let snapshot: Option<(f32, Vec<(u32, f32)>)> =
                    self.lookup_ctx(&ctx).and_then(|view| {
                        if view.sum > 0.0 {
                            Some((
                                view.sum,
                                view.items.iter().map(|c| (c.lex, c.count())).collect(),
                            ))
                        } else {
                            None
                        }
                    });
                if let Some((sum, items)) = snapshot {
                    ordem.hit = true;
                    ordem.soma_contexto = sum as f64;
                    ordem.candidatos = items.len();
                    for (lex, count) in items {
                        let count = count as f64;
                        let faixa = Self::band_of(
                            self.unigram.get(&lex).copied().unwrap_or(0.0),
                        );
                        ordem.total_por_faixa[faixa] += count;
                        if count >= 1.0 {
                            ordem.mantido_poda_1[faixa] += count;
                        }
                        if count >= 2.0 {
                            ordem.mantido_poda_2[faixa] += count;
                        }
                        for (indice_limiar, limiar) in [0.0, 0.5, 0.9999, 2.0].into_iter().enumerate() {
                            if count >= limiar {
                                ordem.mantidos_limiares[indice_limiar][faixa] += count;
                            }
                        }
                        if lex == target {
                            ordem.contagem_ouro = count;
                        }
                    }
                }
                self.soma_duplicatas_contexto = soma_ligada;

                // Fontes da mesma chave, para medir sombreamento C4.
                let chave_ctx = chave(&ctx);
                let mut merged: HashMap<u32, f64> = HashMap::new();
                type FonteChave = (String, Option<usize>, Vec<(u32, f32)>);
                let mut fontes: Vec<FonteChave> = Vec::new();
                if let Some(view) = self.pending.get(chave_ctx) {
                    fontes.push(("pending".into(), None, view.items.iter().map(|c| (c.lex, c.count())).collect()));
                }
                if let Some(store) = self.shards.as_mut() {
                    for (indice, items, _sum) in store.fontes_chave(chave_ctx) {
                        fontes.push(("shard".into(), Some(indice), items.iter().map(|c| (c.lex, c.count())).collect()));
                    }
                }
                if !self.clause_consolidado()
                    && let Some(view) = self.table.get(chave_ctx)
                {
                    fontes.push(("table".into(), None, view.items.iter().map(|c| (c.lex, c.count())).collect()));
                }
                ordem.fontes = fontes.len();
                ordem.fontes_shard = fontes.iter().filter(|f| f.0 == "shard").count();
                ordem.primeiro_shard = fontes.iter().find(|f| f.0 == "shard").and_then(|f| f.1);
                ordem.pending_tem_chave = fontes.iter().any(|f| f.0 == "pending");
                ordem.table_tem_chave = fontes.iter().any(|f| f.0 == "table");
                let mut ouro_fontes: Vec<String> = Vec::new();
                for (tipo, indice, items) in &fontes {
                    let mut tem_ouro = false;
                    for &(lex, count) in items {
                        *merged.entry(lex).or_insert(0.0) += count as f64;
                        if lex == target { tem_ouro = true; }
                    }
                    if tem_ouro {
                        ouro_fontes.push(match indice { Some(i) => format!("shard:{i}"), None => tipo.clone() });
                    }
                }
                ordem.ouro_em_pending = ouro_fontes.iter().any(|f| f == "pending");
                ordem.ouro_em_primeiro_shard = match ordem.primeiro_shard {
                    Some(i) => ouro_fontes.iter().any(|f| f == &format!("shard:{i}")),
                    None => false,
                };
                ordem.ouro_so_table = ouro_fontes.len() == 1 && ouro_fontes[0] == "table";
                ordem.ouro_so_fonte_posterior = ordem.contagem_ouro == 0.0
                    && merged.get(&target).copied().unwrap_or(0.0) > 0.0;
                if !merged.is_empty() {
                    ordem.hit_somado = true;
                    ordem.candidatos_somado = merged.len();
                    let mut pares: Vec<(u32, f64)> = merged.into_iter().collect();
                    pares.sort_unstable_by_key(|&(lex, _)| lex);
                    for (lex, count_bruto) in pares {
                        // A geração opt-in mescla em Candidate, que
                        // requantiza a contagem. O cache precisa da mesma
                        // contagem efetiva para poda 2 não divergir.
                        let count = Candidate::new(lex, count_bruto as f32).count() as f64;
                        ordem.soma_contexto_somado += count;
                        let faixa = Self::band_of(self.unigram.get(&lex).copied().unwrap_or(0.0));
                        ordem.total_por_faixa_somado[faixa] += count;
                        if count >= 2.0 {
                            ordem.mantido_poda_2_somado[faixa] += count;
                        }
                        for (indice_limiar, limiar) in [0.0, 0.5, 0.9999, 2.0].into_iter().enumerate() {
                            if count >= limiar {
                                ordem.mantidos_limiares_somado[indice_limiar][faixa] += count;
                            }
                        }
                        if lex == target {
                            ordem.contagem_ouro_somado = count;
                        }
                    }
                }
            }
            ordens.push(ordem);
        }
        TokenMassaCache {
            faixa_ouro,
            unigrama_ouro,
            total_lex: self.total_lex as f64,
            soma_unigrama,
            lambdas_por_ordem_e_faixa,
            ordens,
        }
    }

    /// Conta continuação (KN): cada contexto distinto contribui 1
    /// candidato por lex. Cobre `table+pending`; shards não são varridos
    /// (limitação assumida para medição — com spill a conta subestima).
    pub fn compute_continuation(&mut self) {
        self.cont.clear();
        self.cont_total = 0.0;
        for (_, cands, _) in self.table.iter() {
            for c in cands {
                *self.cont.entry(c.lex).or_insert(0.0) += 1.0;
                self.cont_total += 1.0;
            }
        }
        for (_, cands, _) in self.pending.iter() {
            for c in cands {
                *self.cont.entry(c.lex).or_insert(0.0) += 1.0;
                self.cont_total += 1.0;
            }
        }
    }

    /// Histagrama de contagens brutas (`c` candidatos com count==1,2,3,4…).
    /// `count()` já é o float decodificado do `u16` log-quantizado; o
    /// arredondamento recupera o inteiro aproximado.
    fn count_histogram(&self) -> HashMap<u64, usize> {
        let mut h: HashMap<u64, usize> = HashMap::new();
        for (_, cands, _) in self.table.iter() {
            for c in cands {
                let k = c.count().round().max(1.0) as u64;
                *h.entry(k).or_insert(0) += 1;
            }
        }
        for (_, cands, _) in self.pending.iter() {
            for c in cands {
                let k = c.count().round().max(1.0) as u64;
                *h.entry(k).or_insert(0) += 1;
            }
        }
        h
    }

    /// Estima descontos modificados (Chen & Goodman 1998):
    /// `D_c = c − (c+1)·(N_{c+1}/N_c)·(N_1/(N_1+2·N_2))`, e `D3+` com `c=3`.
    /// Limita a `[0.05, 1.0]`. Sem histograma real, cai para `[0.4, 0.6, 0.8]`.
    pub fn compute_kn_discounts(&mut self) {
        let h = self.count_histogram();
        let n1 = *h.get(&1).unwrap_or(&0) as f64;
        let n2 = *h.get(&2).unwrap_or(&0) as f64;
        let n3 = *h.get(&3).unwrap_or(&0) as f64;
        let n4 = *h.get(&4).unwrap_or(&0) as f64;
        if n1 <= 0.0 {
            self.kn_discounts = Some([0.4, 0.6, 0.8]);
            return;
        }
        let base = n1 / (n1 + 2.0 * n2).max(1.0);
        let d1 = (1.0 - 2.0 * (n2 / n1.max(1.0)) * base).clamp(0.05, 1.0);
        let d2 = (2.0 - 3.0 * (n3 / n2.max(1.0)) * base).clamp(0.05, 1.0);
        let d3 = (3.0 - 4.0 * (n4 / n3.max(1.0)) * base).clamp(0.05, 1.0);
        self.kn_discounts = Some([d1 as f32, d2 as f32, d3 as f32]);
    }

    /// Desconto aplicável a uma contagem (modified KN ou absoluto único).
    #[inline]
    fn discount_for(&self, count: f64) -> f64 {
        if let Some(d) = self.kn_discounts {
            let c = count.round() as u64;
            if c == 1 { d[0] as f64 } else if c == 2 { d[1] as f64 } else { d[2] as f64 }
        } else { self.kn_discount as f64 }
    }

    /// Habilita spill para disco. A partir daqui `train()` acumula em
    /// `pending` e descarrega em shards, em vez de crescer `table` em RAM.
    pub fn enable_spill(&mut self, dir: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        self.enable_spill_prefixado(dir, "")
    }

    /// Como `enable_spill`, mas grava `{prefixo}_00000.cuboshard`. Permite que
    /// clause, sentence, paragraph e text compartilhem um diretório sem que um
    /// `File::create` trunque o shard mmap de outro nível (o que derrubava o
    /// treino com SIGBUS).
    pub fn enable_spill_prefixado(
        &mut self,
        dir: impl AsRef<std::path::Path>,
        prefixo: impl Into<String>,
    ) -> std::io::Result<()> {
        let prefixo = prefixo.into();
        if prefixo.is_empty()
            && crate::amadeus_m::shard::ler_manifesto_consolidado(dir.as_ref())?.is_some()
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "diretório clause consolidado é somente leitura; use diretório legado para spill ou treino",
            ));
        }
        self.shards = Some(crate::amadeus_m::shard::ShardStore::open_com_prefixo(
            dir, prefixo,
        )?);
        self.spill_enabled = true;
        Ok(())
    }

    /// Carrega um modelo shardado existente. Deixa `table` vazia: a leitura
    /// passa a vir do mmap.
    pub fn load_shards(&mut self, dir: impl AsRef<std::path::Path>) -> std::io::Result<usize> {
        let dir = dir.as_ref();
        let manifesto = crate::amadeus_m::shard::ler_manifesto_consolidado(dir)?;
        if manifesto.is_some() && !self.pending.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "anexar consolidado com pending não vazio é ambíguo; pending de consolidado é só aprendizado pós-carga",
            ));
        }
        let store = crate::amadeus_m::shard::ShardStore::open_dir(dir)?;
        if let Some(manifesto) = &manifesto {
            manifesto.validar_diretorio(dir)?;
            manifesto.validar_store(&store)?;
        }
        let n = store.total_contexts();
        self.shards = Some(store);
        self.manifesto_consolidado = manifesto;
        self.table.clear();
        Ok(n)
    }

    /// Anexa shards já gravados sem descartar `table`/`pending`. É o caso de
    /// um GGUF com spill: o blob guarda os contextos recentes e os shards
    /// guardam os já descarregados. Os dois precisam ser consultados.
    pub fn attach_shards(&mut self, dir: impl AsRef<std::path::Path>) -> std::io::Result<usize> {
        self.attach_shards_prefixado(dir, "")
    }

    /// Como `attach_shards`, para um nível prefixado como sentence,
    /// paragraph ou text. Religar esses níveis é opt-in de quem chama,
    /// porque contextos descarregados voltam a influenciar a geração em
    /// cascata.
    pub fn attach_shards_prefixado(
        &mut self,
        dir: impl AsRef<std::path::Path>,
        prefixo: impl Into<String>,
    ) -> std::io::Result<usize> {
        let dir = dir.as_ref();
        let prefixo = prefixo.into();
        let manifesto = if prefixo.is_empty() {
            crate::amadeus_m::shard::ler_manifesto_consolidado(dir)?
        } else {
            None
        };
        if manifesto.is_some() && !self.pending.is_empty() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "anexar consolidado com pending não vazio é ambíguo; pending de consolidado é só aprendizado pós-carga",
            ));
        }
        let store = crate::amadeus_m::shard::ShardStore::open_dir_prefixado(dir, prefixo)?;
        if let Some(manifesto) = &manifesto {
            manifesto.validar_diretorio(dir)?;
            manifesto.validar_store(&store)?;
        }
        let n = store.total_contexts();
        if n > 0 || manifesto.is_some() {
            self.shards = Some(store);
        }
        if manifesto.is_some() {
            self.manifesto_consolidado = manifesto;
        }
        Ok(n)
    }

    /// Migra a tabela em RAM para `pending` e habilita spill. Usado para
    /// converter um modelo já carregado (ex.: via `load_gguf`) em um
    /// shardado, sem precisar retreinar.
    ///
    /// Chame `flush_pending()` depois para materializar o primeiro shard.
    pub fn migrate_to_spill(&mut self, dir: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        self.pending = std::mem::take(&mut self.table);
        self.enable_spill(dir)
    }

    /// Descarrega os contextos pendentes para um shard. Sem efeito se vazio.
    pub fn flush_pending(&mut self) -> std::io::Result<Option<std::path::PathBuf>> {
        if self.clause_consolidado() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "diretório clause consolidado é somente leitura; flush exige diretório legado e nova consolidação",
            ));
        }
        if self.pending.is_empty() {
            return Ok(None);
        }
        let Some(store) = self.shards.as_mut() else {
            return Ok(None);
        };
        // `take` devolve a alocação ao allocator; `clear` manteria a
        // capacidade reservada (GB) e a memória não cairia.
        let pending = std::mem::take(&mut self.pending);
        let path = store.flush(&pending, self.total_lex)?;
        Ok(Some(path))
    }

    /// Busca um contexto com a semântica atual de duplicata, que é
    /// mista e está caracterizada em `docs/FORMATO_PERSISTENCIA.md`:
    ///
    /// Com `pending`: soma `pending` com o primeiro shard que acerta, ou
    /// com `table` quando não há store de shards. Se há store, `table`
    /// não entra na soma mesmo tendo o mesmo contexto.
    /// Sem `pending`: o primeiro shard que acerta vence inteiro e
    /// `table` só é consultada em miss de todos os shards. Entre shards,
    /// o primeiro acerto vence, sem soma entre eles.
    ///
    /// Somar todas as fontes mudaria a distribuição e exige experimento.
    /// Esta função preserva o comportamento histórico de propósito.
    ///
    /// Devolve uma visão emprestada. O merge pendente+antigo usa `scratch`,
    /// reutilizado entre chamadas: não há alocação por consulta.
    pub fn lookup_ctx(&mut self, ctx: &[u128]) -> Option<CandsView<'_>> {
        self.lookup_ctx_impl(ctx, true)
    }

    /// Candidatos do contexto exato, **sem** mexer nos contadores de
    /// diagnóstico. Usado pela decodificação restrita.
    pub fn candidatos_exatos(
        &mut self,
        history: &[Token7],
        clause_depths: &[u8],
    ) -> Vec<(u32, f32)> {
        if history.is_empty() {
            return Vec::new();
        }
        let mask = self.dim_mask;
        let ctx: Vec<u128> = history
            .iter()
            .enumerate()
            .map(|(j, t)| pack8d_masked(t, clause_depths.get(j).copied().unwrap_or(0), mask))
            .collect();
        self.lookup_ctx_impl(&ctx, false)
            .map(|v| v.items.iter().map(|c| (c.lex, c.count())).collect())
            .unwrap_or_default()
    }

    fn lookup_ctx_impl(&mut self, ctx: &[u128], contar: bool) -> Option<CandsView<'_>> {
        let n = ctx.len();
        if contar {
            self.lookups += 1;
            if n < self.lookups_ordem.len() {
                self.lookups_ordem[n] += 1;
            }
        }
        let k = chave(ctx);

        if self.soma_duplicatas_contexto {
            let mut scratch = std::mem::take(&mut self.scratch);
            scratch.clear();
            let mut found = false;
            if let Some(view) = self.pending.get(k) {
                scratch.extend_from_slice(view.items);
                found = true;
            }
            if let Some(store) = self.shards.as_mut() {
                for (_indice, items, _sum) in store.fontes_chave(k) {
                    merge_sorted(&mut scratch, &items, 1.0);
                    found = true;
                }
            }
            if !self.clause_consolidado()
                && let Some(view) = self.table.get(k)
            {
                let items: Vec<Candidate> = view.items.to_vec();
                merge_sorted(&mut scratch, &items, 1.0);
                found = true;
            }
            if !found {
                self.scratch = scratch;
                return None;
            }
            let sum = scratch.iter().map(|c| c.count()).sum();
            self.scratch = scratch;
            if contar { self.registrar_hit(n); }
            return Some(CandsView { items: &self.scratch, sum });
        }

        if self.clause_consolidado() && self.pending.get(k).is_none() {
            // Consolidado já embute pending e table do GGUF de origem.
            // Sem pending pós-carga, a fonte é só o shard e table não é
            // fallback. Com pending pós-carga, cai no caminho abaixo,
            // que soma pending novo ao primeiro shard e exclui table.
            let Self {
                shards,
                hits,
                hits_ordem,
                ..
            } = self;
            if let Some(store) = shards.as_mut()
                && let Some(found) = store.get_key(k)
            {
                if contar {
                    *hits += 1;
                    if n < hits_ordem.len() {
                        hits_ordem[n] += 1;
                    }
                }
                return Some(found);
            }
            return None;
        }

        let mut scratch = std::mem::take(&mut self.scratch);
        scratch.clear();
        let mut sum = 0.0f32;
        let mut found = false;

        if let Some(view) = self.pending.get(k) {
            scratch.extend_from_slice(view.items);
            sum = view.sum;
            found = true;
        }

        if found {
            if let Some(store) = self.shards.as_mut() {
                if let Some(old) = store.get_key(k) {
                    merge_sorted(&mut scratch, old.items, 1.0);
                    sum = scratch.iter().map(|c| c.count()).sum();
                }
            } else if let Some(old) = self.table.get(k) {
                merge_sorted(&mut scratch, old.items, 1.0);
                sum = scratch.iter().map(|c| c.count()).sum();
            }
            self.scratch = scratch;
            if contar { self.registrar_hit(n); }
            return Some(CandsView { items: &self.scratch, sum });
        }

        self.scratch = scratch;

        // Desestruturação explícita para provar ao borrow checker que os
        // contadores são campos disjuntos da visão emprestada dos shards.
        let Self {
            shards,
            table,
            hits,
            hits_ordem,
            ..
        } = self;
        if let Some(store) = shards.as_mut() {
            if let Some(found) = store.get_key(k) {
                if contar {
                    *hits += 1;
                    if n < hits_ordem.len() {
                        hits_ordem[n] += 1;
                    }
                }
                return Some(found);
            }
        }
        if self.manifesto_consolidado.is_some() {
            return None;
        }
        if table.get(k).is_some() && contar {
            *hits += 1;
            if n < hits_ordem.len() {
                hits_ordem[n] += 1;
            }
        }
        table.get(k)
    }

    fn registrar_hit(&mut self, ordem: usize) {
        self.hits += 1;
        if ordem < self.hits_ordem.len() {
            self.hits_ordem[ordem] += 1;
        }
    }

    fn pack_tokens(tokens: &[Token7], clause_depths: &[u8], mask: u32) -> Vec<u128> {
        tokens
            .iter()
            .enumerate()
            .map(|(j, token)| {
                pack8d_masked(token, clause_depths.get(j).copied().unwrap_or(0), mask)
            })
            .collect()
    }

    pub fn train(&mut self, tokens: &[Token7], clause_depths: &[u8]) {
        if tokens.is_empty() { return; }
        // Empacota cada token uma vez. O contexto de ordem n na posição i
        // é a fatia packed[i - n..i], sem vetor por posição e ordem.
        let mask = self.dim_mask;
        let packed = Self::pack_tokens(tokens, clause_depths, mask);
        for i in 0..tokens.len() {
            let t = &tokens[i];
            let lex = t.lex;
            // Unigram linear (Fase 1): vetor do tamanho do vocabulário com
            // contagens lineares; a quantização log fica só nos candidatos
            // de contexto (`Candidate::encode_cnt`).
            *self.unigram.entry(lex).or_insert(0.0) += 1.0;
            self.total_lex += 1.0;

            let max_n = self.order.min(i);
            for n in 1..=max_n {
                let k = chave(&packed[i - n..i]);
                if self.spill_enabled || self.clause_consolidado() {
                    self.pending.add(k, lex, 1.0);
                } else {
                    self.table.add(k, lex, 1.0);
                }
            }
        }

        // EM: aprender lambdas dos dados (somente se não congelados, Fase 1)
        if !self.freeze_lambda {
            self.em_train_lambdas(tokens, &packed);
        }

        // Descarrega quando o lote pendente passa do limite. Sem isso, `pending`
        // cresceria sem teto e o ganho de memória se perderia.
        if self.spill_enabled && self.pending.len() >= self.spill_threshold {
            let _ = self.flush_pending();
        }
    }

    fn em_train_lambdas(&mut self, tokens: &[Token7], packed: &[u128]) {
        // EM com normalização por oportunidade e piso Dirichlet — evita o
        // colapso lambda[0]=1.0 investigado em docs/TODO_lambda.md.
        // Sem isso, ordens altas são penalizadas duas vezes: (1) só aparecem
        // em posições i>n, então gamma_sum ganha (L-n) contribuições contra
        // (L-1) da ordem 1; (2) a atribuição é proporcional ao lambda antigo,
        // então o passo se auto-reforça a cada fragmento (cláusula) até
        // convergir para o canto [1, 0, …].
        let order = self.order;
        if order == 0 || tokens.len() < 2 { return; }

        let mut gamma_sum = vec![0.0f64; order];
        let mut opp = vec![0.0f64; order];
        let smooth = 1e-10;

        let mut probs = vec![0.0f64; order];
        for i in 1..tokens.len() {
            let lex = tokens[i].lex;
            let max_n = order.min(i);
            if max_n == 0 { continue; }

            probs.fill(0.0);
            for n in 0..max_n {
                // Via lookup_ctx: no modo spill os contadores estão em `pending`
                // ou em shards, não em `table`. Ler `table` direto daria
                // probs=0 e deixaria os lambdas no valor inicial.
                if let Some(view) = self.lookup_ctx(&packed[i - n - 1..i]) {
                    let total = view.sum.max(1.0);
                    probs[n] = (view.get(lex).unwrap_or(0.0) / total) as f64;
                }
            }

            let pu = if self.total_lex > 0.0 {
                (self.unigram.get(&lex).copied().unwrap_or(0.0) / self.total_lex) as f64
            } else { 0.0 };

            let mut numerator = 0.0f64;
            for n in 0..order {
                numerator += self.lambda[n] as f64 * probs[n];
            }
            numerator += self.unigram_weight as f64 * pu;
            numerator = numerator.max(smooth);

            for n in 0..order {
                if n < max_n { opp[n] += 1.0; }
                if probs[n] > 0.0 {
                    let contrib = self.lambda[n] as f64 * probs[n];
                    gamma_sum[n] += contrib / numerator;
                }
            }
        }

        let sum_g: f64 = gamma_sum.iter().sum();
        if sum_g > 0.0 {
            // Normaliza por oportunidade (remove o viés (L-n)) e aplica piso
            // Dirichlet uniforme: nenhum peso zera exatamente. O unigram
            // fica de fora por ser tratado separado, via `unigram_weight`.
            const PRIOR: f64 = 0.02;
            let mut weighted_sum = 0.0f64;
            let mut weighted = vec![0.0f64; order];
            for n in 0..order {
                weighted[n] = gamma_sum[n] / opp[n].max(1.0) + PRIOR;
                weighted_sum += weighted[n];
            }
            if weighted_sum > 0.0 {
                for n in 0..order {
                    self.lambda[n] = (weighted[n] / weighted_sum) as f32;
                }
            }
        }
    }

    /// Estima lambdas **uma vez** em held-out (Fase 1): interpola sobre
    /// sequências nunca vistas na tabela, em vez do EM em-amostra por
    /// fragmento (que dá `probs=1.0` em contexto único).
    ///
    /// `held` são sequências já com dependências+profundidades calculadas,
    /// no mesmo formato de `train`. Não insere contagens: só acumula
    /// `gamma/opp` sobre a tabela congelada de treino.
    pub fn em_train_lambdas_heldout(&mut self, held: &[(Vec<Token7>, Vec<u8>)], iters: usize) {
        let order = self.order;
        if order == 0 || held.is_empty() { return; }
        let mask = self.dim_mask;
        // Empacota cada sequência uma vez e reutiliza fatias nas iterações.
        let packed_seqs: Vec<Vec<u128>> = held
            .iter()
            .map(|(tokens, depths)| Self::pack_tokens(tokens, depths, mask))
            .collect();

        let mut gamma_sum = vec![0.0f64; order];
        let mut opp = vec![0.0f64; order];
        let smooth = 1e-10;
        let mut probs = vec![0.0f64; order];
        for _ in 0..iters.max(1) {
            gamma_sum.iter_mut().for_each(|g| *g = 0.0);
            opp.iter_mut().for_each(|o| *o = 0.0);
            for (seq_idx, (tokens, _depths)) in held.iter().enumerate() {
                let packed = &packed_seqs[seq_idx];
                for i in 1..tokens.len() {
                    let lex = tokens[i].lex;
                    let max_n = order.min(i);
                    if max_n == 0 { continue; }
                    probs.fill(0.0);
                    for n in 0..max_n {
                        if let Some(view) = self.lookup_ctx(&packed[i - n - 1..i]) {
                            let total = view.sum.max(1.0);
                            probs[n] = (view.get(lex).unwrap_or(0.0) / total) as f64;
                        }
                    }
                    let pu = if self.total_lex > 0.0 {
                        (self.unigram.get(&lex).copied().unwrap_or(0.0) / self.total_lex) as f64
                    } else { 0.0 };
                    let mut numerator = 0.0f64;
                    for n in 0..order { numerator += self.lambda[n] as f64 * probs[n]; }
                    numerator += self.unigram_weight as f64 * pu;
                    numerator = numerator.max(smooth);
                    for n in 0..order {
                        if n < max_n { opp[n] += 1.0; }
                        if probs[n] > 0.0 {
                            gamma_sum[n] += (self.lambda[n] as f64 * probs[n]) / numerator;
                        }
                    }
                }
            }
            let sum_g: f64 = gamma_sum.iter().sum();
            if sum_g <= 0.0 { break; }
            const PRIOR: f64 = 0.02;
            let mut weighted_sum = 0.0f64;
            let mut weighted = vec![0.0f64; order];
            for n in 0..order {
                weighted[n] = gamma_sum[n] / opp[n].max(1.0) + PRIOR;
                weighted_sum += weighted[n];
            }
            if weighted_sum > 0.0 {
                for n in 0..order { self.lambda[n] = (weighted[n] / weighted_sum) as f32; }
            }
        }
    }

    /// Faixa de contagem do alvo: 0 = freqüente (≥100), 1 = médio (10–99),
    /// 2 = raro (1–9). `count` é a contagem unigram em treino (linear).
    #[inline]
    pub fn band_of(count: f32) -> usize {
        if count >= 100.0 { 0 } else if count >= 10.0 { 1 } else { 2 }
    }

    /// Lambda para a ordem `n` (0-based) e a faixa do alvo. Sem banda,
    /// cai no vetor global.
    #[inline]
    /// Ordem 3 opt-in: escala lambdas por grupo de ordem e renormaliza
    /// cada vetor, global e por faixa. Escalas 1,1,1 preservam valores.
    pub fn aplicar_escala_lambda(&mut self, ordem1: f32, ordem2: f32, ordens3a9: f32) -> Result<(), String> {
        for v in [ordem1, ordem2, ordens3a9] {
            if !v.is_finite() || v <= 0.0 {
                return Err(format!("escala de lambda inválida: {v}"));
            }
        }
        let escala = |n: usize| if n == 0 { ordem1 } else if n == 1 { ordem2 } else { ordens3a9 };
        let renormalizar = |vetor: &mut Vec<f32>| {
            for (n, valor) in vetor.iter_mut().enumerate() {
                *valor *= escala(n);
            }
            let soma: f32 = vetor.iter().sum();
            if soma > 0.0 {
                for valor in vetor.iter_mut() { *valor /= soma; }
            }
        };
        renormalizar(&mut self.lambda);
        if let Some(bands) = &mut self.lambdas_by_band {
            for vetor in bands.iter_mut() { renormalizar(vetor); }
        }
        Ok(())
    }

    fn lambda_for(&self, n: usize, target_lex: u32) -> f32 {
        if let Some(bands) = &self.lambdas_by_band {
            let cnt = self.unigram.get(&target_lex).copied().unwrap_or(0.0);
            let b = bands[Self::band_of(cnt)].get(n).copied();
            if let Some(v) = b { return v; }
        }
        self.lambda.get(n).copied().unwrap_or(0.0)
    }

    /// Estima **um vetor por faixa** em held-out (pesos por contagem).
    /// Mesma contabilidade do EM único (`gamma/opp` + piso `PRIOR`), mas
    /// separada por `band_of(count_train[alvo])`. Inicializa cada banda
    /// com o vetor global atual (pós-`em_train_lambdas_heldout`) e refina
    /// só sobre os tokens da banda. Não insere contagens.
    pub fn em_train_lambdas_heldout_by_band(&mut self, held: &[(Vec<Token7>, Vec<u8>)], iters: usize) {
        let order = self.order;
        if order == 0 || held.is_empty() { return; }
        self.lambdas_by_band = Some([self.lambda.clone(), self.lambda.clone(), self.lambda.clone()]);
        let mask = self.dim_mask;
        // Empacota cada sequência uma vez e reutiliza fatias nas iterações.
        let packed_seqs: Vec<Vec<u128>> = held
            .iter()
            .map(|(tokens, depths)| Self::pack_tokens(tokens, depths, mask))
            .collect();
        let smooth = 1e-10;
        let mut probs = vec![0.0f64; order];
        let mut cur = vec![0.0f32; order];
        for _ in 0..iters.max(1) {
            let mut gamma = [vec![0.0f64; order], vec![0.0f64; order], vec![0.0f64; order]];
            let mut opp = [vec![0.0f64; order], vec![0.0f64; order], vec![0.0f64; order]];
            for (seq_idx, (tokens, _)) in held.iter().enumerate() {
                let packed = &packed_seqs[seq_idx];
                for i in 1..tokens.len() {
                    let lex = tokens[i].lex;
                    let b = Self::band_of(self.unigram.get(&lex).copied().unwrap_or(0.0));
                    let max_n = order.min(i);
                    if max_n == 0 { continue; }
                    probs.fill(0.0);
                    for n in 0..max_n {
                        if let Some(view) = self.lookup_ctx(&packed[i - n - 1..i]) {
                            let total = view.sum.max(1.0);
                            probs[n] = (view.get(lex).unwrap_or(0.0) / total) as f64;
                        }
                    }
                    let pu = if self.total_lex > 0.0 {
                        (self.unigram.get(&lex).copied().unwrap_or(0.0) / self.total_lex) as f64
                    } else { 0.0 };
                    cur.copy_from_slice(&self.lambdas_by_band.as_ref().unwrap()[b]);
                    let mut numerator = 0.0f64;
                    for n in 0..order { numerator += cur[n] as f64 * probs[n]; }
                    numerator += self.unigram_weight as f64 * pu;
                    numerator = numerator.max(smooth);
                    for n in 0..order {
                        if n < max_n { opp[b][n] += 1.0; }
                        if probs[n] > 0.0 {
                            gamma[b][n] += (cur[n] as f64 * probs[n]) / numerator;
                        }
                    }
                }
            }
            const PRIOR: f64 = 0.02;
            let bands = self.lambdas_by_band.as_mut().unwrap();
            for b in 0..3 {
                let sum_g: f64 = gamma[b].iter().sum();
                if sum_g <= 0.0 { continue; }
                let mut weighted_sum = 0.0f64;
                let mut weighted = vec![0.0f64; order];
                for n in 0..order {
                    weighted[n] = gamma[b][n] / opp[b][n].max(1.0) + PRIOR;
                    weighted_sum += weighted[n];
                }
                if weighted_sum > 0.0 {
                    for n in 0..order { bands[b][n] = (weighted[n] / weighted_sum) as f32; }
                }
            }
        }
    }

    pub fn sample_lex(&mut self, history: &[Token7], clause_depths: &[u8], temp: f32, explore: f32, rng: &mut fastrand::Rng) -> u32 {
        self.sample_lex_modulated(history, clause_depths, temp, explore, rng, None, 0.0)
    }

    /// Distribuição normalizada sobre o próximo lex (antes de temperatura).
    /// Extrai o cálculo de `sample_lex_modulated` para `prob_lex` medir a
    /// probabilidade do token dourado sem amostrar (Fase 0).
    pub fn lex_dist(&mut self, history: &[Token7], clause_depths: &[u8], graph: Option<&HashMap<u32, u32>>, alpha: f32) -> HashMap<u32, f32> {
        Self::normalize_dist(self.dist_raw(history, clause_depths, graph, alpha))
    }

    /// Probabilidade do lex alvo dado o histórico (0..1), sem temperatura.
    /// Usado para perplexidade em held-out: `P(lex_gold | contexto)`.
    pub fn prob_lex(&mut self, history: &[Token7], clause_depths: &[u8], target: u32) -> f64 {
        let sum_uni: f32 = self.unigram.values().sum();
        self.prob_lex_fast_with_sum(history, clause_depths, target, sum_uni)
    }

    /// Soma do unigram (contagens lineares, Fase 1) — pré-computar uma vez
    /// por avaliação e reutilizar em `prob_lex_fast_with_sum` (evita varrer o
    /// vocabulário por token, que dominava o tempo de held-out em 810k tokens).
    pub fn unigram_sum(&self) -> f32 {
        self.unigram.values().sum()
    }

    /// Probabilidade sem construir a distribuição inteira: só o alvo e o
    /// denominador. Equivalente a `prob_lex` com graph=None, mas O(ordens)
    /// em vez de O(vocabulário) por token.
    fn ordem_maxima_fronteira(&self, history: &[Token7]) -> usize {
        if !self.trunca_fronteira_clausula {
            return self.order.min(history.len());
        }
        let mut distancia = history.len();
        for (i, token) in history.iter().enumerate() {
            if self.lex_pontuacao_fronteira.contains(&token.lex)
                || (token.morph_class() == CLASS_PONTUACAO && (1..=4).contains(&token.punct))
            {
                distancia = history.len() - (i + 1);
            }
        }
        self.order.min(distancia)
    }

    pub fn prob_lex_fast_with_sum(&mut self, history: &[Token7], clause_depths: &[u8], target: u32, sum_unigram: f32) -> f64 {
        let mask = self.dim_mask;
        let min_cand = self.min_cand_count;
        let min_sup = self.min_support;
        let kn_mod = std::env::var("AMADEUS_KN_MOD").is_ok_and(|v| v == "1");
        let kn_disc = self.kn_discount;
        let kn_discs = self.kn_discounts; // cópia antes do borrow mutável
        let mut numerator = 0.0f64;
        let mut denom = 0.0f64;

        let max_n = self.ordem_maxima_fronteira(history);
        for n in 1..=max_n {
            let ctx: Vec<u128> = (history.len() - n..history.len())
                .map(|j| pack8d_masked(&history[j], clause_depths.get(j).copied().unwrap_or(0), mask))
                .collect();
            let lam = self.lambda_for(n - 1, target);
            if lam <= 0.0 { continue; }
            // Segurança: snapshot das candidatas para soltar o borrow antes
            // de ler `self` no discount (borrow-checker).
            let snapshot: Option<(f32, Vec<(u32, f32)>)> = self.lookup_ctx(&ctx).and_then(|view| {
                if view.sum > 0.0 {
                    Some((view.sum, view.items.iter().map(|c| (c.lex, c.count())).collect()))
                } else { None }
            });
            if let Some((sum, items)) = snapshot {
                if sum > 0.0 {
                    let support = (sum / min_sup).min(1.0);
                    let w = (lam * support) as f64;
                    if w <= 0.0 { continue; }
                    denom += w;
                    for (lex, count) in items {
                        if lex != target { continue; }
                        if count < min_cand { continue; }
                        let cnt = if kn_mod && kn_discs.is_some() {
                            let d = match count.round() as u64 {
                                1 => kn_discs.unwrap()[0] as f64,
                                2 => kn_discs.unwrap()[1] as f64,
                                _ => kn_discs.unwrap()[2] as f64,
                            };
                            ((count as f64 - d).max(0.01)) as f64
                        } else if kn_disc > 0.0 {
                            ((count - kn_disc).max(0.01)) as f64
                        } else { count as f64 };
                        numerator += w * (cnt / sum as f64);
                        break;
                    }
                }
            }
        }

        if self.total_lex > 0.0 {
            let uw = self.unigram_weight as f64;
            denom += uw * (sum_unigram as f64 / self.total_lex as f64);
            // Continuação KN (Kneser & Ney): o termo de ordem baixa vira
            // P_cont (contextos distintos) quando `AMADEUS_KN_CONT=1` e
            // `cont` foi computada. Caso contrário, unigram bruto.
            let use_cont = std::env::var("AMADEUS_KN_CONT").is_ok_and(|v| v == "1") && self.cont_total > 0.0;
            if use_cont {
                if let Some(&cnt) = self.cont.get(&target) {
                    numerator += uw * (cnt as f64 / self.cont_total as f64);
                }
            } else if let Some(&cnt) = self.unigram.get(&target) {
                numerator += uw * (cnt as f64 / self.total_lex as f64);
            }
        }

        if denom <= 0.0 { return 0.0; }
        numerator / denom
    }

    /// Log-prob total de uma sequência (somente lex, sem morph).
    /// Devolve (soma log, nº tokens avaliados).
    pub fn seq_logprob(&mut self, tokens: &[Token7], clause_depths: &[u8]) -> (f64, usize) {
        let sum_uni = self.unigram_sum();
        let mut ll = 0.0;
        let mut n = 0;
        for i in 1..tokens.len() {
            let hist = &tokens[..i];
            let depths = &clause_depths[..i];
            let p = self.prob_lex_fast_with_sum(hist, depths, tokens[i].lex, sum_uni).max(1e-12);
            ll += p.ln();
            n += 1;
        }
        (ll, n)
    }

    pub(crate) fn dist_raw(&mut self, history: &[Token7], clause_depths: &[u8], graph: Option<&HashMap<u32, u32>>, alpha: f32) -> HashMap<u32, f32> {
        self.dist_raw_componentes(history, clause_depths, graph, alpha).0
    }

    /// Monta a mesma distribuição de `dist_raw` e devolve também a massa
    /// bruta por ordem, unigrama, GRAPH e poda. A ordem das somas na
    /// distribuição é a histórica; os componentes são somados em f64 em
    /// paralelo, sem consumir RNG.
    fn dist_raw_componentes(
        &mut self,
        history: &[Token7],
        clause_depths: &[u8],
        graph: Option<&HashMap<u32, u32>>,
        alpha: f32,
    ) -> (HashMap<u32, f32>, Vec<f64>, f64, f64, f64) {
        let mut dist: HashMap<u32, f32> = HashMap::new();
        let mut massa_ordem = vec![0.0f64; self.order];
        let mut massa_unigrama = 0.0f64;
        let mut massa_graph = 0.0f64;
        let mut massa_podada = 0.0f64;
        let mask = self.dim_mask;
        let min_cand = self.min_cand_count;
        let min_sup = self.min_support;
        let kn_mod = std::env::var("AMADEUS_KN_MOD").is_ok_and(|v| v == "1");
        let kn_disc = self.kn_discount;
        let kn_discs = self.kn_discounts; // cópia antes do loop

        let max_n = self.ordem_maxima_fronteira(history);
        for n in 1..=max_n {
            let ctx: Vec<u128> = (history.len() - n..history.len())
                .map(|j| pack8d_masked(&history[j], clause_depths.get(j).copied().unwrap_or(0), mask))
                .collect();
            // Peso por candidato (faixa do próprio candidato), não por ordem
            // global: cada candidato usa `lambda_for(n, candidato)`.
            // Copia as candidatas para soltar o borrow de `lookup_ctx`
            // antes de ler `self` (borrow-checker).
            let snapshot: Option<(f32, Vec<(u32, f32)>)> = self.lookup_ctx(&ctx).and_then(|view| {
                if view.sum > 0.0 {
                    Some((view.sum, view.items.iter().map(|c| (c.lex, c.count())).collect()))
                } else { None }
            });
            if let Some((sum, items)) = snapshot {
                if sum > 0.0 {
                    // Backoff por suporte: uma ordem cujo contexto tem
                    // pouca contagem não tem estatística para merecer
                    // o peso do EM. Ela só entra com peso reduzido, e o
                    // peso que ela nao usa desce para a ordem menor. Sem
                    // isso, ordem-2 com contagem 1 ganha o peso inteiro
                    // (0,66) e acerta por acaso, produzindo salada. Com o
                    // unigram global zerado, a geracao travava em 1 token
                    // porque nao havia fallback; aqui o fallback e a ordem-1
                    // (bigrama de ultima palavra), que e local e faz sentido.
                    let support = (sum / min_sup).min(1.0);
                    for (lex, count) in items {
                        let lam = self.lambda_for(n - 1, lex);
                        if lam <= 0.0 { continue; }
                        let w = lam * support;
                        if w <= 0.0 { continue; }
                        // Poda de candidatos raros (Fase 1): contagem < mínima
                        // não entra na distribuição (hapax de contexto único).
                        // O diagnóstico registra a massa que teria entrado
                        // sem poda, sem alterar a distribuição histórica.
                        if count < min_cand {
                            massa_podada += (w * count / sum) as f64;
                            continue;
                        }
                        // Suavização KN (Fase 2, item 3): modificada por contagem
                        // quando AMADEUS_KN_MOD=1, senão desconto único.
                        let cnt: f32 = if kn_mod && kn_discs.is_some() {
                            let d = match count.round() as u64 {
                                1 => kn_discs.unwrap()[0],
                                2 => kn_discs.unwrap()[1],
                                _ => kn_discs.unwrap()[2],
                            };
                            (count - d).max(0.01)
                        } else if kn_disc > 0.0 {
                            (count - kn_disc).max(0.01)
                        } else { count };
                        let contribuicao = w * cnt / sum;
                        massa_ordem[n - 1] += contribuicao as f64;
                        *dist.entry(lex).or_insert(0.0) += contribuicao;
                    }
                }
            }
        }

        if self.total_lex > 0.0 {
            let uw = self.unigram_weight;
            for (&lx, &cnt) in &self.unigram {
                let contribuicao = uw * cnt / self.total_lex;
                massa_unigrama += contribuicao as f64;
                *dist.entry(lx).or_insert(0.0) += contribuicao;
            }
        }

        // Modulação por GRAPH: espalhar massa entre palavras semanticamente similares
        if let Some(g) = graph {
            if alpha > 0.0 && dist.len() >= 2 {
                let top_k = 20usize.min(dist.len());
                let mut items: Vec<(u32, f32)> = dist.iter().map(|(&k, &v)| (k, v)).collect();
                // Desempate por lexema: sort_by é instável e a ordem de
                // iteração do HashMap varia com o layout.
                items.sort_by(|a, b| {
                    b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then(a.0.cmp(&b.0))
                });
                let spread: Vec<(u32, f32)> = items.iter().take(top_k).copied().collect();
                let mut added: HashMap<u32, f32> = HashMap::new();
                for &(lex, prob) in &spread {
                    let g_self = g.get(&lex).copied().unwrap_or(0);
                    let mut total_sim = 0.0f32;
                    for &(other, _) in &spread {
                        if other == lex { continue; }
                        let g_other = g.get(&other).copied().unwrap_or(0);
                        let dist_ham = (g_self ^ g_other).count_ones() as f32;
                        let sim = 1.0 - dist_ham / 32.0;
                        if sim > HAMMING_THRESHOLD {
                            total_sim += sim;
                        }
                    }
                    if total_sim > 0.0 {
                        let boost = prob * alpha * total_sim / spread.len() as f32;
                        for &(other, _) in &spread {
                            if other == lex { continue; }
                            let g_other = g.get(&other).copied().unwrap_or(0);
                            let sim = 1.0 - (g_self ^ g_other).count_ones() as f32 / 32.0;
                            if sim > HAMMING_THRESHOLD {
                                *added.entry(other).or_insert(0.0) += boost * sim / total_sim;
                            }
                        }
                    }
                }
                let mut pares: Vec<(u32, f32)> = added.into_iter().collect();
                pares.sort_unstable_by_key(|&(k, _)| k);
                for (other, boost) in pares {
                    massa_graph += boost as f64;
                    *dist.entry(other).or_insert(0.0) += boost;
                }
            }
        }
        (dist, massa_ordem, massa_unigrama, massa_graph, massa_podada)
    }

    /// Diagnóstico opt-in de massa e entropia. Recomputa a distribuição
    /// crua sem amostrar e sem consumir RNG. Como `dist_raw`, pode
    /// atualizar contadores de lookup e tocar shards; por isso só deve
    /// ser chamado atrás de flag de diagnóstico.
    pub fn diagnostico_massa(
        &mut self,
        history: &[Token7],
        clause_depths: &[u8],
        graph: Option<&HashMap<u32, u32>>,
        alpha: f32,
        candidato: Option<u32>,
    ) -> DiagnosticoMassa {
        let (dist, massa_ordem, massa_unigrama, massa_graph, massa_podada) =
            self.dist_raw_componentes(history, clause_depths, graph, alpha);
        let massa_bruta: f64 = massa_ordem.iter().sum::<f64>() + massa_unigrama + massa_graph;
        let fracoes_ordem = if massa_bruta > 0.0 {
            massa_ordem.iter().map(|m| m / massa_bruta).collect()
        } else {
            vec![0.0; massa_ordem.len()]
        };
        let total_dist: f64 = dist.values().map(|v| *v as f64).sum();
        let entropia_bits = if total_dist > 0.0 {
            dist.values()
                .map(|v| *v as f64 / total_dist)
                .filter(|p| *p > 0.0)
                .map(|p| -p * p.log2())
                .sum()
        } else {
            0.0
        };
        DiagnosticoMassa {
            fracoes_ordem,
            fracao_unigrama: if massa_bruta > 0.0 { massa_unigrama / massa_bruta } else { 0.0 },
            fracao_graph: if massa_bruta > 0.0 { massa_graph / massa_bruta } else { 0.0 },
            fracao_podada_relativa: if massa_bruta + massa_podada > 0.0 {
                massa_podada / (massa_bruta + massa_podada)
            } else {
                0.0
            },
            massa_bruta,
            entropia_bits,
            suporte: dist.values().filter(|v| **v > 0.0).count(),
            candidato_no_suporte: candidato.map(|c| dist.get(&c).is_some_and(|v| *v > 0.0)),
            prob_candidato: candidato.map(|c| {
                if total_dist > 0.0 {
                    dist.get(&c).copied().unwrap_or(0.0) as f64 / total_dist
                } else {
                    0.0
                }
            }),
        }
    }

    /// Zera contadores de diagnóstico de inferência, sem tocar pesos,
    /// tabelas, shards ou parâmetros.
    pub fn reset_contadores_diagnostico(&mut self) {
        self.lookups = 0;
        self.hits = 0;
        for v in &mut self.lookups_ordem { *v = 0; }
        for v in &mut self.hits_ordem { *v = 0; }
        self.explore_tentativas = 0;
        self.explore_disparos = 0;
    }

    /// Normaliza uma distribuição crua no lugar.
    ///
    /// Cada valor é dividido pelo total em `f32`. A ordem da soma é a do
    /// mapa recebido; contra um mapa reconstruído, o total pode diferir em
    /// ulp, sem mudar a distribuição além desse arredondamento.
    pub(crate) fn normalize_dist(mut dist: HashMap<u32, f32>) -> HashMap<u32, f32> {
        // Soma em ordem de lex: HashMap tem ordem de iteração variável
        // entre processos e a soma f32 mudava bits perto de fronteiras
        // de amostragem, quebrando determinismo por seed.
        let mut chaves: Vec<u32> = dist.keys().copied().collect();
        chaves.sort_unstable();
        let sum: f32 = chaves.iter().map(|k| dist[k]).sum();
        if sum <= 0.0 {
            return HashMap::new();
        }
        for value in dist.values_mut() {
            *value /= sum;
        }
        dist
    }

    pub fn sample_lex_modulated(&mut self, history: &[Token7], clause_depths: &[u8], temp: f32, explore: f32, rng: &mut fastrand::Rng, graph: Option<&HashMap<u32, u32>>, alpha: f32) -> u32 {
        let dist = self.dist_raw(history, clause_depths, graph, alpha);
        self.sample_from_dist(&dist, temp, explore, rng)
    }

    /// Amostra de uma distribuição crua já montada, sem reconstruí-la.
    pub(crate) fn sample_from_dist(&mut self, dist: &HashMap<u32, f32>, temp: f32, explore: f32, rng: &mut fastrand::Rng) -> u32 {

        if dist.is_empty() { return 0; }

        self.explore_tentativas += 1;
        if rng.f32() < explore {
            self.explore_disparos += 1;
            // Exploração (Fase 1): amostrar do unigram/distribuição, não
            // uniforme sobre as chaves. Uniforme lançava palavras raras por
            // construção (8% dos tokens). Aqui: ponderado por `dist`
            // (top-k implícito: o peso já concentra nos prováveis).
            // Para avaliação, use `explore = 0` (`--explore 0`).
            let mut items: Vec<(u32, f64)> = dist.iter().map(|(&k, &v)| (k, v as f64)).filter(|(_, v)| *v > 0.0).collect();
            if items.is_empty() { return 0; }
            items.sort_unstable_by_key(|&(k, _)| k);
            let sum: f64 = items.iter().map(|(_, v)| *v).sum();
            if sum <= 0.0 { return items[0].0; }
            let mut r = rng.f64() * sum;
            for &(k, w) in &items { r -= w; if r <= 0.0 { return k; } }
            return items.last().map(|x| x.0).unwrap_or(0);
        }

        let t = temp.max(0.01);
        let t_band = std::env::var("AMADEUS_TEMP_BAND").is_ok_and(|v| v == "1");
        let top_p = self.top_p;
        let mut probs: Vec<(u32, f64)> = Vec::new();
        for (&lx, &prob) in dist {
            // Tempera por faixa (Fase 5, item 3): frequentes mais
            // determinísticos, raros mais exploratórios. Só geração.
            let tc = if t_band {
                let c = self.unigram.get(&lx).copied().unwrap_or(0.0);
                t * if c >= 100.0 { 0.7 } else if c >= 10.0 { 1.0 } else { 1.3 }
            } else { t };
            let w = (prob as f64).powf(1.0 / tc.max(0.01) as f64);
            if w > 0.0 { probs.push((lx, w)); }
        }
        probs.sort_unstable_by_key(|&(lx, _)| lx);
        let mut sum: f64 = probs.iter().map(|(_, w)| *w).sum();
        if sum <= 0.0 { return 0; }

        // Nucleus (top-p): corta a cauda de candidatos improváveis antes de
        // amostrar. Endereça o "sem lastro" — hoje ~70% das palavras geradas
        // são raras (contagem < 10). Determina ordem estável por peso
        // decrescente e, no empate, por lex crescente.
        if top_p > 0.0 && top_p < 1.0 && probs.len() > 1 {
            probs.sort_unstable_by(|a, b| {
                b.1.partial_cmp(&a.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.0.cmp(&b.0))
            });
            let alvo = sum * top_p as f64;
            let mut cum = 0.0;
            let mut keep = probs.len();
            for (i, (_, w)) in probs.iter().enumerate() {
                cum += *w;
                if cum >= alvo {
                    keep = i + 1;
                    break;
                }
            }
            probs.truncate(keep);
            sum = probs.iter().map(|(_, w)| *w).sum();
        }

        // Ordena por lexema antes da varredura cumulativa. A ordem de iteração
        // do HashMap é detalhe de implementação, e a amostra depende dela:
        // sem isso, dois CUBOs com o mesmo conteúdo geram sequências distintas.
        probs.sort_unstable_by_key(|&(lx, _)| lx);

        let mut r = rng.f64() * sum;
        for &(lx, w) in &probs { r -= w; if r <= 0.0 { return lx; } }
        probs.last().map(|x| x.0).unwrap_or(0)
    }

    pub fn sample_pos(&mut self, history: &[Token7], clause_depths: &[u8], temp: f32, explore: f32, rng: &mut fastrand::Rng) -> u8 {
        let lex = self.sample_lex(history, clause_depths, temp, explore, rng);
        if lex == 0 && !history.is_empty() {
            // fallback: repeat last class
            return history.last().unwrap().morph_class();
        }
        // Derive class from lex via unigram — but we may not have this mapping.
        // Return 0 (S) and let guess_pos handle it.
        0
    }

    pub fn reinforce(&mut self, tokens: &[Token7], clause_depths: &[u8], delta: f32) {
        let packed = Self::pack_tokens(tokens, clause_depths, self.dim_mask);
        for i in 1..tokens.len() {
            let t = &tokens[i];
            let max_n = self.order.min(i);
            for n in 1..=max_n {
                let ctx = &packed[i - n..i];
                // `reinforce` escreve. Shards são imutáveis em inferência, então
                // no modo spill aplicamos o delta em `pending` e ele vai para o
                // próximo flush — o shard já gravado não é reescrito.
                let k = chave(ctx);
                if self.spill_enabled || self.clause_consolidado() {
                    self.pending.add(k, t.lex, delta);
                } else {
                    self.table.add_existing(k, t.lex, delta, 0.01);
                }
            }
        }
    }

    // ─── Save / Load ───

    pub fn save(&self, data: &mut Vec<u8>) {
        data.extend_from_slice(&(self.order as u32).to_le_bytes());
        // Salvar lambdas aprendidos por EM
        for &l in &self.lambda { data.extend_from_slice(&l.to_le_bytes()); }
        Self::save_map_lex(&mut *data, &self.table);
        Self::save_unigram(&mut *data, &self.unigram, self.total_lex);
        // Seção opcional por faixa (compatível: blobs antigos terminam no
        // unigram — o leitor só lê bandas se houver bytes após).
        // Flag de 4 bytes (u32): o GGUF dimensiona tensores por numel=len/4;
        // flag de 1 byte deixava o blob %4==1 e truncava o último float.
        match &self.lambdas_by_band {
            Some(bands) => {
                data.extend_from_slice(&1u32.to_le_bytes());
                for b in bands {
                    for &l in b { data.extend_from_slice(&l.to_le_bytes()); }
                }
            }
            None => { data.extend_from_slice(&0u32.to_le_bytes()); }
        }
        // Seção opcional de descontos KN modificados (depois das bandas;
        // blobs antigos terminam antes). Flag u32 + 3 f32.
        match self.kn_discounts {
            Some(d) => {
                data.extend_from_slice(&1u32.to_le_bytes());
                for v in d { data.extend_from_slice(&v.to_le_bytes()); }
            }
            None => { data.extend_from_slice(&0u32.to_le_bytes()); }
        }
    }

    pub fn load(&mut self, data: &[u8], off: &mut usize) {
        self.order = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        self.lambda.clear();
        for _ in 0..self.order {
            let l = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap());
            *off += 4;
            self.lambda.push(l);
        }
        Self::load_map_lex(&data, off, &mut self.table);
        Self::load_unigram(&data, off, &mut self.unigram, &mut self.total_lex);
        self.lambdas_by_band = None;
        if *off + 4 <= data.len() {
            let has = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap());
            *off += 4;
            if has == 1 {
                let mut bands = [Vec::with_capacity(self.order), Vec::with_capacity(self.order), Vec::with_capacity(self.order)];
                for b in &mut bands {
                    for _ in 0..self.order {
                        if *off + 4 > data.len() { break; }
                        let l = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap());
                        *off += 4;
                        b.push(l);
                    }
                }
                self.lambdas_by_band = Some(bands);
            }
        }
        // Seção opcional de descontos KN (blobs antigos terminam antes).
        self.kn_discounts = None;
        if *off + 4 <= data.len() {
            let has = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap());
            *off += 4;
            if has == 1 && *off + 12 <= data.len() {
                let mut d = [0f32; 3];
                for v in &mut d {
                    *v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap());
                    *off += 4;
                }
                self.kn_discounts = Some(d);
            }
        }
    }

    fn save_map_lex(data: &mut Vec<u8>, table: &CtxTable) {
        data.extend_from_slice(&(table.len() as u32).to_le_bytes());
        for (ctx, nexts, total) in table.iter() {
            data.extend_from_slice(&ctx.to_le_bytes());
            data.extend_from_slice(&total.to_le_bytes());
            data.extend_from_slice(&(nexts.len() as u32).to_le_bytes());
            for c in nexts {
                data.extend_from_slice(&c.lex.to_le_bytes());
                data.extend_from_slice(&c.count().to_le_bytes());
            }
        }
    }

    fn load_map_lex(data: &[u8], off: &mut usize, table: &mut CtxTable) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let ctx: CtxKey = u64::from_le_bytes(data[*off..*off+8].try_into().unwrap());
            *off += 8;
            let total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap());
            *off += 4;
            let n_next = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
            *off += 4;
            let mut items = Vec::with_capacity(n_next);
            for _ in 0..n_next {
                let lex = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                let cnt = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                items.push(Candidate::new(lex, cnt));
            }
            table.insert_record(ctx, total, &mut items);
        }
    }

    fn save_unigram(data: &mut Vec<u8>, unigram: &FxHashMap<u32, f32>, total: f32) {
        data.extend_from_slice(&(unigram.len() as u32).to_le_bytes());
        data.extend_from_slice(&total.to_le_bytes());
        for (&k, &v) in unigram { data.extend_from_slice(&k.to_le_bytes()); data.extend_from_slice(&v.to_le_bytes()); }
    }

    fn load_unigram(data: &[u8], off: &mut usize, unigram: &mut FxHashMap<u32, f32>, total: &mut f32) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        *total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap());
        *off += 4;
        for _ in 0..n {
            let k = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            unigram.insert(k, v);
        }
    }
}

#[cfg(test)]
mod tests_otimizacao {
    use super::*;

    #[test]
    fn normalize_dist_preserva_bits_da_divisao() {
        let dist: HashMap<u32, f32> = [(3, 0.125), (1, 2.5), (9, 7.25), (2, 0.0)]
            .into_iter()
            .collect();
        let mut chaves: Vec<u32> = dist.keys().copied().collect();
        chaves.sort_unstable();
        let sum: f32 = chaves.iter().map(|k| dist[k]).sum();
        let expected: HashMap<u32, u32> = dist
            .iter()
            .map(|(&k, &v)| (k, (v / sum).to_bits()))
            .collect();
        let got = HyperCube::normalize_dist(dist);
        assert_eq!(got.len(), expected.len());
        for (k, bits) in expected {
            assert_eq!(got[&k].to_bits(), bits);
        }
        assert!(HyperCube::normalize_dist(HashMap::new()).is_empty());
        assert!(HyperCube::normalize_dist([(1, 0.0)].into_iter().collect()).is_empty());
    }

    #[test]
    fn reuso_da_distribuicao_preserva_escolha_e_rng() {
        let toks: Vec<Token7> = (0..80)
            .map(|i| Token7::new((i % 7 + 1) as u32, 0))
            .collect();
        let depths = vec![0u8; toks.len()];
        let mut cube = HyperCube::new(4);
        cube.train(&toks, &depths);
        cube.top_p = 0.9;
        for explore in [0.0, 0.5] {
            for seed in [1u64, 7, 42, 999] {
                let mut rng_a = fastrand::Rng::with_seed(seed);
                let a = cube.sample_lex_modulated(
                    &toks[..40], &depths[..40], 0.8, explore, &mut rng_a, None, 0.0,
                );
                let dist = cube.dist_raw(&toks[..40], &depths[..40], None, 0.0);
                let mut rng_b = fastrand::Rng::with_seed(seed);
                let b = cube.sample_from_dist(&dist, 0.8, explore, &mut rng_b);
                assert_eq!(a, b, "explore={explore} seed={seed}");
                assert_eq!(rng_a.u64(..), rng_b.u64(..));
            }
        }
        let raw = cube.dist_raw(&toks[..40], &depths[..40], None, 0.0);
        let normalized = HyperCube::normalize_dist(raw.clone());
        let lex_dist = cube.lex_dist(&toks[..40], &depths[..40], None, 0.0);
        assert_eq!(normalized.len(), lex_dist.len());
        for (lex, value) in normalized {
            let other = lex_dist[&lex];
            assert!((value - other).abs() <= f32::EPSILON.max(value.abs() * 1e-6));
        }
    }

    #[test]
    fn parametros_massa_padrao_e_validacao() {
        let mut cube = HyperCube::new(4);
        let antes = cube.parametros_massa_efetivos();
        cube.aplicar_parametros_massa(ParametrosMassa::default()).unwrap();
        assert_eq!(cube.parametros_massa_efetivos(), antes);
        assert!(cube.aplicar_parametros_massa(ParametrosMassa {
            unigram_weight: Some(-0.1), ..Default::default()
        }).is_err());
        assert!(cube.aplicar_parametros_massa(ParametrosMassa {
            min_support: Some(0.0), ..Default::default()
        }).is_err());
        assert!(cube.aplicar_parametros_massa(ParametrosMassa {
            min_cand_count: Some(f32::NAN), ..Default::default()
        }).is_err());
        cube.aplicar_parametros_massa(ParametrosMassa {
            unigram_weight: Some(0.0),
            min_support: Some(3.0),
            min_cand_count: Some(1.0),
        }).unwrap();
        assert_eq!(cube.unigram_weight, 0.0);
        assert_eq!(cube.min_support, 3.0);
        assert_eq!(cube.min_cand_count, 1.0);
    }

    #[test]
    fn parametros_massa_mudam_diagnostico_sem_mudar_padrao() {
        let toks: Vec<Token7> = (0..80).map(|i| Token7::new((i % 7 + 1) as u32, 0)).collect();
        let depths = vec![0u8; toks.len()];
        let mut cube = HyperCube::new(4);
        cube.train(&toks, &depths);
        let padrao = cube.diagnostico_massa(&toks[..40], &depths[..40], None, 0.0, Some(3));
        cube.aplicar_parametros_massa(ParametrosMassa {
            unigram_weight: Some(0.0), ..Default::default()
        }).unwrap();
        let sem_unigrama = cube.diagnostico_massa(&toks[..40], &depths[..40], None, 0.0, Some(3));
        assert!(padrao.fracao_unigrama > 0.0);
        assert_eq!(sem_unigrama.fracao_unigrama, 0.0);
    }

    #[test]
    fn cache_massa_reconstroi_probabilidade_e_massa_sem_graph() {
        let toks: Vec<Token7> = (0..120)
            .map(|i| Token7::new((i % 11 + 1) as u32, 0))
            .collect();
        let depths = vec![0u8; toks.len()];
        let mut cube = HyperCube::new(4);
        cube.train(&toks, &depths);
        cube.aplicar_parametros_massa(ParametrosMassa {
            unigram_weight: Some(0.10),
            min_support: Some(500.0),
            min_cand_count: Some(2.0),
        }).unwrap();
        let history = &toks[..60];
        let target = toks[60].lex;
        let soma_unigrama = cube.unigram_sum() as f64;
        let cache = cube.cache_massa_token(history, &depths[..60], target, soma_unigrama);

        let mut numerador = 0.10 * cache.unigrama_ouro / cache.total_lex;
        let mut denominador = 0.10 * cache.soma_unigrama / cache.total_lex;
        let mut massa_ordem = vec![0.0; cache.ordens.len()];
        for (n, ordem) in cache.ordens.iter().enumerate() {
            if !ordem.hit || ordem.soma_contexto <= 0.0 {
                continue;
            }
            let suporte = (ordem.soma_contexto / 500.0).min(1.0);
            for faixa in 0..3 {
                let massa = cache.lambdas_por_ordem_e_faixa[n][faixa]
                    * suporte
                    * ordem.mantido_poda_2[faixa]
                    / ordem.soma_contexto;
                massa_ordem[n] += massa;
                denominador += massa;
            }
            if ordem.contagem_ouro >= 2.0 {
                numerador += cache.lambdas_por_ordem_e_faixa[n][cache.faixa_ouro]
                    * suporte
                    * ordem.contagem_ouro
                    / ordem.soma_contexto;
            }
        }
        let diag = cube.diagnostico_massa(history, &depths[..60], None, 0.0, Some(target));
        let prob_cache = numerador / denominador;
        assert!((prob_cache - diag.prob_candidato.unwrap()).abs() < 1e-6);
        for (n, massa) in massa_ordem.iter().enumerate() {
            assert!((massa / denominador - diag.fracoes_ordem[n]).abs() < 1e-6);
        }
        assert!(cache.ordens.iter().all(|o| o.oportunidade));
        assert!(cache.ordens[0].hit);
    }

    #[test]
    fn diagnostico_massa_soma_um_antes_da_temperatura() {
        let toks: Vec<Token7> = (0..80)
            .map(|i| Token7::new((i % 7 + 1) as u32, 0))
            .collect();
        let depths = vec![0u8; toks.len()];
        let mut cube = HyperCube::new(4);
        cube.train(&toks, &depths);
        let mut rng = fastrand::Rng::with_seed(123);
        let antes = rng.clone();
        let diag = cube.diagnostico_massa(&toks[..40], &depths[..40], None, 0.0, Some(3));
        assert_eq!(rng.u64(..), antes.clone().u64(..), "diagnóstico não consome RNG externo");
        let soma: f64 = diag.fracoes_ordem.iter().sum::<f64>()
            + diag.fracao_unigrama
            + diag.fracao_graph;
        assert!((soma - 1.0).abs() <= 1e-9, "soma={soma}");
        assert!(diag.massa_bruta > 0.0);
        assert!(diag.entropia_bits >= 0.0);
        assert!(diag.suporte > 0);
        assert_eq!(diag.candidato_no_suporte, Some(true));
        assert!(diag.prob_candidato.unwrap() > 0.0);
    }


    #[test]
    fn ordem10_relaxar_mascara_so_na_consulta_nao_casa_chave_treinada() {
        let toks = vec![Token7::new(10, 7), Token7::new(20, 3), Token7::new(10, 9), Token7::new(20, 3)];
        let depths = vec![0u8; toks.len()];
        let mut cube = HyperCube::new(1).with_dim_mask(DIM_LEX | DIM_MORPH | DIM_PUNCT);
        cube.train(&toks, &depths);
        assert!(!cube.candidatos_exatos(&toks[..1], &depths[..1]).is_empty());
        cube.dim_mask = DIM_LEX | DIM_PUNCT;
        assert!(cube.candidatos_exatos(&toks[..1], &depths[..1]).is_empty(),
            "chave persistida hasheada nao generaliza zerando campo so na consulta");
        let mut relaxado = HyperCube::new(1).with_dim_mask(DIM_LEX | DIM_PUNCT);
        relaxado.train(&toks, &depths);
        assert!(!relaxado.candidatos_exatos(&toks[..1], &depths[..1]).is_empty(),
            "visao relaxada exige reconstruir contextos");
    }

    #[test]
    fn soma_duplicatas_opt_in_soma_shards_e_table_sem_mudar_padrao() {
        let dir = std::env::temp_dir().join(format!(
            "amadeus-ordem2-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let ctx = [pack8d_masked(&Token7::new(10, 0), 0, DIM_ALL)];
        let key = chave(&ctx);

        let mut primeiro = CtxTable::new();
        primeiro.add(key, 20, 2.0);
        let mut segundo = CtxTable::new();
        segundo.add(key, 30, 3.0);
        segundo.add(key, 20, 1.0);

        let mut cube = HyperCube::new(1);
        cube.enable_spill(&dir).unwrap();
        {
            let store = cube.shards.as_mut().unwrap();
            store.flush(&primeiro, 100.0).unwrap();
            store.flush(&segundo, 100.0).unwrap();
        }
        cube.table.add(key, 40, 4.0);
        cube.unigram.insert(20, 10.0);
        cube.unigram.insert(30, 10.0);
        cube.unigram.insert(40, 10.0);
        cube.total_lex = 100.0;

        let historico = cube.lookup_ctx(&ctx).unwrap();
        assert_eq!(historico.items.len(), 1);
        assert_eq!(historico.get(20).unwrap().round(), 2.0);
        assert!(historico.get(30).is_none());

        let cache = cube.cache_massa_token(&[Token7::new(10, 0)], &[0], 30, 30.0);
        let ordem = &cache.ordens[0];
        assert!(ordem.hit);
        assert_eq!(ordem.contagem_ouro, 0.0);
        assert!(ordem.hit_somado);
        assert_eq!(ordem.fontes, 3);
        assert_eq!(ordem.fontes_shard, 2);
        assert_eq!(ordem.primeiro_shard, Some(0));
        assert!(ordem.ouro_so_fonte_posterior);
        assert_eq!(ordem.candidatos_somado, 3);
        assert!((ordem.contagem_ouro_somado - 3.0).abs() < 0.01);
        assert!((ordem.soma_contexto_somado - 10.0).abs() < 0.01);

        cube.soma_duplicatas_contexto = true;
        let somado = cube.lookup_ctx(&ctx).unwrap();
        assert_eq!(somado.items.len(), 3);
        assert!((somado.get(20).unwrap() - 3.0).abs() < 0.01);
        assert!((somado.get(30).unwrap() - 3.0).abs() < 0.01);
        assert!((somado.get(40).unwrap() - 4.0).abs() < 0.01);
        assert!((somado.sum - 10.0).abs() < 0.01);

        drop(cube);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn trunca_fronteira_opt_in_e_cache_limiares() {
        let mut cube = HyperCube::new(3);
        cube.unigram.insert(10, 10.0);
        cube.unigram.insert(20, 10.0);
        cube.unigram.insert(30, 10.0);
        cube.total_lex = 30.0;
        let mut pont = Token7::new(0, CLASS_PONTUACAO as u16);
        pont.punct = 2;
        let history = [Token7::new(10, 0), pont, Token7::new(20, 0)];
        assert_eq!(cube.ordem_maxima_fronteira(&history), 3);
        cube.trunca_fronteira_clausula = true;
        assert_eq!(cube.ordem_maxima_fronteira(&history), 1);
        let mut pont_gerada = Token7::new(99, 0);
        pont_gerada.punct = 0;
        let history_gerada = [Token7::new(10, 0), pont_gerada, Token7::new(20, 0)];
        assert_eq!(cube.ordem_maxima_fronteira(&history_gerada), 3);
        cube.lex_pontuacao_fronteira.insert(99);
        assert_eq!(cube.ordem_maxima_fronteira(&history_gerada), 1);
        let cache = cube.cache_massa_token(&history, &[0, 0, 0], 30, 30.0);
        assert_eq!(cache.ordens.len(), 3);
    }

    #[test]
    fn consolidado_com_marcador_nao_soma_pending_nem_table_de_novo() {
        let dir = std::env::temp_dir().join(format!(
            "amadeus-consolidado-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = [pack8d_masked(&Token7::new(10, 0), 0, DIM_ALL)];
        let key = chave(&ctx);
        // Consolidado: pending 20:2 + shard legado 30:3/20:1 + table 40:4
        // já somados num registro único.
        let registros = vec![(
            key,
            vec![
                Candidate::new(20, 3.0),
                Candidate::new(30, 3.0),
                Candidate::new(40, 4.0),
            ],
        )];
        crate::amadeus_m::shard::escrever_shard_registros(
            &dir.join("00000.cuboshard"),
            &registros,
            100.0,
        )
        .unwrap();
        let bytes = std::fs::metadata(dir.join("00000.cuboshard")).unwrap().len();
        let manifesto = crate::amadeus_m::shard::ManifestoConsolidado {
            schema: crate::amadeus_m::shard::MANIFESTO_CONSOLIDADO_SCHEMA.into(),
            versao: crate::amadeus_m::shard::MANIFESTO_CONSOLIDADO_VERSAO,
            inclui_pending: true,
            inclui_table: true,
            buckets: Some(128),
            contextos: 1,
            candidatos: 3,
            bytes_shards: bytes,
            arquivos: vec![crate::amadeus_m::shard::ArquivoConsolidado {
                nome: "00000.cuboshard".into(),
                bytes,
                contextos: 1,
                candidatos: 3,
            }],
            modelo_sha256: "0".repeat(64),
            ferramenta: "teste".into(),
            criado_em: "2026-12-23T00:00:00Z".into(),
            adocao: None,
        };
        crate::amadeus_m::shard::escrever_manifesto_consolidado(&dir, &manifesto).unwrap();

        let mut cube = HyperCube::new(1);
        cube.table.add(key, 40, 4.0);
        assert_eq!(cube.attach_shards(&dir).unwrap(), 1);
        assert!(cube.clause_consolidado());

        let historico = cube.lookup_ctx(&ctx).unwrap();
        assert!((historico.sum - 10.0).abs() < 0.01);
        assert!((historico.get(20).unwrap() - 3.0).abs() < 0.01);

        cube.soma_duplicatas_contexto = true;
        let somado = cube.lookup_ctx(&ctx).unwrap();
        assert!((somado.sum - 10.0).abs() < 0.01, "soma={}", somado.sum);
        assert!((somado.get(20).unwrap() - 3.0).abs() < 0.01);
        assert!((somado.get(40).unwrap() - 4.0).abs() < 0.01);

        let cache = cube.cache_massa_token(&[Token7::new(10, 0)], &[0], 40, 30.0);
        assert_eq!(cache.ordens[0].fontes, 1);
        assert!(!cache.ordens[0].pending_tem_chave);
        assert!(!cache.ordens[0].table_tem_chave);
        assert!((cache.ordens[0].soma_contexto_somado - 10.0).abs() < 0.01);

        // Pending pós-carga é aprendizado novo: soma por cima do
        // consolidado sem reintroduzir table.
        cube.pending.add(key, 20, 1.0);
        let com_pending_novo = cube.lookup_ctx(&ctx).unwrap();
        assert!((com_pending_novo.sum - 11.0).abs() < 0.01);
        assert!((com_pending_novo.get(20).unwrap() - 4.0).abs() < 0.01);
        cube.soma_duplicatas_contexto = false;
        let historico_com_pending = cube.lookup_ctx(&ctx).unwrap();
        assert!((historico_com_pending.sum - 11.0).abs() < 0.01);

        drop(cube);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
