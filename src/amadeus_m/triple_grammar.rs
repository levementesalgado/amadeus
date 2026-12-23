use std::collections::{HashMap, HashSet};
use std::fs;
use crate::amadeus_m::token7::Token7;
use crate::amadeus_m::syntax::assign_dependencies;
use crate::amadeus_m::hierarchical::HierarchicalCubo;

/// Versão do `.bin` compacto. Separada da versão do GGUF: o layout do
/// `.bin` não mudou quando o GGUF corrigiu os shapes na v6.
const BIN_FORMAT_VERSION: u32 = 5; // v5: lex 24 bits, unigram linear, lexicon.all (Fase 1)
/// Versão gravada em `amadeus.format_version` nos GGUF novos.
/// v6 corrige três divergências da v5 sem mudar o conteúdo lógico:
/// `lexicon.forms` passa a registro de 32 bytes com shape `[n, 8]`
/// verdadeiro, `lexicon.roots` conta também as raízes vazias no shape e
/// `t2.class.data` usa 4 colunas, que é o registro real de 16 bytes.
/// Arquivos v5 continuam lidos com a semântica antiga por padrão. Ver
/// `docs/FORMATO_PERSISTENCIA.md`.
const GGUF_FORMAT_VERSION: u32 = 6;
/// Última versão com shapes divergentes. Ausência do KV conta como legado.
const GGUF_FORMAT_VERSION_LEGADO: u32 = 5;
/// Versão do blob do CUBO. v2 = chave u64 canônico (antes v1 usava Vec<u128>).
const CUBO_BLOB_VERSION: u32 = 2;

/// Escritor sequencial com contagem de bytes e buffer de estágio reutilizável.
///
/// Registros pequenos são acumulados em `scratch` e descarregados em blocos;
/// fatias grandes (por exemplo, uma visão fatorada ainda mapeada) vão direto
/// para o escritor interno. Nenhuma seção precisa existir inteira em RAM.
struct StreamWriter<W: std::io::Write> {
    inner: W,
    written: u64,
    scratch: Vec<u8>,
}

impl<W: std::io::Write> StreamWriter<W> {
    fn new(inner: W) -> Self {
        Self { inner, written: 0, scratch: Vec::with_capacity(64 * 1024) }
    }

    fn written(&self) -> u64 {
        self.written
    }

    fn write_inner(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.inner.write_all(bytes)?;
        self.written = self
            .written
            .checked_add(bytes.len() as u64)
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "tamanho total excede u64"))?;
        Ok(())
    }

    fn flush_scratch(&mut self) -> std::io::Result<()> {
        if self.scratch.is_empty() {
            return Ok(());
        }
        let scratch = std::mem::take(&mut self.scratch);
        let result = self.write_inner(&scratch);
        self.scratch = scratch;
        self.scratch.clear();
        result
    }

    /// Escreve bytes já prontos, preservando a ordem com o estágio.
    fn write_bytes(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.flush_scratch()?;
        self.write_inner(bytes)
    }

    /// Acumula um registro pequeno no buffer reutilizável.
    fn stage_bytes(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        if bytes.len() >= 64 * 1024 {
            return self.write_bytes(bytes);
        }
        if self.scratch.len() + bytes.len() > 64 * 1024 {
            self.flush_scratch()?;
        }
        self.scratch.extend_from_slice(bytes);
        Ok(())
    }

    fn stage_u32(&mut self, value: u32) -> std::io::Result<()> {
        self.stage_bytes(&value.to_le_bytes())
    }

    fn stage_u64(&mut self, value: u64) -> std::io::Result<()> {
        self.stage_bytes(&value.to_le_bytes())
    }

    fn stage_f32(&mut self, value: f32) -> std::io::Result<()> {
        self.stage_bytes(&value.to_le_bytes())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.flush_scratch()?;
        self.inner.flush()
    }

    fn into_inner(mut self) -> std::io::Result<W> {
        self.flush()?;
        Ok(self.inner)
    }
}

/// Tipo de conteúdo de uma seção planejada do GGUF.
#[derive(Clone, Copy)]
enum SectionKind {
    LexiconForms,
    LexiconRoots,
    Graph,
    LexToClass,
    T2Head,
    T2Gparent,
    T2Class,
    T3Exact,
    T3Css,
    T3Cs,
    T3Cst,
    T3Class,
    CuboClause,
    CuboSentence,
    CuboParagraph,
    CuboText,
    FactoredView(usize),
    DeferredView(usize),
    EmptyFactoredView(usize),
    SnnIh,
    SnnHo,
    SnnLabels,
}

/// Plano de uma seção: nome, tamanho exato em bytes, shape persistido e
/// deslocamento alinhado dentro da área de dados.
struct SectionPlan {
    name: &'static str,
    kind: SectionKind,
    size: u64,
    shape: Vec<u64>,
    offset: u64,
}

/// Guarda do arquivo temporário usado na escrita atômica. Remove o temporário
/// em qualquer saída por erro; depois do rename, `disarm` evita a remoção.
struct TempFileGuard {
    path: Option<std::path::PathBuf>,
}

impl TempFileGuard {
    fn disarm(&mut self) {
        self.path = None;
    }
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = &self.path {
            let _ = fs::remove_file(path);
        }
    }
}

/// Resolve o destino real da escrita. Se `path` for um symlink, escreve no
/// alvo e preserva o link, inclusive quando o alvo ainda não existe.
fn resolve_save_destination(path: &std::path::Path) -> std::path::PathBuf {
    let Ok(metadata) = fs::symlink_metadata(path) else {
        return path.to_path_buf();
    };
    if !metadata.file_type().is_symlink() {
        return path.to_path_buf();
    }
    if let Ok(target) = fs::canonicalize(path) {
        return target;
    }
    match fs::read_link(path) {
        Ok(target) if target.is_absolute() => target,
        Ok(target) => match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(target),
            _ => target,
        },
        Err(_) => path.to_path_buf(),
    }
}

