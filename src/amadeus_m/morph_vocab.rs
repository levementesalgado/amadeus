use std::collections::HashMap;

/// Vocabulário morfológico expandido do português
/// ~600 afixos + ~500 raízes = ~1100 componentes
/// Cada componente → 32-bit hash → palavra = XOR dos bits

// ═══════════════════════════════════════════════════════
// PREFIXOS (~80)
// ═══════════════════════════════════════════════════════

const PREFIXES: &[&str] = &[
    // Negação / oposição
    "anti", "contra", "des", "dis", "in", "im", "ir", "non",
    // Direção / movimento
    "ad", "co", "com", "con", "de", "en", "ent", "ex",
    "inter", "intra", "meta", "para", "per", "por", "pre",
    "pro", "re", "retro", "semi", "sub", "super", "supra",
    "trans", "ultra",
    // Tamanho / intensidade
    "hiper", "macro", "micro", "mini", "multi", "omni",
    "poli", "proto", "pseudo",
    // Tempo
    "pós", "pré", "ante", "neo", "paleo",
    // Número
    "bi", "di", "mono", "poli", "tri", "uni", "tetra", "penta",
    "hexa", "hepta", "octa", "ennea", "deca",
    // Origem / relação
    "auto", "eu", "hetero", "iso", "tele", "vice",
    // Verbais
    "entre", "sobre", "sob", "pos", "des",
    // Técnico
    "aero", "astro", "bio", "geo", "foto", "video",
    "eletro", "electro", "mega", "giga", "tera",
    // Outros
    "a", "o", "u",
];

// ═══════════════════════════════════════════════════════
// SUFIXOS (~120)
// ═══════════════════════════════════════════════════════

const SUFFIXES: &[&str] = &[
    // ═══ NOMINAIS ═══
    // Ação / processo
    "ação", "ções", "agem", "agens", "amento", "amentos",
    "imento", "imentos", "ada", "adas", "ida", "idas",
    // Qualidade / estado
    "dade", "dades", "ice", "ices", "eza", "ezas",
    "ismo", "ismos", "ista", "istas", "or", "ores",
    "ência", "ências", "ância", "ânncias",
    // Profissão / agente
    "eiro", "eira", "eiro", "eiras", "ista", "istas",
    "ador", "adora", "adores", "ante", "antes",
    // Coletivo
    "al", "ais", "el", "eis", "ol", "óis",
    "il", "is", "ul", "uis", "ар",
    // Diminutivo
    "inho", "inha", "inhos", "inhas",
    "ito", "ita", "itos", "itas",
    "eta", "etas", "ote", "otes",
    // Aumentativo
    "ão", "ãos", "ona", "onas",
    "arra", "arras", "alhão",
    // Relação
    "eiro", "eira", "ário", "ários",
    "al", "ar", "ial", "ista",
    // ═══ VERBAIS ═══
    // Infinitivo
    "ar", "er", "ir", "or",
    // Gerúndio
    "ando", "endo", "indo", "ondo",
    // Particípio
    "ado", "ados", "ada", "adas",
    "ido", "idos", "ida", "idas",
    // Presente
    "o", "a", "os", "as", "e", "ás", "és", "ís", "amos", "emos", "imos",
    "ais", "eis", "is", "am", "em",
    // Pretérito
    "ei", "aste", "ou", "aram", "eram", "iram", "aste", "iste",
    "eu", "iu", "i", "imos", "istes", "astes",
    // Imperfeito
    "ava", "avas", "ávamos", "áveis", "avam",
    "ia", "ias", "íamos", "íeis", "iam",
    // Mais-que-perfeito
    "ara", "aras", "áramos", "áreis", "aram",
    "era", "eras", "éramos", "éreis", "eram",
    "ira", "iras", "íramos", "íreis", "iram",
    // Futuro do subjuntivo / condicional
    "aria", "arias", "aríamos", "aríeis", "ariam",
    "eria", "erias", "eríamos", "eríeis", "eriam",
    "iria", "irias", "iríamos", "iríeis", "iriam",
    // Futuro
    "arei", "aremos", "ará", "arás", "arão",
    "erei", "eremos", "erá", "erás", "erão",
    "irei", "iremos", "irá", "irás", "irão",
    // ═══ ADJETAIVAIS ═══
    "oso", "osa", "osos", "osas",
    "ível", "íveis", "ável", "áveis",
    "al", "ais", "el", "eis", "il", "is",
    "ento", "enta", "entos",
    "mento", "mentos", "nal", "nais",
    "ico", "ica", "icos", "icas",
    "vel", "veis", "il", "is",
    // ═══ ADVERBIAIS ═══
    "mente", "mentes",
    // ═══ GRAU ═══
    "íssimo", "íssima", "íssimos", "íssimas",
    "érrimo", "érrima",
    // ═══ NEGAÇÃO ═══
    "ável", "ível",
];

