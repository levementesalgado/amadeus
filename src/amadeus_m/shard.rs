//! CUBO com spill para disco.
//!
//! A tabela de contextos cresce sem limite durante o treino (7,67 milhões de
//! contextos no corpus da Wikipédia, ~2,9 GB em RAM com `HashMap`). Em
//! inferência a tabela é só *lida*: `sample_lex_modulated` faz `order` lookups
//! por token, e uma geração curta toca poucos milhares de entradas.
//!
//! A estratégia é manter um shard ativo em RAM, descarregar para um arquivo e
//! trazer de volta sob demanda por mmap. Como inferência nunca reescreve (só
//! `reinforce`, que é treino), a página é lida uma vez e o kernel pode
//! descartá-la sob pressão de memória.
//!
//! Formato v3 (atual):
//! ```text
//! magic    : [u8; 8]   "AMDSHRD3"
//! n_ctx    : u32
//! n_cands  : u32
//! total_lex: f32
//! por contexto:
//!   ctx     : u64
//!   sum     : f32
//!   n_cand  : u32
//!   (lex : u32, cnt : u16) * n_cand   (ordenado por lex, cnt log-quantizado)
//! ```
//!
//! O v2 (`"AMDSHRD2"`, candidato com `cnt: f32`) continua sendo lido: os
//! registros são convertidos para a representação quantizada em um buffer por
//! shard. Escrita nova é sempre v3, então o arquivo encolhe ~25% na parte de
//! candidatos (`ctx_table.rs` explica a quantização).
//!
//! O índice em RAM é compacto: `u32` por balde (sondagem linear) e `u32` de
//! offset por contexto. Os bits baixos do balde guardam índice mais um; os
//! bits altos guardam um fingerprint da chave. Miss com fingerprint
//! diferente não toca o mmap. Hit sempre confere a chave completa no mmap,
//! então o filtro não cria falso negativo nem muda o resultado.
//!
//! A carga do índice fica em ~2/3 (em vez de 1/2): com um shard de 1,16 M
//! contextos isso evita um salto de potência de dois e corta pela metade os
//! baldes. Offsets são `u32` porque shards acima de 4 GiB não existem neste
//! projeto; `open` recusa o arquivo se passar disso.

use crate::amadeus_m::compact::CtxKey;
use crate::amadeus_m::ctx_table::{Candidate, CandsView, CtxTable};
use memmap2::Mmap;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};

const MAGIC_V2: &[u8; 8] = b"AMDSHRD2";
const MAGIC_V3: &[u8; 8] = b"AMDSHRD3";
const EMPTY: u32 = 0;

struct ShardIndex {
    mask: usize,
    /// Máscara dos bits baixos que guardam índice do contexto mais um.
    /// Os bits restantes do balde são fingerprint da chave.
    idx_mask: u32,
    /// Balde -> fingerprint e índice do contexto em `offs` (ou `EMPTY`).
    slots: Vec<u32>,
    /// Índice do contexto -> offset do registro no arquivo.
    offs: Vec<u32>,
}

impl ShardIndex {
    fn with_capacity(n: usize) -> Self {
        // Carga alvo ~2/3. `n * 2` desperdiçava memória e, logo acima de uma
        // potência de dois (ex.: 1,16 M), dobrava os baldes sem necessidade.
        let cap = (n + n / 2).max(16).next_power_of_two();
        let idx_bits = if n == 0 {
            0
        } else {
            32 - (n as u32).leading_zeros()
        };
        let idx_mask = if idx_bits >= 32 {
            u32::MAX
        } else {
            (1u32 << idx_bits) - 1
        };
        Self {
            mask: cap - 1,
            idx_mask,
            slots: vec![EMPTY; cap],
            offs: Vec::with_capacity(n),
        }
    }

    #[inline]
    fn hash(key: CtxKey) -> u64 {
        let mut x = key.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x ^= x >> 29;
        x
    }

    #[inline]
    fn fingerprint(&self, hash: u64) -> u32 {
        (hash >> 32) as u32 & !self.idx_mask
    }

    fn insert(&mut self, key: CtxKey, offset: u32) {
        let s = self.offs.len();
        assert!(
            (s as u64) < self.idx_mask as u64,
            "shard com mais contextos que o declarado"
        );
        let hash = Self::hash(key);
        let mut i = (hash as usize) & self.mask;
        while self.slots[i] != EMPTY {
            i = (i + 1) & self.mask;
        }
        self.slots[i] = self.fingerprint(hash) | (s as u32 + 1);
        self.offs.push(offset);
    }

    fn bytes(&self) -> usize {
        self.slots.len() * 4 + self.offs.len() * 4
    }
}

struct Shard {
    path: PathBuf,
    n_ctx: usize,
    n_cands: usize,
    data: Mmap,
    index: ShardIndex,
    /// 2 ou 3. Define o tamanho do candidato dentro do mmap.
    version: u8,
    /// Conversão de candidatos v2 (`f32`) para a representação quantizada.
    /// v3 lê direto do mmap, sem tocar aqui.
    scratch: Vec<Candidate>,
}

#[inline]
fn read_u32(m: &[u8], off: usize) -> Option<u32> {
    m.get(off..off + 4)
        .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
}

