use std::collections::HashMap;
use std::fs::File;
use memmap2::Mmap;
use crate::quant::gguf::{parse_header, GgufValue};
use super::embedding_compressor::{EmbeddingCompressor, interpolate_graphs};

/// Loader dual-GGUF: mmap simultâneo de grammar + modelo comercial
pub struct DualGgufLoader {
    pub grammar_path: String,
    pub commercial_path: Option<String>,
}

/// Resultado do load dual
pub struct DualLoadResult {
    /// GRAPH do Amadeus (Random Indexing legado)
    pub grammar_graph: HashMap<u32, u32>,
    /// GRAPH comprimido do modelo comercial
    pub llm_graph: HashMap<u32, u32>,
    /// GRAPH interpolado (melhor dos dois mundos)
    pub merged_graph: HashMap<u32, u32>,
    /// Lexicon do compiler: form → (id, morph, class, style)
    pub lexicon: HashMap<String, (u32, u16, u8, u16)>,
    /// lex_id → classe morfológica
    pub lex_to_class: HashMap<u32, u8>,
    /// Metadados do modelo comercial
    pub commercial_arch: String,
    pub commercial_vocab_size: usize,
    pub commercial_embd_dim: usize,
}

impl DualGgufLoader {
    pub fn new(grammar_path: &str, commercial_path: Option<&str>) -> Self {
        Self {
            grammar_path: grammar_path.to_string(),
            commercial_path: commercial_path.map(|s| s.to_string()),
        }
    }