/// Cria um temporário exclusivo no mesmo diretório do destino, condição para
/// o rename final ser atômico no mesmo sistema de arquivos.
fn create_temp_file(
    dir: &std::path::Path,
    file_name: &std::ffi::OsStr,
) -> std::io::Result<(std::path::PathBuf, fs::File)> {
    let base = file_name.to_string_lossy();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    for attempt in 0..100u32 {
        let candidate = dir.join(format!(
            ".{base}.tmp.{}.{}.{}",
            std::process::id(),
            nanos,
            attempt
        ));
        match fs::OpenOptions::new().write(true).create_new(true).open(&candidate) {
            Ok(file) => return Ok((candidate, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "não foi possível criar arquivo temporário exclusivo",
    ))
}

/// Sincroniza o diretório após o rename, para a troca de nome sobreviver a
/// uma queda de energia. Só o Unix expõe isso de forma portável aqui.
fn sync_parent_dir(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        fs::File::open(dir)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        Ok(())
    }
}

/// Faixa de bytes de um tensor no arquivo, com aritmética verificada.
///
/// O tamanho vem do produto do shape vezes 4, como no formato atual, mesmo
/// nas seções cujo shape diverge do tamanho gravado. Shape absurdo, produto
/// com overflow ou faixa fora do arquivo devolvem `None`.
fn gguf_tensor_range(
    data_offset: u64,
    info: &crate::quant::gguf::GgufTensorInfo,
    file_len: usize,
) -> Option<std::ops::Range<usize>> {
    let numel = info
        .shape
        .iter()
        .try_fold(1u64, |acc, &dim| acc.checked_mul(dim))?;
    let byte_size = numel.checked_mul(4)?;
    let start = data_offset.checked_add(info.offset)?;
    let end = start.checked_add(byte_size)?;
    if end > file_len as u64 {
        return None;
    }
    let start = usize::try_from(start).ok()?;
    let end = usize::try_from(end).ok()?;
    Some(start..end)
}

/// Agregado de diagnóstico de mecanismo, preenchido somente quando
/// `diagnostico_mecanismo` está ligado para massa e entropia. Contadores
/// de explore são registrados sempre, porque não consomem RNG, e são
/// zerados por `reset_estado_geracao`.
#[derive(Debug, Clone, Default)]
pub struct DiagnosticoMecanismo {
    pub amostras_massa: u64,
    pub soma_fracoes_ordem: Vec<f64>,
    pub soma_fracao_unigrama: f64,
    pub soma_fracao_graph: f64,
    pub soma_fracao_podada_relativa: f64,
    pub soma_entropia_bits: f64,
    pub soma_suporte: u64,
    pub candidato_no_suporte: u64,
    pub candidato_total: u64,
    pub soma_prob_candidato: f64,
    pub explore_t2_tentativas: u64,
    pub explore_t2_disparos: u64,
    pub explore_t3_tentativas: u64,
    pub explore_t3_disparos: u64,
    pub explore_snn_tentativas: u64,
    pub explore_snn_disparos: u64,
}

impl DiagnosticoMecanismo {
    fn registrar_massa(&mut self, diag: &crate::amadeus_m::hypercube::DiagnosticoMassa) {
        self.amostras_massa += 1;
        if self.soma_fracoes_ordem.len() < diag.fracoes_ordem.len() {
            self.soma_fracoes_ordem.resize(diag.fracoes_ordem.len(), 0.0);
        }
        for (i, fracao) in diag.fracoes_ordem.iter().enumerate() {
            self.soma_fracoes_ordem[i] += fracao;
        }
        self.soma_fracao_unigrama += diag.fracao_unigrama;
        self.soma_fracao_graph += diag.fracao_graph;
        self.soma_fracao_podada_relativa += diag.fracao_podada_relativa;
        self.soma_entropia_bits += diag.entropia_bits;
        self.soma_suporte += diag.suporte as u64;
        if let Some(no_suporte) = diag.candidato_no_suporte {
            self.candidato_total += 1;
            if no_suporte { self.candidato_no_suporte += 1; }
        }
        if let Some(prob) = diag.prob_candidato {
            self.soma_prob_candidato += prob;
        }
    }
}

pub struct TripleGrammar {
    pub syntax_order: usize,
    // Hipercubo hierárquico 4 níveis
    pub hier: HierarchicalCubo,
    // T2 — propagação de traços via dependência (multi-hop)
    pub agreement: HashMap<(u16, u16, u8), HashMap<(u16, u16), f32>>,
    pub agreement_totals: HashMap<(u16, u16, u8), f32>,
    pub agreement_class: HashMap<u8, HashMap<(u16, u16), f32>>,
    pub agreement_class_totals: HashMap<u8, f32>,
    pub agreement_gparent: HashMap<(u16, u16, u8), HashMap<(u16, u16), f32>>,
    pub agreement_gparent_totals: HashMap<(u16, u16, u8), f32>,
    // T3 — seleção lexical
    pub lexicon: HashMap<(u16, u8, u16), HashMap<u32, f32>>,
    pub lexicon_totals: HashMap<(u16, u8, u16), f32>,
    pub lexicon_cls_syn_style: HashMap<(u8, u8, u16), HashMap<u32, f32>>,
    pub lexicon_cls_syn_style_totals: HashMap<(u8, u8, u16), f32>,
    pub lexicon_cls_syn: HashMap<(u8, u8), HashMap<u32, f32>>,
    pub lexicon_cls_syn_totals: HashMap<(u8, u8), f32>,
    pub lexicon_cls_style: HashMap<(u8, u16), HashMap<u32, f32>>,
    pub lexicon_cls_style_totals: HashMap<(u8, u16), f32>,
    pub lexicon_class: HashMap<u8, HashMap<u32, f32>>,
    pub lexicon_class_totals: HashMap<u8, f32>,
    // Mapa lex → classe morfológica (populado durante treino)
    pub lex_to_class: HashMap<u32, u8>,
    // Mapa lex → GRAPH embedding (random indexing, populado pelo compiler)
    pub graph: HashMap<u32, u32>,
    pub graph_alpha: f32,
    // Pilha de cláusulas
    pub clause_stack: Vec<u8>,
    // Params
    pub temperature: f32,
    pub exploration_rate: f32,
    pub rng: fastrand::Rng,
    // SNN para T3
    pub snn: Option<crate::amadeus_m::snn::SpikingNetwork>,
    /// Diretório de shards do CUBO clause. `None` = usa `<modelo>_shards`
    /// ao lado do GGUF. Ver `shard.rs`.
    pub shard_dir: Option<String>,
    pub snn_enc: Option<crate::amadeus_m::snn::MorphEncoding>,
    pub unigrams: HashMap<u32, f32>,
    // Coesão semântica: topic tracking
    pub topic_graph: u32,
    pub topic_momentum: f32,
    pub recent_graphs: Vec<u32>,
    pub cohesion_alpha: f32,
    /// Forma de superfície de cada lexema, indexada por id. Sem isso o modelo
    /// é indecodificável: o GGUF guardava só os campos numéricos e a
    /// palavra associated a cada id se perdia no save.
    pub lex_forms: Vec<String>,
    /// Forma → (id, morph) para **todas** as formas (Fase 1). `lex_forms`
    /// guarda só uma forma por id (a última por id) e perde as demais —
    /// daí `o/um` fora do léxico após 14M. `form_to_id` persiste o mapa
    /// completo (`amadeus.lexicon.all`).
    pub form_to_id: HashMap<String, (u32, u16)>,
    /// Inverso de `form_to_id`: `(id, morph)` → forma canônica. Usado para
    /// reconstruir as dimensões do token na inferência (ver
    /// `compiler::completar_features`).
    pub id_morph_form: HashMap<(u32, u16), String>,
    /// Visões fatoradas (Fase 2): lex4 + cls9 + mix4. `None` = modelo sem
    /// fatorado (GGUF antigo); geração cai para a cláusula única.
    pub factored: Option<crate::amadeus_m::factored::FactoredCube>,
    /// Fatorado persistido ainda não parseado. O mmap mantém o arquivo
    /// consistente até `ensure_factored`; páginas não tocadas não entram
    /// no RSS. No máximo um de `factored` e `factored_deferred` é `Some`
    /// nos caminhos internos.
    pub factored_deferred: Option<crate::amadeus_m::factored::DeferredFactored>,
    /// Diagnóstico do modo SNN: quantos tokens foram gerados e em quantos o
    /// lexema final coincidiu com o que o CUBO previu a partir do contexto.
    /// No modo SNN o lexema final vem de `sample_cohesive` (features +
    /// coesão), então essa razão mede quanto do contexto sobrevive ao passo
    /// de reamostragem.
    pub snn_passos: u64,
    pub snn_mantidos: u64,
    /// Peso do contexto no modo SNN (`0` = comportamento antigo, `1` = só
    /// contexto dentro do suporte coeso). Ver `sample_cohesive_ctx`.
    /// `gerar --ctx W` define; `AMADEUS_SNN_CTX` é a forma equivalente.
    pub snn_ctx_weight: f64,
    /// Usa o cubo fatorado como distribuição de contexto no modo SNN
    /// (`--snn-fatorado` / `AMADEUS_SNN_FATORADO=1`). Sem fatorado treinado,
    /// cai no comportamento de `--ctx`.
    pub snn_factored: bool,
    /// Usa a morfologia canônica da forma no léxico em vez da amostrada pelo
    /// T2. A chave do CUBO inclui `MORPH`; o T2 pode amostrar flexão diferente
    /// da que o `Compiler` atribuiu no treino, quebrando o contexto.
    /// `AMADEUS_MORPH_CANONICO=1`.
    pub morph_canonico: bool,
    /// Decodificação restrita: só aceita transições que existam no contexto
    /// de ordem 2 da tabela treinada. `AMADEUS_RESTRITO=1`.
    pub restrito: bool,
    /// Opt-in desligado por padrão: no `load_gguf`, religa também os
    /// shards prefixados de sentence, paragraph e text que estiverem em
    /// `shard_dir`. O padrão histórico religa só o clause canônico.
    /// Ligar muda a geração em cascata quando há contextos descarregados
    /// nesses níveis, porque eles voltam a ser consultados. A decisão de
    /// promover isso a padrão é científica e não foi tomada.
    pub hier_shards_opt_in: bool,
    /// Opt-in desligado por padrão: em GGUF legado (v5 ou sem versão),
    /// recupera o registro final de `t2.class.data` que o shape antigo
    /// truncava, lendo a seção até o próximo tensor. O padrão preserva a
    /// leitura histórica dos artefatos existentes, inclusive os já
    /// avaliados. Ligar muda a distribuição de concordância carregada.
    pub recuperar_t2_class_legado: bool,
    /// Diagnóstico opt-in de massa, entropia, suporte e explore.
    /// Desligado por padrão. Ligar recomputa a distribuição clause para
    /// diagnóstico, sem consumir RNG e sem mudar a amostra.
    pub diagnostico_mecanismo: bool,
    pub diagnostico: DiagnosticoMecanismo,
    /// Realização de superfície por par lex e morph. Desligada por
    /// padrão: desligada emite `lex_forms[lex]`, como historicamente.
    pub realizacao_lex_morph: bool,
    /// Reparo opt-in da Ordem 6: par fora do suporte repara o morph
    /// para o existente mais próximo do mesmo lexema. Desligado por
    /// padrão, sem RNG e sem mudar amostragem nem contexto.
    pub superficie_corrigida: bool,
    pub superficie_acertos: u64,
    pub superficie_fallbacks: u64,
    pub superficie_reparos: u64,
    /// Índice lexema → formas por morph, construído sob demanda no
    /// primeiro reparo a partir de `id_morph_form`.
    lex_morph_formas: HashMap<u32, Vec<(u16, String)>>,
    /// Explore gramatical ponderado por contagem em T2 e T3. Desligado
    /// por padrão: desligado mantém explore uniforme entre chaves.
    pub explore_gramatical_ponderado: bool,
    /// Mistura de distribuições no T2 multi-hop. Desligada por padrão:
    /// desligada mantém a média histórica de bitfield.
    pub mistura_t2_multi_hop: bool,
    /// Temperaturas por etapa. `None` usa `temperature` global.
    pub temp_cubo: Option<f32>,
    pub temp_t2: Option<f32>,
    pub temp_t3: Option<f32>,
    pub temp_coesao: Option<f32>,
    /// Explore por etapa. `None` usa `exploration_rate` global.
    pub explore_cubo: Option<f32>,
    pub explore_t2: Option<f32>,
    pub explore_t3: Option<f32>,
    pub explore_snn: Option<f32>,
    /// Parâmetros opt-in da Ordem 1, com escopo somente no cubo clause.
    /// `None` em cada campo preserva o valor efetivo atual. Sentence,
    /// paragraph, text e visões fatoradas não recebem o tratamento, para
    /// a varredura não contaminar cascata nem fatorado.
    pub parametros_massa: crate::amadeus_m::hypercube::ParametrosMassa,
    /// Ordem 7, opt-in desligado: reranqueio determinístico do lexema
    /// final pela distribuição clause, com penalidade de repetição.
    pub coerencia_reranqueio: bool,
    /// Ordem 7, opt-in desligado: portão de número em inferência,
    /// ativo só quando o prompt não contém número.
    pub coerencia_portao_numero: bool,
    /// Ordem 8, opt-in desligado: portão ampliado, bloqueia lexema cuja
    /// qualquer forma emitível contém dígito, mesmo com número no prompt.
    pub coerencia_portao_digito: bool,
    /// Ordem 8, opt-in desligado: portão ampliado com exceção do prompt,
    /// desarmado por dígito ou pedido numérico explícito no prompt.
    pub coerencia_portao_digito_excecao: bool,
    /// Ordem 7, opt-in desligado: bônus para lexemas do prompt no
    /// reranqueio. Sem reranqueio não tem efeito, por desenho.
    pub coerencia_entidades: bool,
    /// Ordem 9, opt-in: feixe curto top-8 clause com penalidade de
    /// repetição e amostragem softmax, sem argmax guloso.
    pub coerencia_feixe_curto: bool,
    /// Ordem 9, opt-in: estado de entidades do prompt com bônus no
    /// feixe curto. Sem feixe, liga o feixe só com bônus.
    pub coerencia_estado_entidades: bool,
    /// Ordem 10, opt-in: amostra o lexema final da distribuição clause
    /// inteira, sem truncar top-k. Controle da troca da escolha coesa.
    pub representacao_clause_inteira: bool,
    /// Ordem 10, opt-in: bônus exp(1.5) para lexema do prompt na
    /// distribuição inteira, sem truncar top-k.
    pub representacao_entidade_inteira: bool,
    /// Ordem 10, opt-in: mistura aritmética clause+fatorado no suporte
    /// inteiro. Sem fatorado utilizável, cai para clause inteira.
    pub representacao_mistura_fatorado: bool,
    /// Lexemas do prompt para o bônus de entidades. Definido pelo
    /// chamador a partir da semente compilada.
    pub coerencia_prompt_lex: HashSet<u32>,
    /// Prompt contém forma numérica: desarma o portão de número.
    pub coerencia_prompt_tem_numero: bool,
    /// Prompt pede número pelo léxico fechado da Ordem 8.
    pub coerencia_prompt_pede_numero: bool,
    /// Cache preguiçoso de lexemas com dígito em alguma forma emitível.
    coerencia_lex_com_digito: Option<HashSet<u32>>,
    pub coerencia_reranqueios: u64,
    pub coerencia_numeros_bloqueados: u64,
    pub coerencia_entidades_escolhidas: u64,
}

impl TripleGrammar {
    pub fn new(_syntax_order: usize) -> Self {
        Self {
            syntax_order: _syntax_order,
            hier: HierarchicalCubo::new(),
            agreement: HashMap::new(),
            agreement_totals: HashMap::new(),
            agreement_class: HashMap::new(),
            agreement_class_totals: HashMap::new(),
            agreement_gparent: HashMap::new(),
            agreement_gparent_totals: HashMap::new(),
            lexicon: HashMap::new(),
            lexicon_totals: HashMap::new(),
            lexicon_cls_syn_style: HashMap::new(),
            lexicon_cls_syn_style_totals: HashMap::new(),
            lexicon_cls_syn: HashMap::new(),
            lexicon_cls_syn_totals: HashMap::new(),
            lexicon_cls_style: HashMap::new(),
            lexicon_cls_style_totals: HashMap::new(),
            lexicon_class: HashMap::new(),
            lexicon_class_totals: HashMap::new(),
            lex_to_class: HashMap::new(),
            graph: HashMap::new(),
            graph_alpha: 0.15,
            clause_stack: Vec::new(),
            temperature: 1.0,
            exploration_rate: 0.08,
            rng: fastrand::Rng::new(),
            snn: None,
            shard_dir: None,
            snn_enc: None,
            unigrams: HashMap::new(),
            topic_graph: 0,
            topic_momentum: 0.8,
            recent_graphs: Vec::new(),
            cohesion_alpha: 0.4,
            lex_forms: Vec::new(),
            form_to_id: HashMap::new(),
            id_morph_form: HashMap::new(),
            factored: None,
            factored_deferred: None,
            snn_passos: 0,
            snn_mantidos: 0,
            snn_ctx_weight: 0.0,
            snn_factored: std::env::var("AMADEUS_SNN_FATORADO").is_ok_and(|v| v == "1"),
            morph_canonico: std::env::var("AMADEUS_MORPH_CANONICO").is_ok_and(|v| v == "1"),
            restrito: std::env::var("AMADEUS_RESTRITO").is_ok_and(|v| v == "1"),
            hier_shards_opt_in: false,
            recuperar_t2_class_legado: false,
            diagnostico_mecanismo: false,
            diagnostico: DiagnosticoMecanismo::default(),
            realizacao_lex_morph: false,
            superficie_corrigida: false,
            superficie_acertos: 0,
            superficie_fallbacks: 0,
            superficie_reparos: 0,
            lex_morph_formas: HashMap::new(),
            explore_gramatical_ponderado: false,
            mistura_t2_multi_hop: false,
            temp_cubo: None,
            temp_t2: None,
            temp_t3: None,
            temp_coesao: None,
            explore_cubo: None,
            explore_t2: None,
            explore_t3: None,
            explore_snn: None,
            parametros_massa: Default::default(),
            coerencia_reranqueio: false,
            coerencia_portao_numero: false,
            coerencia_portao_digito: false,
            coerencia_portao_digito_excecao: false,
            coerencia_entidades: false,
            coerencia_feixe_curto: false,
            coerencia_estado_entidades: false,
            representacao_clause_inteira: false,
            representacao_entidade_inteira: false,
            representacao_mistura_fatorado: false,
            coerencia_prompt_lex: HashSet::new(),
            coerencia_prompt_tem_numero: false,
            coerencia_prompt_pede_numero: false,
            coerencia_lex_com_digito: None,
            coerencia_reranqueios: 0,
            coerencia_numeros_bloqueados: 0,
            coerencia_entidades_escolhidas: 0,
        }
    }

    /// Aplica parâmetros opt-in de massa somente ao cubo clause.
    /// Campos `None` preservam o padrão efetivo atual. O escopo restrito
    /// é parte do desenho da Ordem 1: sentence, paragraph, text e
    /// visões fatoradas seguem no padrão, sem contaminação do tratamento.
    pub fn aplicar_parametros_massa(
        &mut self,
        parametros: crate::amadeus_m::hypercube::ParametrosMassa,
    ) -> Result<(), String> {
        parametros.validar()?;
        self.parametros_massa = parametros;
        self.hier.clause.aplicar_parametros_massa(parametros)
    }

    /// Religa os shards dos quatro níveis hierárquicos a partir de um
    /// diretório de spill, sem descartar os blobs já carregados. Devolve
    /// quantos contextos foram anexados em clause, sentence, paragraph e
    /// text, nessa ordem.
    ///
    /// Isto é opt-in explícito. O `load_gguf` padrão religa só o clause.
    /// Chamar este método reativa contextos descarregados dos outros
    /// níveis e pode mudar a geração em cascata. Use para experimento ou
    /// diagnóstico, não como padrão silencioso.
    pub fn attach_hier_shards(
        &mut self,
        dir: impl AsRef<std::path::Path>,
    ) -> std::io::Result<[usize; 4]> {
        let dir = dir.as_ref();
        Ok([
            self.hier.clause.attach_shards(dir)?,
            self.hier.sentence.attach_shards_prefixado(dir, "sentence")?,
            self.hier.paragraph.attach_shards_prefixado(dir, "paragraph")?,
            self.hier.text.attach_shards_prefixado(dir, "text")?,
        ])
    }

    fn temperatura_cubo(&self) -> f32 { self.temp_cubo.unwrap_or(self.temperature).max(0.01) }
    fn temperatura_t2(&self) -> f32 { self.temp_t2.unwrap_or(self.temperature).max(0.01) }
    fn temperatura_t3(&self) -> f32 { self.temp_t3.unwrap_or(self.temperature).max(0.01) }
    fn temperatura_coesao(&self) -> f32 { self.temp_coesao.unwrap_or(self.temperature).max(0.01) }
    fn explore_cubo_efetivo(&self) -> f32 { self.explore_cubo.unwrap_or(self.exploration_rate) }
    fn explore_t2_efetivo(&self) -> f32 { self.explore_t2.unwrap_or(self.exploration_rate) }
    fn explore_t3_efetivo(&self) -> f32 { self.explore_t3.unwrap_or(self.exploration_rate) }
    fn explore_snn_efetivo(&self) -> f32 { self.explore_snn.unwrap_or(self.exploration_rate) }

    /// Reset explícito do estado volátil de geração.
    ///
    /// Zera tópico, gráficos recentes, pilha de cláusulas, membranas da
    /// SNN, contadores de diagnóstico e de superfície. Com `seed`, também
    /// reinicia o RNG da gramática e o RNG hierárquico. Não toca pesos,
    /// tabelas, shards, léxico, parâmetros nem flags. Histórico de tokens
    /// pertence ao chamador e não é apagado aqui.
    pub fn reset_estado_geracao(&mut self, seed: Option<u64>) {
        self.topic_graph = 0;
        self.recent_graphs.clear();
        self.clause_stack.clear();
        self.snn_passos = 0;
        self.snn_mantidos = 0;
        self.diagnostico = DiagnosticoMecanismo::default();
        self.superficie_acertos = 0;
        self.superficie_fallbacks = 0;
        self.superficie_reparos = 0;
        self.coerencia_reranqueios = 0;
        self.coerencia_numeros_bloqueados = 0;
        self.coerencia_entidades_escolhidas = 0;
        if let Some(net) = self.snn.as_mut() {
            net.reset();
        }
        self.hier.clause.reset_contadores_diagnostico();
        self.hier.sentence.reset_contadores_diagnostico();
        self.hier.paragraph.reset_contadores_diagnostico();
        self.hier.text.reset_contadores_diagnostico();
        if let Some(f) = self.factored.as_mut() {
            f.reset_contadores_diagnostico();
        }
        if let Some(seed) = seed {
            self.rng = fastrand::Rng::with_seed(seed);
            self.hier.seed(seed);
        }
    }

    /// Forma de superfície de um token.
    ///
    /// Desligado, devolve `lex_forms[lex]`, comportamento histórico e sem
    /// contadores. Ligado, procura o par exato lex e morph em
    /// `id_morph_form`, ignorando só o bit de continuação subword. Acerto
    /// exige forma não vazia dentro do suporte do par. Fallback devolve
    /// `lex_forms[lex]`. Não força morfologia canônica: imprime a escolha
    /// de morph já amostrada quando ela existe no inventário.
    pub fn realizar_forma(&mut self, lex: u32, morph: u16) -> String {
        if !self.realizacao_lex_morph {
            return self.lex_forms.get(lex as usize).cloned().unwrap_or_default();
        }
        let morph_suporte = morph & !crate::amadeus_m::token7::SUB_MORPH_CONT;
        if let Some(forma) = self.id_morph_form.get(&(lex, morph_suporte)) {
            if !forma.is_empty() {
                self.superficie_acertos += 1;
                return forma.clone();
            }
        }
        if self.superficie_corrigida {
            if self.lex_morph_formas.is_empty() && !self.id_morph_form.is_empty() {
                for (&(id, m), forma) in &self.id_morph_form {
                    if !forma.is_empty() {
                        self.lex_morph_formas.entry(id).or_default().push((m, forma.clone()));
                    }
                }
                for formas in self.lex_morph_formas.values_mut() {
                    formas.sort();
                }
            }
            if let Some(formas) = self.lex_morph_formas.get(&lex) {
                if let Some((_, forma)) = formas.iter().min_by_key(|(m, f)| {
                    ((m ^ morph_suporte).count_ones(), *m, f.len(), f.clone())
                }) {
                    self.superficie_reparos += 1;
                    return forma.clone();
                }
            }
        }
        self.superficie_fallbacks += 1;
        self.lex_forms.get(lex as usize).cloned().unwrap_or_default()
    }

    fn registrar_diagnostico_clausula(
        &mut self,
        history: &[Token7],
        clause_depths: &[u8],
        candidato: Option<u32>,
    ) {
        if !self.diagnostico_mecanismo {
            return;
        }
        let (graph, alpha) = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
            (Some(&self.graph), self.graph_alpha)
        } else {
            (None, 0.0)
        };
        let diag = self.hier.clause.diagnostico_massa(
            history,
            clause_depths,
            graph,
            alpha,
            candidato,
        );
        self.diagnostico.registrar_massa(&diag);
    }

    /// Há fatorado materializado ou persistido aguardando parse.
    pub fn has_factored(&self) -> bool {
        self.factored.is_some() || self.factored_deferred.is_some()
    }

    /// O fatorado foi carregado do GGUF, mas ainda não foi parseado.
    pub fn factored_pending(&self) -> bool {
        self.factored_deferred.is_some()
    }

    /// Materializa o fatorado preguiçoso, se houver.
    ///
    /// Devolve `true` quando há fatorado utilizável depois da chamada.
    pub fn ensure_factored(&mut self) -> std::io::Result<bool> {
        if self.factored.is_some() {
            self.factored_deferred = None;
            return Ok(true);
        }
        let Some(deferred) = self.factored_deferred.as_ref() else {
            return Ok(false);
        };
        // Validar antes de retirar o pendente: faixa pública inválida vira
        // erro controlado, sem panic e sem perder o estado para diagnóstico.
        for (index, view) in deferred.views.iter().enumerate() {
            if let Some(blob) = view {
                let raw = deferred.mmap.get(blob.range.clone()).ok_or_else(|| {
                    std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("faixa da visão fatorada {index} fora do arquivo mapeado"),
                    )
                })?;
                if index == 0 && !Self::cubo_blob_header_valido(raw) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "visão fatorada lex com blob inválido",
                    ));
                }
            }
        }
        if deferred.views[0].is_none() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "fatorado pendente sem visão lex",
            ));
        }
        let deferred = self.factored_deferred.take().expect("pendente validado");
        eprintln!("  CUBO fatorado: materializando visões persistidas");
        let mut factored = crate::amadeus_m::factored::FactoredCube::new();
        for (index, view) in deferred.views.iter().enumerate() {
            if let Some(blob) = view {
                if let Some(raw) = deferred.mmap.get(blob.range.clone()) {
                    Self::read_cubo_blob(raw, &mut factored.views[index]);
                }
            }
        }
        self.factored = Some(factored);
        Ok(true)
    }

    // ─── Construir SNN a partir das tabelas gramaticais ───

    pub fn build_snn(&mut self) {
        let (net, enc) = crate::amadeus_m::snn::build_snn_from_grammar(
            &self.lexicon,
            &self.lexicon_cls_syn_style,
            &self.lexicon_cls_syn,
            &self.lexicon_cls_style,
            &self.lexicon_class,
            5.0,    // tau
            1.0,    // threshold
            2,      // refrac
            1.0,    // dt
            16,     // tsteps
        );
        self.snn = Some(net);
        self.snn_enc = Some(enc);
    }

    // ─── Treinamento iterativo STDP ───
    pub fn train_snn_iterative(&mut self, epochs: usize, learning_rate: f32) {
        if self.snn.is_none() || self.snn_enc.is_none() {
            println!("  SNN não construída. Execute build_snn() primeiro.");
            return;
        }

        let lexicon_clone = self.lexicon.clone();
        let enc = self.snn_enc.as_ref().unwrap().clone();
        let net = self.snn.as_mut().unwrap();

        let samples_per_epoch = 500.min(lexicon_clone.values().map(|m| m.len()).sum::<usize>());

        println!("    Treinando SNN por {} épocas (lr={})...", epochs, learning_rate);

        // ─── Early Stopping: salvar melhor modelo ───
        let mut best_top1 = 0.0f32;
        let mut best_epoch = 0;
        let mut best_weights_ih: Vec<Vec<f32>> = Vec::new();
        let mut best_weights_ho: Vec<Vec<f32>> = Vec::new();

        let mut results = Vec::new();
        let mut rng = fastrand::Rng::with_seed(42);

        // Extrair exemplos de treino
        let mut training_examples: Vec<(u16, u8, u16, u32)> = Vec::new();
        for (&(morph, syn_func, style), _candidates) in &lexicon_clone {
            let class_id = (morph & 0x7) as u32;
            training_examples.push((morph, syn_func, style, class_id));
        }

        if training_examples.is_empty() {
            return;
        }

        for epoch in 0..epochs {
            // Fisher-Yates shuffle
            let n = training_examples.len();
            for i in (1..n).rev() {
                let j = rng.usize(0..=i);
                training_examples.swap(i, j);
            }

            let n_samples = samples_per_epoch.min(training_examples.len());
            let mut correct_top1 = 0usize;
            let mut correct_top3 = 0usize;

            for idx in 0..n_samples {
                let (morph, syn_func, style, target_class) = training_examples[idx];

                let trains = enc.encode(morph, syn_func, style, net.tsteps, &mut rng);
                let output_spikes = net.run(&trains);

                // Scores das 7 classes
                let mut scores: Vec<(u32, f32)> = net.output_neurons.iter().enumerate()
                    .map(|(i, n)| {
                        let class_id = net.output_labels[i];
                        let spike_count = output_spikes.get(i).map(|s| s.len()).unwrap_or(0) as f32;
                        let potential: f32 = n.spike_times.iter().map(|&t| (-(t as f32) / 5.0).exp()).sum();
                        (class_id, spike_count + potential)
                    })
                    .collect();
                scores.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());

                // Verificar acurácia
                for (rank, &(class_id, _)) in scores.iter().take(3).enumerate() {
                    if class_id == target_class {
                        if rank == 0 { correct_top1 += 1; }
                        correct_top3 += 1;
                        break;
                    }
                }

                // STDP de 3 fatores
                if let Some(target_idx) = net.output_labels.iter().position(|&id| id == target_class) {
                    let predicted_class = scores.first().map(|(c, _)| *c).unwrap_or(0);
                    let modulator = if predicted_class == target_class { 1.0 } else { 0.3 };
                    net.stdp_train_3factor(&trains, target_idx, learning_rate, modulator);
                }
            }

            let acc_top1 = correct_top1 as f32 / n_samples as f32;
            let acc_top3 = correct_top3 as f32 / n_samples as f32;
            results.push((epoch + 1, acc_top1, acc_top3));

            println!("    Época {}: Top-1={:.1}% Top-3={:.1}%", epoch + 1, acc_top1 * 100.0, acc_top3 * 100.0);

            // ─── Early Stopping: salvar melhor modelo ───
            if acc_top1 > best_top1 {
                best_top1 = acc_top1;
                best_epoch = epoch + 1;
                best_weights_ih = net.synapses_ih.clone();
                best_weights_ho = net.synapses_ho.clone();
            }
        }

        // ─── Restaurar melhor modelo ───
        if best_epoch < epochs {
            println!("    Early stopping: restaurando época {} (Top-1={:.1}%)", best_epoch, best_top1 * 100.0);
            self.snn.as_mut().unwrap().synapses_ih = best_weights_ih;
            self.snn.as_mut().unwrap().synapses_ho = best_weights_ho;
        }

        // Resumo final
        if let Some(&(_, last_top1, last_top3)) = results.last() {
            println!("    Treinamento concluído:");
            println!("      Melhor época: {} (Top-1={:.1}%)", best_epoch, best_top1 * 100.0);
            println!("      Top-1 final: {:.1}%", last_top1 * 100.0);
            println!("      Top-3 final: {:.1}%", last_top3 * 100.0);
        }
    }

    // ─── Amostragem via SNN (substitui cascade T3) ───

    pub fn snn_sample(&mut self, morph: u16, syn_func: u8, style: u16, candidate: u32) -> u32 {
        let explore = self.explore_snn_efetivo();
        let temp = self.temperature;
        let net = self.snn.as_mut().unwrap();
        let enc = self.snn_enc.as_ref().unwrap();
        let (classe, disparou) = crate::amadeus_m::snn::snn_sample_lex_diag(
            net, enc, morph, syn_func, style,
            candidate, temp, explore, &mut self.rng,
        );
        self.diagnostico.explore_snn_tentativas += 1;
        if disparou { self.diagnostico.explore_snn_disparos += 1; }
        classe
    }

    /// SNN recorrente: mantém membrana entre tokens
    pub fn snn_sample_recurrent(&mut self, morph: u16, syn_func: u8, style: u16, candidate: u32) -> u32 {
        let explore = self.explore_snn_efetivo();
        let temp = self.temperature;
        let net = self.snn.as_mut().unwrap();
        let enc = self.snn_enc.as_ref().unwrap();
        let (classe, disparou) = crate::amadeus_m::snn::snn_sample_lex_recurrent_diag(
            net, enc, morph, syn_func, style,
            candidate, temp, explore, &mut self.rng,
        );
        self.diagnostico.explore_snn_tentativas += 1;
        if disparou { self.diagnostico.explore_snn_disparos += 1; }
        classe
    }

    // ─── Amostragem com fallback: SNN → cascade legada ───

    pub fn sample_lex_with_snn(&mut self, morph: u16, syn_func: u8, style: u16, cls: u8, candidate: u32) -> u32 {
        if self.snn.is_some() {
            // SNN retorna class_id (0-6) como "melhor classe POS"
            let predicted_class = self.snn_sample(morph, syn_func, style, candidate) as u8;

            // Usar predicted_class para modular a distribuição do grammar
            // Mistura: 70% grammar com predicted_class, 30% grammar original
            return self.sample_lex_modulated(morph, syn_func, style, cls, predicted_class, 0.7, candidate);
        }
        self.sample_lex_full(morph, syn_func, style, cls, candidate)
    }

    // ─── Amostragem modulada por classe SNN ───
    pub fn sample_lex_modulated(&mut self, morph: u16, syn_func: u8, style: u16, cls: u8, snn_class: u8, snn_weight: f32, candidate: u32) -> u32 {
        // Buscar distribuições do grammar
        let key_exact = (morph, syn_func, style);
        let key_css = (cls, syn_func, style);
        let key_cs = (cls, syn_func);

        // Distribuição base (grammar original)
        let base_dist: Vec<(u32, f32)> = self.lexicon.get(&key_exact)
            .or(self.lexicon_cls_syn_style.get(&key_css))
            .or(self.lexicon_cls_syn.get(&key_cs))
            .or(self.lexicon_class.get(&cls))
            .map(|m| {
                let total: f32 = m.values().sum();
                m.iter().map(|(&id, &count)| (id, count / total)).collect()
            })
            .unwrap_or_default();

        if base_dist.is_empty() {
            return candidate;
        }

        // Modulação: boost da classe predita pelo SNN
        let modulated: Vec<(u32, f32)> = base_dist.iter().map(|&(id, prob)| {
            // Verificar se este lexema pertence à classe predita
            let lex_class = self.lex_to_class.get(&id).copied().unwrap_or(0);
            let boost = if lex_class == snn_class { snn_weight } else { 1.0 - snn_weight };
            (id, prob * boost)
        }).collect();

        // Amostrar da distribuição modulada
        let total: f32 = modulated.iter().map(|(_, p)| p).sum();
        if total <= 0.0 {
            return candidate;
        }

        let mut r = self.rng.f32() * total;
        for &(id, prob) in &modulated {
            r -= prob;
            if r <= 0.0 {
                return id;
            }
        }

        modulated.last().map(|&(id, _)| id).unwrap_or(candidate)
    }

    // ─── GRAPH: Hamming distance para similaridade semântica ───

    /// Conta bits diferentes entre dois u32 (Hamming distance)
    pub fn hamming(a: u32, b: u32) -> u32 {
        (a ^ b).count_ones()
    }

    /// Encontra os K vizinhos mais similares (menor Hamming) de um GRAPH target
    /// dentro de uma classe POS específica
    pub fn graph_neighbors(&self, target_graph: u32, class: u8, k: usize) -> Vec<(u32, u32, u32)> {
        let mut candidates: Vec<(u32, u32, u32)> = self.graph.iter()
            .filter(|(id, _)| {
                self.lex_to_class.get(*id).copied().unwrap_or(0) == class
            })
            .map(|(&id, &g)| (id, g, Self::hamming(target_graph, g)))
            .collect();

        candidates.sort_by_key(|&(_, _, dist)| dist);
        candidates.truncate(k);
        candidates
    }

    /// Amostragem ponderada por similaridade semântica (GRAPH)
    /// Dado um contexto, encontra palavras da mesma classe com GRAPH similar
    pub fn sample_semantic(
        &mut self,
        context_graph: u32,
        target_class: u8,
        k: usize,
        temperature: f32,
    ) -> u32 {
        let neighbors = self.graph_neighbors(context_graph, target_class, k);
        if neighbors.is_empty() { return 0; }

        // Ponderar por inverso da distância (menor dist = maior peso)
        let temp = temperature.max(0.01) as f64;
        let scores: Vec<(u32, f64)> = neighbors.iter()
            .map(|&(id, _, dist)| {
                let similarity = 1.0 / (1.0 + dist as f64);
                (id, similarity.powf(1.0 / temp))
            })
            .collect();

        let sum: f64 = scores.iter().map(|(_, s)| s).sum();
        if sum <= 0.0 { return 0; }

        let mut r = self.rng.f64() * sum;
        for &(id, score) in &scores {
            r -= score;
            if r <= 0.0 { return id; }
        }
        scores.last().map(|&(id, _)| id).unwrap_or(0)
    }

    // ─── Coesão semântica: topic tracking ───

    /// Atualiza o tópico atual baseado nos tokens recentes
    /// Usa média ponderada exponencial (mais peso para tokens recentes)
    pub fn update_topic(&mut self, new_graph: u32) {
        if new_graph == 0 { return; }

        self.recent_graphs.push(new_graph);
        // Manter janela de 32 tokens
        if self.recent_graphs.len() > 32 {
            self.recent_graphs.remove(0);
        }

        // Calcular média ponderada exponencial
        // Tokens recentes têm peso maior
        let mut weighted_sum: u32 = 0;
        let mut total_weight: f32 = 0.0;
        let n = self.recent_graphs.len();

        for (i, &g) in self.recent_graphs.iter().enumerate() {
            // Peso exponencial: último token tem peso 1.0, primeiro tem peso ~0.1
            let age = (n - i) as f32;
            let weight = (-age * 0.1).exp();
            // XOR ponderado não existe, então usamos XOR com pesos binários
            if weight > 0.5 {
                weighted_sum ^= g;
            }
            total_weight += weight;
        }

        // Misturar com tópico anterior (momentum)
        let momentum = self.topic_momentum;
        self.topic_graph = if self.topic_graph == 0 {
            weighted_sum
        } else {
            // Mistura: momentum * tópico_anterior + (1-momentum) * novo
            if total_weight > 0.0 && self.rng.f32() < (1.0 - momentum) {
                weighted_sum
            } else {
                self.topic_graph
            }
        };
    }

    /// Calcula score de coesão semântica para um candidato
    /// Retorna valor entre 0.0 (sem coesão) e 1.0 (perfeita coesão)
    pub fn cohesion_score(&self, candidate_lex: u32) -> f32 {
        if self.topic_graph == 0 || candidate_lex == 0 {
            return 0.5; // neutro quando não há tópico
        }

        let candidate_graph = self.graph.get(&candidate_lex).copied().unwrap_or(0);
        if candidate_graph == 0 {
            return 0.3; // baixa coesão para palavras sem embedding
        }

        // Hamming distance normalizado
        let dist = Self::hamming(self.topic_graph, candidate_graph) as f32;
        let max_dist = 32.0;

        // Similaridade: 1.0 (idêntico) a 0.0 (completamente diferente)
        let similarity = 1.0 - (dist / max_dist);

        // Aplicar sigmoid para comprimir
        let sigmoid = 1.0 / (1.0 + (-10.0 * (similarity - 0.5)).exp());
        sigmoid
    }

    /// Candidatos coesos com score (features + tópico + sufixo + frequência).
    /// Extraído de `sample_cohesive` para permitir combinar o score com a
    /// distribuição de contexto em `sample_cohesive_ctx`.
    fn cohesive_scored(
        &mut self,
        morph: u16,
        syn_func: u8,
        style: u16,
        cls: u8,
        temperature: f32,
    ) -> Vec<(u32, f64)> {
        let temp = temperature.max(0.01);

        // 1. Buscar candidatos do T3 (morfologicamente corretos)
        let candidates: Vec<(u32, f32)> = {
            let key_exact = (morph, syn_func, style);
            let key_css = (cls, syn_func, style);
            let key_cs = (cls, syn_func);

            self.lexicon.get(&key_exact)
                .or(self.lexicon_cls_syn_style.get(&key_css))
                .or(self.lexicon_cls_syn.get(&key_cs))
                .or(self.lexicon_class.get(&cls))
                .map(|m| {
                    // Ordem estável (id crescente): `HashMap::values().sum()`
                    // e a varredura cumulativa abaixo dependiam da ordem de
                    // iteração, que muda entre processos (hasher aleatório).
                    let mut items: Vec<(u32, f32)> = m.iter().map(|(&id, &c)| (id, c)).collect();
                    items.sort_unstable_by_key(|&(id, _)| id);
                    let total: f32 = items.iter().map(|(_, c)| *c).sum();
                    if total > 0.0 {
                        items.into_iter().map(|(id, c)| (id, c / total)).collect()
                    } else {
                        Vec::new()
                    }
                })
                .unwrap_or_default()
        };

        if candidates.is_empty() {
            return Vec::new();
        }

        // 2. Para cada candidato, calcular score combinado:
        //    score = α * coesão + (1-α) * frequência
        //    coesão = similaridade com tópico + bônus para mesmo sufixo
        let alpha = self.cohesion_alpha as f64;
        let scored: Vec<(u32, f64)> = candidates.iter()
            .map(|&(id, freq)| {
                // Coesão base (Hamming distance)
                let base_cohesion = self.cohesion_score(id) as f64;

                // Bônus: se o candidato tem o mesmo sufixo que a última palavra
                let suffix_bonus = if let Some(last) = self.recent_graphs.last() {
                    if *last != 0 {
                        let last_graph = *last;
                        let cand_graph = self.graph.get(&id).copied().unwrap_or(0);
                        // Se os bits do sufixo estão presentes (aproximação)
                        let suffix_bits = cand_graph & 0x00FF0000; // bits 16-23 = sufixo
                        let last_suffix_bits = last_graph & 0x00FF0000;
                        if suffix_bits == last_suffix_bits && suffix_bits != 0 {
                            0.2 // bônus de 20%
                        } else {
                            0.0
                        }
                    } else {
                        0.0
                    }
                } else {
                    0.0
                };

                let cohesion = (base_cohesion + suffix_bonus).min(1.0);
                let freq_score = (freq as f64).powf(1.0 / temp as f64);
                let combined = alpha * cohesion + (1.0 - alpha) * freq_score;
                (id, combined)
            })
            .collect();

        scored
    }

    /// Amostragem com coesão: combina T3 (morfologia) + GRAPH (semântica)
    /// Retorna o lex_id mais coerente
    pub fn sample_cohesive(
        &mut self,
        morph: u16,
        syn_func: u8,
        style: u16,
        cls: u8,
        temperature: f32,
    ) -> u32 {
        let scored = self.cohesive_scored(morph, syn_func, style, cls, temperature);
        if scored.is_empty() {
            return 0;
        }
        let sum: f64 = scored.iter().map(|(_, s)| s).sum();
        if sum <= 0.0 {
            return scored[0].0;
        }
        let mut r = self.rng.f64() * sum;
        for &(id, score) in &scored {
            r -= score;
            if r <= 0.0 {
                return id;
            }
        }

        scored.last().map(|&(id, _)| id).unwrap_or(scored[0].0)
    }

    /// Amostragem coesa **condicionada ao contexto**.
    ///
    /// Produto de especialistas entre a distribuição do CUBO `clause`
    /// (`ctx`) e o score coeso (`cohesive_scored`):
    /// `P(w) ∝ P_ctx(w)^w · P_coeso(w)^(1-w)`, com `w` em [0,1].
    /// `w = 0` reproduz `sample_cohesive`; `w = 1` usa só o contexto.
    /// A temperatura é aplicada uma vez, no final.
    pub fn sample_cohesive_ctx(
        &mut self,
        morph: u16,
        syn_func: u8,
        style: u16,
        cls: u8,
        temperature: f32,
        ctx: &HashMap<u32, f32>,
        ctx_weight: f64,
    ) -> u32 {
        // Sem temperatura na base: ela é aplicada uma vez no combinado.
        let base = self.cohesive_scored(morph, syn_func, style, cls, 1.0);
        if base.is_empty() {
            return 0;
        }
        let sum_base: f64 = base.iter().map(|(_, s)| *s).sum();
        if sum_base <= 0.0 {
            return base[0].0;
        }
        let w = ctx_weight.clamp(0.0, 1.0);
        let t = temperature.max(0.01) as f64;
        let eps = 1e-12;
        let mut probs: Vec<(u32, f64)> = base
            .iter()
            .map(|&(id, s)| {
                let pc = (s / sum_base).max(eps);
                let px = (ctx.get(&id).copied().unwrap_or(0.0) as f64).max(eps);
                let combined = (1.0 - w) * pc.ln() + w * px.ln();
                (id, (combined / t).exp())
            })
            .collect();
        if probs.is_empty() {
            return 0;
        }
        let sum: f64 = probs.iter().map(|(_, s)| *s).sum();
        if sum <= 0.0 || !sum.is_finite() {
            return base[0].0;
        }
        // Ordem estável por lexema: a varredura cumulativa não pode depender
        // da ordem de iteração do HashMap.
        probs.sort_unstable_by_key(|&(id, _)| id);
        let mut r = self.rng.f64() * sum;
        for &(id, s) in &probs {
            r -= s;
            if r <= 0.0 {
                return id;
            }
        }
        probs.last().map(|&(id, _)| id).unwrap_or(base[0].0)
    }

    // ─── Backoff estruturado: CUBO → classe → T3 refina ───

    /// Geração com backoff estruturado:
    /// 1. CUBO prediz classe da próxima palavra
    /// 2. GRAPH encontra semanticamente similar dentro dessa classe
    /// 3. T3 refina morfologia/estilo
    pub fn sample_structured(
        &mut self,
        history: &[Token7],
        clause_depths: &[u8],
    ) -> (u32, u8) {
        let temp = self.temperatura_cubo();
        let explore = self.explore_cubo_efetivo();

        // 1. CUBO prediz: qual classe vem depois?
        let cubo_lex = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
            self.hier.clause.sample_lex_modulated(history, clause_depths, temp, explore, &mut self.rng, Some(&self.graph), self.graph_alpha)
        } else {
            self.hier.clause.sample_lex(history, clause_depths, temp, explore, &mut self.rng)
        };

        let predicted_class = self.lex_to_class.get(&cubo_lex).copied().unwrap_or(0);

        // 2. GRAPH: buscar similar semântico dentro da classe predita
        if let Some(&_context_graph) = history.last().and_then(|t| self.graph.get(&t.lex)) {
            if let Some(&target_graph) = self.graph.get(&cubo_lex) {
                // Mistura: 60% GRAPH similar, 40% CUBO original
                let graph_lex = self.sample_semantic(target_graph, predicted_class, 32, temp);
                if graph_lex != 0 && self.rng.f32() < 0.6 {
                    return (graph_lex, predicted_class);
                }
            }
        }

        // 3. Fallback: CUBO + classe
        (cubo_lex, predicted_class)
    }

    // ─── Geração incremental com memória global ───

    /// Gera texto pedaço por pedaço, mantendo memória global
    /// Retorna Vec de tokens gerados
    pub fn generate_incremental(
        &mut self,
        seed: &[Token7],
        total_tokens: usize,
        chunk_size: usize,
    ) -> Vec<Token7> {
        let mut out = seed.to_vec();

        // Seed: inicializar tópico com GRAPHs do seed
        for t in seed {
            if let Some(&g) = self.graph.get(&t.lex) {
                self.update_topic(g);
            }
        }

        let mut generated = 0;
        while generated < total_tokens {
            // Gerar chunk de tamanho chunk_size
            for _ in 0..chunk_size {
                let syn_history = if out.len() >= 2 {
                    assign_dependencies(&out)
                } else {
                    out.clone()
                };
                let clause_depths = Self::compute_clause_depths(&syn_history);

                // 1. CUBO prediz classe
                let cubo_lex = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
                    self.hier.clause.sample_lex_modulated(&syn_history, &clause_depths, self.temperatura_cubo(), self.explore_cubo_efetivo(), &mut self.rng, Some(&self.graph), self.graph_alpha)
                } else {
                    self.hier.clause.sample_lex(&syn_history, &clause_depths, self.temperatura_cubo(), self.explore_cubo_efetivo(), &mut self.rng)
                };
                if cubo_lex == 0 { break; }

                let predicted_class = self.lex_to_class.get(&cubo_lex).copied().unwrap_or(0);

                // 2. Refinar morph/style
                let refined = self.refine_token(&out, cubo_lex);

                // 3. Amostragem coesa
                let final_lex = self.sample_cohesive(
                    refined.morph, refined.syn_func, refined.style,
                    predicted_class, self.temperatura_coesao(),
                );

                let final_lex = if final_lex == 0 { cubo_lex } else { final_lex };

                let final_token = self.token_completo(final_lex, &refined);
                out.push(final_token);

                // 4. Atualizar tópico
                if let Some(&g) = self.graph.get(&final_lex) {
                    self.update_topic(g);
                }

                generated += 1;
                if final_lex == 0 { break; }
            }
        }

        out
    }

    // ─── Geração por frazes (frase como unidade) ───

    /// Gera uma frase completa: CUBO prediz sequência de classes,
    /// depois enche cada posição com lexema coerente
    pub fn generate_phrase(&mut self, _seed_graph: u32, max_len: usize) -> Vec<Token7> {
        let mut out: Vec<Token7> = Vec::new();

        for _ in 0..max_len {
            let temp = self.temperatura_cubo();
            let explore = self.explore_cubo_efetivo();

            // 1. CUBO prediz classe via estrutura sintática
            let syn_history = if out.len() >= 2 { assign_dependencies(&out) } else { out.clone() };
            let clause_depths = Self::compute_clause_depths(&syn_history);

            let cubo_lex = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
                self.hier.clause.sample_lex_modulated(&syn_history, &clause_depths, temp, explore, &mut self.rng, Some(&self.graph), self.graph_alpha)
            } else {
                self.hier.clause.sample_lex(&syn_history, &clause_depths, temp, explore, &mut self.rng)
            };

            if cubo_lex == 0 { break; }

            let predicted_class = self.lex_to_class.get(&cubo_lex).copied().unwrap_or(0);

            // 2. Refinar morph/style via T2 multi-hop
            let refined = self.refine_token(&out, cubo_lex);

            // 3. Amostragem coesa: T3 (morfologia) + GRAPH (semântica)
            let final_lex = self.sample_cohesive(
                refined.morph, refined.syn_func, refined.style,
                predicted_class, self.temperatura_coesao(),
            );

            let final_lex = if final_lex == 0 { cubo_lex } else { final_lex };

            let final_token = self.token_completo(final_lex, &refined);
            out.push(final_token);

            // 4. Atualizar tópico com o GRAPH do token gerado
            if let Some(&g) = self.graph.get(&final_lex) {
                self.update_topic(g);
            }

            if predicted_class == 6 { break; }
        }

        out
    }

    /// Gera texto completo: múltiplas frazes com memória global
    /// Cada frase usa o GRAPH final da frase anterior como contexto
    pub fn generate_text(&mut self, seed_lex: u32, n_sentences: usize) -> Vec<Token7> {
        let mut all_tokens: Vec<Token7> = Vec::new();

        // Inicializar tópico com seed
        if let Some(&g) = self.graph.get(&seed_lex) {
            self.update_topic(g);
        }

        for _sent_i in 0..n_sentences {
            // Gerar frase usando tópico atual como contexto
            let phrase = self.generate_phrase(self.topic_graph, 15);

            // Atualizar tópico com tokens da frase
            for t in &phrase {
                if let Some(&g) = self.graph.get(&t.lex) {
                    self.update_topic(g);
                }
            }

            all_tokens.extend(phrase);
        }

        all_tokens
    }

    /// Geração com planejamento retórico: decide estrutura antes de gerar tokens
    pub fn generate_text_rhetorical(&mut self, seed_lex: u32, n_sentences: usize) -> Vec<Token7> {
        let mut all_tokens: Vec<Token7> = Vec::new();
        let mut planner = crate::amadeus_m::rhetoric::RhetoricPlanner::new();

        // Inicializar tópico com seed
        if let Some(&g) = self.graph.get(&seed_lex) {
            self.update_topic(g);
        }

        for _sent_i in 0..n_sentences {
            // 1. Decidir papel retórico
            let role = planner.next_role();

            // 2. Gerar esqueleto de sentença
            let skeleton = planner.plan_sentence();

            // 3. Gerar tokens seguindo o esqueleto
            let phrase = self.generate_with_skeleton(&skeleton, role, 20);

            // 4. Atualizar tópico
            for t in &phrase {
                if let Some(&g) = self.graph.get(&t.lex) {
                    self.update_topic(g);
                }
            }

            all_tokens.extend(phrase);
        }

        all_tokens
    }

    /// Gerar sentença seguindo esqueleto retórico
    fn generate_with_skeleton(
        &mut self,
        skeleton: &[Option<u8>],
        _role: crate::amadeus_m::rhetoric::RhetoricRole,
        max_len: usize,
    ) -> Vec<Token7> {
        let mut out: Vec<Token7> = Vec::new();

        for &expected_class in skeleton.iter() {
            if out.len() >= max_len { break; }

            let cls = expected_class.unwrap_or(0);

            let lex = if let Some(dist) = self.lexicon_class.get(&cls) {
                let total = self.lexicon_class_totals.get(&cls).copied().unwrap_or(0.0);
                if total > 0.0 {
                    let mut r = self.rng.f32() * total;
                    let mut chosen = 0u32;
                    for (&id, &freq) in dist {
                        r -= freq;
                        if r <= 0.0 {
                            chosen = id;
                            break;
                        }
                    }
                    if chosen == 0 { *dist.keys().next().unwrap_or(&0) } else { chosen }
                } else {
                    *dist.keys().next().unwrap_or(&0)
                }
            } else {
                0
            };

            if lex != 0 {
                let morph = (cls as u16) << 8;
                let token = Token7::new(lex, morph)
                    .with_syn(0, 0)
                    .with_style(0);
                out.push(token);
            }
        }

        out
    }

    // ─── Rastreio de profundidade de cláusula ───
    // Heurística: PREP/ADV com syn_func de subordinação → push,
    // PONT final → pop. Durante treino, computamos do golden.

    pub fn compute_clause_depths(tokens: &[Token7]) -> Vec<u8> {
        let mut depths = vec![0u8; tokens.len()];
        let mut stack: Vec<usize> = Vec::new();
        let mut depth = 0u8;
        for i in 0..tokens.len() {
            let t = &tokens[i];
            let cls = t.morph_class();
            let sf = t.syn_func;

            // Subordinadores: PREP(4) com syn_func ADV(3) ou PREP(6)
            if cls == 4 || (sf == 3 && cls != 5 && cls != 1) {
                if depth < 15 {
                    depth += 1;
                    stack.push(i);
                }
            }

            depths[i] = depth;

            // Fim de subordinada: PONT(5) ou verbo principal retomando
            if cls == 5 && depth > 0 {
                if let Some(_) = stack.last() {
                    depth = depth.saturating_sub(1);
                    stack.pop();
                }
            }
        }
        depths
    }

    pub fn train(&mut self, tokens: &[Token7]) {
        // Unigramas
        for t in tokens {
            if t.lex != 0 {
                *self.unigrams.entry(t.lex).or_insert(0.0) += 1.0;
            }
        }

        for i in 0..tokens.len() {
            let t = &tokens[i];
            let cls = t.morph_class();

            // Mapear lex → classe
            self.lex_to_class.entry(t.lex).or_insert(cls);

            // Copiar GRAPH dos tokens compilados
            if t.graph != 0 {
                self.graph.entry(t.lex).or_insert(t.graph);
            }

            // T3 — cascata completa
            let t3key = (t.morph, t.syn_func, t.style);
            *self.lexicon.entry(t3key).or_default().entry(t.lex).or_insert(0.0) += 1.0;
            *self.lexicon_totals.entry(t3key).or_insert(0.0) += 1.0;
            let css = (cls, t.syn_func, t.style);
            *self.lexicon_cls_syn_style.entry(css).or_default().entry(t.lex).or_insert(0.0) += 1.0;
            *self.lexicon_cls_syn_style_totals.entry(css).or_insert(0.0) += 1.0;
            let cs = (cls, t.syn_func);
            *self.lexicon_cls_syn.entry(cs).or_default().entry(t.lex).or_insert(0.0) += 1.0;
            *self.lexicon_cls_syn_totals.entry(cs).or_insert(0.0) += 1.0;
            let cst = (cls, t.style);
            *self.lexicon_cls_style.entry(cst).or_default().entry(t.lex).or_insert(0.0) += 1.0;
            *self.lexicon_cls_style_totals.entry(cst).or_insert(0.0) += 1.0;
            *self.lexicon_class.entry(cls).or_default().entry(t.lex).or_insert(0.0) += 1.0;
            *self.lexicon_class_totals.entry(cls).or_insert(0.0) += 1.0;

            if i > 0 {
                let prev = &tokens[i-1];

                // T2 — head imediato
                let head_idx = (i as i16 + t.syn_off) as usize;
                if head_idx < tokens.len() && head_idx != i {
                    let head = &tokens[head_idx];
                    let t2key = (head.morph, head.style, cls);
                    *self.agreement.entry(t2key).or_default()
                        .entry((t.morph, t.style)).or_insert(0.0) += 1.0;
                    *self.agreement_totals.entry(t2key).or_insert(0.0) += 1.0;

                    // T2 multi-hop: avô
                    let gp_idx = (head_idx as i16 + head.syn_off) as usize;
                    if gp_idx < tokens.len() && gp_idx != head_idx && gp_idx != i {
                        let gp = &tokens[gp_idx];
                        let gpkey = (gp.morph, gp.style, cls);
                        *self.agreement_gparent.entry(gpkey).or_default()
                            .entry((t.morph, t.style)).or_insert(0.0) += 1.0;
                        *self.agreement_gparent_totals.entry(gpkey).or_insert(0.0) += 1.0;
                    }
                }

                // T2 fallback sequencial
                let t2key_seq = (prev.morph, prev.style, cls);
                *self.agreement.entry(t2key_seq).or_default()
                    .entry((t.morph, t.style)).or_insert(0.0) += 1.0;
                *self.agreement_totals.entry(t2key_seq).or_insert(0.0) += 1.0;

                // T2 class-based fallback
                *self.agreement_class.entry(cls).or_default()
                    .entry((t.morph, t.style)).or_insert(0.0) += 1.0;
                *self.agreement_class_totals.entry(cls).or_insert(0.0) += 1.0;
            }
        }

        // Treinar hipercubo hierárquico
        self.hier.train(tokens);

        // Visões fatoradas (Fase 2): treino incremental por fragmento,
        // mesma preparação (deps+profundidades) do hier.
        let _ = self.ensure_factored();
        if self.factored.is_none() {
            self.factored = Some(crate::amadeus_m::factored::FactoredCube::new());
        }
        {
            let parsed = assign_dependencies(tokens);
            let depths = Self::compute_clause_depths(&parsed);
            if let Some(f) = self.factored.as_mut() { f.train(&parsed, &depths); }
        }
    }

    // ─── Refinamento T2/T3 sobre um lex predito ───

    /// Preenche as dimensões que o treino gravou e que `Token7::new` deixa
    /// zeradas. A chave do CUBO inclui graph/orth/phonetic/semantic/style;
    /// sem reconstruí-las, a inferência nunca encontra o contexto treinado.
    pub fn completar_token(&self, t: &mut Token7) {
        if t.lex == 0 {
            return;
        }
        if let Some(forma) = self.id_morph_form.get(&(t.lex, t.morph)) {
            let class = t.morph_class();
            crate::amadeus_m::compiler::completar_features(
                t,
                forma,
                class,
                self.graph.get(&t.lex).copied(),
            );
        }
    }

    /// Versão de `completar_token` para um histórico inteiro (prompt/seed).
    pub fn enriquecer_seed(&self, seed: &[Token7]) -> Vec<Token7> {
        let mut out = seed.to_vec();
        for t in &mut out {
            self.completar_token(t);
        }
        out
    }

    /// Decodificação restrita (Fase 1): mantém a transição dentro do contexto
    /// de ordem 2 treinado. Se o candidato não existe no contexto exato do
    /// último token, amostra um que exista, proporcional à contagem.
    fn restringir_lex(&mut self, history: &[Token7], lex: u32) -> u32 {
        if !self.restrito || lex == 0 || history.is_empty() {
            return lex;
        }
        let ultimo = &history[history.len() - 1..];
        let cands = self.hier.clause.candidatos_exatos(ultimo, &[0]);
        if cands.is_empty() {
            return lex; // sem estatística para o último token: não força
        }
        // Prefere candidatos cujo par (anterior, candidato) também tenha
        // contexto treinado. O morph do candidato ainda não existe aqui;
        // usa o canônico da forma como proxy.
        let mut validos: Vec<(u32, f32)> = Vec::new();
        for &(c, w) in &cands {
            let m = self
                .lex_forms
                .get(c as usize)
                .and_then(|f| self.form_to_id.get(&f.to_lowercase()))
                .map(|&(_, m)| m)
                .unwrap_or(0);
            let par = [ultimo[0].clone(), Token7::new(c, m)];
            if !self.hier.clause.candidatos_exatos(&par, &[0, 0]).is_empty() {
                validos.push((c, w));
            }
        }
        let cands = if validos.is_empty() { cands } else { validos };
        if cands.iter().any(|&(l, _)| l == lex) {
            return lex;
        }
        let total: f64 = cands.iter().map(|&(_, c)| c as f64).sum();
        if total <= 0.0 {
            return cands[0].0;
        }
        let mut r = self.rng.f64() * total;
        for (l, c) in cands {
            r -= c as f64;
            if r <= 0.0 {
                return l;
            }
        }
        lex
    }

    /// Monta o token final de uma amostragem já refinada, com as dimensões
    /// reconstruídas. Centraliza o caminho para que nenhuma via de geração
    /// devolva ao histórico um token com `graph/orth/...` zerados.
    fn token_completo(&self, lex: u32, refined: &Token7) -> Token7 {
        let mut t = Token7::new(lex, refined.morph)
            .with_syn(refined.syn_off, refined.syn_func)
            .with_style(refined.style);
        self.completar_token(&mut t);
        t
    }

    fn refine_token(&mut self, history: &[Token7], lex: u32) -> Token7 {
        if lex == 0 { return Token7::new(0, 0); }
        let temp = self.temperatura_cubo();
        let explore = self.explore_cubo_efetivo();

        let syn_history = if history.len() >= 2 { assign_dependencies(history) } else { history.to_vec() };
        let clause_depths = self.current_clause_depths(&syn_history);

        let cls = self.lex_to_class.get(&lex).copied().unwrap_or_else(|| {
            self.guess_class(&syn_history, temp, explore)
        });

        let mut extended = syn_history.clone();
        extended.push(Token7::new(lex, cls as u16));
        let dep = assign_dependencies(&extended);
        let temp_tok = dep.last().unwrap();
        let syn_off = temp_tok.syn_off;
        let syn_func = temp_tok.syn_func;

        let (morph_detail, style) = self.sample_features_multi_hop(&syn_history, syn_off, cls, &clause_depths);
        let morph = (cls as u16) | morph_detail;
        let lex = self.sample_lex_full(morph, syn_func, style, cls, lex);

        // Experimento: morfologia canônica da forma no léxico (ver campo).
        let morph = if self.morph_canonico {
            self.lex_forms
                .get(lex as usize)
                .and_then(|f| self.form_to_id.get(&f.to_lowercase()))
                .map(|&(_, m)| m)
                .unwrap_or(morph)
        } else {
            morph
        };

        let mut tok = Token7::new(lex, morph).with_syn(syn_off, syn_func).with_style(style);
        self.completar_token(&mut tok);
        tok
    }

    // ─── Sample token (CUBO clause para retrocompatibilidade) ───

    pub fn sample_token(&mut self, history: &[Token7]) -> Token7 {
        let syn_history = if history.len() >= 2 { assign_dependencies(history) } else { history.to_vec() };
        let clause_depths = self.current_clause_depths(&syn_history);
        let temp = self.temperatura_cubo();
        let explore = self.explore_cubo_efetivo();

        let lex = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
            self.hier.clause.sample_lex_modulated(&syn_history, &clause_depths, temp, explore, &mut self.rng, Some(&self.graph), self.graph_alpha)
        } else {
            self.hier.clause.sample_lex(&syn_history, &clause_depths, temp, explore, &mut self.rng)
        };
        self.registrar_diagnostico_clausula(&syn_history, &clause_depths, Some(lex));
        if lex == 0 { return Token7::new(0, 0); }
        self.refine_token(&syn_history, lex)
    }

    fn current_clause_depths(&self, history: &[Token7]) -> Vec<u8> {
        // Recompute depths for full history efficiently
        // For generation, we track incrementally
        if history.is_empty() { return vec![]; }
        // Just use compute for now (small history)
        Self::compute_clause_depths(history)
    }

    fn guess_class(&mut self, history: &[Token7], temp: f32, explore: f32) -> u8 {
        // Usar hipercubo para inferir classe do contexto
        let clause_depths = self.current_clause_depths(history);
        let lex = self.hier.clause.sample_lex(history, &clause_depths, temp, explore, &mut self.rng);
        if let Some(&cls) = self.lex_to_class.get(&lex) {
            return cls;
        }
        // Fallback: último POS do histórico
        history.last().map(|t| t.morph_class()).unwrap_or(0)
    }

    // ─── T2 multi-hop: head + avô ───

    fn sample_features_multi_hop(&mut self, history: &[Token7], syn_off: i16, curr_cls: u8, _depths: &[u8]) -> (u16, u16) {
        let temp = self.temperatura_t2();
        let explore = self.explore_t2_efetivo();

        let head_idx = history.len() as i16 + syn_off;
        let head = if syn_off < 0 && head_idx >= 0 && (head_idx as usize) < history.len() {
            Some(&history[head_idx as usize])
        } else {
            history.last()
        };

        let (head_morph, head_style) = head.map(|h| (h.morph, h.style)).unwrap_or((curr_cls as u16, 0));

        // Tentar propagação do avô primeiro (mais distante → mais contexto)
        if let Some(h) = head {
            let gp_idx = (head_idx as usize) as i16 + h.syn_off;
            if gp_idx >= 0 && (gp_idx as usize) < history.len() && (gp_idx as usize) != head_idx as usize {
                let gp = &history[gp_idx as usize];
                let gpkey = (gp.morph, gp.style, curr_cls);
                if self.mistura_t2_multi_hop {
                    let headkey = (head_morph, head_style, curr_cls);
                    if let Some(res) = self.sample_t2_mistura(&gpkey, &headkey, temp, explore) {
                        return res;
                    }
                }
                if let Some(res) = self.sample_t2_key(&gpkey, temp, explore) {
                    // Interpolar com head: 0.4 gp + 0.6 head (soft)
                    let head_res = self.sample_t2_key(&(head_morph, head_style, curr_cls), temp, explore);
                    if let Some((hm, hs)) = head_res {
                        let md = ((res.0 as f32 * 0.4 + hm as f32 * 0.6) as u16) & !0x07;
                        let st = (res.1 as f32 * 0.4 + hs as f32 * 0.6) as u16;
                        return (md, st);
                    }
                    return res;
                }
            }
        }

        // Head imediato
        let key = (head_morph, head_style, curr_cls);
        if let Some(res) = self.sample_t2_key(&key, temp, explore) { return res; }

        // Fallback classe
        if let Some(res) = self.sample_t2_class(curr_cls, temp, explore) { return res; }

        // Copiar detalhe do head
        ((head_morph & !0x07), head_style)
    }

    fn registrar_explore_t2(&mut self, disparou: bool) {
        self.diagnostico.explore_t2_tentativas += 1;
        if disparou { self.diagnostico.explore_t2_disparos += 1; }
    }

    fn sample_t2_key(&mut self, key: &(u16, u16, u8), temp: f32, explore: f32) -> Option<(u16, u16)> {
        let ponderado = self.explore_gramatical_ponderado;
        let resultado = {
            let candidates = self.agreement.get(key)?;
            let total = *self.agreement_totals.get(key)?;
            Self::sample_t2_dist_diag(&mut self.rng, candidates, total, temp, explore, ponderado)
        };
        if let Some((valor, disparou)) = resultado {
            self.registrar_explore_t2(disparou);
            Some(valor)
        } else {
            None
        }
    }

    fn sample_t2_class(&mut self, cls: u8, temp: f32, explore: f32) -> Option<(u16, u16)> {
        let ponderado = self.explore_gramatical_ponderado;
        let resultado = {
            let candidates = self.agreement_class.get(&cls)?;
            let total = *self.agreement_class_totals.get(&cls)?;
            Self::sample_t2_dist_diag(&mut self.rng, candidates, total, temp, explore, ponderado)
        };
        if let Some((valor, disparou)) = resultado {
            self.registrar_explore_t2(disparou);
            Some(valor)
        } else {
            None
        }
    }

    /// Mistura opt-in das distribuições do avô e do head.
    ///
    /// Cada fonte é temperada e normalizada separadamente. A mistura é
    /// 0,4 avô mais 0,6 head sobre a união dos suportes. O par amostrado
    /// sempre existe em pelo menos uma fonte. Isso substitui, só com a
    /// flag ligada, a média histórica de bitfield que podia inventar
    /// morph e style fora do suporte. A sequência de RNG difere do
    /// caminho histórico porque há uma amostragem, não duas.
    fn sample_t2_mistura(
        &mut self,
        gpkey: &(u16, u16, u8),
        headkey: &(u16, u16, u8),
        temp: f32,
        explore: f32,
    ) -> Option<(u16, u16)> {
        let gp = self.agreement.get(gpkey)?.clone();
        let gp_total = *self.agreement_totals.get(gpkey)?;
        let head = self.agreement.get(headkey)?.clone();
        let head_total = *self.agreement_totals.get(headkey)?;
        if gp_total < 1.0 || head_total < 1.0 {
            return None;
        }
        let mut mistura: HashMap<(u16, u16), f64> = HashMap::new();
        for (fonte, peso_fonte) in [(&gp, 0.4f64), (&head, 0.6f64)] {
            let mut pesos: Vec<((u16, u16), f64)> = Vec::new();
            for (&valor, &count) in fonte {
                if count <= 0.0 { continue; }
                let peso = (count as f64).powf(1.0 / temp.max(0.01) as f64);
                if peso > 0.0 && peso.is_finite() {
                    pesos.push((valor, peso));
                }
            }
            pesos.sort_unstable_by_key(|&(valor, _)| valor);
            let soma: f64 = pesos.iter().map(|(_, peso)| *peso).sum();
            if soma <= 0.0 {
                return None;
            }
            for (valor, peso) in pesos {
                *mistura.entry(valor).or_insert(0.0) += peso_fonte * peso / soma;
            }
        }
        if mistura.is_empty() {
            return None;
        }
        let mut itens: Vec<((u16, u16), f64)> = mistura.into_iter().collect();
        itens.sort_unstable_by_key(|&(valor, _)| valor);
        self.diagnostico.explore_t2_tentativas += 1;
        if self.rng.f32() < explore {
            self.diagnostico.explore_t2_disparos += 1;
            if self.explore_gramatical_ponderado {
                let soma: f64 = itens.iter().map(|(_, peso)| *peso).sum();
                let mut r = self.rng.f64() * soma;
                for &(valor, peso) in &itens {
                    r -= peso;
                    if r <= 0.0 { return Some(valor); }
                }
                return itens.last().map(|x| x.0);
            }
            return Some(itens[self.rng.usize(0..itens.len())].0);
        }
        let soma: f64 = itens.iter().map(|(_, peso)| *peso).sum();
        if soma <= 0.0 || !soma.is_finite() {
            return None;
        }
        let mut r = self.rng.f64() * soma;
        for &(valor, peso) in &itens {
            r -= peso;
            if r <= 0.0 { return Some(valor); }
        }
        itens.last().map(|x| x.0)
    }

    #[cfg(test)]
    fn sample_t2_dist(rng: &mut fastrand::Rng, candidates: &HashMap<(u16, u16), f32>, total: f32, temp: f32, explore: f32) -> Option<(u16, u16)> {
        Self::sample_t2_dist_diag(rng, candidates, total, temp, explore, false).map(|(valor, _)| valor)
    }

    fn sample_t2_dist_diag(
        rng: &mut fastrand::Rng,
        candidates: &HashMap<(u16, u16), f32>,
        total: f32,
        temp: f32,
        explore: f32,
        explore_ponderado: bool,
    ) -> Option<((u16, u16), bool)> {
        if total < 1.0 { return None; }
        if rng.f32() < explore {
            // Ordem estável: a iteração do HashMap muda entre processos
            // (hasher com seed aleatória) e quebrava `--seed`.
            let mut itens: Vec<((u16, u16), f32)> = candidates
                .iter()
                .map(|(&valor, &count)| (valor, count))
                .filter(|(_, count)| *count > 0.0)
                .collect();
            if itens.is_empty() { return None; }
            itens.sort_unstable_by_key(|&(valor, _)| valor);
            if explore_ponderado {
                let soma: f64 = itens.iter().map(|(_, count)| *count as f64).sum();
                let mut r = rng.f64() * soma;
                for &(valor, count) in &itens {
                    r -= count as f64;
                    if r <= 0.0 { return Some((valor, true)); }
                }
                return itens.last().map(|x| (x.0, true));
            }
            return Some((itens[rng.usize(0..itens.len())].0, true));
        }
        let mut probs: Vec<((u16, u16), f64)> = Vec::new();
        for (&v, &count) in candidates {
            let w = (count as f64).powf(1.0 / temp as f64);
            if w > 0.0 { probs.push((v, w)); }
        }
        probs.sort_unstable_by_key(|&(v, _)| v);
        let sum: f64 = probs.iter().map(|(_, w)| *w).sum();
        if sum <= 0.0 { return None; }
        let mut r = rng.f64() * sum;
        for &(v, w) in &probs { r -= w; if r <= 0.0 { return Some((v, false)); } }
        probs.last().map(|x| (x.0, false))
    }

    // ─── T3 cascata (inalterada) ───

    pub fn sample_lex_full(&mut self, morph: u16, syn_func: u8, style: u16, cls: u8, candidate: u32) -> u32 {
        let temp = self.temperatura_t3();
        let explore = self.explore_t3_efetivo();
        let ponderado = self.explore_gramatical_ponderado;

        // Se o candidato do CUBO existe na T3 exata, usá-lo
        let key = (morph, syn_func, style);
        if let Some(map) = self.lexicon.get(&key) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some((id, disparou)) = Self::sample_lex_map_diag(&mut self.rng, map, *self.lexicon_totals.get(&key).unwrap_or(&0.0), temp, explore, ponderado) {
                self.diagnostico.explore_t3_tentativas += 1;
                if disparou { self.diagnostico.explore_t3_disparos += 1; }
                return id;
            }
        }
        // Próximos níveis da cascata — preferir candidato se existir
        let css = (cls, syn_func, style);
        if let Some(map) = self.lexicon_cls_syn_style.get(&css) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some((id, disparou)) = Self::sample_lex_map_diag(&mut self.rng, map, *self.lexicon_cls_syn_style_totals.get(&css).unwrap_or(&0.0), temp, explore, ponderado) {
                self.diagnostico.explore_t3_tentativas += 1;
                if disparou { self.diagnostico.explore_t3_disparos += 1; }
                return id;
            }
        }
        let cs = (cls, syn_func);
        if let Some(map) = self.lexicon_cls_syn.get(&cs) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some((id, disparou)) = Self::sample_lex_map_diag(&mut self.rng, map, *self.lexicon_cls_syn_totals.get(&cs).unwrap_or(&0.0), temp, explore, ponderado) {
                self.diagnostico.explore_t3_tentativas += 1;
                if disparou { self.diagnostico.explore_t3_disparos += 1; }
                return id;
            }
        }
        let cst = (cls, style);
        if let Some(map) = self.lexicon_cls_style.get(&cst) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some((id, disparou)) = Self::sample_lex_map_diag(&mut self.rng, map, *self.lexicon_cls_style_totals.get(&cst).unwrap_or(&0.0), temp, explore, ponderado) {
                self.diagnostico.explore_t3_tentativas += 1;
                if disparou { self.diagnostico.explore_t3_disparos += 1; }
                return id;
            }
        }
        if let Some(map) = self.lexicon_class.get(&cls) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some((id, disparou)) = Self::sample_lex_map_diag(&mut self.rng, map, *self.lexicon_class_totals.get(&cls).unwrap_or(&0.0), temp, explore, ponderado) {
                self.diagnostico.explore_t3_tentativas += 1;
                if disparou { self.diagnostico.explore_t3_disparos += 1; }
                return id;
            }
        }
        // Último recurso: devolver o candidato do CUBO
        candidate
    }

    fn sample_lex_map_diag(
        rng: &mut fastrand::Rng,
        candidates: &HashMap<u32, f32>,
        total: f32,
        temp: f32,
        explore: f32,
        explore_ponderado: bool,
    ) -> Option<(u32, bool)> {
        if total < 1.0 { return None; }
        if rng.f32() < explore {
            // Ordena antes de sortear: a ordem de iteração do HashMap é
            // layout-dependente e quebrava a reprodutibilidade por seed.
            let mut itens: Vec<(u32, f32)> = candidates
                .iter()
                .map(|(&id, &count)| (id, count))
                .filter(|(_, count)| *count > 0.0)
                .collect();
            if itens.is_empty() { return None; }
            itens.sort_unstable_by_key(|&(id, _)| id);
            if explore_ponderado {
                let soma: f64 = itens.iter().map(|(_, count)| *count as f64).sum();
                let mut r = rng.f64() * soma;
                for &(id, count) in &itens {
                    r -= count as f64;
                    if r <= 0.0 { return Some((id, true)); }
                }
                return itens.last().map(|x| (x.0, true));
            }
            return Some((itens[rng.usize(0..itens.len())].0, true));
        }
        let mut probs: Vec<(u32, f64)> = Vec::new();
        for (&id, &count) in candidates {
            let w = (count as f64).powf(1.0 / temp as f64);
            if w > 0.0 { probs.push((id, w)); }
        }
        // Mesma razão: varredura cumulativa e soma exigem ordem estável.
        probs.sort_unstable_by_key(|&(id, _)| id);
        let sum: f64 = probs.iter().map(|(_, w)| *w).sum();
        if sum <= 0.0 { return None; }
        let mut r = rng.f64() * sum;
        for &(id, w) in &probs { r -= w; if r <= 0.0 { return Some((id, false)); } }
        probs.last().map(|x| (x.0, false))
    }

    // ─── Geração (hierárquica top-down) ───

    pub fn generate(&mut self, seed: &[Token7], max_len: usize) -> Vec<Token7> {
        let seed = self.enriquecer_seed(seed);
        let raw = self.hier.generate(&seed, max_len);
        let mut out = seed.clone();
        for tok in raw.iter().skip(seed.len()) {
            if self.diagnostico_mecanismo {
                let syn_history = if out.len() >= 2 { assign_dependencies(&out) } else { out.clone() };
                let clause_depths = Self::compute_clause_depths(&syn_history);
                self.registrar_diagnostico_clausula(&syn_history, &clause_depths, Some(tok.lex));
            }
            let lex = self.restringir_lex(&out, tok.lex);
            let refined = self.refine_token(&out, lex);
            out.push(refined);
            if refined.lex == 0 { break; }
        }
        out
    }

    /// Geração em duas fases (Fase 2, Brown): visão de classe escolhe o slot,
    /// o lex é amostrado entre os candidatos compatíveis. Sem `factored`
    /// (GGUF antigo), cai para `generate`.
    pub fn generate_two_phase(&mut self, seed: &[Token7], max_len: usize) -> Vec<Token7> {
        if !self.ensure_factored().unwrap_or(false) { return self.generate(seed, max_len); }
        let seed = self.enriquecer_seed(seed);
        let mut out = seed.clone();
        let temp = self.temperatura_cubo();
        let explore = self.explore_cubo_efetivo();
        for _ in 0..max_len {
            let syn_history = if out.len() >= 2 { assign_dependencies(&out) } else { out.clone() };
            let clause_depths = Self::compute_clause_depths(&syn_history);
            self.registrar_diagnostico_clausula(&syn_history, &clause_depths, None);
            let lex = match self.factored.as_mut() {
                Some(f) => f.sample_two_phase(&syn_history, &clause_depths, temp, explore, &mut self.rng, &self.lex_to_class),
                None => 0,
            };
            if lex == 0 { break; }
            let lex = self.restringir_lex(&syn_history, lex);
            let refined = self.refine_token(&out, lex);
            out.push(refined);
            if refined.lex == 0 { break; }
        }
        out
    }

    /// Distribuição de contexto do modo SNN e o peso a usar no produto de
    /// especialistas. Com `--snn-fatorado`, usa o cubo fatorado (peso 1) se
    /// ele existir; senão cai no CUBO `clause` com o peso de `--ctx`.
    fn snn_context_dist(
        &mut self,
        history: &[Token7],
        clause_depths: &[u8],
        ctx_weight: f64,
        clause_dist: HashMap<u32, f32>,
    ) -> Option<(HashMap<u32, f32>, f64)> {
        if self.snn_factored && self.ensure_factored().unwrap_or(false) {
            if let Some(f) = self.factored.as_mut() {
                return Some((f.lex_dist(history, clause_depths), 1.0));
            }
        }
        if ctx_weight > 0.0 {
            let dist = crate::amadeus_m::hypercube::HyperCube::normalize_dist(clause_dist);
            return Some((dist, ctx_weight));
        }
        None
    }

    /// Forma numérica de superfície: dígitos com separador decimal
    /// opcional. Usado pelo portão de número da Ordem 7.
    pub fn forma_numerica(forma: &str) -> bool {
        let f = forma.trim();
        !f.is_empty()
            && f.chars().all(|c| c.is_ascii_digit() || c == '.' || c == ',')
            && f.chars().any(|c| c.is_ascii_digit())
    }

    fn lex_numerico(&self, lex: u32) -> bool {
        self.lex_forms
            .get(lex as usize)
            .map(|f| Self::forma_numerica(f))
            .unwrap_or(false)
    }

    /// Forma contendo dígito ASCII em qualquer posição, tipo
    /// `18h27min`, `1942-43` ou `300px`. Ordem 8.
    pub fn forma_com_digito(forma: &str) -> bool {
        forma.bytes().any(|b| b.is_ascii_digit())
    }

    /// Prompt pede número pelo léxico fechado pré-registrado da Ordem 8,
    /// ou contém dígito. Comparação em minúsculas, sem acento removido.
    pub fn prompt_pede_numero(prompt: &str) -> bool {
        if Self::forma_com_digito(prompt) {
            return true;
        }
        let limpo: String = prompt
            .to_lowercase()
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { ' ' })
            .collect();
        let texto = format!(" {} ", limpo.split_whitespace().collect::<Vec<_>>().join(" "));
        [
            "quantos", "quantas", "quanto", "quanta", "que ano", "a que horas",
            "qual é a temperatura", "temperatura", "data", "ano", "hora", "horas",
            "preço", "custa", "idade", "distância", "quilômetros", "gramas",
            "metros", "litros", "por cento",
        ]
        .iter()
        .any(|termo| texto.contains(&format!(" {termo} ")))
    }

    /// Portão ampliado ativo neste passo, já considerando a exceção.
    fn portao_digito_ativo(&self) -> bool {
        self.coerencia_portao_digito
            || (self.coerencia_portao_digito_excecao
                && !self.coerencia_prompt_tem_numero
                && !self.coerencia_prompt_pede_numero)
    }

    /// Lexema bloqueado pelo portão ampliado: alguma forma emitível,
    /// `lex_forms` ou par lex/morph, contém dígito. Cache preguiçoso
    /// construído uma vez; inventário não muda durante a geração.
    fn lex_com_digito(&mut self, lex: u32) -> bool {
        if self.coerencia_lex_com_digito.is_none() {
            let mut conjunto: HashSet<u32> = HashSet::new();
            for (id, forma) in self.lex_forms.iter().enumerate() {
                if Self::forma_com_digito(forma) {
                    conjunto.insert(id as u32);
                }
            }
            for (&(id, _), forma) in &self.id_morph_form {
                if Self::forma_com_digito(forma) {
                    conjunto.insert(id);
                }
            }
            self.coerencia_lex_com_digito = Some(conjunto);
        }
        self.coerencia_lex_com_digito
            .as_ref()
            .is_some_and(|c| c.contains(&lex))
    }

    /// Escolha pontuada da Ordem 7 sobre a distribuição clause do
    /// passo. Determinística, sem RNG. Devolve também se a escolha
    /// foi lexema do prompt com bônus aplicado.
    fn coerencia_escolha(
        &mut self,
        dist: &HashMap<u32, f32>,
        out: &[Token7],
        seed_len: usize,
    ) -> Option<(u32, bool)> {
        let gerados: Vec<u32> = out.iter().skip(seed_len).map(|t| t.lex).collect();
        let ultimos = |n: usize| -> &[u32] {
            let ini = gerados.len().saturating_sub(n);
            &gerados[ini..]
        };
        let portao = self.coerencia_portao_numero && !self.coerencia_prompt_tem_numero;
        let portao_digito = self.portao_digito_ativo();
        // Pré-computa bloqueados do suporte para não emprestar self no laço.
        let bloqueados: HashSet<u32> = if portao_digito {
            dist.keys().copied().filter(|&lex| self.lex_com_digito(lex)).collect()
        } else {
            HashSet::new()
        };
        let mut melhor: Option<(f64, u32, bool)> = None;
        for (&lex, &prob) in dist {
            if lex == 0 || !(prob > 0.0) {
                continue;
            }
            if portao && self.lex_numerico(lex) {
                continue;
            }
            if bloqueados.contains(&lex) {
                continue;
            }
            let mut score = (prob as f64).ln();
            if self.coerencia_reranqueio {
                if ultimos(6).contains(&lex) {
                    score -= 3.0;
                } else if ultimos(20).contains(&lex) {
                    score -= 1.5;
                }
            }
            let mut bonus = false;
            if self.coerencia_reranqueio
                && self.coerencia_entidades
                && self.coerencia_prompt_lex.contains(&lex)
                && !ultimos(4).contains(&lex)
            {
                score += 1.0;
                bonus = true;
            }
            let troca = match melhor {
                None => true,
                Some((bs, blex, _)) => score > bs || (score == bs && lex < blex),
            };
            if troca {
                melhor = Some((score, lex, bonus));
            }
        }
        melhor.map(|(_, lex, bonus)| (lex, bonus))
    }


    /// Ordem 9: feixe curto. Top-8 da distribuição clause por
    /// log p, penalidade de repetição se feixe ligado, bônus de
    /// entidade do prompt se estado ligado, amostragem softmax
    /// temperatura 0.7 com RNG do gerador. Portão de dígito vale.
    fn coerencia_feixe_escolha(
        &mut self,
        dist: &HashMap<u32, f32>,
        out: &[Token7],
        seed_len: usize,
    ) -> Option<u32> {
        let gerados: Vec<u32> = out.iter().skip(seed_len).map(|t| t.lex).collect();
        let ultimos = |n: usize| -> &[u32] {
            let ini = gerados.len().saturating_sub(n);
            &gerados[ini..]
        };
        let portao_digito = self.portao_digito_ativo();
        let bloqueados: HashSet<u32> = if portao_digito {
            dist.keys().copied().filter(|&lex| self.lex_com_digito(lex)).collect()
        } else { HashSet::new() };
        let mut cand: Vec<(f64, u32)> = Vec::new();
        for (&lex, &prob) in dist {
            if lex == 0 || !(prob > 0.0) || bloqueados.contains(&lex) { continue; }
            let mut score = (prob as f64).ln();
            if self.coerencia_feixe_curto {
                if ultimos(6).contains(&lex) { score -= 3.0; }
                else if ultimos(20).contains(&lex) { score -= 1.5; }
            }
            if self.coerencia_estado_entidades
                && self.coerencia_prompt_lex.contains(&lex)
                && !ultimos(4).contains(&lex) {
                score += 1.5;
            }
            cand.push((score, lex));
        }
        if cand.len() > 8 {
            cand.select_nth_unstable_by(8, |a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
            cand.truncate(8);
        }
        cand.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
        if cand.is_empty() { return None; }
        let max = cand[0].0;
        let pesos: Vec<f64> = cand.iter().map(|(s, _)| ((s - max) / 0.7).exp()).collect();
        let total: f64 = pesos.iter().sum();
        let mut r = self.rng.f64() * total;
        for (i, peso) in pesos.iter().enumerate() {
            r -= peso;
            if r <= 0.0 { return Some(cand[i].1); }
        }
        Some(cand[cand.len() - 1].1)
    }


    /// Ordem 10: amostragem no suporte inteiro. Clause normalizada,
    /// mistura 0.5 clause + 0.5 fatorado quando ligada, bônus de
    /// entidade exp(1.5) fora dos últimos 4 gerados quando ligado.
    /// Portão de dígito vale. Sem truncar top-k e sem argmax.
    fn representacao_escolha(
        &mut self,
        clause_dist: &HashMap<u32, f32>,
        history: &[Token7],
        clause_depths: &[u8],
        out: &[Token7],
        seed_len: usize,
    ) -> Option<u32> {
        let mut pesos: HashMap<u32, f64> = HashMap::new();
        let soma_clause: f64 = clause_dist.values().map(|&v| v as f64).filter(|v| *v > 0.0).sum();
        if soma_clause <= 0.0 { return None; }
        let peso_clause = if self.representacao_mistura_fatorado { 0.5 } else { 1.0 };
        for (&lex, &prob) in clause_dist {
            if lex != 0 && prob > 0.0 {
                *pesos.entry(lex).or_insert(0.0) += peso_clause * prob as f64 / soma_clause;
            }
        }
        if self.representacao_mistura_fatorado && self.ensure_factored().unwrap_or(false) {
            if let Some(f) = self.factored.as_mut() {
                let dist_f = f.lex_dist(history, clause_depths);
                let soma_f: f64 = dist_f.values().map(|&v| v as f64).filter(|v| *v > 0.0).sum();
                if soma_f > 0.0 {
                    for (&lex, &prob) in &dist_f {
                        if lex != 0 && prob > 0.0 {
                            *pesos.entry(lex).or_insert(0.0) += 0.5 * prob as f64 / soma_f;
                        }
                    }
                }
            }
        }
        let gerados: Vec<u32> = out.iter().skip(seed_len).map(|t| t.lex).collect();
        let ultimos4 = &gerados[gerados.len().saturating_sub(4)..];
        let portao_digito = self.portao_digito_ativo();
        let bloqueados: HashSet<u32> = if portao_digito {
            pesos.keys().copied().filter(|&lex| self.lex_com_digito(lex)).collect()
        } else { HashSet::new() };
        let mut cand: Vec<(u32, f64)> = pesos.into_iter()
            .filter(|(lex, peso)| *peso > 0.0 && !bloqueados.contains(lex))
            .map(|(lex, peso)| {
                let bonus = if self.representacao_entidade_inteira
                    && self.coerencia_prompt_lex.contains(&lex)
                    && !ultimos4.contains(&lex) { 1.5f64.exp() } else { 1.0 };
                (lex, peso * bonus)
            }).collect();
        cand.sort_unstable_by_key(|&(lex, _)| lex);
        let total: f64 = cand.iter().map(|&(_, peso)| peso).sum();
        if total <= 0.0 || cand.is_empty() { return None; }
        let mut r = self.rng.f64() * total;
        for &(lex, peso) in &cand {
            r -= peso;
            if r <= 0.0 { return Some(lex); }
        }
        cand.last().map(|&(lex, _)| lex)
    }

    /// Geração usando SNN + coesão semântica
    pub fn generate_with_snn(&mut self, seed: &[Token7], max_len: usize) -> Vec<Token7> {
        if self.snn.is_none() {
            return self.generate(seed, max_len);
        }

        let seed = self.enriquecer_seed(seed);
        let seed_len = seed.len();
        let mut out = seed.clone();

        // Inicializar tópico
        for t in seed {
            if let Some(&g) = self.graph.get(&t.lex) {
                self.update_topic(g);
            }
        }

        for _ in 0..max_len {
            let syn_history = if out.len() >= 2 { assign_dependencies(&out) } else { out.clone() };
            let clause_depths = Self::compute_clause_depths(&syn_history);
            let temp = self.temperatura_coesao();

            // 1. CUBO prediz lex_id. A distribuição crua é montada uma vez:
            // amostrar dela preserva RNG e fronteiras; normalizar depois
            // produz o mesmo p_ctx do segundo dist_raw antigo.
            let (graph, alpha) = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
                (Some(&self.graph), self.graph_alpha)
            } else {
                (None, 0.0)
            };
            let clause_dist = self.hier.clause.dist_raw(&syn_history, &clause_depths, graph, alpha);
            let cubo_lex = self.hier.clause.sample_from_dist(
                &clause_dist,
                self.temperatura_cubo(),
                self.explore_cubo_efetivo(),
                &mut self.rng,
            );
            self.registrar_diagnostico_clausula(&syn_history, &clause_depths, Some(cubo_lex));

            if cubo_lex == 0 { break; }

            // 2. Refinar morph/style
            let refined = self.refine_token(&out, cubo_lex);

            // 3. SNN prediz classe MODOS (recorrente: membrana persiste)
            let snn_class = self.snn_sample_recurrent(refined.morph, refined.syn_func, refined.style, cubo_lex) as u8;

            // 4. Amostragem coesa (T3 + GRAPH). Com `AMADEUS_SNN_CTX=w`
            // (0 < w ≤ 1), o produto de especialistas inclui a distribuição
            // do CUBO para o contexto, em vez de descartá-la no passo 5.
            let ctx_weight: f64 = if self.snn_ctx_weight > 0.0 {
                self.snn_ctx_weight
            } else {
                std::env::var("AMADEUS_SNN_CTX")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0.0)
            };
            // Ordem 7: escolha pontuada calculada sobre a distribuição
            // clause do passo, antes de ela ser consumida pelo contexto.
            // A amostragem atual roda igual e consome o mesmo RNG; a
            // intervenção só substitui o lexema final.
            let representacao_escolha = if self.representacao_clause_inteira
                || self.representacao_entidade_inteira
                || self.representacao_mistura_fatorado
            {
                self.representacao_escolha(&clause_dist, &syn_history, &clause_depths, &out, seed_len)
            } else { None };
            let feixe_escolha = if self.coerencia_feixe_curto || self.coerencia_estado_entidades {
                self.coerencia_feixe_escolha(&clause_dist, &out, seed_len)
            } else { None };
            let coerencia_escolha = if self.coerencia_reranqueio
                || (self.coerencia_portao_numero && !self.coerencia_prompt_tem_numero)
                || self.portao_digito_ativo()
            {
                self.coerencia_escolha(&clause_dist, &out, seed_len)
            } else {
                None
            };
            let cohesive_lex = if let Some((p_ctx, w)) =
                self.snn_context_dist(&syn_history, &clause_depths, ctx_weight, clause_dist)
            {
                self.sample_cohesive_ctx(
                    refined.morph, refined.syn_func, refined.style,
                    snn_class, temp, &p_ctx, w,
                )
            } else {
                self.sample_cohesive(
                    refined.morph, refined.syn_func, refined.style,
                    snn_class, temp,
                )
            };

            // 5. Se SNN confirma classe, usar coesa; senão, fallback
            let final_lex = if cohesive_lex != 0 {
                cohesive_lex
            } else {
                // Fallback: grammar morfológica
                self.sample_lex_full(refined.morph, refined.syn_func, refined.style, refined.morph_class(), cubo_lex)
            };
            let mut final_lex = self.restringir_lex(&syn_history, final_lex);
            if let Some(escolha) = representacao_escolha {
                if self.coerencia_prompt_lex.contains(&escolha) {
                    self.coerencia_entidades_escolhidas += 1;
                }
                final_lex = escolha;
                self.coerencia_reranqueios += 1;
            } else if let Some(escolha) = feixe_escolha {
                if self.coerencia_estado_entidades && self.coerencia_prompt_lex.contains(&escolha) {
                    self.coerencia_entidades_escolhidas += 1;
                }
                final_lex = escolha;
                self.coerencia_reranqueios += 1;
            } else if self.coerencia_reranqueio {
                if let Some((escolha, bonus)) = coerencia_escolha {
                    final_lex = escolha;
                    self.coerencia_reranqueios += 1;
                    if bonus {
                        self.coerencia_entidades_escolhidas += 1;
                    }
                }
            } else if (self.coerencia_portao_numero
                && !self.coerencia_prompt_tem_numero
                && self.lex_numerico(final_lex))
                || (self.portao_digito_ativo() && self.lex_com_digito(final_lex))
            {
                if let Some((escolha, _)) = coerencia_escolha {
                    final_lex = escolha;
                    self.coerencia_numeros_bloqueados += 1;
                }
            }

            self.snn_passos += 1;
            if final_lex == cubo_lex {
                self.snn_mantidos += 1;
            }
            let final_token = self.token_completo(final_lex, &refined);
            out.push(final_token);

            // 6. Atualizar tópico
            if let Some(&g) = self.graph.get(&final_lex) {
                self.update_topic(g);
            }
        }

        out
    }

    // ─── Reforço ───

    pub fn reinforce(&mut self, tokens: &[Token7], delta: f32) {
        let depths = Self::compute_clause_depths(tokens);
        self.hier.clause.reinforce(tokens, &depths, delta);
        for i in 1..tokens.len() {
            let t = &tokens[i];
            let prev = &tokens[i-1];

            let t3key = (t.morph, t.syn_func, t.style);
            if let Some(map) = self.lexicon.get_mut(&t3key) {
                if let Some(c) = map.get_mut(&t.lex) { *c = (*c + delta).max(0.01); }
            }
            let cls = t.morph_class();
            let css = (cls, t.syn_func, t.style);
            if let Some(map) = self.lexicon_cls_syn_style.get_mut(&css) {
                if let Some(c) = map.get_mut(&t.lex) { *c = (*c + delta).max(0.01); }
            }
            let cs = (cls, t.syn_func);
            if let Some(map) = self.lexicon_cls_syn.get_mut(&cs) {
                if let Some(c) = map.get_mut(&t.lex) { *c = (*c + delta).max(0.01); }
            }
            let cst = (cls, t.style);
            if let Some(map) = self.lexicon_cls_style.get_mut(&cst) {
                if let Some(c) = map.get_mut(&t.lex) { *c = (*c + delta).max(0.01); }
            }
            if let Some(map) = self.lexicon_class.get_mut(&cls) {
                if let Some(c) = map.get_mut(&t.lex) { *c = (*c + delta).max(0.01); }
            }

            let head_idx = (i as i16 + t.syn_off) as usize;
            if head_idx < tokens.len() && head_idx != i {
                let head = &tokens[head_idx];
                let t2key = (head.morph, head.style, cls);
                if let Some(map) = self.agreement.get_mut(&t2key) {
                    if let Some(c) = map.get_mut(&(t.morph, t.style)) { *c = (*c + delta).max(0.01); }
                }
            }
            let t2key_seq = (prev.morph, prev.style, cls);
            if let Some(map) = self.agreement.get_mut(&t2key_seq) {
                if let Some(c) = map.get_mut(&(t.morph, t.style)) { *c = (*c + delta).max(0.01); }
            }
        }
    }

    // ─── Save / Load ───

    pub fn save(&self, path: &str) -> std::io::Result<()> {
        let mut data = Vec::new();
        data.extend_from_slice(&BIN_FORMAT_VERSION.to_le_bytes());
        data.extend_from_slice(&(self.syntax_order as u32).to_le_bytes());
        data.extend_from_slice(&self.temperature.to_le_bytes());
        data.extend_from_slice(&self.exploration_rate.to_le_bytes());

        // Hipercubo hierárquico
        self.hier.save(&mut data);

        // T2
        Self::save_t2(&mut data, &self.agreement, &self.agreement_totals);
        Self::save_t2_class(&mut data, &self.agreement_class, &self.agreement_class_totals);
        Self::save_t2(&mut data, &self.agreement_gparent, &self.agreement_gparent_totals);

        // T3
        Self::save_t3(&mut data, &self.lexicon, &self.lexicon_totals);
        Self::save_t3_css(&mut data, &self.lexicon_cls_syn_style, &self.lexicon_cls_syn_style_totals);
        Self::save_t3_cs(&mut data, &self.lexicon_cls_syn, &self.lexicon_cls_syn_totals);
        Self::save_t3_cst(&mut data, &self.lexicon_cls_style, &self.lexicon_cls_style_totals);
        Self::save_lex_class(&mut data, &self.lexicon_class, &self.lexicon_class_totals);

        // lex_to_class
        Self::save_lex_map_u32_u8(&mut data, &self.lex_to_class);

        // graph
        Self::save_lex_map_u32_u32(&mut data, &self.graph);
        data.extend_from_slice(&self.graph_alpha.to_le_bytes());

        fs::write(path, &data)
    }

    pub fn load(&mut self, path: &str) -> std::io::Result<()> {
        let data = fs::read(path)?;
        let mut off = 0;

        let version = u32::from_le_bytes(data[off..off+4].try_into().unwrap());
        off += 4;
        if version != BIN_FORMAT_VERSION {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,
                format!("formato {} incompatível (esperado {})", version, BIN_FORMAT_VERSION)));
        }

        self.syntax_order = u32::from_le_bytes(data[off..off+4].try_into().unwrap()) as usize;
        off += 4;
        self.temperature = f32::from_le_bytes(data[off..off+4].try_into().unwrap());
        off += 4;
        self.exploration_rate = f32::from_le_bytes(data[off..off+4].try_into().unwrap());
        off += 4;

        self.hier.load(&data, &mut off);

        Self::load_t2(&data, &mut off, &mut self.agreement, &mut self.agreement_totals);
        Self::load_t2_class(&data, &mut off, &mut self.agreement_class, &mut self.agreement_class_totals);
        Self::load_t2(&data, &mut off, &mut self.agreement_gparent, &mut self.agreement_gparent_totals);

        Self::load_t3(&data, &mut off, &mut self.lexicon, &mut self.lexicon_totals);
        Self::load_t3_css(&data, &mut off, &mut self.lexicon_cls_syn_style, &mut self.lexicon_cls_syn_style_totals);
        Self::load_t3_cs(&data, &mut off, &mut self.lexicon_cls_syn, &mut self.lexicon_cls_syn_totals);
        Self::load_t3_cst(&data, &mut off, &mut self.lexicon_cls_style, &mut self.lexicon_cls_style_totals);
        Self::load_lex_class(&data, &mut off, &mut self.lexicon_class, &mut self.lexicon_class_totals);

        // lex_to_class
        Self::load_lex_map_u32_u8(&data, &mut off, &mut self.lex_to_class);

        // graph
        Self::load_lex_map_u32_u32(&data, &mut off, &mut self.graph);
        if off + 4 <= data.len() {
            self.graph_alpha = f32::from_le_bytes(data[off..off+4].try_into().unwrap_or([0;4]));
            off += 4;
        }

        Ok(())
    }

    // ─── Serializers ───

    fn save_t2(data: &mut Vec<u8>, map: &HashMap<(u16, u16, u8), HashMap<(u16, u16), f32>>, totals: &HashMap<(u16, u16, u8), f32>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&(m1, s1, c), nexts) in map {
            data.extend_from_slice(&m1.to_le_bytes());
            data.extend_from_slice(&s1.to_le_bytes());
            data.push(c);
            data.extend_from_slice(&totals.get(&(m1, s1, c)).copied().unwrap_or(0.0).to_le_bytes());
            let n = nexts.len() as u32;
            data.extend_from_slice(&n.to_le_bytes());
            for (&(m2, s2), &v) in nexts {
                data.extend_from_slice(&m2.to_le_bytes());
                data.extend_from_slice(&s2.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    fn load_t2(data: &[u8], off: &mut usize, map: &mut HashMap<(u16, u16, u8), HashMap<(u16, u16), f32>>, totals: &mut HashMap<(u16, u16, u8), f32>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let m1 = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
            let s1 = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
            let c = data[*off]; *off += 1;
            let total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let n_next = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
            *off += 4;
            let mut nexts = HashMap::with_capacity(n_next);
            for _ in 0..n_next {
                let m2 = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
                let s2 = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
                let v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                nexts.insert((m2, s2), v);
            }
            totals.insert((m1, s1, c), total);
            map.insert((m1, s1, c), nexts);
        }
    }

    fn save_t2_class(data: &mut Vec<u8>, map: &HashMap<u8, HashMap<(u16, u16), f32>>, totals: &HashMap<u8, f32>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&c, nexts) in map {
            data.push(c);
            data.extend_from_slice(&totals.get(&c).copied().unwrap_or(0.0).to_le_bytes());
            let n = nexts.len() as u32;
            data.extend_from_slice(&n.to_le_bytes());
            for (&(m2, s2), &v) in nexts {
                data.extend_from_slice(&m2.to_le_bytes());
                data.extend_from_slice(&s2.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    fn load_t2_class(data: &[u8], off: &mut usize, map: &mut HashMap<u8, HashMap<(u16, u16), f32>>, totals: &mut HashMap<u8, f32>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let c = data[*off]; *off += 1;
            let total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let n_next = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
            *off += 4;
            let mut nexts = HashMap::with_capacity(n_next);
            for _ in 0..n_next {
                let m2 = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
                let s2 = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
                let v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                nexts.insert((m2, s2), v);
            }
            totals.insert(c, total);
            map.insert(c, nexts);
        }
    }

    fn save_t3(data: &mut Vec<u8>, map: &HashMap<(u16, u8, u16), HashMap<u32, f32>>, totals: &HashMap<(u16, u8, u16), f32>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&(m, sf, st), nexts) in map {
            data.extend_from_slice(&m.to_le_bytes());
            data.push(sf);
            data.extend_from_slice(&st.to_le_bytes());
            data.extend_from_slice(&totals.get(&(m, sf, st)).copied().unwrap_or(0.0).to_le_bytes());
            let n = nexts.len() as u32;
            data.extend_from_slice(&n.to_le_bytes());
            for (&id, &v) in nexts {
                data.extend_from_slice(&id.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    fn load_t3(data: &[u8], off: &mut usize, map: &mut HashMap<(u16, u8, u16), HashMap<u32, f32>>, totals: &mut HashMap<(u16, u8, u16), f32>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let m = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
            let sf = data[*off]; *off += 1;
            let st = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
            let total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let n_next = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
            *off += 4;
            let mut nexts = HashMap::with_capacity(n_next);
            for _ in 0..n_next {
                let id = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                let v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                nexts.insert(id, v);
            }
            totals.insert((m, sf, st), total);
            map.insert((m, sf, st), nexts);
        }
    }

    fn save_t3_css(data: &mut Vec<u8>, map: &HashMap<(u8, u8, u16), HashMap<u32, f32>>, totals: &HashMap<(u8, u8, u16), f32>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&(c, sf, st), nexts) in map {
            data.push(c); data.push(sf);
            data.extend_from_slice(&st.to_le_bytes());
            data.extend_from_slice(&totals.get(&(c, sf, st)).copied().unwrap_or(0.0).to_le_bytes());
            let n = nexts.len() as u32;
            data.extend_from_slice(&n.to_le_bytes());
            for (&id, &v) in nexts {
                data.extend_from_slice(&id.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    fn load_t3_css(data: &[u8], off: &mut usize, map: &mut HashMap<(u8, u8, u16), HashMap<u32, f32>>, totals: &mut HashMap<(u8, u8, u16), f32>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let c = data[*off]; *off += 1;
            let sf = data[*off]; *off += 1;
            let st = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
            let total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let n_next = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
            *off += 4;
            let mut nexts = HashMap::with_capacity(n_next);
            for _ in 0..n_next {
                let id = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                let v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                nexts.insert(id, v);
            }
            totals.insert((c, sf, st), total);
            map.insert((c, sf, st), nexts);
        }
    }

    fn save_t3_cs(data: &mut Vec<u8>, map: &HashMap<(u8, u8), HashMap<u32, f32>>, totals: &HashMap<(u8, u8), f32>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&(c, sf), nexts) in map {
            data.push(c); data.push(sf);
            data.extend_from_slice(&totals.get(&(c, sf)).copied().unwrap_or(0.0).to_le_bytes());
            let n = nexts.len() as u32;
            data.extend_from_slice(&n.to_le_bytes());
            for (&id, &v) in nexts {
                data.extend_from_slice(&id.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    fn load_t3_cs(data: &[u8], off: &mut usize, map: &mut HashMap<(u8, u8), HashMap<u32, f32>>, totals: &mut HashMap<(u8, u8), f32>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let c = data[*off]; *off += 1;
            let sf = data[*off]; *off += 1;
            let total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let n_next = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
            *off += 4;
            let mut nexts = HashMap::with_capacity(n_next);
            for _ in 0..n_next {
                let id = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                let v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                nexts.insert(id, v);
            }
            totals.insert((c, sf), total);
            map.insert((c, sf), nexts);
        }
    }

    fn save_t3_cst(data: &mut Vec<u8>, map: &HashMap<(u8, u16), HashMap<u32, f32>>, totals: &HashMap<(u8, u16), f32>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&(c, st), nexts) in map {
            data.push(c);
            data.extend_from_slice(&st.to_le_bytes());
            data.extend_from_slice(&totals.get(&(c, st)).copied().unwrap_or(0.0).to_le_bytes());
            let n = nexts.len() as u32;
            data.extend_from_slice(&n.to_le_bytes());
            for (&id, &v) in nexts {
                data.extend_from_slice(&id.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    fn load_t3_cst(data: &[u8], off: &mut usize, map: &mut HashMap<(u8, u16), HashMap<u32, f32>>, totals: &mut HashMap<(u8, u16), f32>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let c = data[*off]; *off += 1;
            let st = u16::from_le_bytes(data[*off..*off+2].try_into().unwrap()); *off += 2;
            let total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let n_next = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
            *off += 4;
            let mut nexts = HashMap::with_capacity(n_next);
            for _ in 0..n_next {
                let id = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                let v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                nexts.insert(id, v);
            }
            totals.insert((c, st), total);
            map.insert((c, st), nexts);
        }
    }

    fn save_lex_map_u32_u8(data: &mut Vec<u8>, map: &HashMap<u32, u8>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&k, &v) in map {
            data.extend_from_slice(&k.to_le_bytes());
            data.push(v);
        }
    }

    fn load_lex_map_u32_u8(data: &[u8], off: &mut usize, map: &mut HashMap<u32, u8>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let k = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let v = data[*off]; *off += 1;
            map.insert(k, v);
        }
    }

    fn save_lex_map_u32_u32(data: &mut Vec<u8>, map: &HashMap<u32, u32>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&k, &v) in map {
            data.extend_from_slice(&k.to_le_bytes());
            data.extend_from_slice(&v.to_le_bytes());
        }
    }

    fn load_lex_map_u32_u32(data: &[u8], off: &mut usize, map: &mut HashMap<u32, u32>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let k = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let v = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            map.insert(k, v);
        }
    }

    fn save_lex_class(data: &mut Vec<u8>, map: &HashMap<u8, HashMap<u32, f32>>, totals: &HashMap<u8, f32>) {
        data.extend_from_slice(&(map.len() as u32).to_le_bytes());
        for (&c, nexts) in map {
            data.push(c);
            data.extend_from_slice(&totals.get(&c).copied().unwrap_or(0.0).to_le_bytes());
            let n = nexts.len() as u32;
            data.extend_from_slice(&n.to_le_bytes());
            for (&id, &v) in nexts {
                data.extend_from_slice(&id.to_le_bytes());
                data.extend_from_slice(&v.to_le_bytes());
            }
        }
    }

    fn load_lex_class(data: &[u8], off: &mut usize, map: &mut HashMap<u8, HashMap<u32, f32>>, totals: &mut HashMap<u8, f32>) {
        let n = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
        *off += 4;
        for _ in 0..n {
            let c = data[*off]; *off += 1;
            let total = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
            let n_next = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()) as usize;
            *off += 4;
            let mut nexts = HashMap::with_capacity(n_next);
            for _ in 0..n_next {
                let id = u32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                let v = f32::from_le_bytes(data[*off..*off+4].try_into().unwrap()); *off += 4;
                nexts.insert(id, v);
            }
            totals.insert(c, total);
            map.insert(c, nexts);
        }
    }

    // ═══════════════════════════════════════════════════════
    // GGUF Export / Import
    // ═══════════════════════════════════════════════════════

    /// Export grammar to GGUF format. Tensors use F32 for portability.
    ///
    /// A escrita é sequencial: primeiro um plano com nome, tamanho exato e
    /// shape de cada seção, depois a serialização direta em um temporário no
    /// mesmo diretório, com verificação de bytes por seção, sync e rename
    /// atômico. Nenhum blob de seção é montado em RAM. Grava formato v6,
    /// em que os shapes de `lexicon.forms`, `lexicon.roots` e
    /// `t2.class.data` descrevem os bytes gravados. Arquivos v5 são lidos
    /// pelo `load_gguf` com a semântica antiga.
    pub fn save_gguf(&self, path: &str, compiler_lexicon: &HashMap<String, (u32, u16, u8, u16)>, compiler_roots: &[String]) -> std::io::Result<()> {
        use crate::quant::gguf::{GgufWriter, GgufKv, GgufValue, GgufTensorInfo};
        use crate::quant::QuantType;

        let syntax_order = u32::try_from(self.syntax_order).map_err(|_| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "syntax_order excede u32")
        })?;

        // Formas em ordem de id, separadas por \n. Sem isto o tensor
        // `lexicon.forms` só carregava campos numéricos e o modelo salvo não
        // podia ser decodificado: não havia forma de saber qual palavra
        // corresponde a cada lexema.
        //
        // Fase 1 + re-treino: `forms` por id ainda perde formas do mesmo
        // id (última vence, HashMap arbitrário) — daí `o/um` fora do
        // `lex_forms` mesmo após o fix do mapa completo. O mapa completo
        // vai em `amadeus.lexicon.all` (forma\tid\tmorph), ordenado por
        // (id, forma). Para `lex_forms` (1 forma/id) ser determinístico e
        // cobrir palavras-base, escolhe a **forma canônica**: mais curta,
        // desempate alfabético. Ex.: id de {o, os} → "o"; {um, uma} → "um".
        let mut forms_by_id: HashMap<u32, Vec<&String>> = HashMap::new();
        for (form, &(id, _, _, _)) in compiler_lexicon {
            forms_by_id.entry(id).or_default().push(form);
        }
        let max_id = forms_by_id.keys().copied().max().unwrap_or(0) as usize;
        let n_forms = max_id.checked_add(1).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidData, "id de lexema grande demais")
        })?;
        // Um id esparso absurdo pediria um vetor de formas inviável. O erro
        // controlado substitui a falha de alocação do comportamento antigo.
        if n_forms.checked_mul(std::mem::size_of::<String>()).is_none_or(|bytes| bytes > (1usize << 31)) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "id de lexema esparso demais para o vetor de formas",
            ));
        }
        let mut forms: Vec<String> = vec![String::new(); n_forms];
        for (&id, cands) in &forms_by_id {
            let mut best = cands[0];
            for &c in &cands[1..] {
                if c.len() < best.len() || (c.len() == best.len() && *c < *best) {
                    best = c;
                }
            }
            forms[id as usize] = best.clone();
        }
        drop(forms_by_id);
        let mut all_entries: Vec<(&String, u32, u16)> = compiler_lexicon.iter()
            .map(|(f, &(id, morph, _, _))| (f, id, morph))
            .collect();
        all_entries.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(b.0)));
        let forms_all: String = all_entries.iter()
            .map(|(f, id, morph)| format!("{}\t{}\t{}", f.replace(['\t', '\n'], " "), id, morph))
            .collect::<Vec<_>>().join("\n");
        drop(all_entries);

        // Plano das seções, na ordem histórica do arquivo. O tamanho é o
        // número exato de bytes gravados e o shape da v6 descreve esse
        // tamanho: numel vezes 4 bytes é o tamanho da seção.
        let mut plan: Vec<SectionPlan> = Vec::with_capacity(24);
        let mut push_plan = |name: &'static str, kind: SectionKind, size: u64, shape: Vec<u64>| {
            plan.push(SectionPlan { name, kind, size, shape, offset: 0 });
        };

        // lexicon.forms v6: registro de 32 bytes, shape [n, 8]. Na v5 o
        // registro tinha 30 bytes e o mesmo shape prometia 32 por entrada.
        push_plan(
            "lexicon.forms",
            SectionKind::LexiconForms,
            Self::checked_size(compiler_lexicon.len() as u64, 32, "lexicon.forms")?,
            vec![compiler_lexicon.len() as u64, 8],
        );
        // lexicon.roots v6: shape conta todas as raízes gravadas, inclusive
        // as vazias, que vão como id 0. Na v5 o shape contava só as não
        // vazias e truncava a leitura pelo shape.
        push_plan(
            "lexicon.roots",
            SectionKind::LexiconRoots,
            Self::checked_size(compiler_roots.len() as u64, 4, "lexicon.roots")?,
            vec![compiler_roots.len() as u64],
        );
        push_plan(
            "graph.data",
            SectionKind::Graph,
            Self::checked_size(self.graph.len() as u64, 8, "graph.data")?,
            vec![self.graph.len() as u64, 2],
        );
        push_plan(
            "lex_to_class.data",
            SectionKind::LexToClass,
            Self::checked_size(self.lex_to_class.len() as u64, 8, "lex_to_class.data")?,
            vec![self.lex_to_class.len() as u64, 2],
        );

        // T2/T3: shape genérico por colunas, com colunas iguais aos campos
        // de 4 bytes do registro. Em t2.class.data o registro tem 16 bytes
        // e 4 campos. A v5 usava 5 colunas e o leitor, que dimensiona a
        // seção pelo shape, perdia o último registro quando a contagem de
        // registros não era múltipla de 5.
        let t2_head_size = Self::flat_size(Self::nested_records(&self.agreement)?, 24, "t2.head.data")?;
        push_plan("t2.head.data", SectionKind::T2Head, t2_head_size, Self::shape_for_size(t2_head_size, 6));
        let t2_gparent_size = Self::flat_size(Self::nested_records(&self.agreement_gparent)?, 24, "t2.gparent.data")?;
        push_plan("t2.gparent.data", SectionKind::T2Gparent, t2_gparent_size, Self::shape_for_size(t2_gparent_size, 6));
        let t2_class_size = Self::flat_size(Self::nested_records(&self.agreement_class)?, 16, "t2.class.data")?;
        push_plan("t2.class.data", SectionKind::T2Class, t2_class_size, Self::shape_for_size(t2_class_size, 4));
        let t3_exact_size = Self::flat_size(Self::nested_records(&self.lexicon)?, 20, "t3.exact.data")?;
        push_plan("t3.exact.data", SectionKind::T3Exact, t3_exact_size, Self::shape_for_size(t3_exact_size, 5));
        let t3_css_size = Self::flat_size(Self::nested_records(&self.lexicon_cls_syn_style)?, 20, "t3.css.data")?;
        push_plan("t3.css.data", SectionKind::T3Css, t3_css_size, Self::shape_for_size(t3_css_size, 5));
        let t3_cs_size = Self::flat_size(Self::nested_records(&self.lexicon_cls_syn)?, 16, "t3.cs.data")?;
        push_plan("t3.cs.data", SectionKind::T3Cs, t3_cs_size, Self::shape_for_size(t3_cs_size, 4));
        let t3_cst_size = Self::flat_size(Self::nested_records(&self.lexicon_cls_style)?, 16, "t3.cst.data")?;
        push_plan("t3.cst.data", SectionKind::T3Cst, t3_cst_size, Self::shape_for_size(t3_cst_size, 4));
        let t3_class_size = Self::flat_size(Self::nested_records(&self.lexicon_class)?, 12, "t3.class.data")?;
        push_plan("t3.class.data", SectionKind::T3Class, t3_class_size, Self::shape_for_size(t3_class_size, 3));

        // CUBO hierárquico.
        for (name, kind, cube) in [
            ("cubo.clause.blob", SectionKind::CuboClause, &self.hier.clause),
            ("cubo.sentence.blob", SectionKind::CuboSentence, &self.hier.sentence),
            ("cubo.paragraph.blob", SectionKind::CuboParagraph, &self.hier.paragraph),
            ("cubo.text.blob", SectionKind::CuboText, &self.hier.text),
        ] {
            let size = Self::cubo_blob_size(cube)?;
            push_plan(name, kind, size, Self::shape_for_size(size, 1));
        }

        // Fatorado materializado serializa as visões. Fatorado pendente copia
        // os bytes crus do mmap, com o shape original, sem materializar.
        // Visão ausente no pendente grava o blob de uma visão vazia, para as
        // três seções continuarem existindo.
        const FACTORED_NAMES: [&str; 3] = ["factored.lex.blob", "factored.cls.blob", "factored.mix.blob"];
        const FACTORED_ORDERS: [usize; 3] = [4, 9, 4];
        if let Some(f) = self.factored.as_ref() {
            if f.views.len() < 3 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "fatorado materializado com menos de três visões",
                ));
            }
            for index in 0..3 {
                let size = Self::cubo_blob_size(&f.views[index])?;
                push_plan(FACTORED_NAMES[index], SectionKind::FactoredView(index), size, Self::shape_for_size(size, 1));
            }
        } else if let Some(deferred) = self.factored_deferred.as_ref() {
            for index in 0..3 {
                match &deferred.views[index] {
                    Some(blob) => {
                        if blob.range.start > blob.range.end || blob.range.end > deferred.mmap.len() {
                            return Err(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!("faixa da visão fatorada {} fora do arquivo mapeado", FACTORED_NAMES[index]),
                            ));
                        }
                        let size = (blob.range.end - blob.range.start) as u64;
                        push_plan(FACTORED_NAMES[index], SectionKind::DeferredView(index), size, blob.shape.clone());
                    }
                    None => {
                        let size = Self::empty_cubo_blob_size(FACTORED_ORDERS[index]);
                        push_plan(FACTORED_NAMES[index], SectionKind::EmptyFactoredView(index), size, Self::shape_for_size(size, 1));
                    }
                }
            }
        }

        // SNN: tamanho somado das linhas, shape pelas contagens de neurônios,
        // como no formato atual.
        if let Some(snn) = self.snn.as_ref() {
            let ih_values = Self::row_values(&snn.synapses_ih)?;
            let ih_size = Self::checked_size(ih_values, 4, "snn.synapses_ih")?;
            push_plan(
                "snn.synapses_ih",
                SectionKind::SnnIh,
                ih_size,
                vec![snn.input_neurons.len() as u64, snn.hidden_neurons.len() as u64],
            );
            let ho_values = Self::row_values(&snn.synapses_ho)?;
            let ho_size = Self::checked_size(ho_values, 4, "snn.synapses_ho")?;
            push_plan(
                "snn.synapses_ho",
                SectionKind::SnnHo,
                ho_size,
                vec![snn.hidden_neurons.len() as u64, snn.output_neurons.len() as u64],
            );
            let labels_size = Self::checked_size(snn.output_labels.len() as u64, 4, "snn.output_labels")?;
            push_plan(
                "snn.output_labels",
                SectionKind::SnnLabels,
                labels_size,
                vec![snn.output_neurons.len() as u64],
            );
        }

        // Deslocamentos alinhados a 4 bytes dentro da área de dados.
        let mut data_off: u64 = 0;
        for section in &mut plan {
            data_off = data_off
                .checked_add(3)
                .map(|v| v & !3)
                .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "deslocamento de seção excede u64"))?;
            section.offset = data_off;
            data_off = data_off.checked_add(section.size).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::InvalidData, "tamanho total das seções excede u64")
            })?;
        }

        let kv = vec![
            GgufKv { key: "general.architecture".into(), value: GgufValue::String("amadeus".into()) },
            GgufKv { key: "amadeus.format_version".into(), value: GgufValue::U32(GGUF_FORMAT_VERSION) },
            GgufKv { key: "amadeus.syntax_order".into(), value: GgufValue::U32(syntax_order) },
            GgufKv { key: "amadeus.temperature".into(), value: GgufValue::F32(self.temperature) },
            GgufKv { key: "amadeus.exploration_rate".into(), value: GgufValue::F32(self.exploration_rate) },
            GgufKv { key: "amadeus.graph_alpha".into(), value: GgufValue::F32(self.graph_alpha) },
            GgufKv { key: "amadeus.dim_mask".into(), value: GgufValue::U32(self.hier.clause.dim_mask) },
            GgufKv { key: "amadeus.lexicon.forms".into(), value: GgufValue::String(forms.join("\n")) },
            GgufKv { key: "amadeus.lexicon.all".into(), value: GgufValue::String(forms_all) },
        ];
        let tensor_infos: Vec<GgufTensorInfo> = plan
            .iter()
            .map(|section| GgufTensorInfo {
                name: section.name.to_string(),
                n_dims: section.shape.len() as u32,
                shape: section.shape.clone(),
                quant_type: QuantType::F32,
                offset: section.offset,
            })
            .collect();
        let mut header_writer = GgufWriter::new();
        header_writer.write_header(3, plan.len() as u64, kv.len() as u64, &kv, &tensor_infos);
        let header = header_writer.finish();
        drop(kv);
        drop(tensor_infos);

        // Escrita atômica: temporário no mesmo diretório do destino real
        // (symlink preservado), permissões do arquivo anterior mantidas,
        // sync do arquivo, rename e sync do diretório.
        let destination = resolve_save_destination(std::path::Path::new(path));
        let file_name = destination.file_name().ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::InvalidInput, "caminho de destino sem nome de arquivo")
        })?.to_os_string();
        let parent = match destination.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => std::path::PathBuf::from("."),
        };
        let previous_permissions = fs::metadata(&destination).ok().map(|m| m.permissions());
        let (temp_path, temp_file) = create_temp_file(&parent, &file_name)?;
        let mut guard = TempFileGuard { path: Some(temp_path.clone()) };
        if let Some(permissions) = previous_permissions {
            temp_file.set_permissions(permissions)?;
        }

        let buffered = std::io::BufWriter::with_capacity(1 << 20, temp_file);
        let mut writer = StreamWriter::new(buffered);
        writer.write_bytes(&header)?;
        drop(header);

        let mut cur: u64 = 0;
        for section in &plan {
            let aligned = (cur + 3) & !3;
            if aligned != section.offset {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("deslocamento planejado diverge na seção {}", section.name),
                ));
            }
            if aligned > cur {
                writer.write_bytes(&[0u8; 3][..(aligned - cur) as usize])?;
                cur = aligned;
            }
            let before = writer.written();
            self.write_section(&mut writer, section.kind, compiler_lexicon, compiler_roots)?;
            writer.flush_scratch()?;
            let written = writer.written() - before;
            if written != section.size {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "seção {} gravou {} bytes, plano previa {}",
                        section.name, written, section.size
                    ),
                ));
            }
            cur += section.size;
        }

        let buffered = writer.into_inner()?;
        buffered.get_ref().sync_all()?;
        drop(buffered);
        fs::rename(&temp_path, &destination)?;
        guard.disarm();
        sync_parent_dir(&parent)
    }

    /// Serializa uma seção planejada direto no escritor.
    fn write_section<W: std::io::Write>(
        &self,
        writer: &mut StreamWriter<W>,
        kind: SectionKind,
        compiler_lexicon: &HashMap<String, (u32, u16, u8, u16)>,
        compiler_roots: &[String],
    ) -> std::io::Result<()> {
        match kind {
            SectionKind::LexiconForms => {
                // Registro v6 de 32 bytes: id, morph, classe e estilo como
                // u32, mais quatro u32 reservados em zero. Na v5 morph era
                // u16 e o registro tinha 30 bytes, com classe no byte 6 e
                // estilo no byte 10. O leitor principal não lê este tensor,
                // ele usa os KV de formas. Quem lê é o `dual_loader`, que
                // distingue o stride pela versão do formato.
                for &(id, morph, cls, sty) in compiler_lexicon.values() {
                    writer.stage_u32(id)?;
                    writer.stage_u32(morph as u32)?;
                    writer.stage_u32(cls as u32)?;
                    writer.stage_u32(sty as u32)?;
                    writer.stage_u32(0)?;
                    writer.stage_u32(0)?;
                    writer.stage_u32(0)?;
                    writer.stage_u32(0)?;
                }
            }
            SectionKind::LexiconRoots => {
                for root in compiler_roots {
                    let id = compiler_lexicon.get(root).map(|v| v.0).unwrap_or(0);
                    writer.stage_u32(id)?;
                }
            }
            SectionKind::Graph => {
                for (&lex_id, &sig) in &self.graph {
                    writer.stage_u32(lex_id)?;
                    writer.stage_u32(sig)?;
                }
            }
            SectionKind::LexToClass => {
                for (&lex_id, &cls) in &self.lex_to_class {
                    writer.stage_u32(lex_id)?;
                    writer.stage_u32(cls as u32)?;
                }
            }
            SectionKind::T2Head => Self::write_t2_flat(writer, &self.agreement)?,
            SectionKind::T2Gparent => Self::write_t2_flat(writer, &self.agreement_gparent)?,
            SectionKind::T2Class => Self::write_t2_class_flat(writer, &self.agreement_class)?,
            SectionKind::T3Exact => Self::write_t3_flat(writer, &self.lexicon)?,
            SectionKind::T3Css => Self::write_t3_css_flat(writer, &self.lexicon_cls_syn_style)?,
            SectionKind::T3Cs => Self::write_t3_cs_flat(writer, &self.lexicon_cls_syn)?,
            SectionKind::T3Cst => Self::write_t3_cst_flat(writer, &self.lexicon_cls_style)?,
            SectionKind::T3Class => Self::write_t3_class_flat(writer, &self.lexicon_class)?,
            SectionKind::CuboClause => Self::write_cubo_blob(writer, &self.hier.clause)?,
            SectionKind::CuboSentence => Self::write_cubo_blob(writer, &self.hier.sentence)?,
            SectionKind::CuboParagraph => Self::write_cubo_blob(writer, &self.hier.paragraph)?,
            SectionKind::CuboText => Self::write_cubo_blob(writer, &self.hier.text)?,
            SectionKind::FactoredView(index) => {
                let factored = self.factored.as_ref().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "fatorado materializado ausente")
                })?;
                let cube = factored.views.get(index).ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "visão fatorada ausente")
                })?;
                Self::write_cubo_blob(writer, cube)?;
            }
            SectionKind::DeferredView(index) => {
                let deferred = self.factored_deferred.as_ref().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "fatorado pendente ausente")
                })?;
                let blob = deferred.views[index].as_ref().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "visão fatorada pendente ausente")
                })?;
                let raw = deferred.mmap.get(blob.range.clone()).ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "faixa fatorada fora do arquivo mapeado")
                })?;
                writer.write_bytes(raw)?;
            }
            SectionKind::EmptyFactoredView(index) => {
                const FACTORED_ORDERS: [usize; 3] = [4, 9, 4];
                Self::write_empty_cubo_blob(writer, FACTORED_ORDERS[index])?;
            }
            SectionKind::SnnIh => {
                let snn = self.snn.as_ref().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "SNN ausente")
                })?;
                for row in &snn.synapses_ih {
                    for &value in row {
                        writer.stage_f32(value)?;
                    }
                }
            }
            SectionKind::SnnHo => {
                let snn = self.snn.as_ref().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "SNN ausente")
                })?;
                for row in &snn.synapses_ho {
                    for &value in row {
                        writer.stage_f32(value)?;
                    }
                }
            }
            SectionKind::SnnLabels => {
                let snn = self.snn.as_ref().ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "SNN ausente")
                })?;
                for &label in &snn.output_labels {
                    writer.stage_f32(label as f32)?;
                }
            }
        }
        Ok(())
    }

    /// Load grammar from GGUF format.
    ///
    /// O arquivo é mapeado com mmap, sem leitura inteira para RAM. Tudo é
    /// carregado de imediato, exceto o fatorado: quando a faixa de
    /// `factored.lex.blob` é válida, as visões ficam pendentes no mmap e só
    /// são parseadas em `ensure_factored`.
    pub fn load_gguf(&mut self, path: &str) -> std::io::Result<()> {
        use crate::quant::gguf::{parse_header, GgufValue};

        let file = std::fs::File::open(path)?;
        if file.metadata()?.len() == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "arquivo GGUF vazio",
            ));
        }
        // SAFETY: o mapeamento é somente leitura e as faixas de tensor são
        // validadas contra o comprimento mapeado antes de qualquer leitura.
        // Se o arquivo for substituído por rename, o mmap segue no inode
        // antigo, que é exatamente a consistência que o fatorado pendente
        // precisa. Truncar o mesmo inode durante o uso continua fora do
        // contrato, como em qualquer mmap de modelo.
        let mmap = unsafe { memmap2::Mmap::map(&file)? };
        drop(file);
        let header = parse_header(&mmap).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        // Verify architecture
        let arch = header.kv_pairs.iter().find(|kv| kv.key == "general.architecture")
            .and_then(|kv| if let GgufValue::String(s) = &kv.value { Some(s.as_str()) } else { None });
        if arch != Some("amadeus") {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not an amadeus GGUF file"));
        }

        // Versão do formato. Ausência do KV conta como legado, porque
        // arquivos antigos podem não gravar a chave. Versão futura é erro
        // claro em vez de leitura silenciosa com layout errado. Versões
        // até a v5 mantêm a semântica histórica de leitura, inclusive a
        // truncagem de `t2.class.data` pelo shape, salvo opt-in explícito
        // em `recuperar_t2_class_legado`.
        let format_version = header.kv_pairs.iter()
            .find(|kv| kv.key == "amadeus.format_version")
            .and_then(|kv| match &kv.value {
                GgufValue::U32(v) => Some(*v),
                GgufValue::U64(v) => u32::try_from(*v).ok(),
                _ => None,
            })
            .unwrap_or(GGUF_FORMAT_VERSION_LEGADO);
        if format_version > GGUF_FORMAT_VERSION {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "formato GGUF v{format_version} mais novo que o suportado v{GGUF_FORMAT_VERSION}"
                ),
            ));
        }
        let legado = format_version <= GGUF_FORMAT_VERSION_LEGADO;

        // Load substitui o estado do modelo. Sem esta limpeza, tensor
        // ausente num arquivo novo herdaria mapas, cubos ou SNN do arquivo
        // anterior carregado na mesma gramática. Configuração do chamador
        // como shard_dir, flags de geração e top_p é preservada.
        let clause_top_p = self.hier.clause.top_p;
        self.hier = crate::amadeus_m::hierarchical::HierarchicalCubo::new();
        self.hier.clause.top_p = clause_top_p;
        self.agreement.clear();
        self.agreement_totals.clear();
        self.agreement_class.clear();
        self.agreement_class_totals.clear();
        self.agreement_gparent.clear();
        self.agreement_gparent_totals.clear();
        self.lexicon.clear();
        self.lexicon_totals.clear();
        self.lexicon_cls_syn_style.clear();
        self.lexicon_cls_syn_style_totals.clear();
        self.lexicon_cls_syn.clear();
        self.lexicon_cls_syn_totals.clear();
        self.lexicon_cls_style.clear();
        self.lexicon_cls_style_totals.clear();
        self.lexicon_class.clear();
        self.lexicon_class_totals.clear();
        self.lex_to_class.clear();
        self.graph.clear();
        self.graph_alpha = 0.15;
        self.clause_stack.clear();
        self.temperature = 1.0;
        self.exploration_rate = 0.08;
        self.snn = None;
        self.snn_enc = None;
        self.unigrams.clear();
        self.topic_graph = 0;
        self.recent_graphs.clear();
        self.lex_forms.clear();
        self.form_to_id.clear();
        self.id_morph_form.clear();
        self.lex_morph_formas.clear();
        self.factored = None;
        self.factored_deferred = None;
        self.snn_passos = 0;
        self.snn_mantidos = 0;

        // Read metadata
        let get_u32 = |key: &str| -> Option<u32> {
            header.kv_pairs.iter().find(|kv| kv.key == key).and_then(|kv| match &kv.value {
                GgufValue::U32(v) => Some(*v),
                GgufValue::U64(v) => Some(*v as u32),
                _ => None,
            })
        };
        let get_f32 = |key: &str| -> Option<f32> {
            header.kv_pairs.iter().find(|kv| kv.key == key).and_then(|kv| match &kv.value {
                GgufValue::F32(v) => Some(*v),
                GgufValue::F64(v) => Some(*v as f32),
                _ => None,
            })
        };

        if let Some(v) = get_u32("amadeus.syntax_order") { self.syntax_order = v as usize; }
        if let Some(v) = get_f32("amadeus.temperature") { self.temperature = v; }
        if let Some(v) = get_f32("amadeus.exploration_rate") { self.exploration_rate = v; }
        if let Some(v) = get_f32("amadeus.graph_alpha") { self.graph_alpha = v; }
        if let Some(GgufValue::U32(m)) = header.kv_pairs.iter()
            .find(|kv| kv.key == "amadeus.dim_mask")
            .map(|kv| &kv.value)
        {
            self.hier.clause.dim_mask = *m;
        }

        // Formas de superfície por lexema. Sem isso o modelo carrega mas não
        // pode ser lido: qualquer decodificação seria por ids adivinhados.
        self.lex_forms = header.kv_pairs
            .iter()
            .find(|kv| kv.key == "amadeus.lexicon.forms")
            .and_then(|kv| if let GgufValue::String(s) = &kv.value { Some(s.clone()) } else { None })
            .map(|s| s.split('\n').map(|x| x.to_string()).collect())
            .unwrap_or_default();

        // Mapa completo forma→(id,morph) (Fase 1). GGUFs antigos não têm
        // `amadeus.lexicon.all`: caem no fallback `lex_forms` + morph 0.
        self.form_to_id.clear();
        let forms_all = header.kv_pairs
            .iter()
            .find(|kv| kv.key == "amadeus.lexicon.all")
            .and_then(|kv| if let GgufValue::String(s) = &kv.value { Some(s.clone()) } else { None });
        if let Some(s) = forms_all {
            for line in s.lines() {
                let mut it = line.split('\t');
                let form = it.next().unwrap_or("");
                let id: u32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let morph: u16 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                if form.is_empty() { continue; }
                self.form_to_id.entry(form.to_lowercase()).or_insert((id, morph));
            }
        }
        if self.form_to_id.is_empty() {
            for (id, forma) in self.lex_forms.iter().enumerate() {
                if !forma.is_empty() {
                    self.form_to_id.entry(forma.to_lowercase()).or_insert((id as u32, 0));
                }
            }
        }

        // Inverso para a inferência. Se mais de uma forma compartilha
        // `(id, morph)`, guarda a mais curta (desempate alfabético), que é a
        // forma canônica usada pelo `lexicon.forms`.
        self.id_morph_form.clear();
        for (forma, &(id, morph)) in &self.form_to_id {
            if id == 0 {
                continue;
            }
            let entrada = self.id_morph_form.entry((id, morph));
            match entrada {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(forma.clone());
                }
                std::collections::hash_map::Entry::Occupied(mut o) => {
                    let atual = o.get();
                    if (forma.len(), forma.as_str()) < (atual.len(), atual.as_str()) {
                        o.insert(forma.clone());
                    }
                }
            }
        }

        // Build tensor name → info map
        let tensor_map: std::collections::HashMap<&str, &crate::quant::gguf::GgufTensorInfo> = header
            .tensor_infos.iter().map(|t| (t.name.as_str(), t)).collect();

        // Faixa validada de um tensor, com aritmética verificada. Shape
        // absurdo ou faixa fora do arquivo devolvem None.
        let tensor_range = |name: &str| -> Option<(std::ops::Range<usize>, Vec<u64>)> {
            let info = tensor_map.get(name)?;
            match gguf_tensor_range(header.data_offset, info, mmap.len()) {
                Some(range) => Some((range, info.shape.clone())),
                None => {
                    eprintln!(
                        "  WARN: tensor '{}' com shape {:?} e offset {} fora do arquivo de {} bytes",
                        name, info.shape, info.offset, mmap.len()
                    );
                    None
                }
            }
        };
        // Helper: read raw tensor bytes
        let read_tensor = |name: &str| -> Option<&[u8]> {
            let (range, _shape) = tensor_range(name)?;
            mmap.get(range)
        };

        // Faixa física da seção: do offset dela até o offset do próximo
        // tensor, ou até o fim do arquivo. Só é usada na recuperação
        // opt-in do `t2.class.data` legado, cujo shape subdimensiona a
        // seção. O tamanho real do registro é múltiplo de 4, então o
        // padding de alinhamento até o próximo tensor é zero e a faixa
        // física é exatamente a seção gravada.
        let tensor_extent = |name: &str| -> Option<&[u8]> {
            let info = tensor_map.get(name)?;
            let start = header.data_offset.checked_add(info.offset)?;
            let next = header.tensor_infos.iter()
                .map(|t| t.offset)
                .filter(|&off| off > info.offset)
                .min();
            let end = match next {
                Some(off) => header.data_offset.checked_add(off)?,
                None => mmap.len() as u64,
            };
            if end < start || end > mmap.len() as u64 {
                return None;
            }
            mmap.get(usize::try_from(start).ok()?..usize::try_from(end).ok()?)
        };

        // Load GRAPH
        if let Some(raw) = read_tensor("graph.data") {
            self.graph.clear();
            for chunk in raw.chunks_exact(8) {
                let lex_id = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
                let sig = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
                self.graph.insert(lex_id, sig);
            }
        }

        // Load lex_to_class
        if let Some(raw) = read_tensor("lex_to_class.data") {
            self.lex_to_class.clear();
            for chunk in raw.chunks_exact(8) {
                let lex_id = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
                let cls = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u8;
                self.lex_to_class.insert(lex_id, cls);
            }
        }

        // Load T2 head
        if let Some(raw) = read_tensor("t2.head.data") {
            self.agreement.clear();
            self.agreement_totals.clear();
            Self::read_t2_flat(raw, &mut self.agreement, &mut self.agreement_totals);
        }
        // Load T2 gparent
        if let Some(raw) = read_tensor("t2.gparent.data") {
            self.agreement_gparent.clear();
            self.agreement_gparent_totals.clear();
            Self::read_t2_flat(raw, &mut self.agreement_gparent, &mut self.agreement_gparent_totals);
        }
        // Load T2 class. Na v6 o shape descreve a seção inteira. No legado
        // o shape tinha 5 colunas para registro de 4 campos e a leitura
        // pelo shape perde o último registro quando a contagem não é
        // múltipla de 5. O padrão preserva essa leitura histórica. Com
        // `recuperar_t2_class_legado`, lê a faixa física inteira e o
        // registro final volta, o que muda a distribuição carregada e por
        // isso é opt-in, não padrão.
        // A faixa física só é aceita se for compatível com o shape legado
        // de 5 colunas: o tamanho real excede o tamanho pelo shape em no
        // máximo 16 bytes e é múltiplo do registro. Sem essa guarda, uma
        // seção vazia, que compartilha offset com a próxima, leria bytes
        // da seção seguinte como se fossem registros.
        let t2_extent_valido = |raw: &[u8]| -> bool {
            let Some(info) = tensor_map.get("t2.class.data") else {
                return false;
            };
            if info.shape.len() != 2 || info.shape[1] != 5 {
                return false;
            }
            let shape_bytes = info.shape[0].saturating_mul(20);
            raw.len() % 16 == 0
                && (raw.len() as u64) >= shape_bytes
                && (raw.len() as u64) - shape_bytes <= 16
        };
        let t2_class_raw = if legado && self.recuperar_t2_class_legado {
            tensor_extent("t2.class.data")
                .filter(|raw| t2_extent_valido(raw))
                .or_else(|| read_tensor("t2.class.data"))
        } else {
            read_tensor("t2.class.data")
        };
        if let Some(raw) = t2_class_raw {
            self.agreement_class.clear();
            self.agreement_class_totals.clear();
            Self::read_t2_class_flat(raw, &mut self.agreement_class, &mut self.agreement_class_totals);
        }

        // Load T3 exact
        if let Some(raw) = read_tensor("t3.exact.data") {
            self.lexicon.clear();
            self.lexicon_totals.clear();
            Self::read_t3_flat(raw, &mut self.lexicon, &mut self.lexicon_totals);
        }
        // Load T3 CSS
        if let Some(raw) = read_tensor("t3.css.data") {
            self.lexicon_cls_syn_style.clear();
            self.lexicon_cls_syn_style_totals.clear();
            Self::read_t3_css_flat(raw, &mut self.lexicon_cls_syn_style, &mut self.lexicon_cls_syn_style_totals);
        }
        // Load T3 CS
        if let Some(raw) = read_tensor("t3.cs.data") {
            self.lexicon_cls_syn.clear();
            self.lexicon_cls_syn_totals.clear();
            Self::read_t3_cs_flat(raw, &mut self.lexicon_cls_syn, &mut self.lexicon_cls_syn_totals);
        }
        // Load T3 CST
        if let Some(raw) = read_tensor("t3.cst.data") {
            self.lexicon_cls_style.clear();
            self.lexicon_cls_style_totals.clear();
            Self::read_t3_cst_flat(raw, &mut self.lexicon_cls_style, &mut self.lexicon_cls_style_totals);
        }
        // Load T3 class
        if let Some(raw) = read_tensor("t3.class.data") {
            self.lexicon_class.clear();
            self.lexicon_class_totals.clear();
            Self::read_t3_class_flat(raw, &mut self.lexicon_class, &mut self.lexicon_class_totals);
        }

        // Load CUBO blobs
        if let Some(raw) = read_tensor("cubo.clause.blob") {
            Self::read_cubo_blob(raw, &mut self.hier.clause);
        }
        if let Some(raw) = read_tensor("cubo.sentence.blob") {
            Self::read_cubo_blob(raw, &mut self.hier.sentence);
        }
        if let Some(raw) = read_tensor("cubo.paragraph.blob") {
            Self::read_cubo_blob(raw, &mut self.hier.paragraph);
        }
        if let Some(raw) = read_tensor("cubo.text.blob") {
            Self::read_cubo_blob(raw, &mut self.hier.text);
        }

        // Fatorado (Fase 2): fica pendente no mmap. A visão lex decide a
        // existência do fatorado; cls e mix ausentes ou inválidas viram
        // None dentro do pendente e materializam vazias no primeiro uso.
        // Sem lex válida, não há fatorado nem pendente.
        let valid_blob_range = |entry: Option<(std::ops::Range<usize>, Vec<u64>)>| {
            entry.filter(|(range, _)| {
                mmap.get(range.clone())
                    .is_some_and(Self::cubo_blob_header_valido)
            })
        };
        let lex_range = valid_blob_range(tensor_range("factored.lex.blob"));
        let factored_ranges: [Option<(std::ops::Range<usize>, Vec<u64>)>; 3] =
            if lex_range.is_some() {
                [
                    lex_range,
                    valid_blob_range(tensor_range("factored.cls.blob")),
                    valid_blob_range(tensor_range("factored.mix.blob")),
                ]
            } else {
                [None, None, None]
            };
        let has_deferred_factored = factored_ranges[0].is_some();
        self.factored = None;
        self.factored_deferred = None;

        // Um GGUF com spill guarda no blob apenas os contextos recentes; os
        // já descarregados estão no diretório de shards. Se o chamador passou
        // `shard_dir`, anexa os shards existentes sem descartar o blob. Antes
        // disso o `--shards` do `gerar` era ignorado sempre que o blob tinha
        // menos de 1M de contextos, e a inferência via só uma fração do CUBO.
        //
        // Por padrão só o clause canônico religa, como sempre foi. Os
        // shards prefixados de sentence, paragraph e text só religam com
        // `hier_shards_opt_in`, porque reativar contextos descarregados
        // desses níveis muda a geração em cascata e essa promoção ainda
        // não foi decidida nem medida.
        const SPILL_MIN_CTX: usize = 1_000_000;
        let ctx_count = self.hier.clause.table.len();
        if let Some(dir) = self.shard_dir.clone().map(std::path::PathBuf::from) {
            if dir.is_dir() {
                // Manifesto consolidado é contrato de formato: schema,
                // contagens e hash do GGUF divergentes são erro claro,
                // nunca WARN com fallback para leitura legada, porque
                // fallback somaria pending e table já embutidos.
                let manifesto = crate::amadeus_m::shard::ler_manifesto_consolidado(&dir)?;
                if let Some(manifesto) = &manifesto {
                    manifesto.validar_modelo_com_cache(&dir, std::path::Path::new(path))?;
                }
                match self.hier.clause.attach_shards(&dir) {
                    Ok(n) if n > 0 => eprintln!(
                        "  CUBO clause: {n} contextos anexados de {} (+{ctx_count} no blob{})",
                        dir.display(),
                        if manifesto.is_some() {
                            "; consolidado com marcador, pending/table não somam de novo"
                        } else {
                            ""
                        }
                    ),
                    Ok(_) => {}
                    Err(e) if manifesto.is_some() => return Err(e),
                    Err(e) => eprintln!("  WARN: shards em {}: {e}", dir.display()),
                }
                if self.hier_shards_opt_in && manifesto.is_some() {
                    eprintln!(
                        "  aviso: --hier-shards ignorado em consolidado com marcador; prefixados não são declarados pelo manifesto clause"
                    );
                } else if self.hier_shards_opt_in {
                    for (nome, cube) in [
                        ("sentence", &mut self.hier.sentence),
                        ("paragraph", &mut self.hier.paragraph),
                        ("text", &mut self.hier.text),
                    ] {
                        match cube.attach_shards_prefixado(&dir, nome) {
                            Ok(n) if n > 0 => eprintln!(
                                "  CUBO {nome}: {n} contextos anexados de {} (opt-in)",
                                dir.display()
                            ),
                            Ok(_) => {}
                            Err(e) => eprintln!("  WARN: shards {nome} em {}: {e}", dir.display()),
                        }
                    }
                }
            }
        }

        // Migra o CUBO clause para disco se o modelo for grande e ainda não
        // houver shards. O blob é ~97% do arquivo e vira ~2,9 GB de HashMap
        // em RAM; com spill, fica em disco e o acesso passa por mmap. O limiar
        // evita o custo de disco para modelos pequenos.
        if self.shard_dir.is_none() && ctx_count >= SPILL_MIN_CTX {
            let stem = std::path::Path::new(path)
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "modelo".into());
            let dir_padrao = std::path::PathBuf::from(format!("{stem}_shards"));
            if dir_padrao.is_dir()
                && crate::amadeus_m::shard::ler_manifesto_consolidado(&dir_padrao)?.is_some()
            {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!(
                        "consolidado com marcador no diretório padrão {}; passe --shards explícito para anexar, migração para spill não vai sobrescrever",
                        dir_padrao.display()
                    ),
                ));
            }
        }
        if self.hier.clause.shards.is_none() && ctx_count >= SPILL_MIN_CTX {
            let dir = self
                .shard_dir
                .clone()
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| {
                    let stem = std::path::Path::new(path)
                        .file_stem()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "modelo".into());
                    std::path::PathBuf::from(format!("{stem}_shards"))
                });

            let _ = std::fs::create_dir_all(&dir);
            if self.hier.clause.migrate_to_spill(&dir).is_ok() {
                let _ = self.hier.clause.flush_pending();
                eprintln!(
                    "  CUBO clause: {} contextos migrados para disco em {}",
                    ctx_count,
                    dir.display()
                );
            }
        }

        // Load SNN weights (se disponível)
        if let (Some(raw_ih), Some(raw_ho), Some(raw_labels)) = (
            read_tensor("snn.synapses_ih"),
            read_tensor("snn.synapses_ho"),
            read_tensor("snn.output_labels"),
        ) {
            use crate::amadeus_m::snn::SpikingNetwork;

            fn bytes_to_f32(b: &[u8]) -> Vec<f32> {
                b.chunks_exact(4)
                    .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                    .collect()
            }

            // Converter bytes → f32 slices (sem UB mesmo se o ponteiro
            // não for alinhado p/ f32 — header/tensor podem cair em
            // offset % 4 != 0 no arquivo).
            let labels_f32 = bytes_to_f32(raw_labels);
            let labels = SpikingNetwork::from_flat_labels(&labels_f32);
            let n_out = labels.len();

            // Determinar dimensões dos tensores. Shape com menos de duas
            // dimensões, dimensão que não cabe em usize ou dimensão maior
            // que os dados presentes é arquivo malformado: pula a SNN em
            // vez de panicar ou alocar sem bound.
            let ih_shape = tensor_map
                .get("snn.synapses_ih")
                .map(|info| info.shape.clone())
                .unwrap_or_default();
            let dims = match (ih_shape.first(), ih_shape.get(1)) {
                (Some(&input), Some(&hidden)) => {
                    match (usize::try_from(input), usize::try_from(hidden)) {
                        (Ok(input), Ok(hidden)) => Some((input, hidden)),
                        _ => None,
                    }
                }
                _ => None,
            };
            let ho_shape = tensor_map
                .get("snn.synapses_ho")
                .map(|info| info.shape.clone())
                .unwrap_or_default();
            let labels_shape = tensor_map
                .get("snn.output_labels")
                .map(|info| info.shape.clone())
                .unwrap_or_default();
            let Some((n_input, n_hidden)) = dims.filter(|&(input, hidden)| {
                input > 0
                    && hidden > 0
                    && n_out > 0
                    && raw_ih.len() % 4 == 0
                    && raw_ho.len() % 4 == 0
                    && raw_labels.len() == n_out * 4
                    && input.checked_mul(hidden) == Some(raw_ih.len() / 4)
                    && hidden.checked_mul(n_out) == Some(raw_ho.len() / 4)
                    && ho_shape == vec![hidden as u64, n_out as u64]
                    && labels_shape == vec![n_out as u64]
            }) else {
                eprintln!(
                    "  WARN: shape da SNN inválido {:?}; SNN não carregada",
                    ih_shape
                );
                return Self::finish_load(self, mmap, factored_ranges, has_deferred_factored);
            };

            let ih_f32 = bytes_to_f32(raw_ih);
            let ho_f32 = bytes_to_f32(raw_ho);
            let synapses_ih = SpikingNetwork::from_flat_ih(&ih_f32, n_input, n_hidden);
            let synapses_ho = SpikingNetwork::from_flat_ho(&ho_f32, n_hidden, n_out);

            // Reconstruir rede com pesos carregados
            let tau = 5.0;
            let threshold = 1.0;
            let refrac = 2;
            let dt = 1.0;
            let tsteps = 16;

            let mut net = SpikingNetwork::new(n_input, n_hidden, labels, tau, threshold, refrac, dt, tsteps);
            net.synapses_ih = synapses_ih;
            net.synapses_ho = synapses_ho;

            self.snn = Some(net);
            self.snn_enc = Some(crate::amadeus_m::snn::MorphEncoding::new());
        }

        // O mmap muda de dono para o fatorado pendente. Os fechamentos de
        // leitura e o mapa de tensores saem de cena antes da transferência.
        let _ = read_tensor;
        let _ = tensor_range;
        drop(tensor_map);
        drop(header);
        Self::finish_load(self, mmap, factored_ranges, has_deferred_factored)
    }


    /// Entrega o mmap ao fatorado pendente, quando a visão lex era válida.
    fn finish_load(
        grammar: &mut TripleGrammar,
        mmap: memmap2::Mmap,
        factored_ranges: [Option<(std::ops::Range<usize>, Vec<u64>)>; 3],
        has_deferred_factored: bool,
    ) -> std::io::Result<()> {
        if has_deferred_factored {
            let views = factored_ranges.map(|entry| {
                entry.map(|(range, shape)| crate::amadeus_m::factored::DeferredBlob { range, shape })
            });
            grammar.factored = None;
            grammar.factored_deferred = Some(crate::amadeus_m::factored::DeferredFactored { mmap, views });
        } else {
            grammar.factored = None;
            grammar.factored_deferred = None;
        }
        Ok(())
    }
    // ─── GGUF flat serialization helpers ───

    fn invalid_data(message: impl Into<String>) -> std::io::Error {
        std::io::Error::new(std::io::ErrorKind::InvalidData, message.into())
    }

    /// Multiplicação de tamanho com erro controlado em vez de overflow.
    fn checked_size(count: u64, record_bytes: u64, section: &str) -> std::io::Result<u64> {
        count
            .checked_mul(record_bytes)
            .ok_or_else(|| Self::invalid_data(format!("tamanho da seção {section} excede u64")))
    }

    fn flat_size(records: u64, record_bytes: u64, section: &str) -> std::io::Result<u64> {
        Self::checked_size(records, record_bytes, section)
    }

    /// Total de registros de um mapa aninhado, com soma verificada.
    fn nested_records<K, IK, IV>(map: &HashMap<K, HashMap<IK, IV>>) -> std::io::Result<u64> {
        map.values().try_fold(0u64, |acc, nexts| {
            acc.checked_add(nexts.len() as u64)
                .ok_or_else(|| Self::invalid_data("contagem de registros excede u64"))
        })
    }

    /// Total de valores nas linhas da SNN, com soma verificada.
    fn row_values(rows: &[Vec<f32>]) -> std::io::Result<u64> {
        rows.iter().try_fold(0u64, |acc, row| {
            acc.checked_add(row.len() as u64)
                .ok_or_else(|| Self::invalid_data("contagem de pesos da SNN excede u64"))
        })
    }

    /// Shape genérico atual: numel é tamanho dividido por 4, com colunas
    /// fixas quando há registros.
    fn shape_for_size(size: u64, cols: u64) -> Vec<u64> {
        let numel = size / 4;
        if cols > 1 && numel > 0 {
            vec![numel / cols, cols]
        } else {
            vec![numel]
        }
    }

    fn count_u32(count: usize, what: &str) -> std::io::Result<u32> {
        u32::try_from(count)
            .map_err(|_| Self::invalid_data(format!("contagem de {what} excede u32")))
    }

    fn write_t2_flat<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        map: &HashMap<(u16, u16, u8), HashMap<(u16, u16), f32>>,
    ) -> std::io::Result<()> {
        for (&(m1, s1, c), nexts) in map {
            for (&(m2, s2), &v) in nexts {
                writer.stage_u32(m1 as u32)?;
                writer.stage_u32(s1 as u32)?;
                writer.stage_u32(c as u32)?;
                writer.stage_u32(m2 as u32)?;
                writer.stage_u32(s2 as u32)?;
                writer.stage_f32(v)?;
            }
        }
        Ok(())
    }

    fn write_t2_class_flat<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        map: &HashMap<u8, HashMap<(u16, u16), f32>>,
    ) -> std::io::Result<()> {
        for (&c, nexts) in map {
            for (&(m2, s2), &v) in nexts {
                writer.stage_u32(c as u32)?;
                writer.stage_u32(m2 as u32)?;
                writer.stage_u32(s2 as u32)?;
                writer.stage_f32(v)?;
            }
        }
        Ok(())
    }

    fn write_t3_flat<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        map: &HashMap<(u16, u8, u16), HashMap<u32, f32>>,
    ) -> std::io::Result<()> {
        for (&(m, sf, st), nexts) in map {
            for (&id, &v) in nexts {
                writer.stage_u32(m as u32)?;
                writer.stage_u32(sf as u32)?;
                writer.stage_u32(st as u32)?;
                writer.stage_u32(id)?;
                writer.stage_f32(v)?;
            }
        }
        Ok(())
    }

    fn write_t3_css_flat<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        map: &HashMap<(u8, u8, u16), HashMap<u32, f32>>,
    ) -> std::io::Result<()> {
        for (&(c, sf, st), nexts) in map {
            for (&id, &v) in nexts {
                writer.stage_u32(c as u32)?;
                writer.stage_u32(sf as u32)?;
                writer.stage_u32(st as u32)?;
                writer.stage_u32(id)?;
                writer.stage_f32(v)?;
            }
        }
        Ok(())
    }

    fn write_t3_cs_flat<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        map: &HashMap<(u8, u8), HashMap<u32, f32>>,
    ) -> std::io::Result<()> {
        for (&(c, sf), nexts) in map {
            for (&id, &v) in nexts {
                writer.stage_u32(c as u32)?;
                writer.stage_u32(sf as u32)?;
                writer.stage_u32(id)?;
                writer.stage_f32(v)?;
            }
        }
        Ok(())
    }

    fn write_t3_cst_flat<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        map: &HashMap<(u8, u16), HashMap<u32, f32>>,
    ) -> std::io::Result<()> {
        for (&(c, st), nexts) in map {
            for (&id, &v) in nexts {
                writer.stage_u32(c as u32)?;
                writer.stage_u32(st as u32)?;
                writer.stage_u32(id)?;
                writer.stage_f32(v)?;
            }
        }
        Ok(())
    }

    fn write_t3_class_flat<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        map: &HashMap<u8, HashMap<u32, f32>>,
    ) -> std::io::Result<()> {
        for (&c, nexts) in map {
            for (&id, &v) in nexts {
                writer.stage_u32(c as u32)?;
                writer.stage_u32(id)?;
                writer.stage_f32(v)?;
            }
        }
        Ok(())
    }

    /// Tamanho exato do blob do CUBO, validando as contagens u32 do formato.
    ///
    /// Formato v2: a chave do contexto é um `u64` canônico fixo (ver
    /// `compact.rs`). `table` e `pending` são disjuntos: com spill, os
    /// contextos ainda não descarregados ficam em `pending` e precisam
    /// entrar no save.
    fn cubo_blob_size(cube: &crate::amadeus_m::hypercube::HyperCube) -> std::io::Result<u64> {
        // Contexto presente em table e pending vai uma vez só, com o
        // registro do pending. O leitor sobrescreve duplicata com o último
        // registro e o pending era gravado depois da table, então omitir o
        // registro sombreado preserva exatamente a tabela carregada.
        let n_ctx = cube
            .table
            .iter()
            .filter(|(ctx, _, _)| cube.pending.get(*ctx).is_none())
            .count()
            .checked_add(cube.pending.len())
            .ok_or_else(|| Self::invalid_data("contagem de contextos excede usize"))?;
        Self::count_u32(n_ctx, "contextos do CUBO")?;
        Self::count_u32(cube.unigram.len(), "unigramas do CUBO")?;
        Self::count_u32(cube.lambda.len(), "lambdas do CUBO")?;

        // versão + n_contextos, depois unigramas, lambda e flag de bandas.
        let mut size: u64 = 8 + 8 + 4 + 4;
        for (_ctx, nexts, _total) in cube
            .table
            .iter()
            .filter(|(ctx, _, _)| cube.pending.get(*ctx).is_none())
            .chain(cube.pending.iter())
        {
            Self::count_u32(nexts.len(), "candidatos de um contexto")?;
            let record = 16u64
                .checked_add(Self::checked_size(nexts.len() as u64, 8, "cubo.blob")?)
                .ok_or_else(|| Self::invalid_data("tamanho de registro do CUBO excede u64"))?;
            size = size
                .checked_add(record)
                .ok_or_else(|| Self::invalid_data("tamanho do blob do CUBO excede u64"))?;
        }
        size = size
            .checked_add(Self::checked_size(cube.unigram.len() as u64, 8, "cubo.blob")?)
            .ok_or_else(|| Self::invalid_data("tamanho do blob do CUBO excede u64"))?;
        size = size
            .checked_add(Self::checked_size(cube.lambda.len() as u64, 4, "cubo.blob")?)
            .ok_or_else(|| Self::invalid_data("tamanho do blob do CUBO excede u64"))?;
        if let Some(bands) = &cube.lambdas_by_band {
            for band in bands {
                size = size
                    .checked_add(Self::checked_size(band.len() as u64, 4, "cubo.blob")?)
                    .ok_or_else(|| Self::invalid_data("tamanho do blob do CUBO excede u64"))?;
            }
        }
        Ok(size)
    }

    /// Serializa o CUBO direto no escritor, sem montar o blob em RAM.
    fn write_cubo_blob<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        cube: &crate::amadeus_m::hypercube::HyperCube,
    ) -> std::io::Result<()> {
        writer.stage_u32(CUBO_BLOB_VERSION)?;
        // Mesma regra do tamanho: duplicata entre table e pending grava só
        // o registro do pending, que é o que o leitor manteria.
        let n_ctx = cube
            .table
            .iter()
            .filter(|(ctx, _, _)| cube.pending.get(*ctx).is_none())
            .count()
            .checked_add(cube.pending.len())
            .ok_or_else(|| Self::invalid_data("contagem de contextos excede usize"))?;
        writer.stage_u32(Self::count_u32(n_ctx, "contextos do CUBO")?)?;
        for (ctx, nexts, total) in cube
            .table
            .iter()
            .filter(|(ctx, _, _)| cube.pending.get(*ctx).is_none())
            .chain(cube.pending.iter())
        {
            writer.stage_u64(ctx)?;
            writer.stage_f32(total)?;
            writer.stage_u32(Self::count_u32(nexts.len(), "candidatos de um contexto")?)?;
            for candidate in nexts {
                writer.stage_u32(candidate.lex)?;
                writer.stage_f32(candidate.count())?;
            }
        }
        writer.stage_u32(Self::count_u32(cube.unigram.len(), "unigramas do CUBO")?)?;
        writer.stage_f32(cube.total_lex)?;
        for (&k, &v) in &cube.unigram {
            writer.stage_u32(k)?;
            writer.stage_f32(v)?;
        }
        writer.stage_u32(Self::count_u32(cube.lambda.len(), "lambdas do CUBO")?)?;
        for &lambda in &cube.lambda {
            writer.stage_f32(lambda)?;
        }
        // Bandas por contagem (opcional, após o lambda): blobs antigos
        // terminam no lambda e o leitor só lê bandas se houver bytes.
        // Flag u32: o GGUF dimensiona por numel igual a tamanho dividido
        // por 4; um byte truncaria a seção.
        match &cube.lambdas_by_band {
            Some(bands) => {
                writer.stage_u32(1)?;
                for band in bands {
                    for &lambda in band {
                        writer.stage_f32(lambda)?;
                    }
                }
            }
            None => writer.stage_u32(0)?,
        }
        Ok(())
    }

    /// Tamanho do blob de uma visão vazia da ordem dada.
    fn empty_cubo_blob_size(order: usize) -> u64 {
        24 + 4 * order as u64
    }

    /// Blob de uma visão vazia, igual ao de um `HyperCube` recém-criado:
    /// sem contextos, sem unigramas, lambda padrão da ordem e sem bandas.
    fn write_empty_cubo_blob<W: std::io::Write>(
        writer: &mut StreamWriter<W>,
        order: usize,
    ) -> std::io::Result<()> {
        writer.stage_u32(CUBO_BLOB_VERSION)?;
        writer.stage_u32(0)?;
        writer.stage_u32(0)?;
        writer.stage_f32(0.0)?;
        writer.stage_u32(Self::count_u32(order, "ordem da visão vazia")?)?;
        let raw: Vec<f32> = (0..order).map(|i| 0.5_f32.powi(i as i32 + 1)).collect();
        let sum: f32 = raw.iter().sum();
        for lambda in raw {
            writer.stage_f32(lambda / sum)?;
        }
        writer.stage_u32(0)
    }

    fn cubo_blob_header_valido(raw: &[u8]) -> bool {
        raw.len() >= 8
            && u32::from_le_bytes(raw[0..4].try_into().unwrap()) == CUBO_BLOB_VERSION
    }

    fn read_cubo_blob(raw: &[u8], cube: &mut crate::amadeus_m::hypercube::HyperCube) {
        use crate::amadeus_m::ctx_table::{Candidate, CtxTable};
        cube.table.clear();
        cube.unigram.clear();
        cube.total_lex = 0.0;

        // Blob curto ou versão errada: limpa tabela, unigramas e total, mas
        // preserva lambda e bandas, como no comportamento anterior.
        if raw.len() < 8 { return; }

        // Versão do formato. v1 usava `Vec<u128>` como chave; v2 usa `u64`.
        let version = u32::from_le_bytes(raw[0..4].try_into().unwrap());
        if version != CUBO_BLOB_VERSION {
            eprintln!(
                "  WARN: cubo blob v{version} incompatível com v{CUBO_BLOB_VERSION} — \
                 regenere o modelo (cargo run --bin train_wikipedia)"
            );
            return;
        }

        let n_contexts = u32::from_le_bytes(raw[4..8].try_into().unwrap()) as usize;

        // Varredura prévia: replica exatamente a parada parcial do leitor
        // anterior, inclusive a posição final quando um registro truncado
        // interrompe a leitura, e mede a reserva exata da tabela. A arena
        // soma a faixa de cada registro inserido, incluindo faixas
        // abandonadas por chaves duplicadas. Como cada registro aceito está
        // dentro do blob, contagens absurdas param na varredura e não viram
        // alocação.
        let mut scan_off = 8usize;
        let mut inserted = 0usize;
        let mut arena_capacity = 0usize;
        for _ in 0..n_contexts {
            if scan_off + 16 > raw.len() { break; }
            let n_next = u32::from_le_bytes(raw[scan_off + 12..scan_off + 16].try_into().unwrap()) as usize;
            let candidates_start = scan_off + 16;
            let Some(candidates_end) = n_next
                .checked_mul(8)
                .and_then(|bytes| candidates_start.checked_add(bytes))
            else {
                scan_off = candidates_start;
                break;
            };
            if candidates_end > raw.len() {
                scan_off = candidates_start;
                break;
            }
            let cap = if n_next == 0 {
                0
            } else {
                n_next.max(2).next_power_of_two()
            };
            arena_capacity = arena_capacity.saturating_add(cap);
            inserted += 1;
            scan_off = candidates_end;
        }

        // Segunda passada: escreve os candidatos direto na arena, sem um
        // vetor temporário por contexto. Duplicatas sobrescrevem e a tabela
        // ordena cada faixa, como antes.
        cube.table = CtxTable::with_capacities(inserted, arena_capacity);
        let mut off = 8usize;
        for _ in 0..inserted {
            let ctx = u64::from_le_bytes(raw[off..off + 8].try_into().unwrap());
            let sum = f32::from_le_bytes(raw[off + 8..off + 12].try_into().unwrap());
            let n_next = u32::from_le_bytes(raw[off + 12..off + 16].try_into().unwrap()) as usize;
            off += 16;
            let candidates = &raw[off..off + n_next * 8];
            off += n_next * 8;
            cube.table.insert_record_with(ctx, sum, n_next, |items| {
                for (item, chunk) in items.iter_mut().zip(candidates.as_chunks::<8>().0.iter()) {
                    let lex = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
                    let cnt = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
                    *item = Candidate::new(lex, cnt);
                }
            });
        }
        // A posição final é a da varredura: um registro truncado deixa o
        // cursor onde o leitor anterior deixava, e as seções seguintes são
        // interpretadas a partir dali.
        off = scan_off;

        // Read unigram section
        if off + 4 <= raw.len() {
            let n_uni = u32::from_le_bytes(raw[off..off+4].try_into().unwrap()) as usize;
            off += 4;
            if off + 4 <= raw.len() {
                cube.total_lex = f32::from_le_bytes(raw[off..off+4].try_into().unwrap());
                off += 4;
                for _ in 0..n_uni {
                    if off + 8 > raw.len() { break; }
                    let k = u32::from_le_bytes(raw[off..off+4].try_into().unwrap()); off += 4;
                    let v = f32::from_le_bytes(raw[off..off+4].try_into().unwrap()); off += 4;
                    cube.unigram.insert(k, v);
                }
            }
        }

        // Read lambda section
        if off + 4 <= raw.len() {
            let n_lam = u32::from_le_bytes(raw[off..off+4].try_into().unwrap()) as usize;
            off += 4;
            cube.lambda.clear();
            for _ in 0..n_lam {
                if off + 4 > raw.len() { break; }
                let l = f32::from_le_bytes(raw[off..off+4].try_into().unwrap());
                off += 4;
                cube.lambda.push(l);
            }
        }
        // Seção opcional por faixa (após o lambda).
        cube.lambdas_by_band = None;
        if off + 4 <= raw.len() {
            let has = u32::from_le_bytes(raw[off..off+4].try_into().unwrap());
            off += 4;
            if has == 1 {
                let mut bands = [Vec::with_capacity(cube.order), Vec::with_capacity(cube.order), Vec::with_capacity(cube.order)];
                for b in &mut bands {
                    for _ in 0..cube.order {
                        if off + 4 > raw.len() { break; }
                        let l = f32::from_le_bytes(raw[off..off+4].try_into().unwrap());
                        off += 4;
                        b.push(l);
                    }
                }
                cube.lambdas_by_band = Some(bands);
            }
        }
    }

    fn read_t2_flat(raw: &[u8], map: &mut HashMap<(u16, u16, u8), HashMap<(u16, u16), f32>>, totals: &mut HashMap<(u16, u16, u8), f32>) {
        for chunk in raw.chunks_exact(24) { // 6 * u32 = 24 bytes
            let m1 = u32::from_le_bytes(chunk[0..4].try_into().unwrap()) as u16;
            let s1 = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u16;
            let c = u32::from_le_bytes(chunk[8..12].try_into().unwrap()) as u8;
            let m2 = u32::from_le_bytes(chunk[12..16].try_into().unwrap()) as u16;
            let s2 = u32::from_le_bytes(chunk[16..20].try_into().unwrap()) as u16;
            let v = f32::from_le_bytes(chunk[20..24].try_into().unwrap());
            *map.entry((m1, s1, c)).or_default().entry((m2, s2)).or_insert(0.0) += v;
            *totals.entry((m1, s1, c)).or_insert(0.0) += v;
        }
    }

    fn read_t2_class_flat(raw: &[u8], map: &mut HashMap<u8, HashMap<(u16, u16), f32>>, totals: &mut HashMap<u8, f32>) {
        for chunk in raw.chunks_exact(16) { // 4 * u32 = 16 bytes
            let c = u32::from_le_bytes(chunk[0..4].try_into().unwrap()) as u8;
            let m2 = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u16;
            let s2 = u32::from_le_bytes(chunk[8..12].try_into().unwrap()) as u16;
            let v = f32::from_le_bytes(chunk[12..16].try_into().unwrap());
            *map.entry(c).or_default().entry((m2, s2)).or_insert(0.0) += v;
            *totals.entry(c).or_insert(0.0) += v;
        }
    }

    fn read_t3_flat(raw: &[u8], map: &mut HashMap<(u16, u8, u16), HashMap<u32, f32>>, totals: &mut HashMap<(u16, u8, u16), f32>) {
        for chunk in raw.chunks_exact(20) { // 5 * u32 = 20 bytes
            let m = u32::from_le_bytes(chunk[0..4].try_into().unwrap()) as u16;
            let sf = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u8;
            let st = u32::from_le_bytes(chunk[8..12].try_into().unwrap()) as u16;
            let id = u32::from_le_bytes(chunk[12..16].try_into().unwrap());
            let v = f32::from_le_bytes(chunk[16..20].try_into().unwrap());
            *map.entry((m, sf, st)).or_default().entry(id).or_insert(0.0) += v;
            *totals.entry((m, sf, st)).or_insert(0.0) += v;
        }
    }

    fn read_t3_css_flat(raw: &[u8], map: &mut HashMap<(u8, u8, u16), HashMap<u32, f32>>, totals: &mut HashMap<(u8, u8, u16), f32>) {
        for chunk in raw.chunks_exact(20) { // 5 * u32 = 20 bytes
            let c = u32::from_le_bytes(chunk[0..4].try_into().unwrap()) as u8;
            let sf = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u8;
            let st = u32::from_le_bytes(chunk[8..12].try_into().unwrap()) as u16;
            let id = u32::from_le_bytes(chunk[12..16].try_into().unwrap());
            let v = f32::from_le_bytes(chunk[16..20].try_into().unwrap());
            *map.entry((c, sf, st)).or_default().entry(id).or_insert(0.0) += v;
            *totals.entry((c, sf, st)).or_insert(0.0) += v;
        }
    }

    fn read_t3_cs_flat(raw: &[u8], map: &mut HashMap<(u8, u8), HashMap<u32, f32>>, totals: &mut HashMap<(u8, u8), f32>) {
        for chunk in raw.chunks_exact(16) { // 4 * u32 = 16 bytes
            let c = u32::from_le_bytes(chunk[0..4].try_into().unwrap()) as u8;
            let sf = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u8;
            let id = u32::from_le_bytes(chunk[8..12].try_into().unwrap());
            let v = f32::from_le_bytes(chunk[12..16].try_into().unwrap());
            *map.entry((c, sf)).or_default().entry(id).or_insert(0.0) += v;
            *totals.entry((c, sf)).or_insert(0.0) += v;
        }
    }

    fn read_t3_cst_flat(raw: &[u8], map: &mut HashMap<(u8, u16), HashMap<u32, f32>>, totals: &mut HashMap<(u8, u16), f32>) {
        for chunk in raw.chunks_exact(16) { // 4 * u32 = 16 bytes
            let c = u32::from_le_bytes(chunk[0..4].try_into().unwrap()) as u8;
            let st = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u16;
            let id = u32::from_le_bytes(chunk[8..12].try_into().unwrap());
            let v = f32::from_le_bytes(chunk[12..16].try_into().unwrap());
            *map.entry((c, st)).or_default().entry(id).or_insert(0.0) += v;
            *totals.entry((c, st)).or_insert(0.0) += v;
        }
    }

    fn read_t3_class_flat(raw: &[u8], map: &mut HashMap<u8, HashMap<u32, f32>>, totals: &mut HashMap<u8, f32>) {
        for chunk in raw.chunks_exact(12) { // 3 * u32 = 12 bytes
            let c = u32::from_le_bytes(chunk[0..4].try_into().unwrap()) as u8;
            let id = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
            let v = f32::from_le_bytes(chunk[8..12].try_into().unwrap());
            *map.entry(c).or_default().entry(id).or_insert(0.0) += v;
            *totals.entry(c).or_insert(0.0) += v;
        }
    }
}