#[inline]
fn read_u64(m: &[u8], off: usize) -> Option<u64> {
    m.get(off..off + 8)
        .map(|b| u64::from_le_bytes(b.try_into().unwrap()))
}

#[inline]
fn read_f32(m: &[u8], off: usize) -> Option<f32> {
    m.get(off..off + 4)
        .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
}

impl Shard {
    fn open(path: &Path) -> std::io::Result<Self> {
        let file = File::open(path)?;
        // SAFETY: shards são imutáveis depois de escritos; o arquivo não é
        // truncado nem reescrito enquanto o mmap existe.
        let data = unsafe { Mmap::map(&file)? };
        let _ = data.advise(memmap2::Advice::Random);

        if data.len() < 20 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("shard invalido: {}", path.display()),
            ));
        }
        let version = if &data[0..8] == MAGIC_V3 {
            3u8
        } else if &data[0..8] == MAGIC_V2 {
            2u8
        } else {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("shard invalido: {}", path.display()),
            ));
        };
        if data.len() > u32::MAX as usize {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("shard maior que 4 GiB: {}", path.display()),
            ));
        }
        let n_ctx = read_u32(&data, 8).unwrap_or(0) as usize;
        let n_cands = read_u32(&data, 12).unwrap_or(0) as usize;
        // Cada contexto ocupa pelo menos o cabeçalho de 16 bytes. Validar
        // antes de alocar o índice impede shard forjado de amplificar RAM.
        if n_ctx > (data.len() - 20) / 16 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("shard com contextos demais para o tamanho: {}", path.display()),
            ));
        }
        let cand_bytes = if version == 3 { 6 } else { 8 };

        let mut index = ShardIndex::with_capacity(n_ctx);
        let mut off = 20usize;
        for _ in 0..n_ctx {
            let key = read_u64(&data, off).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "shard truncado")
            })?;
            let n_c = read_u32(&data, off + 12).ok_or_else(|| {
                std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "shard truncado")
            })? as usize;
            index.insert(key, off as u32);
            off = n_c
                .checked_mul(cand_bytes)
                .and_then(|bytes| off.checked_add(16 + bytes))
                .ok_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::InvalidData, "shard com tamanho inválido")
                })?;
            if off > data.len() {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "shard truncado no indice",
                ));
            }
        }

        Ok(Self {
            path: path.to_path_buf(),
            n_ctx,
            n_cands,
            data,
            index,
            version,
            scratch: Vec::new(),
        })
    }

    /// Consulta por chave canônica. Em v3 a visão aponta direto para o mmap;
    /// em v2 os candidatos são convertidos para `scratch` (uma vez por
    /// consulta, sem alocar).
    fn lookup(&mut self, key: CtxKey) -> Option<CandsView<'_>> {
        let hash = ShardIndex::hash(key);
        let fingerprint = self.index.fingerprint(hash);
        let mut i = (hash as usize) & self.index.mask;
        loop {
            let packed = self.index.slots[i];
            if packed == EMPTY {
                return None;
            }
            if packed & !self.index.idx_mask == fingerprint {
                let s = (packed & self.index.idx_mask) - 1;
                let off = self.index.offs[s as usize] as usize;
                if read_u64(&self.data, off)? == key {
                let sum = read_f32(&self.data, off + 8)?;
                let n = read_u32(&self.data, off + 12)? as usize;
                let start = off + 16;
                if self.version == 3 {
                    let items: &[Candidate] =
                        bytemuck::try_cast_slice(self.data.get(start..start + n * 6)?).ok()?;
                    return Some(CandsView { items, sum });
                }
                self.scratch.clear();
                self.scratch.reserve(n);
                let bytes = self.data.get(start..start + n * 8)?;
                for chunk in bytes.chunks_exact(8) {
                    let lex = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
                    let cnt = f32::from_le_bytes(chunk[4..8].try_into().unwrap());
                    self.scratch.push(Candidate::new(lex, cnt));
                }
                return Some(CandsView { items: &self.scratch, sum });
                }
            }
            i = (i + 1) & self.index.mask;
        }
    }

    fn para_cada_registro<F: FnMut(CtxKey, &[Candidate], f32)>(&mut self, mut f: F) {
        let mut off = 20usize;
        for _ in 0..self.n_ctx {
            let Some(key) = read_u64(&self.data, off) else { break };
            let Some(sum) = read_f32(&self.data, off + 8) else { break };
            let Some(n) = read_u32(&self.data, off + 12).map(|v| v as usize) else { break };
            let start = off + 16;
            if self.version == 3 {
                let Some(items) = self.data.get(start..start + n * 6)
                    .and_then(|bytes| bytemuck::try_cast_slice::<u8, Candidate>(bytes).ok())
                else { break };
                // Copia para nao manter borrow do mmap durante callback.
                let items = items.to_vec();
                f(key, &items, sum);
                off = start + n * 6;
            } else {
                let Some(bytes) = self.data.get(start..start + n * 8) else { break };
                let items: Vec<Candidate> = bytes.chunks_exact(8).map(|chunk| {
                    Candidate::new(
                        u32::from_le_bytes(chunk[0..4].try_into().unwrap()),
                        f32::from_le_bytes(chunk[4..8].try_into().unwrap()),
                    )
                }).collect();
                f(key, &items, sum);
                off = start + n * 8;
            }
        }
    }

    fn index_bytes(&self) -> usize {
        self.index.bytes()
    }
}

