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
use std::io::{BufWriter, Write};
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
}