#[cfg(test)]
mod reproducibilidade_tests {
    use super::*;

    /// `sample_t2_dist` (e `sample_lex_map`) varriam o HashMap na ordem de
    /// iteração: com hasher aleatório por processo, o mesmo `--seed` dava
    /// saídas diferentes. Inserir as mesmas entradas em ordens distintas
    /// não pode mudar a amostra.
    #[test]
    fn amostra_independe_da_ordem_do_hashmap() {
        let pares: [((u16, u16), f32); 5] = [
            ((1, 2), 3.0), ((1, 3), 1.0), ((2, 2), 5.0), ((3, 1), 2.0), ((9, 9), 7.0),
        ];
        let mut a: HashMap<(u16, u16), f32> = HashMap::new();
        let mut b: HashMap<(u16, u16), f32> = HashMap::new();
        for &(k, v) in &pares { a.insert(k, v); }
        for &(k, v) in pares.iter().rev() { b.insert(k, v); }
        let total: f32 = pares.iter().map(|&(_, v)| v).sum();

        for explore in [0.0f32, 0.5] {
            let mut r1 = fastrand::Rng::with_seed(42);
            let mut r2 = fastrand::Rng::with_seed(42);
            for _ in 0..50 {
                assert_eq!(
                    TripleGrammar::sample_t2_dist(&mut r1, &a, total, 1.0, explore),
                    TripleGrammar::sample_t2_dist(&mut r2, &b, total, 1.0, explore),
                    "explore={explore}"
                );
            }
        }
    }
}