/// Escreve um shard a partir da tabela em memória.
fn write_shard(
    path: &Path,
    table: &CtxTable,
    total_lex: f32,
) -> std::io::Result<()> {
    let file = File::create(path)?;
    let mut w = BufWriter::with_capacity(1 << 20, file);

    let n_cand: usize = table.iter().map(|(_, items, _)| items.len()).sum();

    w.write_all(MAGIC_V3)?;
    w.write_all(&(table.len() as u32).to_le_bytes())?;
    w.write_all(&(n_cand as u32).to_le_bytes())?;
    w.write_all(&total_lex.to_le_bytes())?;

    for (key, items, sum) in table.iter() {
        w.write_all(&key.to_le_bytes())?;
        w.write_all(&sum.to_le_bytes())?;
        w.write_all(&(items.len() as u32).to_le_bytes())?;
        for c in items {
            let (lex, q) = (c.lex, c.cnt);
            w.write_all(&lex.to_le_bytes())?;
            w.write_all(&q.to_le_bytes())?;
        }
    }
    w.flush()
}

/// Escreve shard v3 a partir de registros já consolidados e ordenados por
/// chave. Candidatos de cada registro devem estar ordenados por lexema.
pub fn escrever_shard_registros(
    path: &Path,
    registros: &[(CtxKey, Vec<Candidate>)],
    total_lex: f32,
) -> std::io::Result<()> {
    let file = File::create(path)?;
    let mut w = BufWriter::with_capacity(1 << 20, file);
    let n_cand: usize = registros.iter().map(|(_, items)| items.len()).sum();
    w.write_all(MAGIC_V3)?;
    w.write_all(&(registros.len() as u32).to_le_bytes())?;
    w.write_all(&(n_cand as u32).to_le_bytes())?;
    w.write_all(&total_lex.to_le_bytes())?;
    for (key, items) in registros {
        let sum: f32 = items.iter().map(|c| c.count()).sum();
        w.write_all(&key.to_le_bytes())?;
        w.write_all(&sum.to_le_bytes())?;
        w.write_all(&(items.len() as u32).to_le_bytes())?;
        for c in items {
            w.write_all(&c.lex.to_le_bytes())?;
            w.write_all(&c.cnt.to_le_bytes())?;
        }
    }
    w.flush()
}


pub const MANIFESTO_CONSOLIDADO_ARQUIVO: &str = "consolidado-clause.json";
pub const MANIFESTO_CONSOLIDADO_SCHEMA: &str = "amadeus.consolidado-clause";
pub const MANIFESTO_CONSOLIDADO_VERSAO: u32 = 1;
pub const CACHE_VALIDACAO_CONSOLIDADO_ARQUIVO: &str = ".consolidado-validacao-cache.json";

/// Marcador sidecar de um diretório clause consolidado.
///
/// A presença válida deste arquivo muda a semântica das fontes: os
/// shards já embutem `pending` e `table` do GGUF de origem. O loader
/// não soma essas fontes de novo. Ausência significa legado. Arquivo
/// presente mas inválido é erro, nunca fallback silencioso para legado.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManifestoConsolidado {
    pub schema: String,
    pub versao: u32,
    pub inclui_pending: bool,
    pub inclui_table: bool,
    pub buckets: Option<usize>,
    pub contextos: usize,
    pub candidatos: usize,
    pub bytes_shards: u64,
    pub arquivos: Vec<ArquivoConsolidado>,
    pub modelo_sha256: String,
    pub ferramenta: String,
    pub criado_em: String,
    /// Presente quando um consolidado antigo sem marcador foi adotado
    /// depois de prova explícita contra o diretório legado.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adocao: Option<AdocaoConsolidadoAntigo>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArquivoConsolidado {
    pub nome: String,
    pub bytes: u64,
    pub contextos: usize,
    pub candidatos: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AdocaoConsolidadoAntigo {
    pub legado_contextos_unicos: usize,
    pub amostra_chaves: usize,
    pub amostra_candidatos_conferidos: usize,
    pub prova: String,
}

fn erro_manifesto(mensagem: impl Into<String>) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, mensagem.into())
}

pub fn caminho_manifesto_consolidado(dir: &Path) -> PathBuf {
    dir.join(MANIFESTO_CONSOLIDADO_ARQUIVO)
}