// ═══════════════════════════════════════════════════════
// RAÍZES (~500) — verbos, substantivos, adjetivos frequentes
// ═══════════════════════════════════════════════════════

const ROOTS: &[&str] = &[
    // ═══ VERBOS AUXILIARES / LINKING ═══
    "ser", "estar", "ter", "haver", "ficar", "andar",
    "est", "hav", "sej", "for",
    // ═══ VERBOS DE AÇÃO BÁSICA ═══
    "fazer", "dizer", "ir", "vir", "dar", "ver",
    "faz", "faz", "sab", "pod", "quer", "ach", "traz",
    "servir", "serv",
    "saber", "poder", "querer", "achar", "trazer",
    "colocar", "começar", "voltar", "partir", "entrar",
    "coloc", "começ", "volt", "part", "entr", "sa", "olh", "corr", "sent",
    "sair", "olhar", "correr", "sentir", "passar",
    "ler", "escrever", "comer", "beber", "dormir",
    "escrev", "com", "beb", "dorm", "abr", "fech",
    "abrir", "fechar", "ligar", "desligar", "lig",
    "pagar", "cobrar", "ganhar", "perder", "ganh",
    "pag", "ganh", "perd",
    "perd", "vender", "comprar", "compr", "vend",
    "trabalhar", "trabalh", "estudar", "estud",
    "ensinar", "ensin", "aprender", "aprend",
    "pensar", "pens", "crer", "acreditar", "acredit",
    "conhecer", "conhec", "viver", "viv",
    "morrer", "morr", "nascer", "nasc",
    "cantar", "cant", "dançar", "danç",
    "jogar", "jog", "correr", "cor",
    "andar", "and", "dizer", "diz",
    "falar", "fal", "ouvir", "ouv",
    "ver", "vi", "vir", "v",
    "dar", "d", "ter", "t",
    "ir", "vai", "ser", "s",
    // ═══ SUBSTANTIVOS — Corpo ═══
    "olho", "olhos", "mão", "mãos", "pé", "pés",
    "cabeça", "cabeç", "corpo", "coraç",
    "boca", "nariz", "orelha", "dente",
    "lingua", "sangue", "osso", "pele",
    // ═══ SUBSTANTIVOS — Natureza ═══
    "sol", "lua", "estrela", "céu",
    "mar", "rio", "lago", "montanha",
    "árvore", "floresta", "pedra", "terra",
    "fogo", "ar", "água", "vento",
    "dia", "noite", "manhã", "tarde",
    "ano", "mês", "semana", "hora",
    "tempo", "vez", "momento", "época",
    // ═══ SUBSTANTIVOS — Sociedade ═══
    "homem", "mulher", "criança", "pessoa",
    "gente", "família", "pai", "mãe",
    "filho", "filha", "irmão", "irmã",
    "amigo", "amiga", "vizinho", "vizinha",
    "rei", "rainha", "príncipe", "princesa",
    "presidente", "ministro", "governo",
    "cidade", "país", "mundo", "terra",
    "letra", "palavra", "língua", "texto",
    "livro", "página", "história", "caso",
    "vida", "morte", "amor", "odio",
    "razão", "verdade", "mentira", "justiça",
    "lei", "direito", "dever", "liberdade",
    "trabalho", "emprego", "ofício", "serviço",
    "casa", "morada", "lar", "quarto",
    "rua", "praça", "estrada", "caminho",
    "escola", "aula", "professor", "aluno",
    "igreja", "templo", "altar", "deus",
    "guerra", "paz", "exército", "soldado",
    "dinheiro", "preço", "valor", "moeda",
    "comida", "pão", "carne", "fruta",
    "roupa", "vestido", "sapato", "chapéu",
    "instrumento", "ferramenta", "máquina",
    "animal", "cachorro", "gato", "pássaro",
    "peixe", "inseto", "mosca", "formiga",
    // ═══ ADJETIVOS COMUNS ═══
    "bom", "boa", "mau", "má",
    "grande", "pequeno", "nova", "novo",
    "velho", "jovem", "rico", "pobre",
    "forte", "fraco", "rápido", "lento",
    "quente", "frio", "claro", "escuro",
    "alto", "baixo", "longo", "curto",
    "profundo", "raso", "largo", "estreito",
    "duro", "mole", "suave", "áspero",
    "limpo", "sujo", "bonito", "feio",
    "verdadeiro", "falso", "certo", "errado",
    "feliz", "triste", "alegre", "calmo",
    "novo", "antigo", "primeiro", "último",
    "melhor", "pior", "maior", "menor",
    "próximo", "distante", "perto", "longe",
    // ═══ ADVÉRBIOS ═══
    "não", "sim", "aqui", "ali",
    "onde", "quando", "como", "porque",
    "muito", "pouco", "mais", "menos",
    "sempre", "nunca", "já", "ainda",
    "bem", "mal", "depressa", "devagar",
    "antes", "depois", "agora", "então",
    "também", "também", "apenas", "só",
    "quase", "talvez", "certamente",
    "realmente", "efetivamente", "possivelmente",
    // ═══ PREPOSIÇÕES / CONJUNÇÕES ═══
    "de", "do", "da", "dos", "das",
    "em", "no", "na", "nos", "nas",
    "a", "ao", "à", "aos", "às",
    "por", "para", "com", "sem",
    "sobre", "sob", "entre", "até",
    "depois", "antes", "durante",
    "porque", "porquê", "pois", "mas",
    "e", "ou", "nem", "se",
    "que", "como", "quando", "onde",
    // ═══ PRONOMES ═══
    "eu", "tu", "ele", "ela", "nós",
    "vocês", "eles", "elas", "me",
    "te", "se", "lhe", "nos",
    // ═══ NÚMEROS ═══
    "um", "dois", "três", "quatro",
    "cinco", "seis", "sete", "oito",
    "nove", "dez", "vinte", "trinta",
    "quarenta", "cinquenta", "sessenta",
    "setenta", "oitenta", "noventa",
    "cem", "mil", "milhão", "bilhão",
    // ═══ PALAVRAS DE USO FREQUENTE ═══
    "todo", "toda", "todos", "todas",
    "outro", "outra", "outros", "outras",
    "mesmo", "mesma", "próprio", "própria",
    "certo", "certa", "tal", "tais",
    "cada", "qual", "quais", "quanto",
    "quanta", "quantos", "quantas",
    "que", "qual", "quem", "onde",
    "este", "esta", "estes", "estas",
    "esse", "essa", "esses", "essas",
    "aquele", "aquela", "aqueles", "aquelas",
    "isto", "isso", "aquilo",
    // ═══ COBERTURA DO CORPUS EMBUTIDO (mede_compiler) ═══
    "pret", "branc", "amarel", "vermelh",
    "tapet", "brinc", "jardim", "menin", "estudant", "tranquila",
    "tranquilo", "empres", "diretor", "acord", "chov", "cas",
    "sala", "mesa", "biblioteca", "computador", "memória",
    "sistema", "dad", "maquin", "process", "model", "informaç",
    "morfológ", "hipercub", "milissegund", "estável", "facil",
    "signific", "melhor", "coer", "origin", "complet", "palavr",
    "padra", "dificil", "difícil", "professora",
    "professor", "crianç", "parqu", "obrig",
    "amadurec", "precis", "trabalh",
];


