//! Tabela de contextos com dois níveis: índice quente + arena fria.
//!
//! O objetivo é tirar a alocação por consulta do caminho crítico. A tabela
//! antiga era `FxHashMap<u64, Vec<(u32, f32)>>`: cada valor carregava um
//! ponteiro, capacidade e uma alocação própria. Aqui:
//!
//! - `index`: vetor de `u32` com sondagem linear, 4 bytes por balde. É a parte
//!   quente e cabe no cache muito mais facilmente que um hashbrown. A carga
//!   fica em ~2/3–3/4, não em 1/2.
//! - `slots`: registros fixos de **20 bytes** (`key_lo`, `key_hi`, `sum`, `off`,
//!   `len`). A chave `u64` é dividida em dois `u32` para evitar o padding de
//!   alinhamento; `cap` é derivado de `len`.
//! - `items`: arena contígua de `Candidate` (**6 bytes**, contagem quantizada).
//!   Cada slot reserva uma faixa (`cap`) e só cresce dobrando, então inserir
//!   dentro da faixa nunca desloca registros de outro slot.
//!
//! Medição de referência no corpus real (7,67 M contextos): 182 bytes por
//! entrada com `FxHashMap` + `Vec` por valor. O cálculo desta estrutura, para
//! a mesma distribuição (mediana 1, p99 3 candidatos), fica em torno de 40
//! bytes por entrada — 4,5× menos.

use crate::amadeus_m::compact::CtxKey;

/// Escala da quantização logarítmica de `cnt`.
///
/// `q = round(ln(1+c) * 4096)` cabe em `u16` até `c ≈ 8,9 M` e mantém erro
/// relativo ~1/4096, muito abaixo da precisão que o modelo usa. A alternativa
/// (u16 linear) estouraria em contagens grandes ou perderia resolução nas
/// pequenas.
const CNT_SCALE: f32 = 4096.0;

#[inline]
fn encode_cnt(v: f32) -> u16 {
    (v.max(0.0).ln_1p() * CNT_SCALE)
        .round()
        .clamp(0.0, u16::MAX as f32) as u16
}

fn decode_cnt_formula(q: u16) -> f32 {
    (q as f32 / CNT_SCALE).exp_m1()
}

/// Tabelas geradas em runtime pela mesma fórmula e pela mesma libm do
/// processo. Isso preserva os bits de `decode_cnt` e da transição de
/// incremento unitário sem pagar `exp_m1`/`ln_1p` por candidato.
static DECODE_CNT: std::sync::LazyLock<Box<[f32]>> = std::sync::LazyLock::new(|| {
    let mut table = vec![0.0f32; 65536];
    for (q, value) in table.iter_mut().enumerate() {
        *value = decode_cnt_formula(q as u16);
    }
    table.into_boxed_slice()
});

static NEXT_CNT: std::sync::LazyLock<Box<[u16]>> = std::sync::LazyLock::new(|| {
    let mut table = vec![0u16; 65536];
    for (q, value) in table.iter_mut().enumerate() {
        *value = encode_cnt(DECODE_CNT[q] + 1.0);
    }
    table.into_boxed_slice()
});

#[inline]
fn decode_cnt(q: u16) -> f32 {
    DECODE_CNT[q as usize]
}

/// Par (lexema, contagem quantizada). `repr(C, packed)` e sem padding:
/// **6 bytes**. A contagem é log-quantizada em `u16`; use `count()`/`set_count`
/// para ler e escrever em `f32`.
///
/// O `packed` é necessário: `u32 + u16` em `repr(C)` normal teria alinhamento 4
/// e voltaria a 8 bytes. Todos os acessos a campos são por valor (nunca
/// referência), que é seguro em struct empacotada.
#[repr(C, packed)]
#[derive(Clone, Copy, Default)]
pub struct Candidate {
    pub lex: u32,
    pub cnt: u16,
}

impl Candidate {
    #[inline]
    pub fn new(lex: u32, cnt: f32) -> Self {
        Self { lex, cnt: encode_cnt(cnt) }
    }