impl ManifestoConsolidado {
    pub fn validar(&self) -> std::io::Result<()> {
        if self.schema != MANIFESTO_CONSOLIDADO_SCHEMA {
            return Err(erro_manifesto(format!(
                "manifesto consolidado com schema desconhecido: {}",
                self.schema
            )));
        }
        if self.versao != MANIFESTO_CONSOLIDADO_VERSAO {
            return Err(erro_manifesto(format!(
                "manifesto consolidado v{} não suportado; este binário lê v{}; use binário novo ou diretório legado",
                self.versao, MANIFESTO_CONSOLIDADO_VERSAO
            )));
        }
        if !self.inclui_pending || !self.inclui_table {
            return Err(erro_manifesto(
                "manifesto consolidado precisa declarar inclui_pending=true e inclui_table=true",
            ));
        }
        if self.buckets.is_some_and(|b| b == 0 || b > 4096) {
            return Err(erro_manifesto(format!(
                "manifesto consolidado com buckets inválidos: {:?}",
                self.buckets
            )));
        }
        if self.modelo_sha256.len() != 64
            || !self
                .modelo_sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(erro_manifesto(
                "manifesto consolidado com modelo_sha256 inválido",
            ));
        }
        let mut nomes = std::collections::HashSet::new();
        let mut soma_contextos = 0usize;
        let mut soma_candidatos = 0usize;
        let mut soma_bytes = 0u64;
        for arquivo in &self.arquivos {
            let nome_valido = arquivo
                .nome
                .strip_suffix(".cuboshard")
                .is_some_and(|base| !base.is_empty() && base.bytes().all(|b| b.is_ascii_digit()));
            if !nome_valido || !nomes.insert(&arquivo.nome) {
                return Err(erro_manifesto(format!(
                    "manifesto consolidado com arquivo inválido ou duplicado: {}",
                    arquivo.nome
                )));
            }
            soma_contextos += arquivo.contextos;
            soma_candidatos += arquivo.candidatos;
            soma_bytes += arquivo.bytes;
        }
        if soma_contextos != self.contextos
            || soma_candidatos != self.candidatos
            || soma_bytes != self.bytes_shards
        {
            return Err(erro_manifesto(
                "manifesto consolidado com totais divergentes da lista de arquivos",
            ));
        }
        if self.ferramenta.trim().is_empty() || self.criado_em.trim().is_empty() {
            return Err(erro_manifesto(
                "manifesto consolidado sem ferramenta ou criado_em",
            ));
        }
        Ok(())
    }

    pub fn validar_modelo(&self, modelo: &Path) -> std::io::Result<()> {
        self.validar()?;
        let hash = sha256_arquivo(modelo)?;
        if hash != self.modelo_sha256 {
            return Err(erro_manifesto(format!(
                "manifesto consolidado pertence a outro GGUF: esperado {}, arquivo {} tem {}",
                self.modelo_sha256,
                modelo.display(),
                hash
            )));
        }
        Ok(())
    }


    /// Valida o GGUF usando cache local de metadados quando possível.
    ///
    /// O hash completo de um GGUF de 1,25 GB custa segundos e tornava o
    /// consolidado mais lento que o legado em geração curta. A ferramenta
    /// de migração/verificação sempre faz hash completo e grava este cache.
    /// O loader só pula o hash se caminho canônico, tamanho, mtime, inode,
    /// dispositivo, hash do manifesto e hash esperado continuarem iguais.
    /// É cache de desempenho local, não prova criptográfica nova:
    /// `AMADEUS_CONSOLIDADO_HASH_COMPLETO=1` força o hash completo.
    pub fn validar_modelo_com_cache(&self, dir: &Path, modelo: &Path) -> std::io::Result<()> {
        self.validar()?;
        if std::env::var("AMADEUS_CONSOLIDADO_HASH_COMPLETO").is_ok_and(|v| v == "1") {
            return self.validar_modelo(modelo);
        }
        if cache_validacao_confere(dir, modelo, &self.modelo_sha256) {
            return Ok(());
        }
        self.validar_modelo(modelo)?;
        let _ = gravar_cache_validacao(dir, modelo, &self.modelo_sha256);
        Ok(())
    }

    pub fn validar_diretorio(&self, dir: &Path) -> std::io::Result<()> {
        self.validar()?;
        let mut encontrados: Vec<String> = Vec::new();
        for entrada in std::fs::read_dir(dir)? {
            let entrada = entrada?;
            let nome = entrada.file_name().to_string_lossy().into_owned();
            if nome
                .strip_suffix(".cuboshard")
                .is_some_and(|base| !base.is_empty() && base.bytes().all(|b| b.is_ascii_digit()))
            {
                encontrados.push(nome);
            }
        }
        encontrados.sort();
        let mut esperados: Vec<String> = self.arquivos.iter().map(|a| a.nome.clone()).collect();
        esperados.sort();
        if encontrados != esperados {
            return Err(erro_manifesto(format!(
                "manifesto consolidado diverge dos arquivos canônicos em {}: manifesto {esperados:?}; diretório {encontrados:?}",
                dir.display()
            )));
        }
        Ok(())
    }

    pub fn validar_store(&self, store: &ShardStore) -> std::io::Result<()> {
        self.validar()?;
        if store.arquivos() != self.arquivos {
            return Err(erro_manifesto(
                "manifesto consolidado diverge da lista de shards abertos",
            ));
        }
        let contextos = store.total_contexts();
        let candidatos = store.total_candidates_header();
        let bytes = store.bytes_on_disk();
        if contextos != self.contextos
            || candidatos != self.candidatos
            || bytes != self.bytes_shards
        {
            return Err(erro_manifesto(format!(
                "manifesto consolidado diverge dos shards: manifesto contextos={} candidatos={} bytes={}; diretório contextos={} candidatos={} bytes={}",
                self.contextos,
                self.candidatos,
                self.bytes_shards,
                contextos,
                candidatos,
                bytes
            )));
        }
        Ok(())
    }
}