pub struct AffixVocabulary {
    pub prefix_to_id: HashMap<String, u32>,
    pub suffix_to_id: HashMap<String, u32>,
    pub root_to_id: HashMap<String, u32>,
    pub id_to_affix: HashMap<u32, String>,
    pub affix_bits: HashMap<u32, u32>,
    pub next_id: u32,
}

impl AffixVocabulary {
    pub fn new() -> Self {
        let mut v = Self {
            prefix_to_id: HashMap::new(),
            suffix_to_id: HashMap::new(),
            root_to_id: HashMap::new(),
            id_to_affix: HashMap::new(),
            affix_bits: HashMap::new(),
            next_id: 1,
        };

        for prefix in PREFIXES {
            v.register_affix(prefix, "prefix");
        }
        for suffix in SUFFIXES {
            v.register_affix(suffix, "suffix");
        }
        for root in ROOTS {
            v.register_affix(root, "root");
        }

        // Inventário induzido (Morfessor, Fase 4C): raízes extras via
        // `AMADEUS_EXTRA_ROOTS` (caminho do arquivo, uma raiz por linha,
        // dedup pelos `register_affix`). Sem a var, só built-ins.
        if let Ok(path) = std::env::var("AMADEUS_EXTRA_ROOTS") {
            if let Ok(content) = std::fs::read_to_string(&path) {
                let mut n = 0usize;
                for line in content.lines() {
                    let r = line.trim().to_lowercase();
                    if r.is_empty() || r.starts_with('#') || r.len() < 3 { continue; }
                    v.register_affix(&r, "root");
                    n += 1;
                }
                eprintln!("  AMADEUS_EXTRA_ROOTS: {} raízes extras ({})", n, path);
            }
        }

        v.generate_affix_bits();
        v
    }