#[cfg(test)]
mod snn_fatorado_tests {
    use super::*;

    #[test]
    fn sem_ctx_e_sem_fatorado_devolve_none() {
        let mut g = TripleGrammar::new(3);
        assert!(g.snn_context_dist(&[], &[], 0.0, HashMap::new()).is_none());
    }

    #[test]
    fn fatorado_tem_prioridade_e_peso_1() {
        let mut g = TripleGrammar::new(3);
        let toks: Vec<Token7> = (0..60)
            .map(|i| Token7::new((i % 5 + 1) as u32, 0))
            .collect();
        let depths = vec![0u8; toks.len()];
        let mut f = crate::amadeus_m::factored::FactoredCube::new();
        f.train(&toks, &depths);
        g.factored = Some(f);
        g.snn_factored = true;

        let (dist, w) = g
            .snn_context_dist(&toks[..40], &depths[..40], 0.5, HashMap::new())
            .expect("com fatorado deve haver distribuição");
        assert_eq!(w, 1.0, "fatorado usa peso 1");
        assert!(!dist.is_empty(), "distribuição fatorada não pode ser vazia");
    }
}

#[cfg(test)]
mod gguf_streaming_tests {
    use super::*;
    use std::path::PathBuf;

    fn temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "amadeus_gguf_{name}_{}_{nanos}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[allow(clippy::type_complexity)]
    fn fixture() -> (TripleGrammar, HashMap<String, (u32, u16, u8, u16)>, Vec<String>) {
        let mut grammar = TripleGrammar::new(3);
        grammar.temperature = 0.7;
        grammar.graph.insert(2, 0x1234);
        grammar.lex_to_class.insert(2, 1);
        grammar.lex_to_class.insert(3, 2);
        // Dois registros: 32 bytes, numel 8, shape [2, 4] na v6.
        grammar.agreement_class.insert(1, HashMap::from([((2, 3), 1.0), ((4, 5), 2.0)]));
        grammar.lexicon_class.insert(1, HashMap::from([(2, 3.0), (3, 1.0)]));

        grammar.hier.clause.table.add(111, 2, 3.0);
        grammar.hier.clause.table.add(111, 3, 1.0);
        grammar.hier.clause.table.add(222, 1, 2.0);
        grammar.hier.clause.unigram.insert(2, 3.0);
        grammar.hier.clause.unigram.insert(3, 1.0);
        grammar.hier.clause.total_lex = 4.0;
        grammar.hier.clause.lambda = vec![0.6, 0.4];
        grammar.hier.clause.lambdas_by_band = Some([vec![0.5], vec![0.6], vec![0.7]]);

        let mut factored = crate::amadeus_m::factored::FactoredCube::new();
        factored.views[0].table.add(1001, 2, 5.0);
        factored.views[0].table.add(1001, 3, 1.0);
        factored.views[0].unigram.insert(2, 5.0);
        factored.views[0].total_lex = 6.0;
        factored.views[0].lambdas_by_band = Some([vec![0.1], vec![0.2], vec![0.3]]);
        factored.views[1].table.add(2002, 2, 4.0);
        factored.views[2].table.add(3003, 3, 2.0);
        grammar.factored = Some(factored);

        let mut snn = crate::amadeus_m::snn::SpikingNetwork::new(2, 3, vec![10, 20], 5.0, 1.0, 2, 1.0, 16);
        snn.synapses_ih = vec![vec![0.1, 0.2, 0.3], vec![0.4, 0.5, 0.6]];
        snn.synapses_ho = vec![vec![0.7, 0.8], vec![0.9, 1.0], vec![1.1, 1.2]];
        grammar.snn = Some(snn);

        let lexicon = HashMap::from([
            ("o".to_string(), (1, 10, 1, 0)),
            ("casa".to_string(), (2, 20, 1, 0)),
            ("corre".to_string(), (3, 30, 2, 0)),
        ]);
        let roots = vec!["casa".to_string(), String::new(), "corre".to_string()];
        (grammar, lexicon, roots)
    }