#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct CacheValidacaoConsolidado {
    modelo_canonico: String,
    modelo_bytes: u64,
    modelo_mtime_ns: u128,
    modelo_inode: u64,
    modelo_dispositivo: u64,
    modelo_sha256: String,
    manifesto_sha256: String,
}

fn metadados_modelo(modelo: &Path) -> std::io::Result<(String, u64, u128, u64, u64)> {
    let canonico = modelo.canonicalize()?;
    let meta = std::fs::metadata(&canonico)?;
    let mtime_ns = meta
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    #[cfg(unix)]
    let (inode, dispositivo) = {
        use std::os::unix::fs::MetadataExt;
        (meta.ino(), meta.dev())
    };
    #[cfg(not(unix))]
    let (inode, dispositivo) = (0, 0);
    Ok((
        canonico.to_string_lossy().into_owned(),
        meta.len(),
        mtime_ns,
        inode,
        dispositivo,
    ))
}

fn manifesto_sha256(dir: &Path) -> Option<String> {
    sha256_arquivo(&caminho_manifesto_consolidado(dir)).ok()
}

fn cache_validacao_confere(dir: &Path, modelo: &Path, modelo_sha256: &str) -> bool {
    let Some(manifesto_sha256) = manifesto_sha256(dir) else {
        return false;
    };
    let Ok(texto) = std::fs::read_to_string(dir.join(CACHE_VALIDACAO_CONSOLIDADO_ARQUIVO)) else {
        return false;
    };
    let Ok(cache) = serde_json::from_str::<CacheValidacaoConsolidado>(&texto) else {
        return false;
    };
    let Ok((canonico, bytes, mtime_ns, inode, dispositivo)) = metadados_modelo(modelo) else {
        return false;
    };
    cache.modelo_canonico == canonico
        && cache.modelo_bytes == bytes
        && cache.modelo_mtime_ns == mtime_ns
        && cache.modelo_inode == inode
        && cache.modelo_dispositivo == dispositivo
        && cache.modelo_sha256 == modelo_sha256
        && cache.manifesto_sha256 == manifesto_sha256
}

pub fn gravar_cache_validacao(
    dir: &Path,
    modelo: &Path,
    modelo_sha256: &str,
) -> std::io::Result<PathBuf> {
    let (canonico, bytes, mtime_ns, inode, dispositivo) = metadados_modelo(modelo)?;
    let manifesto_sha256 = manifesto_sha256(dir)
        .ok_or_else(|| erro_manifesto("manifesto consolidado ausente para cache"))?;
    let cache = CacheValidacaoConsolidado {
        modelo_canonico: canonico,
        modelo_bytes: bytes,
        modelo_mtime_ns: mtime_ns,
        modelo_inode: inode,
        modelo_dispositivo: dispositivo,
        modelo_sha256: modelo_sha256.into(),
        manifesto_sha256,
    };
    let destino = dir.join(CACHE_VALIDACAO_CONSOLIDADO_ARQUIVO);
    let temporario = dir.join(format!(
        "{CACHE_VALIDACAO_CONSOLIDADO_ARQUIVO}.tmp-{}",
        std::process::id()
    ));
    std::fs::write(
        &temporario,
        serde_json::to_string_pretty(&cache)
            .map_err(|e| erro_manifesto(format!("serializar cache de validação: {e}")))?,
    )?;
    std::fs::rename(&temporario, &destino)?;
    Ok(destino)
}

/// Lê o marcador, se existir. Ausência é legado. Presença ilegível,
/// truncada, com schema desconhecido ou versão futura é erro claro.
pub fn ler_manifesto_consolidado(dir: &Path) -> std::io::Result<Option<ManifestoConsolidado>> {
    let path = caminho_manifesto_consolidado(dir);
    if !path.exists() {
        return Ok(None);
    }
    let texto = std::fs::read_to_string(&path).map_err(|e| {
        erro_manifesto(format!(
            "manifesto consolidado ilegível em {}: {e}",
            path.display()
        ))
    })?;
    let manifesto: ManifestoConsolidado = serde_json::from_str(&texto).map_err(|e| {
        erro_manifesto(format!(
            "manifesto consolidado inválido em {}: {e}",
            path.display()
        ))
    })?;
    manifesto.validar()?;
    Ok(Some(manifesto))
}

/// Escreve o marcador por arquivo temporário e rename no mesmo
/// diretório. O marcador é a última peça da migração: diretório sem
/// ele ainda não deve ser anunciado como consolidado pronto.
pub fn escrever_manifesto_consolidado(
    dir: &Path,
    manifesto: &ManifestoConsolidado,
) -> std::io::Result<PathBuf> {
    manifesto.validar()?;
    std::fs::create_dir_all(dir)?;
    let destino = caminho_manifesto_consolidado(dir);
    let temporario = dir.join(format!(
        ".{MANIFESTO_CONSOLIDADO_ARQUIVO}.tmp-{}",
        std::process::id()
    ));
    let texto = serde_json::to_string_pretty(manifesto)
        .map_err(|e| erro_manifesto(format!("serializar manifesto consolidado: {e}")))?;
    {
        let mut file = File::create(&temporario)?;
        file.write_all(texto.as_bytes())?;
        file.write_all(b"\n")?;
        file.sync_all()?;
    }
    std::fs::rename(&temporario, &destino)?;
    Ok(destino)
}