    fn register_affix(&mut self, affix: &str, kind: &str) {
        if self.prefix_to_id.contains_key(affix)
            || self.suffix_to_id.contains_key(affix)
            || self.root_to_id.contains_key(affix)
        {
            return;
        }

        let id = self.next_id;
        self.next_id += 1;
        self.id_to_affix.insert(id, affix.to_string());

        match kind {
            "prefix" => { self.prefix_to_id.insert(affix.to_string(), id); }
            "suffix" => { self.suffix_to_id.insert(affix.to_string(), id); }
            "root" => { self.root_to_id.insert(affix.to_string(), id); }
            _ => {}
        }
    }

    fn generate_affix_bits(&mut self) {
        for (&id, affix) in &self.id_to_affix.clone() {
            let bits = self.affix_hash(affix);
            self.affix_bits.insert(id, bits);
        }
    }

    /// Hash determinístico: cada afixo → 32 bits únicos
    /// Bits codificam: comprimento, vogais, consoantes, padrão
    fn affix_hash(&self, affix: &str) -> u32 {
        let mut h: u32 = 0x811c9dc5;
        for byte in affix.bytes() {
            h ^= byte as u32;
            h = h.wrapping_mul(0x01000193);
        }

        let chars: Vec<char> = affix.chars().collect();
        let len = chars.len() as u32;

        // Bits 0-5: comprimento (0-63)
        let mut bits = len & 0x3F;

        // Bits 6-13: primeira letra (a-z)
        if let Some(&first) = chars.first() {
            if first.is_ascii_lowercase() {
                bits |= ((first as u32 - 'a' as u32) & 0x1F) << 6;
            }
        }

        // Bits 14-21: última letra
        if let Some(&last) = chars.last() {
            if last.is_ascii_lowercase() {
                bits |= ((last as u32 - 'a' as u32) & 0x1F) << 14;
            }
        }

        // Bits 22-25: número de vogais
        let vowels = chars.iter().filter(|c| "aeiou".contains(**c)).count() as u32;
        bits |= (vowels & 0x0F) << 22;

        // Bits 26-29: número de consoantes
        let consonants = chars.iter().filter(|c| c.is_ascii_lowercase() && !"aeiou".contains(**c)).count() as u32;
        bits |= (consonants & 0x0F) << 26;

        // Bits 30-31: tipo (00=prefix, 01=suffix, 10=root)
        // Será preenchido depois se necessário

        bits ^ h
    }