    /// Contagem em `f32`, decodificada da representação logarítmica.
    #[inline]
    pub fn count(self) -> f32 {
        decode_cnt(self.cnt)
    }

    #[inline]
    pub fn set_count(&mut self, v: f32) {
        self.cnt = encode_cnt(v);
    }
}

impl std::fmt::Debug for Candidate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let lex = self.lex;
        f.debug_struct("Candidate")
            .field("lex", &lex)
            .field("cnt", &self.count())
            .finish()
    }
}

// SAFETY: os únicos campos são `u32` e `u16`, tipos `Pod`; a struct é
// `repr(C, packed)` sem padding e aceita qualquer padrão de bits.
unsafe impl bytemuck::Zeroable for Candidate {}
unsafe impl bytemuck::Pod for Candidate {}

const _: () = assert!(std::mem::size_of::<Candidate>() == 6);

/// Visão emprestada de uma distribuição. Não aloca.
#[derive(Clone, Copy, Debug)]
pub struct CandsView<'a> {
    pub items: &'a [Candidate],
    pub sum: f32,
}

impl<'a> CandsView<'a> {
    #[inline]
    pub fn get(&self, lex: u32) -> Option<f32> {
        self.items
            .binary_search_by_key(&lex, |c| c.lex)
            .ok()
            .map(|i| self.items[i].count())
    }