    /// Carrega ambos os GGUFs e retorna dados interpolados
    pub fn load(&self) -> Result<DualLoadResult, String> {
        eprintln!("╔══════════════════════════════════════════════════╗");
        eprintln!("║  DUAL GGUF LOADER — AMADEUS HYBRID              ║");
        eprintln!("╚══════════════════════════════════════════════════╝\n");

        // 1. Carregar grammar GGUF
        eprintln!("▸ Carregando grammar GGUF: {}", self.grammar_path);
        let grammar_data = std::fs::read(&self.grammar_path)
            .map_err(|e| format!("ler grammar: {}", e))?;
        let grammar_header = parse_header(&grammar_data)
            .map_err(|e| format!("parse grammar: {:?}", e))?;

        let mut grammar_graph = HashMap::new();
        let mut lexicon = HashMap::new();
        let mut lex_to_class = HashMap::new();

        // Ler graph.data
        if let Some(info) = grammar_header.tensor_infos.iter().find(|t| t.name == "graph.data") {
            let start = grammar_header.data_offset as usize + info.offset as usize;
            let numel: usize = info.shape.iter().map(|&d| d as usize).product();
            let byte_size = numel * 4;
            if start + byte_size <= grammar_data.len() {
                let raw = &grammar_data[start..start + byte_size];
                for chunk in raw.chunks_exact(8) {
                    let lex_id = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
                    let sig = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
                    grammar_graph.insert(lex_id, sig);
                }
            }
        }

        // Ler lex_to_class.data
        if let Some(info) = grammar_header.tensor_infos.iter().find(|t| t.name == "lex_to_class.data") {
            let start = grammar_header.data_offset as usize + info.offset as usize;
            let numel: usize = info.shape.iter().map(|&d| d as usize).product();
            let byte_size = numel * 4;
            if start + byte_size <= grammar_data.len() {
                let raw = &grammar_data[start..start + byte_size];
                for chunk in raw.chunks_exact(8) {
                    let lex_id = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
                    let cls = u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u8;
                    lex_to_class.insert(lex_id, cls);
                }
            }
        }

        // Ler lexicon.forms com o stride da versão do formato.
        //
        // v5 e legado sem KV: registro de 30 bytes, id u32 no byte 0,
        // morph u16 no byte 4, classe u32 no byte 6, estilo u32 no byte
        // 10. O shape [n, 8] prometia 32 bytes por registro, então ler
        // com stride 32 desalinhava tudo depois do primeiro registro e
        // classe e estilo saíam zerados.
        // v6: registro de 32 bytes, quatro u32 e quatro u32 reservados.
        //
        // O tensor não guarda a forma textual. As formas reais vêm do KV
        // `amadeus.lexicon.all`, com fallback para o KV
        // `amadeus.lexicon.forms` por id. Sem nenhum KV, restam chaves
        // sintéticas `form_i`, mas os campos numéricos ficam corretos.
        let format_version = grammar_header.kv_pairs.iter()
            .find(|kv| kv.key == "amadeus.format_version")
            .and_then(|kv| match &kv.value {
                GgufValue::U32(v) => Some(*v),
                GgufValue::U64(v) => u32::try_from(*v).ok(),
                _ => None,
            })
            .unwrap_or(5);
        if format_version > 6 {
            return Err(format!(
                "formato GGUF v{format_version} mais novo que o suportado v6"
            ));
        }
        let mut registros: Vec<(u32, u16, u8, u16)> = Vec::new();
        if let Some(info) = grammar_header.tensor_infos.iter().find(|t| t.name == "lexicon.forms") {
            let n_forms = info.shape.first().copied().unwrap_or(0);
            let row_size: u64 = if format_version >= 6 { 32 } else { 30 };
            let start = grammar_header.data_offset.checked_add(info.offset);
            let byte_size = n_forms.checked_mul(row_size);
            if let (Some(start), Some(byte_size)) = (start, byte_size) {
                if let Some(end) = start.checked_add(byte_size) {
                    if end <= grammar_data.len() as u64 {
                        let raw = &grammar_data[start as usize..end as usize];
                        for chunk in raw.chunks_exact(row_size as usize) {
                            let id = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
                            let (morph, cls, sty) = if format_version >= 6 {
                                (
                                    u32::from_le_bytes(chunk[4..8].try_into().unwrap()) as u16,
                                    u32::from_le_bytes(chunk[8..12].try_into().unwrap()) as u8,
                                    u32::from_le_bytes(chunk[12..16].try_into().unwrap()) as u16,
                                )
                            } else {
                                (
                                    u16::from_le_bytes(chunk[4..6].try_into().unwrap()),
                                    u32::from_le_bytes(chunk[6..10].try_into().unwrap()) as u8,
                                    u32::from_le_bytes(chunk[10..14].try_into().unwrap()) as u16,
                                )
                            };
                            registros.push((id, morph, cls, sty));
                        }
                    }
                }
            }
        }

        // Estilo e classe por (id, morph), vindos do tensor. Formas que
        // compartilham id e morph dividem o mesmo registro numérico.
        let mut por_id_morph: HashMap<(u32, u16), (u8, u16)> = HashMap::new();
        let mut por_id: HashMap<u32, (u16, u8, u16)> = HashMap::new();
        for &(id, morph, cls, sty) in &registros {
            por_id_morph.entry((id, morph)).or_insert((cls, sty));
            por_id.entry(id).or_insert((morph, cls, sty));
        }

        let kv_string = |key: &str| -> Option<String> {
            grammar_header.kv_pairs.iter()
                .find(|kv| kv.key == key)
                .and_then(|kv| match &kv.value {
                    GgufValue::String(s) => Some(s.clone()),
                    _ => None,
                })
        };
        if let Some(all) = kv_string("amadeus.lexicon.all") {
            for line in all.lines() {
                let mut it = line.split('\t');
                let form = it.next().unwrap_or("");
                let id: u32 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                let morph: u16 = it.next().and_then(|v| v.parse().ok()).unwrap_or(0);
                if form.is_empty() {
                    continue;
                }
                let (cls, sty) = por_id_morph.get(&(id, morph)).copied()
                    .unwrap_or_else(|| {
                        let cls = lex_to_class.get(&id).copied().unwrap_or(0);
                        (cls, 0)
                    });
                lexicon.entry(form.to_string()).or_insert((id, morph, cls, sty));
            }
        }
        if lexicon.is_empty() {
            if let Some(forms) = kv_string("amadeus.lexicon.forms") {
                for (id, form) in forms.split('\n').enumerate() {
                    if form.is_empty() {
                        continue;
                    }
                    let id = id as u32;
                    let (morph, cls, sty) = por_id.get(&id).copied()
                        .unwrap_or((0, lex_to_class.get(&id).copied().unwrap_or(0), 0));
                    lexicon.entry(form.to_string()).or_insert((id, morph, cls, sty));
                }
            }
        }
        if lexicon.is_empty() {
            for (i, &(id, morph, cls, sty)) in registros.iter().enumerate() {
                lexicon.insert(format!("form_{i}"), (id, morph, cls, sty));
            }
        }

        eprintln!("  Grammar: {} GRAPH entries, {} lex entries, {} lex_to_class",
            grammar_graph.len(), lexicon.len(), lex_to_class.len());

        // 2. Carregar modelo comercial (se disponível)
        let (llm_graph, commercial_arch, commercial_vocab_size, commercial_embd_dim) =
            if let Some(ref path) = self.commercial_path {
                eprintln!("\n▸ Carregando modelo comercial: {}", path);
                let compressor = EmbeddingCompressor::from_commercial_gguf(path)?;
                (compressor.graph, "llama".into(), compressor.vocab_size, compressor.orig_dim)
            } else {
                eprintln!("\n  (sem modelo comercial — usando GRAPH legado)");
                (HashMap::new(), "none".into(), 0, 0)
            };

        // 3. Interpolar GRAPHs
        let merged = if !llm_graph.is_empty() {
            eprintln!("\n▸ Interpolando GRAPHs (legado + LLM)...");
            let merged = interpolate_graphs(&grammar_graph, &llm_graph, 0.6);
            eprintln!("  Resultado: {} GRAPH entries", merged.len());
            merged
        } else {
            grammar_graph.clone()
        };

        Ok(DualLoadResult {
            grammar_graph,
            llm_graph,
            merged_graph: merged,
            lexicon,
            lex_to_class,
            commercial_arch,
            commercial_vocab_size,
            commercial_embd_dim,
        })
    }
}