    /// Decomposição canônica em strings: maior prefixo e maior sufixo que
    /// deixem uma raiz com pelo menos 3 caracteres. Diferente de `decompose`,
    /// não exige que a raiz esteja no inventário — serve também para dar
    /// código às raízes desconhecidas.
    ///
    /// Sufixos de uma letra são aceitos apenas para flexão (`a`, `o`, `e`, `s`),
    /// porque `as`/`os`/`es` já são cobertos pelos sufixos de duas letras.
    pub fn split(&self, word: &str) -> (Option<String>, String, Option<String>) {
        let w = word.to_lowercase();
        let chars: Vec<char> = w.chars().collect();
        let n = chars.len();
        if n < 5 {
            return (None, w, None);
        }

        let max_affix = 8usize.min(n.saturating_sub(3));
        let mut plens = vec![0usize];
        for plen in 2..=max_affix {
            let p: String = chars[..plen].iter().collect();
            if self.prefix_to_id.contains_key(&p) {
                plens.push(plen);
            }
        }
        let mut slens = vec![0usize];
        for slen in 1..=max_affix {
            let s: String = chars[n - slen..].iter().collect();
            if slen == 1 && !matches!(s.as_str(), "a" | "o" | "e" | "s") {
                continue;
            }
            if self.suffix_to_id.contains_key(&s) {
                slens.push(slen);
            }
        }

        let mut best: Option<(i32, Option<String>, String, Option<String>)> = None;
        for &plen in &plens {
            for &slen in &slens {
                if plen + slen == 0 || n < plen + slen + 3 {
                    continue;
                }
                let root: String = chars[plen..n - slen].iter().collect();
                if root.chars().count() < 3 {
                    continue;
                }
                let prefix = if plen > 0 {
                    Some(chars[..plen].iter().collect::<String>())
                } else {
                    None
                };
                let suffix = if slen > 0 {
                    Some(chars[n - slen..].iter().collect::<String>())
                } else {
                    None
                };
                // Raiz conhecida domina. Sem ela, afixos mais longos valem
                // mais que uma raiz artificialmente longa (evita `co+rrend+o`
                // em "correndo").
                let known = self.root_to_id.contains_key(&root) as i32;
                let score = known * 1000
                    + root.chars().count() as i32 * 2
                    + (plen + slen) as i32 * 3;
                if best.as_ref().map_or(true, |b| score > b.0) {
                    best = Some((score, prefix, root, suffix));
                }
            }
        }

        best.map(|(_, p, r, s)| (p, r, s))
            .unwrap_or((None, w, None))
    }

    /// Decompor palavra em (prefix_id, root_id, suffix_id)
    /// Algoritmo guloso: maior prefixo + maior sufixo = raiz
    pub fn decompose(&self, word: &str) -> (Option<u32>, Option<u32>, Option<u32>) {
        let (p, r, s) = self.split(word);
        (
            p.and_then(|x| self.prefix_to_id.get(&x).copied()),
            self.root_to_id.get(&r).copied(),
            s.and_then(|x| self.suffix_to_id.get(&x).copied()),
        )
    }