pub fn agora_iso8601_utc() -> String {
    let segundos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let dias = segundos.div_euclid(86_400);
    let resto = segundos.rem_euclid(86_400);
    let (ano, mes, dia) = civil_de_dias(dias);
    format!(
        "{ano:04}-{mes:02}-{dia:02}T{:02}:{:02}:{:02}Z",
        resto / 3600,
        (resto % 3600) / 60,
        resto % 60
    )
}

fn civil_de_dias(dias_desde_epoch: i64) -> (i64, u32, u32) {
    // Algoritmo civil de Howard Hinnant, dias desde 1970-01-01.
    let z = dias_desde_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut ano = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let dia = doy - (153 * mp + 2) / 5 + 1;
    let mes = if mp < 10 { mp + 3 } else { mp - 9 };
    if mes <= 2 {
        ano += 1;
    }
    (ano, mes as u32, dia as u32)
}

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
    0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
    0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
    0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
    0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
    0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
    0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
    0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
    0xc67178f2,
];

struct Sha256 {
    estado: [u32; 8],
    buffer: [u8; 64],
    buffer_len: usize,
    total_len: u64,
}

impl Sha256 {
    fn new() -> Self {
        Self {
            estado: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c,
                0x1f83d9ab, 0x5be0cd19,
            ],
            buffer: [0; 64],
            buffer_len: 0,
            total_len: 0,
        }
    }

    fn compress(&mut self, bloco: &[u8]) {
        debug_assert_eq!(bloco.len(), 64);
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(bloco[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = self.estado;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        for (estado, valor) in self.estado.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *estado = estado.wrapping_add(valor);
        }
    }

    fn update(&mut self, mut dados: &[u8]) {
        self.total_len = self.total_len.wrapping_add(dados.len() as u64);
        if self.buffer_len > 0 {
            let falta = 64 - self.buffer_len;
            let usa = falta.min(dados.len());
            self.buffer[self.buffer_len..self.buffer_len + usa].copy_from_slice(&dados[..usa]);
            self.buffer_len += usa;
            dados = &dados[usa..];
            if self.buffer_len == 64 {
                let bloco = self.buffer;
                self.compress(&bloco);
                self.buffer_len = 0;
            }
        }
        while dados.len() >= 64 {
            self.compress(&dados[..64]);
            dados = &dados[64..];
        }
        if !dados.is_empty() {
            self.buffer[..dados.len()].copy_from_slice(dados);
            self.buffer_len = dados.len();
        }
    }

    fn finish(mut self) -> [u8; 32] {
        let bits = self.total_len.wrapping_mul(8);
        self.update(&[0x80]);
        while self.buffer_len != 56 {
            self.update(&[0]);
        }
        // update acima alterou total_len; o comprimento original já foi
        // capturado em bits. Escreve o tamanho sem passar por update.
        self.buffer[56..64].copy_from_slice(&bits.to_be_bytes());
        let bloco = self.buffer;
        self.compress(&bloco);
        let mut saida = [0u8; 32];
        for (i, palavra) in self.estado.iter().enumerate() {
            saida[i * 4..i * 4 + 4].copy_from_slice(&palavra.to_be_bytes());
        }
        saida
    }
}