    #[inline]
    pub fn total(&self) -> f32 {
        self.sum
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
struct Slot {
    /// Metade baixa da chave canônica (a metade alta fica em `key_hi`).
    /// Guardar a chave como dois `u32` mantém o registro em 20 bytes sem
    /// `repr(packed)`; um campo `u64` forçaria alinhamento 8 e padding.
    key_lo: u32,
    key_hi: u32,
    sum: f32,
    /// Início da faixa em `items`.
    off: u32,
    /// Quantos candidatos válidos. A capacidade reservada é sempre
    /// `len.max(2).next_power_of_two()`, então não precisa de campo próprio.
    len: u32,
}

impl Slot {
    #[inline]
    fn key(&self) -> CtxKey {
        (self.key_lo as u64) | ((self.key_hi as u64) << 32)
    }

    #[inline]
    fn set_key(&mut self, key: CtxKey) {
        self.key_lo = key as u32;
        self.key_hi = (key >> 32) as u32;
    }

    /// Capacidade reservada na arena, derivada do comprimento. Um slot recém
    /// criado (`len == 0`) ainda não tem faixa alocada.
    #[inline]
    fn cap(&self) -> usize {
        if self.len == 0 {
            0
        } else {
            (self.len as usize).max(2).next_power_of_two()
        }
    }
}

/// O ganho de memória depende deste layout; se um campo for adicionado,
/// quebre a compilação em vez de crescer silenciosamente.
const _: () = assert!(std::mem::size_of::<Slot>() == 20);

const EMPTY: u32 = u32::MAX;
const MIN_INDEX: usize = 16;

pub struct CtxTable {
    mask: usize,
    index: Vec<u32>,
    slots: Vec<Slot>,
    items: Vec<Candidate>,
}

impl Default for CtxTable {
    fn default() -> Self {
        Self::new()
    }
}

impl CtxTable {
    pub fn new() -> Self {
        Self::with_capacity(0)
    }

    pub fn with_capacity(n: usize) -> Self {
        // Carga alvo ~2/3: `n * 2` dobrava os baldes logo acima de uma potência
        // de dois sem ganho de velocidade perceptível.
        let cap = (n + n / 2).max(MIN_INDEX).next_power_of_two();
        Self {
            mask: cap - 1,
            index: vec![EMPTY; cap],
            slots: Vec::with_capacity(n),
            items: Vec::with_capacity(n + n / 4),
        }
    }

    /// Reserva exata para desserialização: índice pela mesma regra de
    /// `with_capacity`, slots para `n_contexts` e arena para
    /// `arena_capacity` candidatos, incluindo faixas abandonadas por
    /// registros duplicados.
    pub fn with_capacities(n_contexts: usize, arena_capacity: usize) -> Self {
        let mut table = Self::with_capacity(n_contexts);
        table.items = Vec::with_capacity(arena_capacity);
        table
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Total de candidatos válidos, sem visitar a arena.
    pub fn candidate_count(&self) -> usize {
        self.slots.iter().map(|slot| slot.len as usize).sum()
    }

    pub fn clear(&mut self) {
        self.index.fill(EMPTY);
        self.slots.clear();
        self.items.clear();
    }

    /// Bytes ocupados por índice + registros + arena.
    pub fn memory_bytes(&self) -> usize {
        self.index.len() * 4 + self.slots.len() * std::mem::size_of::<Slot>()
            + self.items.len() * std::mem::size_of::<Candidate>()
    }

    /// Bytes do índice quente sozinho.
    pub fn index_bytes(&self) -> usize {
        self.index.len() * 4
    }

    #[inline]
    fn home(&self, key: CtxKey) -> usize {
        let mut x = key.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        x ^= x >> 29;
        (x as usize) & self.mask
    }

    #[inline]
    fn find(&self, key: CtxKey) -> Option<usize> {
        let mut i = self.home(key);
        loop {
            let s = self.index[i];
            if s == EMPTY {
                return None;
            }
            if self.slots[s as usize].key() == key {
                return Some(s as usize);
            }
            i = (i + 1) & self.mask;
        }
    }

    fn grow(&mut self) {
        let cap = self.index.len() * 2;
        let mut index = vec![EMPTY; cap];
        let mask = cap - 1;
        for (s, slot) in self.slots.iter().enumerate() {
            let mut x = slot.key().wrapping_mul(0x9E37_79B9_7F4A_7C15);
            x ^= x >> 29;
            let mut i = x as usize & mask;
            while index[i] != EMPTY {
                i = (i + 1) & mask;
            }
            index[i] = s as u32;
        }
        self.mask = mask;
        self.index = index;
    }

    fn find_or_insert(&mut self, key: CtxKey) -> usize {
        // Cresce antes de passar de ~3/4 de ocupação. A sondagem linear ainda
        // é barata nessa carga e economiza uma potência de dois inteira.
        if (self.slots.len() + 1) * 4 > self.index.len() * 3 {
            self.grow();
        }
        let mut i = self.home(key);
        loop {
            let s = self.index[i];
            if s == EMPTY {
                let sid = self.slots.len();
                assert!(sid < u32::MAX as usize, "CtxTable cheia demais para u32");
                let mut slot = Slot::default();
                slot.set_key(key);
                self.slots.push(slot);
                self.index[i] = sid as u32;
                return sid;
            }
            if self.slots[s as usize].key() == key {
                return s as usize;
            }
            i = (i + 1) & self.mask;
        }
    }

    fn grow_slot(&mut self, s: usize) {
        let old_off = self.slots[s].off as usize;
        let len = self.slots[s].len as usize;
        // A capacidade cresce para caber o próximo elemento: é sempre a
        // potência de dois seguinte a `len + 1`.
        let new_cap = (len + 1).max(2).next_power_of_two();
        let new_off = self.items.len();
        assert!(new_off + new_cap < u32::MAX as usize, "arena de candidatos > 4 G");
        self.items
            .resize(new_off + new_cap, Candidate::default());
        if len > 0 {
            self.items.copy_within(old_off..old_off + len, new_off);
        }
        self.slots[s].off = new_off as u32;
    }

    fn add_to_slot(&mut self, s: usize, lex: u32, delta: f32) {
        let off = self.slots[s].off as usize;
        let len = self.slots[s].len as usize;
        match self.items[off..off + len].binary_search_by_key(&lex, |c| c.lex) {
            Ok(i) => {
                let c = &mut self.items[off + i];
                if delta == 1.0 {
                    c.cnt = NEXT_CNT[c.cnt as usize];
                } else {
                    c.set_count(c.count() + delta);
                }
                self.slots[s].sum += delta;
            }
            Err(i) => {
                if len == self.slots[s].cap() {
                    self.grow_slot(s);
                }
                let off = self.slots[s].off as usize;
                let len = self.slots[s].len as usize;
                self.items.copy_within(off + i..off + len, off + i + 1);
                self.items[off + i] = if delta == 1.0 {
                    Candidate { lex, cnt: NEXT_CNT[0] }
                } else {
                    Candidate::new(lex, delta)
                };
                self.slots[s].len = len as u32 + 1;
                self.slots[s].sum += delta;
            }
        }
    }

    /// Insere ou acumula um candidato. Cria o contexto se não existir.
    pub fn add(&mut self, key: CtxKey, lex: u32, delta: f32) {
        let s = self.find_or_insert(key);
        self.add_to_slot(s, lex, delta);
    }

    /// Atualiza apenas se o contexto **e** o candidato já existirem.
    /// É o que `reinforce` faz: reforço não cria memória nova.
    pub fn add_existing(&mut self, key: CtxKey, lex: u32, delta: f32, floor: f32) -> bool {
        let Some(s) = self.find(key) else { return false };
        let off = self.slots[s].off as usize;
        let len = self.slots[s].len as usize;
        let Ok(i) = self.items[off..off + len].binary_search_by_key(&lex, |c| c.lex) else {
            return false;
        };
        let old = self.items[off + i].count();
        let new = (old + delta).max(floor);
        self.items[off + i].set_count(new);
        self.slots[s].sum += new - old;
        true
    }

    #[inline]
    pub fn get(&self, key: CtxKey) -> Option<CandsView<'_>> {
        let s = self.find(key)?;
        let off = self.slots[s].off as usize;
        let len = self.slots[s].len as usize;
        Some(CandsView {
            items: &self.items[off..off + len],
            sum: self.slots[s].sum,
        })
    }

    /// Insere um registro completo (usado na desserialização).
    pub fn insert_record(&mut self, key: CtxKey, sum: f32, items: &mut Vec<Candidate>) {
        items.sort_unstable_by_key(|c| c.lex);
        let s = self.find_or_insert(key);
        let len = items.len();
        let cap = if len == 0 {
            0
        } else {
            len.max(2).next_power_of_two()
        };
        let off = self.items.len();
        self.items.resize(off + cap, Candidate::default());
        self.items[off..off + len].copy_from_slice(items);
        self.slots[s].off = off as u32;
        self.slots[s].len = len as u32;
        self.slots[s].sum = sum;
    }

    /// Insere um registro escrevendo candidatos direto na arena.
    ///
    /// `fill` recebe exatamente `len` posições e deve preenchê-las todas.
    /// A fatia é ordenada no lugar, como em `insert_record`. Chave duplicada
    /// sobrescreve o registro anterior e abandona a faixa antiga.
    pub fn insert_record_with(
        &mut self,
        key: CtxKey,
        sum: f32,
        len: usize,
        fill: impl FnOnce(&mut [Candidate]),
    ) {
        let s = self.find_or_insert(key);
        let cap = if len == 0 {
            0
        } else {
            len.max(2).next_power_of_two()
        };
        let off = self.items.len();
        assert!(off + cap < u32::MAX as usize, "arena de candidatos > 4 G");
        self.items.resize(off + cap, Candidate::default());
        fill(&mut self.items[off..off + len]);
        self.items[off..off + len].sort_unstable_by_key(|c| c.lex);
        self.slots[s].off = off as u32;
        self.slots[s].len = len as u32;
        self.slots[s].sum = sum;
    }

    /// Itera em ordem de slot (determinística para a mesma sequência de inserção).
    pub fn iter(&self) -> impl Iterator<Item = (CtxKey, &[Candidate], f32)> + '_ {
        self.slots.iter().map(move |s| {
            let off = s.off as usize;
            let len = s.len as usize;
            (s.key(), &self.items[off..off + len], s.sum)
        })
    }

    /// Procura o candidato dentro do contexto e devolve a contagem.
    #[inline]
    pub fn get_cand(&self, key: CtxKey, lex: u32) -> Option<f32> {
        self.get(key)?.get(lex)
    }

    /// Soma de referência do contexto, sem montar a visão.
    #[inline]
    pub fn sum(&self, key: CtxKey) -> Option<f32> {
        self.find(key).map(|s| self.slots[s].sum)
    }
}

/// Mescla `outra` (ordenada) dentro de `dst` (ordenada), somando `peso`.
pub fn merge_sorted(dst: &mut Vec<Candidate>, outra: &[Candidate], peso: f32) {
    if outra.is_empty() {
        return;
    }
    if dst.is_empty() {
        dst.extend_from_slice(outra);
        if peso != 1.0 {
            for c in dst.iter_mut() {
                c.set_count(c.count() * peso);
            }
        }
        return;
    }
    let mut merged = Vec::with_capacity(dst.len() + outra.len());
    let (mut i, mut j) = (0, 0);
    while i < dst.len() && j < outra.len() {
        let li = dst[i].lex;
        let lj = outra[j].lex;
        match li.cmp(&lj) {
            std::cmp::Ordering::Less => {
                merged.push(dst[i]);
                i += 1;
            }
            std::cmp::Ordering::Greater => {
                let mut c = outra[j];
                c.set_count(c.count() * peso);
                merged.push(c);
                j += 1;
            }
            std::cmp::Ordering::Equal => {
                let mut c = dst[i];
                let v = c.count() + outra[j].count() * peso;
                c.set_count(v);
                merged.push(c);
                i += 1;
                j += 1;
            }
        }
    }
    merged.extend_from_slice(&dst[i..]);
    for c in &outra[j..] {
        let mut c = *c;
        c.set_count(c.count() * peso);
        merged.push(c);
    }
    *dst = merged;
}

/// Chave canônica de um contexto, exposta para quem já tem os `u128` na mão.
pub fn key_of(ctx: &[u128]) -> CtxKey {
    use crate::amadeus_m::compact::chave;
    chave(ctx)
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabelas_de_contagem_sao_exatas_para_todo_u16() {
        for q in 0..=u16::MAX {
            assert_eq!(decode_cnt(q).to_bits(), decode_cnt_formula(q).to_bits());
            assert_eq!(NEXT_CNT[q as usize], encode_cnt(decode_cnt_formula(q) + 1.0));
            assert_eq!(encode_cnt(decode_cnt(q)), q);
        }
        assert_eq!(NEXT_CNT[u16::MAX as usize], u16::MAX);
    }

    #[test]
    fn incremento_unitario_usa_transicao_exata() {
        let mut table = CtxTable::new();
        table.add(42, 7, 1.0);
        let cnt = table.get(42).unwrap().items[0].cnt;
        assert_eq!(cnt, NEXT_CNT[0]);
        for _ in 0..100 {
            table.add(42, 7, 1.0);
        }
        let mut expected = NEXT_CNT[0];
        for _ in 0..100 {
            expected = NEXT_CNT[expected as usize];
        }
        let cnt = table.get(42).unwrap().items[0].cnt;
        assert_eq!(cnt, expected);
        assert_eq!(table.candidate_count(), 1);
    }

    #[test]
    fn insert_record_with_ordena_e_sobrescreve_duplicata() {
        let mut table = CtxTable::with_capacities(2, 8);
        table.insert_record_with(9, 3.0, 2, |items| {
            items[0] = Candidate::new(20, 1.0);
            items[1] = Candidate::new(10, 2.0);
        });
        let view = table.get(9).unwrap();
        assert_eq!(view.items.iter().map(|c| c.lex).collect::<Vec<_>>(), vec![10, 20]);
        table.insert_record_with(9, 1.0, 1, |items| {
            items[0] = Candidate::new(30, 1.0);
        });
        let view = table.get(9).unwrap();
        assert_eq!(view.items.len(), 1);
        let lex = view.items[0].lex;
        assert_eq!(lex, 30);
        assert_eq!(table.candidate_count(), 1);
    }
}