    fn section(path: &PathBuf, name: &str) -> (Vec<u8>, Vec<u64>) {
        let data = fs::read(path).unwrap();
        let header = crate::quant::gguf::parse_header(&data).unwrap();
        let info = header.tensor_infos.iter().find(|t| t.name == name).unwrap();
        let numel: u64 = info.shape.iter().product();
        let start = (header.data_offset + info.offset) as usize;
        let end = start + (numel * 4) as usize;
        (data[start..end].to_vec(), info.shape.clone())
    }

    #[test]
    fn save_load_com_fatorado_pendente_e_materializacao() {
        let dir = temp_dir("pendente");
        let path = dir.join("modelo.gguf");
        let (grammar, lexicon, roots) = fixture();
        grammar.save_gguf(path.to_str().unwrap(), &lexicon, &roots).unwrap();

        // Shapes v6 descrevem os bytes gravados. Roots tem uma vazia no
        // meio e mesmo assim conta as três entradas.
        assert_eq!(section(&path, "lexicon.forms").1, vec![3, 8]);
        assert_eq!(section(&path, "lexicon.roots").1, vec![3]);
        assert_eq!(section(&path, "t2.class.data").1, vec![2, 4]);

        let mut loaded = TripleGrammar::new(3);
        loaded.load_gguf(path.to_str().unwrap()).unwrap();
        assert!(loaded.has_factored());
        assert!(loaded.factored_pending());
        assert!(loaded.factored.is_none());
        assert_eq!(loaded.hier.clause.table.len(), 2);
        assert_eq!(loaded.hier.clause.table.candidate_count(), 3);
        assert_eq!(loaded.graph.get(&2), Some(&0x1234));
        assert!(loaded.lex_forms.iter().any(|f| f == "casa"));
        let snn = loaded.snn.as_ref().expect("SNN deve carregar");
        assert_eq!(snn.output_labels, vec![10, 20]);
        assert_eq!(snn.synapses_ih.len(), 2);
        assert!((snn.synapses_ih[1][2] - 0.6).abs() < 1e-6);
        assert!((snn.synapses_ho[2][1] - 1.2).abs() < 1e-6);

        // Geração comum não usa o fatorado e não materializa.
        let seed = vec![Token7::new(1, 0), Token7::new(2, 0)];
        let _ = loaded.generate(&seed, 3);
        assert!(loaded.factored_pending(), "generate não pode materializar o fatorado");
        assert!(loaded.factored.is_none());

        assert!(loaded.ensure_factored().unwrap());
        assert!(!loaded.factored_pending());
        let factored = loaded.factored.as_ref().expect("fatorado materializado");
        assert_eq!(factored.views[0].table.len(), 1);
        assert_eq!(factored.views[0].table.candidate_count(), 2);
        assert_eq!(factored.views[1].table.candidate_count(), 1);
        assert_eq!(factored.views[2].table.candidate_count(), 1);
        assert_eq!(factored.views[0].unigram.get(&2), Some(&5.0));
        assert!(factored.views[0].lambdas_by_band.is_some());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_apos_load_sem_ensure_preserva_bytes_fatorados() {
        let dir = temp_dir("preserva");
        let first = dir.join("primeiro.gguf");
        let second = dir.join("segundo.gguf");
        let (grammar, lexicon, roots) = fixture();
        grammar.save_gguf(first.to_str().unwrap(), &lexicon, &roots).unwrap();

        let mut loaded = TripleGrammar::new(3);
        loaded.load_gguf(first.to_str().unwrap()).unwrap();
        assert!(loaded.factored_pending());
        loaded.save_gguf(second.to_str().unwrap(), &lexicon, &roots).unwrap();
        assert!(loaded.factored_pending(), "save não pode materializar o fatorado");
        assert!(loaded.factored.is_none());

        for name in ["factored.lex.blob", "factored.cls.blob", "factored.mix.blob"] {
            assert_eq!(section(&first, name), section(&second, name), "seção {name}");
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sobrescrita_atomica_sem_temporario() {
        let dir = temp_dir("atomica");
        let path = dir.join("modelo.gguf");
        let (mut grammar, lexicon, roots) = fixture();
        grammar.save_gguf(path.to_str().unwrap(), &lexicon, &roots).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
        }
        grammar.temperature = 0.9;
        grammar.save_gguf(path.to_str().unwrap(), &lexicon, &roots).unwrap();

        let entries: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(entries, vec!["modelo.gguf".to_string()], "temporário vazou: {entries:?}");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o640, "permissões devem ser preservadas");

            // Salvar pelo symlink escreve no alvo e mantém o link.
            let link = dir.join("link.gguf");
            std::os::unix::fs::symlink(&path, &link).unwrap();
            grammar.temperature = 1.1;
            grammar.save_gguf(link.to_str().unwrap(), &lexicon, &roots).unwrap();
            assert!(fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
            let mut loaded = TripleGrammar::new(3);
            loaded.load_gguf(path.to_str().unwrap()).unwrap();
            assert!((loaded.temperature - 1.1).abs() < 1e-6);
            let entries: Vec<String> = fs::read_dir(&dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            assert!(
                entries.iter().all(|name| !name.contains(".tmp.")),
                "temporário vazou: {entries:?}"
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn arquivo_vazio_e_magic_errado_dao_erro() {
        let dir = temp_dir("erros");
        let empty = dir.join("vazio.gguf");
        fs::write(&empty, []).unwrap();
        let mut grammar = TripleGrammar::new(3);
        assert!(grammar.load_gguf(empty.to_str().unwrap()).is_err());

        let bad = dir.join("errado.gguf");
        fs::write(&bad, b"XXXX conteudo qualquer").unwrap();
        assert!(grammar.load_gguf(bad.to_str().unwrap()).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sem_fatorado_nao_fica_pendente() {
        let dir = temp_dir("sem_fatorado");
        let path = dir.join("modelo.gguf");
        let (mut grammar, lexicon, roots) = fixture();
        grammar.factored = None;
        grammar.save_gguf(path.to_str().unwrap(), &lexicon, &roots).unwrap();

        let mut loaded = TripleGrammar::new(3);
        loaded.load_gguf(path.to_str().unwrap()).unwrap();
        assert!(!loaded.has_factored());
        assert!(!loaded.factored_pending());
        assert!(!loaded.ensure_factored().unwrap());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn pendente_com_visao_ausente_grava_tres_secoes() {
        let dir = temp_dir("visao_ausente");
        let raw_path = dir.join("lex.blob");
        let path = dir.join("modelo.gguf");

        // Blob cru da visão lex, mapeado como um load anterior faria.
        let mut cube = crate::amadeus_m::hypercube::HyperCube::new(4);
        cube.table.add(777, 2, 3.0);
        let mut writer = StreamWriter::new(Vec::new());
        TripleGrammar::write_cubo_blob(&mut writer, &cube).unwrap();
        let raw = writer.into_inner().unwrap();
        fs::write(&raw_path, &raw).unwrap();
        let file = fs::File::open(&raw_path).unwrap();
        let mmap = unsafe { memmap2::Mmap::map(&file).unwrap() };
        drop(file);

        let (mut grammar, lexicon, roots) = fixture();
        grammar.factored = None;
        grammar.factored_deferred = Some(crate::amadeus_m::factored::DeferredFactored {
            mmap,
            views: [
                Some(crate::amadeus_m::factored::DeferredBlob {
                    range: 0..raw.len(),
                    shape: vec![(raw.len() / 4) as u64],
                }),
                None,
                None,
            ],
        });
        grammar.save_gguf(path.to_str().unwrap(), &lexicon, &roots).unwrap();

        assert_eq!(section(&path, "factored.lex.blob").0, raw);
        assert_eq!(section(&path, "factored.cls.blob").0.len(), 60);
        assert_eq!(section(&path, "factored.mix.blob").0.len(), 40);

        let mut loaded = TripleGrammar::new(3);
        loaded.load_gguf(path.to_str().unwrap()).unwrap();
        assert!(loaded.factored_pending());
        assert!(loaded.ensure_factored().unwrap());
        let factored = loaded.factored.as_ref().unwrap();
        assert_eq!(factored.views[0].table.candidate_count(), 1);
        assert_eq!(factored.views[1].table.len(), 0);
        assert_eq!(factored.views[1].lambda.len(), 9);
        assert_eq!(factored.views[2].table.len(), 0);
        assert_eq!(factored.views[2].lambda.len(), 4);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn faixas_de_tensor_com_overflow_sao_recusadas() {
        use crate::quant::gguf::GgufTensorInfo;
        use crate::quant::QuantType;
        let info = |shape: Vec<u64>, offset: u64| GgufTensorInfo {
            name: "x".into(),
            n_dims: shape.len() as u32,
            shape,
            quant_type: QuantType::F32,
            offset,
        };
        assert_eq!(gguf_tensor_range(100, &info(vec![2, 3], 8), 200), Some(108..132));
        assert_eq!(gguf_tensor_range(100, &info(vec![u64::MAX, 2], 0), 200), None);
        assert_eq!(gguf_tensor_range(100, &info(vec![10], u64::MAX), 200), None);
        assert_eq!(gguf_tensor_range(100, &info(vec![1000], 0), 200), None);
        // Shape vazio mantém o produto 1 do comportamento anterior.
        assert_eq!(gguf_tensor_range(100, &info(vec![], 0), 200), Some(100..104));
    }

    fn blob_record(blob: &mut Vec<u8>, ctx: u64, sum: f32, candidates: &[(u32, f32)]) {
        blob.extend_from_slice(&ctx.to_le_bytes());
        blob.extend_from_slice(&sum.to_le_bytes());
        blob.extend_from_slice(&(candidates.len() as u32).to_le_bytes());
        for &(lex, cnt) in candidates {
            blob.extend_from_slice(&lex.to_le_bytes());
            blob.extend_from_slice(&cnt.to_le_bytes());
        }
    }

    #[test]
    fn blob_duplicado_fora_de_ordem_e_secoes_finais() {
        let mut blob = Vec::new();
        blob.extend_from_slice(&CUBO_BLOB_VERSION.to_le_bytes());
        blob.extend_from_slice(&3u32.to_le_bytes());
        blob_record(&mut blob, 9, 3.0, &[(30, 1.0), (10, 2.0)]);
        blob_record(&mut blob, 5, 1.0, &[(7, 1.0)]);
        // Duplicata sobrescreve o registro anterior da chave 9.
        blob_record(&mut blob, 9, 1.5, &[(20, 1.5)]);
        blob.extend_from_slice(&1u32.to_le_bytes());
        blob.extend_from_slice(&4.0f32.to_le_bytes());
        blob.extend_from_slice(&42u32.to_le_bytes());
        blob.extend_from_slice(&4.0f32.to_le_bytes());
        blob.extend_from_slice(&2u32.to_le_bytes());
        blob.extend_from_slice(&0.25f32.to_le_bytes());
        blob.extend_from_slice(&0.75f32.to_le_bytes());
        blob.extend_from_slice(&1u32.to_le_bytes());
        for value in [0.1f32, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0, 1.1, 1.2] {
            blob.extend_from_slice(&value.to_le_bytes());
        }

        let mut cube = crate::amadeus_m::hypercube::HyperCube::new(4);
        TripleGrammar::read_cubo_blob(&blob, &mut cube);
        assert_eq!(cube.table.len(), 2);
        assert_eq!(cube.table.candidate_count(), 2);
        let view = cube.table.get(9).unwrap();
        assert_eq!(view.items.len(), 1);
        let lex = view.items[0].lex;
        assert_eq!(lex, 20);
        assert_eq!(view.sum, 1.5);
        let view = cube.table.get(5).unwrap();
        let lex = view.items[0].lex;
        assert_eq!(lex, 7);
        assert_eq!(cube.unigram.get(&42), Some(&4.0));
        assert_eq!(cube.total_lex, 4.0);
        assert_eq!(cube.lambda, vec![0.25, 0.75]);
        let bands = cube.lambdas_by_band.as_ref().expect("bandas");
        assert_eq!(bands[0].len(), 4);
        assert_eq!(bands[2].len(), 4);
    }

    #[test]
    fn blob_curto_ou_versao_errada_preserva_lambda_e_bandas() {
        let mut cube = crate::amadeus_m::hypercube::HyperCube::new(4);
        cube.table.add(1, 2, 1.0);
        cube.unigram.insert(2, 1.0);
        cube.total_lex = 1.0;
        cube.lambda = vec![9.0];
        cube.lambdas_by_band = Some([vec![1.0], vec![2.0], vec![3.0]]);

        TripleGrammar::read_cubo_blob(&[1, 2, 3], &mut cube);
        assert_eq!(cube.table.len(), 0);
        assert!(cube.unigram.is_empty());
        assert_eq!(cube.total_lex, 0.0);
        assert_eq!(cube.lambda, vec![9.0]);
        assert!(cube.lambdas_by_band.is_some());

        let mut wrong = Vec::new();
        wrong.extend_from_slice(&99u32.to_le_bytes());
        wrong.extend_from_slice(&0u32.to_le_bytes());
        TripleGrammar::read_cubo_blob(&wrong, &mut cube);
        assert_eq!(cube.lambda, vec![9.0]);
        assert!(cube.lambdas_by_band.is_some());
    }

    #[test]
    fn blob_truncado_replica_parada_parcial() {
        // O registro promete candidatos além do blob. O leitor anterior
        // parava com o cursor no início dos candidatos, e a seção de
        // unigramas era interpretada dali. A varredura preserva isso,
        // inclusive com contagem absurda.
        for n_next in [10u32, u32::MAX] {
            let mut blob = Vec::new();
            blob.extend_from_slice(&CUBO_BLOB_VERSION.to_le_bytes());
            blob.extend_from_slice(&1u32.to_le_bytes());
            blob.extend_from_slice(&9u64.to_le_bytes());
            blob.extend_from_slice(&1.0f32.to_le_bytes());
            blob.extend_from_slice(&n_next.to_le_bytes());
            // A partir daqui, o que seria candidato vira unigrama e lambda.
            blob.extend_from_slice(&1u32.to_le_bytes());
            blob.extend_from_slice(&7.0f32.to_le_bytes());
            blob.extend_from_slice(&42u32.to_le_bytes());
            blob.extend_from_slice(&3.0f32.to_le_bytes());
            blob.extend_from_slice(&1u32.to_le_bytes());
            blob.extend_from_slice(&0.5f32.to_le_bytes());
            blob.extend_from_slice(&0u32.to_le_bytes());

            let mut cube = crate::amadeus_m::hypercube::HyperCube::new(4);
            TripleGrammar::read_cubo_blob(&blob, &mut cube);
            assert_eq!(cube.table.len(), 0, "n_next={n_next}");
            assert_eq!(cube.unigram.get(&42), Some(&3.0), "n_next={n_next}");
            assert_eq!(cube.total_lex, 7.0, "n_next={n_next}");
            assert_eq!(cube.lambda, vec![0.5], "n_next={n_next}");
            assert!(cube.lambdas_by_band.is_none(), "n_next={n_next}");
        }
    }
}

#[cfg(test)]
mod mecanismo_optin_tests {
    use super::*;

    #[test]
    fn superficie_lex_morph_usa_flexao_amostrada_e_fallback() {
        let mut g = TripleGrammar::new(3);
        g.lex_forms = vec![String::new(), "casa".into(), "corre".into()];
        g.id_morph_form.insert((1, 0), "casa".into());
        g.id_morph_form.insert((1, 16), "casas".into());

        // Desligado: comportamento histórico, sem contadores.
        assert_eq!(g.realizar_forma(1, 16), "casa");
        assert_eq!(g.superficie_acertos, 0);
        assert_eq!(g.superficie_fallbacks, 0);

        g.realizacao_lex_morph = true;
        assert_eq!(g.realizar_forma(1, 0), "casa");
        assert_eq!(g.realizar_forma(1, 16), "casas");
        assert_eq!(
            g.realizar_forma(1, 16 | crate::amadeus_m::token7::SUB_MORPH_CONT),
            "casas",
            "bit de continuação não faz parte do suporte morph"
        );
        assert_eq!(g.realizar_forma(1, 99), "casa", "fallback para lex_forms");
        assert_eq!(g.superficie_acertos, 3);
        assert_eq!(g.superficie_fallbacks, 1);

        // Corrigida: morph 99 (bits 0,1,5,6) repara para o existente
        // mais próximo do lexema, sem fallback e sem RNG.
        g.superficie_corrigida = true;
        let reparada = g.realizar_forma(1, 99);
        assert!(reparada == "casa" || reparada == "casas");
        assert_eq!(g.superficie_reparos, 1);
        assert_eq!(g.superficie_fallbacks, 1, "reparo não conta fallback");
        // Lexema sem forma alguma continua fallback honesto.
        assert_eq!(g.realizar_forma(2, 99), "corre");
        assert_eq!(g.superficie_fallbacks, 2);
    }

    #[test]
    fn mistura_t2_multi_hop_fica_no_suporte() {
        let mut g = TripleGrammar::new(3);
        g.mistura_t2_multi_hop = true;
        g.exploration_rate = 0.0;
        // Histórico: avô, meio, head. Head aponta para o avô.
        let gp = Token7::new(10, 8);
        let meio = Token7::new(11, 0);
        let head = Token7::new(12, 24).with_syn(-2, 0);
        let history = vec![gp, meio, head];
        let gpkey = (8, 0, 0);
        let headkey = (24, 0, 0);
        g.agreement.insert(gpkey, HashMap::from([((8, 1), 3.0), ((16, 2), 1.0)]));
        g.agreement_totals.insert(gpkey, 4.0);
        g.agreement.insert(headkey, HashMap::from([((24, 3), 1.0), ((32, 4), 3.0)]));
        g.agreement_totals.insert(headkey, 4.0);
        let suporte = [(8, 1), (16, 2), (24, 3), (32, 4)];
        for seed in 0..100u64 {
            g.rng = fastrand::Rng::with_seed(seed);
            let valor = g.sample_features_multi_hop(&history, -1, 0, &[]);
            assert!(suporte.contains(&valor), "seed={seed} valor={valor:?} fora do suporte");
        }
    }

    #[test]
    fn explore_gramatical_ponderado_favorece_contagem() {
        let candidatos: HashMap<(u16, u16), f32> =
            HashMap::from([((8, 0), 1000.0), ((16, 0), 1.0)]);
        let mut rng = fastrand::Rng::with_seed(7);
        let mut frequente = 0usize;
        for _ in 0..200 {
            let (valor, disparou) = TripleGrammar::sample_t2_dist_diag(
                &mut rng,
                &candidatos,
                1001.0,
                1.0,
                1.0,
                true,
            )
            .unwrap();
            assert!(disparou);
            if valor == (8, 0) { frequente += 1; }
        }
        assert!(frequente > 190, "frequente={frequente}");
    }

    #[test]
    fn coerencia_escolha_portao_entidade_e_repeticao() {
        let mut g = TripleGrammar::new(3);
        g.lex_forms = vec![".".into(), "casa".into(), "2024".into(), "rio".into(), "cidade".into()];
        let dist: HashMap<u32, f32> =
            HashMap::from([(0, 0.9), (1, 0.05), (2, 0.50), (3, 0.04), (4, 0.03)]);
        let seed = vec![Token7::new(3, 0)];
        // Sem flags: maior log p fora o lex 0.
        assert_eq!(g.coerencia_escolha(&dist, &seed, 1), Some((2, false)));
        // Portão sem número no prompt: número sai do suporte.
        g.coerencia_portao_numero = true;
        assert_eq!(g.coerencia_escolha(&dist, &seed, 1), Some((1, false)));
        // Prompt com número desarma o portão.
        g.coerencia_prompt_tem_numero = true;
        assert_eq!(g.coerencia_escolha(&dist, &seed, 1), Some((2, false)));
        g.coerencia_prompt_tem_numero = false;
        // Reranqueio penaliza repetição recente de "casa".
        g.coerencia_reranqueio = true;
        let out = vec![Token7::new(3, 0), Token7::new(1, 0)];
        assert_eq!(g.coerencia_escolha(&dist, &out, 1), Some((3, false)));
        // Bônus de entidade do prompt escolhe "rio" com bônus marcado,
        // desde que ele não esteja nos últimos 4 gerados.
        g.coerencia_entidades = true;
        g.coerencia_prompt_lex.insert(3);
        let out2 = vec![
            Token7::new(3, 0),
            Token7::new(4, 0),
            Token7::new(4, 0),
            Token7::new(4, 0),
            Token7::new(4, 0),
            Token7::new(4, 0),
        ];
        assert_eq!(g.coerencia_escolha(&dist, &out2, 1), Some((3, true)));
        assert!(TripleGrammar::forma_numerica("2024"));
        assert!(TripleGrammar::forma_numerica("3,14"));
        assert!(!TripleGrammar::forma_numerica("casa"));
        assert!(!TripleGrammar::forma_numerica("."));
        // Ordem 8: forma com dígito e portão ampliado.
        assert!(TripleGrammar::forma_com_digito("18h27min"));
        assert!(TripleGrammar::forma_com_digito("1942-43"));
        assert!(!TripleGrammar::forma_com_digito("casa"));
        assert!(TripleGrammar::prompt_pede_numero("quantos gramas de farinha"));
        assert!(TripleGrammar::prompt_pede_numero("em 1822"));
        assert!(!TripleGrammar::prompt_pede_numero("a gravidade mantém os planetas"));
        let mut g8 = TripleGrammar::new(3);
        g8.lex_forms = vec![".".into(), "casa".into(), "18h27min".into(), "rio".into()];
        g8.id_morph_form.insert((3, 1), "rio2".into());
        let dist8: HashMap<u32, f32> = HashMap::from([(1, 0.05), (2, 0.50), (3, 0.40)]);
        let seed8 = vec![Token7::new(1, 0)];
        g8.coerencia_portao_digito = true;
        // 18h27min sai e rio sai porque alguma forma lex/morph tem dígito.
        assert_eq!(g8.coerencia_escolha(&dist8, &seed8, 1), Some((1, false)));
        assert!(g8.lex_com_digito(2));
        assert!(g8.lex_com_digito(3));
        assert!(!g8.lex_com_digito(1));
        // Exceção desarma com pedido numérico no prompt.
        g8.coerencia_portao_digito = false;
        g8.coerencia_portao_digito_excecao = true;
        g8.coerencia_prompt_pede_numero = true;
        assert_eq!(g8.coerencia_escolha(&dist8, &seed8, 1), Some((2, false)));
        g8.coerencia_prompt_pede_numero = false;
        assert_eq!(g8.coerencia_escolha(&dist8, &seed8, 1), Some((1, false)));
    }

    #[test]
    fn reset_estado_geracao_repete_com_mesma_seed() {
        let mut g = TripleGrammar::new(3);
        let toks: Vec<Token7> = (0..80)
            .map(|i| Token7::new((i % 7 + 1) as u32, 0))
            .collect();
        let depths = vec![0u8; toks.len()];
        g.hier.clause.train(&toks, &depths);
        for lex in 1..=7u32 {
            g.lex_to_class.insert(lex, 0);
            g.graph.insert(lex, lex.wrapping_mul(0x9e3779b9));
        }
        g.exploration_rate = 0.0;
        g.reset_estado_geracao(Some(42));
        let a = g.generate_with_snn(&toks[..10], 20);
        // Polui estado volátil entre repetições.
        g.topic_graph = 0xdeadbeef;
        g.recent_graphs.push(12345);
        g.snn_passos = 99;
        g.reset_estado_geracao(Some(42));
        let b = g.generate_with_snn(&toks[..10], 20);
        assert_eq!(a, b);
        assert_eq!(g.topic_graph, {
            let mut esperado = TripleGrammar::new(3);
            esperado.graph = g.graph.clone();
            esperado.rng = fastrand::Rng::with_seed(42);
            for t in &toks[..10] {
                if let Some(&graph) = esperado.graph.get(&t.lex) {
                    esperado.update_topic(graph);
                }
            }
            // O tópico final também inclui tokens gerados; aqui só
            // garantimos que o reset não deixou o valor poluído.
            assert_ne!(g.topic_graph, 0xdeadbeef);
            g.topic_graph
        });
    }

    #[test]
    fn parametros_por_etapa_tem_padrao_global() {
        let mut g = TripleGrammar::new(3);
        g.temperature = 0.7;
        g.exploration_rate = 0.03;
        assert_eq!(g.temperatura_cubo(), 0.7);
        assert_eq!(g.temperatura_t2(), 0.7);
        assert_eq!(g.temperatura_t3(), 0.7);
        assert_eq!(g.temperatura_coesao(), 0.7);
        assert_eq!(g.explore_cubo_efetivo(), 0.03);
        assert_eq!(g.explore_t2_efetivo(), 0.03);
        assert_eq!(g.explore_t3_efetivo(), 0.03);
        assert_eq!(g.explore_snn_efetivo(), 0.03);
        g.temp_t2 = Some(0.2);
        g.explore_snn = Some(0.0);
        assert_eq!(g.temperatura_t2(), 0.2);
        assert_eq!(g.explore_snn_efetivo(), 0.0);
        assert_eq!(g.temperatura_cubo(), 0.7);
    }
}