pub fn sha256_bytes(dados: &[u8]) -> String {
    let mut hash = Sha256::new();
    hash.update(dados);
    hash.finish()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn sha256_arquivo(path: &Path) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let lidos = file.read(&mut buffer)?;
        if lidos == 0 {
            break;
        }
        hash.update(&buffer[..lidos]);
    }
    Ok(hash
        .finish()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Diretório de shards de um CUBO.
pub struct ShardStore {
    dir: PathBuf,
    /// Prefixo dos arquivos escritos por este store. Vazio = nome canônico
    /// (`00000.cuboshard`), usado pelo CUBO `clause`, que é o único religado
    /// por padrão na inferência. Os demais níveis usam prefixo próprio (`sentence_`, …)
    /// para não colidirem no mesmo diretório de spill.
    prefixo: String,
    shards: Vec<Shard>,
}

impl ShardStore {
    pub fn open(dir: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::open_com_prefixo(dir, "")
    }

    /// Abre um store que escreve arquivos `{prefixo}_00000.cuboshard`.
    /// Vários níveis podem compartilhar o diretório sem sobrescrever uns aos
    /// outros.
    pub fn open_com_prefixo(
        dir: impl AsRef<Path>,
        prefixo: impl Into<String>,
    ) -> std::io::Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        std::fs::create_dir_all(&dir)?;
        Ok(Self {
            dir,
            prefixo: prefixo.into(),
            shards: Vec::new(),
        })
    }

    pub fn len(&self) -> usize {
        self.shards.len()
    }

    pub fn is_empty(&self) -> bool {
        self.shards.is_empty()
    }

    /// Carrega os shards canônicos de um diretório (nome só de dígitos), em
    /// ordem lexicográfica. Arquivos com prefixo de outro nível são ignorados:
    /// eles pertencem a sentence/paragraph/text e contaminariam o CUBO
    /// `clause`, que é o único religado por padrão na inferência.
    pub fn open_dir(dir: impl AsRef<Path>) -> std::io::Result<Self> {
        Self::open_dir_prefixado(dir, "")
    }

    /// Carrega os shards de um nível prefixado, por exemplo
    /// `sentence_00000.cuboshard`, em ordem lexicográfica. Prefixo vazio é
    /// o canônico do clause. Arquivos de outros níveis são ignorados.
    /// Quem chama decide se religar o nível é desejado. O `load_gguf`
    /// padrão não religa sentence, paragraph nem text.
    pub fn open_dir_prefixado(
        dir: impl AsRef<Path>,
        prefixo: impl Into<String>,
    ) -> std::io::Result<Self> {
        let dir = dir.as_ref().to_path_buf();
        let prefixo = prefixo.into();
        let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.extension().map(|e| e == "cuboshard").unwrap_or(false))
            .filter(|p| {
                p.file_stem()
                    .and_then(|s| s.to_str())
                    .map(|s| {
                        let resto = if prefixo.is_empty() {
                            Some(s)
                        } else {
                            s.strip_prefix(&prefixo)
                                .and_then(|r| r.strip_prefix('_'))
                        };
                        resto
                            .map(|r| !r.is_empty() && r.bytes().all(|b| b.is_ascii_digit()))
                            .unwrap_or(false)
                    })
                    .unwrap_or(false)
            })
            .collect();
        paths.sort();

        let mut shards = Vec::with_capacity(paths.len());
        for p in paths {
            match Shard::open(&p) {
                Ok(s) => shards.push(s),
                Err(e) => eprintln!("  WARN: shard ignorado {}: {e}", p.display()),
            }
        }
        Ok(Self {
            dir,
            prefixo,
            shards,
        })
    }

    /// Descarrega a tabela para um shard novo.
    pub fn flush(&mut self, table: &CtxTable, total_lex: f32) -> std::io::Result<PathBuf> {
        let nome = if self.prefixo.is_empty() {
            format!("{:05}.cuboshard", self.shards.len())
        } else {
            format!("{}_{:05}.cuboshard", self.prefixo, self.shards.len())
        };
        let path = self.dir.join(nome);
        write_shard(&path, table, total_lex)?;
        self.shards.push(Shard::open(&path)?);
        Ok(path)
    }

    /// Procura um contexto em todos os shards.
    pub fn get(&mut self, ctx: &[u128]) -> Option<CandsView<'_>> {
        self.get_key(crate::amadeus_m::compact::chave(ctx))
    }

    /// Procura por chave canônica já calculada.
    ///
    /// Recebe `&mut self` porque shards v2 convertem candidatos para um buffer
    /// interno; v3 devolve uma visão direta do mmap.
    pub fn get_key(&mut self, key: CtxKey) -> Option<CandsView<'_>> {
        for shard in &mut self.shards {
            if let Some(found) = shard.lookup(key) {
                return Some(found);
            }
        }
        None
    }

    /// Todas as fontes shard com a chave, em ordem lexicográfica.
    /// Diagnóstico e opt-in da Ordem 2: copia candidatos para o chamador
    /// poder somar sem manter borrow de vários shards. A consulta histórica
    /// continua sendo `get_key`, primeiro acerto.
    pub fn fontes_chave(&mut self, key: CtxKey) -> Vec<(usize, Vec<Candidate>, f32)> {
        let mut fontes = Vec::new();
        for (indice, shard) in self.shards.iter_mut().enumerate() {
            if let Some(found) = shard.lookup(key) {
                fontes.push((indice, found.items.to_vec(), found.sum));
            }
        }
        fontes
    }

    /// Visita todos os registros de todos os shards, em ordem de arquivo.
    /// Ferramenta offline de consolidação; consulta histórica não usa isto.
    pub fn para_cada_registro<F: FnMut(CtxKey, &[Candidate], f32)>(&mut self, mut f: F) {
        for shard in &mut self.shards {
            shard.para_cada_registro(&mut f);
        }
    }

    pub fn candidate_count(&mut self) -> usize {
        let mut total = 0usize;
        self.para_cada_registro(|_, items, _| total += items.len());
        total
    }

    /// Total de contextos indexados (sem mmap). Só para métricas.
    pub fn total_contexts(&self) -> usize {
        self.shards.iter().map(|s| s.n_ctx).sum()
    }

    /// Total de candidatos declarado nos cabeçalhos, sem varrer registros.
    pub fn total_candidates_header(&self) -> usize {
        self.shards.iter().map(|s| s.n_cands).sum()
    }

    pub fn arquivos(&self) -> Vec<ArquivoConsolidado> {
        let mut arquivos: Vec<ArquivoConsolidado> = self
            .shards
            .iter()
            .map(|s| ArquivoConsolidado {
                nome: s
                    .path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
                bytes: s.path.metadata().map(|m| m.len()).unwrap_or(0),
                contextos: s.n_ctx,
                candidatos: s.n_cands,
            })
            .collect();
        arquivos.sort_by(|a, b| a.nome.cmp(&b.nome));
        arquivos
    }

    /// Bytes ocupados pelos arquivos de shard.
    pub fn bytes_on_disk(&self) -> u64 {
        self.shards
            .iter()
            .filter_map(|s| s.path.metadata().ok())
            .map(|m| m.len())
            .sum()
    }

    /// Bytes do índice em RAM (não conta as páginas do mmap).
    pub fn index_bytes(&self) -> usize {
        self.shards.iter().map(|s| s.index_bytes()).sum()
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mascara_de_indice_nas_fronteiras() {
        assert_eq!(ShardIndex::with_capacity(0).idx_mask, 0);
        assert_eq!(ShardIndex::with_capacity(1).idx_mask, 1);
        assert_eq!(ShardIndex::with_capacity(524_287).idx_mask, (1 << 19) - 1);
        assert_eq!(ShardIndex::with_capacity(524_288).idx_mask, (1 << 20) - 1);
        assert_eq!(ShardIndex::with_capacity(2_000_000).idx_mask, (1 << 21) - 1);
    }

    #[test]
    fn shard_hit_e_miss_preservam_semantica() {
        let dir = std::env::temp_dir().join(format!(
            "amadeus-shard-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut table = CtxTable::new();
        for key in 0..1_000u64 {
            table.add(key * 17 + 3, (key % 50) as u32 + 1, 1.0);
            table.add(key * 17 + 3, (key % 50) as u32 + 100, 2.0);
        }
        let mut store = ShardStore::open(&dir).unwrap();
        store.flush(&table, 3_000.0).unwrap();
        for key in 0..1_000u64 {
            let view = store.get_key(key * 17 + 3).expect("hit esperado");
            assert_eq!(view.items.len(), 2);
            assert_eq!(view.sum, 3.0);
        }
        for key in 0..1_000u64 {
            assert!(store.get_key(key * 17 + 4).is_none(), "miss esperado");
        }
        drop(store);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn fingerprint_empacota_sem_colidir_com_vazio() {
        let mut index = ShardIndex::with_capacity(3);
        for (s, key) in [10u64, 20, 30].into_iter().enumerate() {
            index.insert(key, (s * 16) as u32);
        }
        let mut found = Vec::new();
        for packed in index.slots.iter().copied().filter(|packed| *packed != EMPTY) {
            assert_ne!(packed, EMPTY);
            found.push((packed & index.idx_mask) - 1);
        }
        found.sort_unstable();
        assert_eq!(found, vec![0, 1, 2]);
        assert_eq!(index.bytes(), index.slots.len() * 4 + index.offs.len() * 4);
    }

    #[test]
    fn sha256_vetores_conhecidos() {
        assert_eq!(
            sha256_bytes(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_bytes(&vec![b'a'; 1_000_000]),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn manifesto_invalido_e_erro_nao_legado() {
        let dir = std::env::temp_dir().join(format!(
            "amadeus-manifesto-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(ler_manifesto_consolidado(&dir).unwrap().is_none());
        std::fs::write(caminho_manifesto_consolidado(&dir), "{").unwrap();
        assert!(ler_manifesto_consolidado(&dir).is_err());
        std::fs::write(
            caminho_manifesto_consolidado(&dir),
            r#"{"schema":"amadeus.consolidado-clause","versao":99,"inclui_pending":true,"inclui_table":true,"buckets":128,"contextos":0,"candidatos":0,"bytes_shards":0,"arquivos":[],"modelo_sha256":"0000000000000000000000000000000000000000000000000000000000000000","ferramenta":"teste","criado_em":"2026-12-23T00:00:00Z"}"#,
        )
        .unwrap();
        let erro = ler_manifesto_consolidado(&dir).unwrap_err().to_string();
        assert!(erro.contains("v99"), "{erro}");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn cache_validacao_exige_metadados_e_manifesto_iguais() {
        let dir = std::env::temp_dir().join(format!(
            "amadeus-cache-consolidado-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let modelo = dir.join("modelo.gguf");
        std::fs::write(&modelo, b"modelo").unwrap();
        let hash = sha256_arquivo(&modelo).unwrap();
        let manifesto = ManifestoConsolidado {
            schema: MANIFESTO_CONSOLIDADO_SCHEMA.into(),
            versao: MANIFESTO_CONSOLIDADO_VERSAO,
            inclui_pending: true,
            inclui_table: true,
            buckets: Some(1),
            contextos: 0,
            candidatos: 0,
            bytes_shards: 0,
            arquivos: vec![],
            modelo_sha256: hash.clone(),
            ferramenta: "teste".into(),
            criado_em: "2026-12-23T00:00:00Z".into(),
            adocao: None,
        };
        escrever_manifesto_consolidado(&dir, &manifesto).unwrap();
        manifesto.validar_modelo_com_cache(&dir, &modelo).unwrap();
        assert!(cache_validacao_confere(&dir, &modelo, &hash));
        std::fs::write(&modelo, b"outro modelo maior").unwrap();
        assert!(!cache_validacao_confere(&dir, &modelo, &hash));
        assert!(manifesto.validar_modelo_com_cache(&dir, &modelo).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