/// mmap Reader para tensors específicos de um GGUF
/// Permite acessar tensores sem carregar o arquivo inteiro
pub struct GgufMmapReader {
    #[allow(dead_code)]
    file: File,
    #[allow(dead_code)]
    mmap: Mmap,
    data: Vec<u8>,
    #[allow(dead_code)]
    header: crate::quant::gguf::GgufHeader,
}

impl GgufMmapReader {
    pub fn open(path: &str) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("abrir: {}", e))?;
        let mmap = unsafe { Mmap::map(&file).map_err(|e| format!("mmap: {}", e))? };
        let data = mmap.to_vec(); // copia para acesso seguro
        let header = parse_header(&data).map_err(|e| format!("parse: {:?}", e))?;
        Ok(Self { file, mmap, data, header })
    }

    /// Ler tensor F32 por nome
    pub fn read_tensor_f32(&self, name: &str) -> Option<Vec<f32>> {
        let info = self.header.tensor_infos.iter().find(|t| t.name == name)?;
        let start = self.header.data_offset as usize + info.offset as usize;
        let numel: usize = info.shape.iter().map(|&d| d as usize).product();

        match info.quant_type {
            crate::quant::QuantType::F32 => {
                let byte_size = numel * 4;
                if start + byte_size > self.data.len() { return None; }
                let raw = &self.data[start..start + byte_size];
                Some(raw.chunks_exact(4).map(|c| f32::from_le_bytes(c.try_into().unwrap())).collect())
            }
            crate::quant::QuantType::F16 => {
                let byte_size = numel * 2;
                if start + byte_size > self.data.len() { return None; }
                let raw = &self.data[start..start + byte_size];
                Some(raw.chunks_exact(2).map(|c| {
                    let _bits = u16::from_le_bytes(c.try_into().unwrap());
                    super::embedding_compressor::f16_to_f32([c[0], c[1]])
                }).collect())
            }
            _ => None,
        }
    }

    /// Ler tensor bruto (bytes) por nome
    pub fn read_tensor_raw(&self, name: &str) -> Option<&[u8]> {
        let info = self.header.tensor_infos.iter().find(|t| t.name == name)?;
        let start = self.header.data_offset as usize + info.offset as usize;
        let numel: usize = info.shape.iter().map(|&d| d as usize).product();
        let bytes_per = match info.quant_type {
            crate::quant::QuantType::F32 => 4,
            crate::quant::QuantType::F16 => 2,
            crate::quant::QuantType::Q8_0 => 1,
            _ => 4,
        };
        let byte_size = numel * bytes_per;
        if start + byte_size > self.data.len() { return None; }
        Some(&self.data[start..start + byte_size])
    }

    /// Listar todos os tensores disponíveis
    pub fn list_tensors(&self) -> Vec<(&str, Vec<u64>)> {
        self.header.tensor_infos.iter()
            .map(|t| (t.name.as_str(), t.shape.clone()))
            .collect()
    }
}