    /// Embedding de palavra = XOR dos bits dos seus morfemas.
    ///
    /// Usa as strings (e não os IDs) para que uma raiz desconhecida também
    /// contribua. Sem isso, duas palavras diferentes com os mesmos afixos
    /// recebiam exatamente o mesmo código.
    pub fn word_embedding(&self, word: &str) -> u32 {
        let (prefix, root, suffix) = self.split(word);

        let mut embedding: u32 = 0;
        if let Some(p) = prefix {
            embedding ^= self.affix_hash(&p);
        }
        if !root.is_empty() {
            embedding ^= self.affix_hash(&root);
        }
        if let Some(s) = suffix {
            embedding ^= self.affix_hash(&s);
        }

        if embedding == 0 {
            embedding = self.affix_hash(word);
        }

        embedding
    }

    /// Similaridade morfológica: quantos afixos compartilham?
    pub fn morphological_similarity(&self, word1: &str, word2: &str) -> f32 {
        let (p1, r1, s1) = self.split(word1);
        let (p2, r2, s2) = self.split(word2);

        let mut score = 0.0f32;
        let mut total = 0.0f32;

        // Prefixo: 0.25
        total += 0.25;
        if p1.is_some() && p1 == p2 { score += 0.25; }

        // Raiz: 0.50 (mais importante)
        total += 0.50;
        if !r1.is_empty() && r1 == r2 { score += 0.50; }

        // Sufixo: 0.25
        total += 0.25;
        if s1.is_some() && s1 == s2 { score += 0.25; }

        score / total
    }

    /// Encontrar k palavras mais similares morfologicamente
    pub fn find_similar(&self, word: &str, vocabulary: &[String], k: usize) -> Vec<(String, f32)> {
        let mut candidates: Vec<(String, f32)> = vocabulary.iter()
            .filter(|w| *w != word)
            .map(|w| (w.clone(), self.morphological_similarity(word, w)))
            .filter(|(_, sim)| *sim > 0.0)
            .collect();

        candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap());
        candidates.truncate(k);
        candidates
    }

    /// Estatísticas
    pub fn stats(&self) -> AffixStats {
        AffixStats {
            n_prefixes: self.prefix_to_id.len(),
            n_suffixes: self.suffix_to_id.len(),
            n_roots: self.root_to_id.len(),
            n_total: self.next_id as usize - 1,
        }
    }

    /// Decompor e mostrar como string legível
    pub fn decompose_str(&self, word: &str) -> String {
        let (p, r, s) = self.decompose(word);
        let p_str = p.map(|id| self.id_to_affix[&id].as_str()).unwrap_or("-");
        let r_str = r.map(|id| self.id_to_affix[&id].as_str()).unwrap_or("-");
        let s_str = s.map(|id| self.id_to_affix[&id].as_str()).unwrap_or("-");
        format!("{} = {}+{}+{}", word, p_str, r_str, s_str)
    }
}

pub struct AffixStats {
    pub n_prefixes: usize,
    pub n_suffixes: usize,
    pub n_roots: usize,
    pub n_total: usize,
}

impl std::fmt::Display for AffixStats {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Vocabulário morfológico: {} prefixos + {} sufixos + {} raízes = {} componentes",
            self.n_prefixes, self.n_suffixes, self.n_roots, self.n_total
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decompose() {
        let v = AffixVocabulary::new();
        println!("{}", v.decompose_str("invisível"));
        println!("{}", v.decompose_str("desconhecido"));
        println!("{}", v.decompose_str("bonitas"));
        println!("{}", v.decompose_str("correndo"));
        println!("{}", v.decompose_str("brasileiro"));
        println!("{}", v.decompose_str("anticonstitucionalmente"));
        println!("{}", v.decompose_str("microcomputador"));
        println!("{}", v.decompose_str("desenvolvimento"));
        println!("{}", v.decompose_str("internacionalização"));
    }

    #[test]
    fn test_similarity() {
        let v = AffixVocabulary::new();

        let pairs = vec![
            ("casa", "casas"),
            ("bonito", "bonita"),
            ("invisível", "visível"),
            ("correr", "correndo"),
            ("desconhecido", "conhecido"),
            ("casa", "carro"),
        ];

        for (w1, w2) in &pairs {
            let sim = v.morphological_similarity(w1, w2);
            println!("{} vs {}: {:.2}", w1, w2, sim);
        }
    }
}
