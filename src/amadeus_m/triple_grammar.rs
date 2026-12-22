use std::collections::HashMap;
use std::fs;
use crate::amadeus_m::token7::Token7;
use crate::amadeus_m::syntax::assign_dependencies;
use crate::amadeus_m::hierarchical::HierarchicalCubo;

const FORMAT_VERSION: u32 = 5; // v5: lex 24 bits, unigram linear, lexicon.all (Fase 1)
/// Versão do blob do CUBO. v2 = chave u64 canônico (antes v1 usava Vec<u128>).
const CUBO_BLOB_VERSION: u32 = 2;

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
    // Bigramas: P(next | prev2, prev1)
    pub context_bigrams: HashMap<(u32, u32), HashMap<u32, f32>>,
    pub context_totals: HashMap<(u32, u32), f32>,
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
            context_bigrams: HashMap::new(),
            context_totals: HashMap::new(),
            unigrams: HashMap::new(),
            topic_graph: 0,
            topic_momentum: 0.8,
            recent_graphs: Vec::new(),
            cohesion_alpha: 0.4,
            lex_forms: Vec::new(),
            form_to_id: HashMap::new(),
            id_morph_form: HashMap::new(),
            factored: None,
            snn_passos: 0,
            snn_mantidos: 0,
            snn_ctx_weight: 0.0,
            snn_factored: std::env::var("AMADEUS_SNN_FATORADO").is_ok_and(|v| v == "1"),
            morph_canonico: std::env::var("AMADEUS_MORPH_CANONICO").is_ok_and(|v| v == "1"),
            restrito: std::env::var("AMADEUS_RESTRITO").is_ok_and(|v| v == "1"),
        }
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
        let net = self.snn.as_mut().unwrap();
        let enc = self.snn_enc.as_ref().unwrap();
        crate::amadeus_m::snn::snn_sample_lex(
            net, enc, morph, syn_func, style,
            candidate, self.temperature, self.exploration_rate, &mut self.rng,
        )
    }

    /// SNN recorrente: mantém membrana entre tokens
    pub fn snn_sample_recurrent(&mut self, morph: u16, syn_func: u8, style: u16, candidate: u32) -> u32 {
        let net = self.snn.as_mut().unwrap();
        let enc = self.snn_enc.as_ref().unwrap();
        crate::amadeus_m::snn::snn_sample_lex_recurrent(
            net, enc, morph, syn_func, style,
            candidate, self.temperature, self.exploration_rate, &mut self.rng,
        )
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

    // ─── Amostragem com contexto (bigramas) ───
    pub fn sample_lex_with_context(
        &mut self,
        morph: u16,
        syn_func: u8,
        style: u16,
        cls: u8,
        candidate: u32,
        prev2_lex: u32,
        prev1_lex: u32,
        context_weight: f32,
    ) -> u32 {
        // 1. Distribuição morfológica do grammar
        let key_exact = (morph, syn_func, style);
        let key_css = (cls, syn_func, style);
        let key_cs = (cls, syn_func);

        let morph_dist: Vec<(u32, f32)> = self.lexicon.get(&key_exact)
            .or(self.lexicon_cls_syn_style.get(&key_css))
            .or(self.lexicon_cls_syn.get(&key_cs))
            .or(self.lexicon_class.get(&cls))
            .map(|m| {
                let total: f32 = m.values().sum();
                if total > 0.0 {
                    m.iter().map(|(&id, &count)| (id, count / total)).collect()
                } else {
                    Vec::new()
                }
            })
            .unwrap_or_default();

        // 2. Distribuição de contexto (bigramas)
        let ctx_key = (prev2_lex, prev1_lex);
        let ctx_dist: Vec<(u32, f32)> = if let Some(candidates) = self.context_bigrams.get(&ctx_key) {
            let total = self.context_totals.get(&ctx_key).copied().unwrap_or(1.0);
            candidates.iter().map(|(&id, &count)| (id, count / total)).collect()
        } else {
            // Fallback: bigramas por classe (P(next | prev_class))
            let prev1_class = self.lex_to_class.get(&prev1_lex).copied().unwrap_or(0);
            let mut class_words: Vec<(u32, f32)> = Vec::new();
            for (&id, &cls) in &self.lex_to_class {
                if cls == prev1_class && id != prev1_lex {
                    let freq = self.unigrams.get(&id).copied().unwrap_or(0.0);
                    if freq > 0.0 {
                        class_words.push((id, freq));
                    }
                }
            }
            let total: f32 = class_words.iter().map(|(_, f)| f).sum();
            if total > 0.0 {
                class_words.iter().map(|&(id, f)| (id, f / total * 0.5)).collect()
            } else {
                Vec::new()
            }
        };

        // 3. Combinar distribuições
        let mut combined: HashMap<u32, f32> = HashMap::new();

        for &(id, prob) in &morph_dist {
            *combined.entry(id).or_insert(0.0) += prob * (1.0 - context_weight);
        }
        for &(id, prob) in &ctx_dist {
            *combined.entry(id).or_insert(0.0) += prob * context_weight;
        }

        if combined.is_empty() {
            return candidate;
        }

        // 4. Amostrar
        let total: f32 = combined.values().sum();
        if total <= 0.0 {
            return candidate;
        }

        let mut r = self.rng.f32() * total;
        for (&id, &prob) in &combined {
            r -= prob;
            if r <= 0.0 {
                return id;
            }
        }

        *combined.keys().next().unwrap_or(&candidate)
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
        let temp = self.temperature.max(0.01);
        let explore = self.exploration_rate;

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
                    self.hier.clause.sample_lex_modulated(&syn_history, &clause_depths, self.temperature.max(0.01), self.exploration_rate, &mut self.rng, Some(&self.graph), self.graph_alpha)
                } else {
                    self.hier.clause.sample_lex(&syn_history, &clause_depths, self.temperature.max(0.01), self.exploration_rate, &mut self.rng)
                };
                if cubo_lex == 0 { break; }

                let predicted_class = self.lex_to_class.get(&cubo_lex).copied().unwrap_or(0);

                // 2. Refinar morph/style
                let refined = self.refine_token(&out, cubo_lex);

                // 3. Amostragem coesa
                let final_lex = self.sample_cohesive(
                    refined.morph, refined.syn_func, refined.style,
                    predicted_class, self.temperature,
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
            let temp = self.temperature.max(0.01);
            let explore = self.exploration_rate;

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
                predicted_class, temp,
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
        // Bigramas: P(next | prev2, prev1)
        for i in 2..tokens.len() {
            if tokens[i].lex == 0 || tokens[i-1].lex == 0 || tokens[i-2].lex == 0 {
                continue;
            }
            let key = (tokens[i-2].lex, tokens[i-1].lex);
            let next = tokens[i].lex;
            *self.context_bigrams.entry(key).or_default().entry(next).or_insert(0.0) += 1.0;
            *self.context_totals.entry(key).or_insert(0.0) += 1.0;
        }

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
        let temp = self.temperature.max(0.01);
        let explore = self.exploration_rate;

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
        let temp = self.temperature.max(0.01);
        let explore = self.exploration_rate;

        let lex = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
            self.hier.clause.sample_lex_modulated(&syn_history, &clause_depths, temp, explore, &mut self.rng, Some(&self.graph), self.graph_alpha)
        } else {
            self.hier.clause.sample_lex(&syn_history, &clause_depths, temp, explore, &mut self.rng)
        };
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
        let temp = self.temperature.max(0.01);
        let explore = self.exploration_rate;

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

    fn sample_t2_key(&mut self, key: &(u16, u16, u8), temp: f32, explore: f32) -> Option<(u16, u16)> {
        let candidates = self.agreement.get(key)?;
        let total = *self.agreement_totals.get(key)?;
        Self::sample_t2_dist(&mut self.rng, candidates, total, temp, explore)
    }

    fn sample_t2_class(&mut self, cls: u8, temp: f32, explore: f32) -> Option<(u16, u16)> {
        let candidates = self.agreement_class.get(&cls)?;
        let total = *self.agreement_class_totals.get(&cls)?;
        Self::sample_t2_dist(&mut self.rng, candidates, total, temp, explore)
    }

    fn sample_t2_dist(rng: &mut fastrand::Rng, candidates: &HashMap<(u16, u16), f32>, total: f32, temp: f32, explore: f32) -> Option<(u16, u16)> {
        if total < 1.0 { return None; }
        if rng.f32() < explore {
            // Ordem estável: a iteração do HashMap muda entre processos
            // (hasher com seed aleatória) e quebrava `--seed`.
            let mut filtered: Vec<(u16, u16)> = candidates.keys().copied().collect();
            if filtered.is_empty() { return None; }
            filtered.sort_unstable();
            return Some(filtered[rng.usize(0..filtered.len())]);
        }
        let mut sum = 0.0f64;
        let mut probs: Vec<((u16, u16), f64)> = Vec::new();
        for (&v, &count) in candidates {
            let w = (count as f64).powf(1.0 / temp as f64);
            if w > 0.0 { sum += w; probs.push((v, w)); }
        }
        if sum <= 0.0 { return None; }
        probs.sort_unstable_by_key(|&(v, _)| v);
        let mut r = rng.f64() * sum;
        for &(v, w) in &probs { r -= w; if r <= 0.0 { return Some(v); } }
        probs.last().map(|x| x.0)
    }

    // ─── T3 cascata (inalterada) ───

    pub fn sample_lex_full(&mut self, morph: u16, syn_func: u8, style: u16, cls: u8, candidate: u32) -> u32 {
        let temp = self.temperature.max(0.01);
        let explore = self.exploration_rate;

        // Se o candidato do CUBO existe na T3 exata, usá-lo
        let key = (morph, syn_func, style);
        if let Some(map) = self.lexicon.get(&key) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some(id) = Self::sample_lex_map(&mut self.rng, map, *self.lexicon_totals.get(&key).unwrap_or(&0.0), temp, explore) {
                return id;
            }
        }
        // Próximos níveis da cascata — preferir candidato se existir
        let css = (cls, syn_func, style);
        if let Some(map) = self.lexicon_cls_syn_style.get(&css) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some(id) = Self::sample_lex_map(&mut self.rng, map, *self.lexicon_cls_syn_style_totals.get(&css).unwrap_or(&0.0), temp, explore) { return id; }
        }
        let cs = (cls, syn_func);
        if let Some(map) = self.lexicon_cls_syn.get(&cs) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some(id) = Self::sample_lex_map(&mut self.rng, map, *self.lexicon_cls_syn_totals.get(&cs).unwrap_or(&0.0), temp, explore) { return id; }
        }
        let cst = (cls, style);
        if let Some(map) = self.lexicon_cls_style.get(&cst) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some(id) = Self::sample_lex_map(&mut self.rng, map, *self.lexicon_cls_style_totals.get(&cst).unwrap_or(&0.0), temp, explore) { return id; }
        }
        if let Some(map) = self.lexicon_class.get(&cls) {
            if map.contains_key(&candidate) { return candidate; }
            if let Some(id) = Self::sample_lex_map(&mut self.rng, map, *self.lexicon_class_totals.get(&cls).unwrap_or(&0.0), temp, explore) { return id; }
        }
        // Último recurso: devolver o candidato do CUBO
        candidate
    }

    fn sample_lex_map(rng: &mut fastrand::Rng, candidates: &HashMap<u32, f32>, total: f32, temp: f32, explore: f32) -> Option<u32> {
        if total < 1.0 { return None; }
        if rng.f32() < explore {
            // Ordena antes de sortear: a ordem de iteração do HashMap é
            // layout-dependente e quebrava a reprodutibilidade por seed.
            let mut filtered: Vec<u32> = candidates.keys().copied().collect();
            if filtered.is_empty() { return None; }
            filtered.sort_unstable();
            return Some(filtered[rng.usize(0..filtered.len())]);
        }
        let mut sum = 0.0f64;
        let mut probs: Vec<(u32, f64)> = Vec::new();
        for (&id, &count) in candidates {
            let w = (count as f64).powf(1.0 / temp as f64);
            if w > 0.0 { sum += w; probs.push((id, w)); }
        }
        if sum <= 0.0 { return None; }
        // Mesma razão: varredura cumulativa exige ordem estável.
        probs.sort_unstable_by_key(|&(id, _)| id);
        let mut r = rng.f64() * sum;
        for &(id, w) in &probs { r -= w; if r <= 0.0 { return Some(id); } }
        probs.last().map(|x| x.0)
    }

    // ─── Geração (hierárquica top-down) ───

    pub fn generate(&mut self, seed: &[Token7], max_len: usize) -> Vec<Token7> {
        let seed = self.enriquecer_seed(seed);
        let raw = self.hier.generate(&seed, max_len);
        let mut out = seed.clone();
        for tok in raw.iter().skip(seed.len()) {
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
        if self.factored.is_none() { return self.generate(seed, max_len); }
        let seed = self.enriquecer_seed(seed);
        let mut out = seed.clone();
        let temp = self.temperature.max(0.01);
        let explore = self.exploration_rate;
        for _ in 0..max_len {
            let syn_history = if out.len() >= 2 { assign_dependencies(&out) } else { out.clone() };
            let clause_depths = Self::compute_clause_depths(&syn_history);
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
    ) -> Option<(HashMap<u32, f32>, f64)> {
        if self.snn_factored {
            if let Some(f) = self.factored.as_mut() {
                return Some((f.lex_dist(history, clause_depths), 1.0));
            }
        }
        if ctx_weight > 0.0 {
            let dist = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
                self.hier.clause.lex_dist(
                    history, clause_depths, Some(&self.graph), self.graph_alpha,
                )
            } else {
                self.hier.clause.lex_dist(history, clause_depths, None, 0.0)
            };
            return Some((dist, ctx_weight));
        }
        None
    }

    /// Geração usando SNN + coesão semântica
    pub fn generate_with_snn(&mut self, seed: &[Token7], max_len: usize) -> Vec<Token7> {
        if self.snn.is_none() {
            return self.generate(seed, max_len);
        }

        let seed = self.enriquecer_seed(seed);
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
            let temp = self.temperature.max(0.01);

            // 1. CUBO prediz lex_id
            let cubo_lex = if self.graph_alpha > 0.0 && !self.graph.is_empty() {
                self.hier.clause.sample_lex_modulated(&syn_history, &clause_depths, temp, self.exploration_rate, &mut self.rng, Some(&self.graph), self.graph_alpha)
            } else {
                self.hier.clause.sample_lex(&syn_history, &clause_depths, temp, self.exploration_rate, &mut self.rng)
            };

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
            let cohesive_lex = if let Some((p_ctx, w)) =
                self.snn_context_dist(&syn_history, &clause_depths, ctx_weight)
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
            let final_lex = self.restringir_lex(&syn_history, final_lex);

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
        data.extend_from_slice(&FORMAT_VERSION.to_le_bytes());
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
        if version != FORMAT_VERSION {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData,
                format!("formato {} incompatível (esperado {})", version, FORMAT_VERSION)));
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
    pub fn save_gguf(&self, path: &str, compiler_lexicon: &HashMap<String, (u32, u16, u8, u16)>, compiler_roots: &[String]) -> std::io::Result<()> {
        use crate::quant::gguf::{GgufWriter, GgufKv, GgufValue, GgufTensorInfo};
        use crate::quant::QuantType;

        // ─── 1. Build all tensor data sections first (no padding) ───
        let mut sections: Vec<(&str, Vec<u8>)> = Vec::new();

        // Lexicon
        let mut lex_data = Vec::new();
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
        let mut forms: Vec<String> = vec![String::new(); max_id + 1];
        for (&id, cands) in &forms_by_id {
            let mut best = cands[0];
            for &c in &cands[1..] {
                if c.len() < best.len() || (c.len() == best.len() && *c < *best) {
                    best = c;
                }
            }
            forms[id as usize] = best.clone();
        }
        let mut all_entries: Vec<(&String, u32, u16)> = compiler_lexicon.iter()
            .map(|(f, &(id, morph, _, _))| (f, id, morph))
            .collect();
        all_entries.sort_by(|a, b| a.1.cmp(&b.1).then(a.0.cmp(b.0)));
        let forms_all: String = all_entries.iter()
            .map(|(f, id, morph)| format!("{}\t{}\t{}", f.replace(['\t', '\n'], " "), id, morph))
            .collect::<Vec<_>>().join("\n");
        for (_form, &(id, morph, cls, sty)) in compiler_lexicon {
            lex_data.extend_from_slice(&id.to_le_bytes());
            lex_data.extend_from_slice(&morph.to_le_bytes());
            lex_data.extend_from_slice(&(cls as u32).to_le_bytes());
            lex_data.extend_from_slice(&(sty as u32).to_le_bytes());
            lex_data.extend_from_slice(&0u32.to_le_bytes());
            lex_data.extend_from_slice(&0u32.to_le_bytes());
            lex_data.extend_from_slice(&0u32.to_le_bytes());
            lex_data.extend_from_slice(&0u32.to_le_bytes());
        }
        sections.push(("lexicon.forms", lex_data));

        // Roots
        let mut roots_data = Vec::new();
        for root in compiler_roots {
            let id = compiler_lexicon.get(root).map(|v| v.0).unwrap_or(0);
            roots_data.extend_from_slice(&id.to_le_bytes());
        }
        sections.push(("lexicon.roots", roots_data));

        // GRAPH
        let mut graph_data = Vec::new();
        for (&lex_id, &sig) in &self.graph {
            graph_data.extend_from_slice(&lex_id.to_le_bytes());
            graph_data.extend_from_slice(&sig.to_le_bytes());
        }
        sections.push(("graph.data", graph_data));

        // lex_to_class
        let mut ltc_data = Vec::new();
        for (&lex_id, &cls) in &self.lex_to_class {
            ltc_data.extend_from_slice(&lex_id.to_le_bytes());
            ltc_data.extend_from_slice(&(cls as u32).to_le_bytes());
        }
        sections.push(("lex_to_class.data", ltc_data));

        // T2 head
        sections.push(("t2.head.data", Self::serialize_t2_flat(&self.agreement, &self.agreement_totals)));
        // T2 gparent
        sections.push(("t2.gparent.data", Self::serialize_t2_flat(&self.agreement_gparent, &self.agreement_gparent_totals)));
        // T2 class
        sections.push(("t2.class.data", Self::serialize_t2_class_flat(&self.agreement_class, &self.agreement_class_totals)));

        // T3 exact
        sections.push(("t3.exact.data", Self::serialize_t3_flat(&self.lexicon, &self.lexicon_totals)));
        // T3 CSS
        sections.push(("t3.css.data", Self::serialize_t3_css_flat(&self.lexicon_cls_syn_style, &self.lexicon_cls_syn_style_totals)));
        // T3 CS
        sections.push(("t3.cs.data", Self::serialize_t3_cs_flat(&self.lexicon_cls_syn, &self.lexicon_cls_syn_totals)));
        // T3 CST
        sections.push(("t3.cst.data", Self::serialize_t3_cst_flat(&self.lexicon_cls_style, &self.lexicon_cls_style_totals)));
        // T3 class
        sections.push(("t3.class.data", Self::serialize_t3_class_flat(&self.lexicon_class, &self.lexicon_class_totals)));

        // CUBO blobs
        sections.push(("cubo.clause.blob", Self::serialize_cubo_blob(&self.hier.clause)));
        sections.push(("cubo.sentence.blob", Self::serialize_cubo_blob(&self.hier.sentence)));
        sections.push(("cubo.paragraph.blob", Self::serialize_cubo_blob(&self.hier.paragraph)));
        sections.push(("cubo.text.blob", Self::serialize_cubo_blob(&self.hier.text)));

        // Fatorado (Fase 2): 3 visões persistidas como blobs independentes.
        if let Some(f) = self.factored.as_ref() {
            if f.views.len() >= 3 {
                sections.push(("factored.lex.blob", Self::serialize_cubo_blob(&f.views[0])));
                sections.push(("factored.cls.blob", Self::serialize_cubo_blob(&f.views[1])));
                sections.push(("factored.mix.blob", Self::serialize_cubo_blob(&f.views[2])));
            }
        }

        // SNN weights (se disponível)
        let _has_snn = self.snn.is_some();
        if let Some(ref snn) = self.snn {
            // snn.synapses_ih: flat [n_input * n_hidden]
            let ih_flat = snn.flat_ih();
            let _n_input = snn.input_neurons.len();
            let _n_hidden = snn.hidden_neurons.len();
            let mut ih_data = Vec::with_capacity(ih_flat.len() * 4);
            for v in &ih_flat { ih_data.extend_from_slice(&v.to_le_bytes()); }
            sections.push(("snn.synapses_ih", ih_data));

            // snn.synapses_ho: flat [n_hidden * n_output]
            let ho_flat = snn.flat_ho();
            let _n_out = snn.output_neurons.len();
            let mut ho_data = Vec::with_capacity(ho_flat.len() * 4);
            for v in &ho_flat { ho_data.extend_from_slice(&v.to_le_bytes()); }
            sections.push(("snn.synapses_ho", ho_data));

            // snn.output_labels: [n_output]
            let labels_flat = snn.flat_labels();
            let mut labels_data = Vec::with_capacity(labels_flat.len() * 4);
            for v in &labels_flat { labels_data.extend_from_slice(&v.to_le_bytes()); }
            sections.push(("snn.output_labels", labels_data));
        }

        // ─── 2. Compute offsets and shapes ───
        // Alinhar cada seção a 4 bytes (F32). Sem isso, um blob com
        // comprimento % 4 != 0 desalinhava todos os tensores seguintes e
        // from_raw_parts abortava no load (UB). O pad é 0..3 bytes zeros.
        let mut data_off: u64 = 0;
        let _paddings: Vec<u64> = Vec::with_capacity(sections.len());
        let mut tensor_infos = Vec::new();
        let n_lex = compiler_lexicon.len() as u64;
        let n_roots = compiler_roots.iter().filter(|r| !r.is_empty()).count() as u64;
        let n_graph = self.graph.len() as u64;
        let n_ltc = self.lex_to_class.len() as u64;
        let n_tensors = sections.len() as u64;

        for (i, (name, data)) in sections.iter().enumerate() {
            data_off = (data_off + 3) & !3;
            let pad_before: u64 = if i == 0 { 0 } else { 0 };
            let _ = pad_before;
            let start = data_off;
            let numel = data.len() / 4;
            let n_dims = match *name {
                "lexicon.forms" => vec![n_lex, 8],
                "lexicon.roots" => vec![n_roots],
                "graph.data" => vec![n_graph, 2],
                "lex_to_class.data" => vec![n_ltc, 2],
                "snn.synapses_ih" => {
                    if let Some(ref snn) = self.snn {
                        vec![snn.input_neurons.len() as u64, snn.hidden_neurons.len() as u64]
                    } else { vec![numel as u64] }
                }
                "snn.synapses_ho" => {
                    if let Some(ref snn) = self.snn {
                        vec![snn.hidden_neurons.len() as u64, snn.output_neurons.len() as u64]
                    } else { vec![numel as u64] }
                }
                "snn.output_labels" => {
                    if let Some(ref snn) = self.snn {
                        vec![snn.output_neurons.len() as u64]
                    } else { vec![numel as u64] }
                }
                _ => {
                    let count = numel as u64;
                    let cols: u64 = match *name {
                        "t2.head.data" | "t2.gparent.data" => 6,
                        "t2.class.data" | "t3.exact.data" | "t3.css.data" => 5,
                        "t3.cs.data" | "t3.cst.data" => 4,
                        "t3.class.data" => 3,
                        _ => 1,
                    };
                    if cols > 1 && count > 0 { vec![count / cols, cols] } else { vec![count] }
                }
            };
            tensor_infos.push(GgufTensorInfo {
                name: name.to_string(),
                n_dims: n_dims.len() as u32,
                shape: n_dims,
                quant_type: QuantType::F32,
                offset: start,
            });
            data_off = start + data.len() as u64;
        }

        // ─── 3. Build KV metadata ───
        let kv = vec![
            GgufKv { key: "general.architecture".into(), value: GgufValue::String("amadeus".into()) },
            GgufKv { key: "amadeus.format_version".into(), value: GgufValue::U32(FORMAT_VERSION) },
            GgufKv { key: "amadeus.syntax_order".into(), value: GgufValue::U32(self.syntax_order as u32) },
            GgufKv { key: "amadeus.temperature".into(), value: GgufValue::F32(self.temperature) },
            GgufKv { key: "amadeus.exploration_rate".into(), value: GgufValue::F32(self.exploration_rate) },
            GgufKv { key: "amadeus.graph_alpha".into(), value: GgufValue::F32(self.graph_alpha) },
            GgufKv { key: "amadeus.dim_mask".into(), value: GgufValue::U32(self.hier.clause.dim_mask) },
            GgufKv { key: "amadeus.lexicon.forms".into(), value: GgufValue::String(forms.join("\n")) },
            GgufKv { key: "amadeus.lexicon.all".into(), value: GgufValue::String(forms_all) },
        ];

        // ─── 4. Write header + data (4-byte aligned sections) ───
        let mut w = GgufWriter::new();
        w.write_header(3, n_tensors, kv.len() as u64, &kv, &tensor_infos);

        // Espelha o alinhamento de offsets: pad até múltiplo de 4 antes
        // de cada seção (a primeira não precisa; as demais começam
        // alinhadas por construção, mas custo zero de segurança).
        let mut cur: u64 = 0;
        for (_name, data) in &sections {
            let aligned = (cur + 3) & !3;
            if aligned > cur {
                w.write_raw(&vec![0u8; (aligned - cur) as usize]);
                cur = aligned;
            }
            w.write_raw(data);
            cur += data.len() as u64;
        }

        let bytes = w.finish();
        std::fs::write(path, &bytes)
    }

    /// Load grammar from GGUF format.
    pub fn load_gguf(&mut self, path: &str) -> std::io::Result<()> {
        use crate::quant::gguf::{parse_header, GgufValue};

        let data = std::fs::read(path)?;
        let header = parse_header(&data).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        // Verify architecture
        let arch = header.kv_pairs.iter().find(|kv| kv.key == "general.architecture")
            .and_then(|kv| if let GgufValue::String(s) = &kv.value { Some(s.as_str()) } else { None });
        if arch != Some("amadeus") {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "not an amadeus GGUF file"));
        }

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

        // Helper: read raw tensor bytes
        let read_tensor = |name: &str| -> Option<&[u8]> {
            let info = tensor_map.get(name)?;
            let start = header.data_offset as usize + info.offset as usize;
            let numel: usize = info.shape.iter().map(|&d| d as usize).product();
            let byte_size = numel * 4;
            let end = start + byte_size;
            if end > data.len() {
                eprintln!("  WARN: tensor '{}' end {} > file {}", name, end, data.len());
                return None;
            }
            Some(&data[start..end])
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
        // Load T2 class
        if let Some(raw) = read_tensor("t2.class.data") {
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

        // Fatorado (Fase 2): reconstrói as 3 visões se persistidas.
        if read_tensor("factored.lex.blob").is_some() {
            let mut f = crate::amadeus_m::factored::FactoredCube::new();
            if let Some(raw) = read_tensor("factored.lex.blob") {
                Self::read_cubo_blob(raw, &mut f.views[0]);
            }
            if let Some(raw) = read_tensor("factored.cls.blob") {
                Self::read_cubo_blob(raw, &mut f.views[1]);
            }
            if let Some(raw) = read_tensor("factored.mix.blob") {
                Self::read_cubo_blob(raw, &mut f.views[2]);
            }
            // restaura máscaras/pesos padrão (mesmos do treino)
            self.factored = Some(f);
        } else {
            self.factored = None;
        }

        // Um GGUF com spill guarda no blob apenas os contextos recentes; os
        // já descarregados estão no diretório de shards. Se o chamador passou
        // `shard_dir`, anexa os shards existentes sem descartar o blob. Antes
        // disso o `--shards` do `gerar` era ignorado sempre que o blob tinha
        // menos de 1M de contextos, e a inferência via só uma fração do CUBO.
        const SPILL_MIN_CTX: usize = 1_000_000;
        let ctx_count = self.hier.clause.table.len();
        if let Some(dir) = self.shard_dir.clone().map(std::path::PathBuf::from) {
            if dir.is_dir() {
                match self.hier.clause.attach_shards(&dir) {
                    Ok(n) if n > 0 => eprintln!(
                        "  CUBO clause: {n} contextos anexados de {} (+{ctx_count} no blob)",
                        dir.display()
                    ),
                    Ok(_) => {}
                    Err(e) => eprintln!("  WARN: shards em {}: {e}", dir.display()),
                }
            }
        }

        // Migra o CUBO clause para disco se o modelo for grande e ainda não
        // houver shards. O blob é ~97% do arquivo e vira ~2,9 GB de HashMap
        // em RAM; com spill, fica em disco e o acesso passa por mmap. O limiar
        // evita o custo de disco para modelos pequenos.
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

            // Determinar dimensões dos tensores
            let ih_info = tensor_map.get("snn.synapses_ih").unwrap();
            let n_input = ih_info.shape[0] as usize;
            let n_hidden = ih_info.shape[1] as usize;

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

        Ok(())
    }

    // ─── GGUF flat serialization helpers ───

    fn serialize_t2_flat(map: &HashMap<(u16, u16, u8), HashMap<(u16, u16), f32>>, totals: &HashMap<(u16, u16, u8), f32>) -> Vec<u8> {
        let mut buf = Vec::new();
        for (&(m1, s1, c), nexts) in map {
            let _total = totals.get(&(m1, s1, c)).copied().unwrap_or(0.0);
            for (&(m2, s2), &v) in nexts {
                buf.extend_from_slice(&(m1 as u32).to_le_bytes());
                buf.extend_from_slice(&(s1 as u32).to_le_bytes());
                buf.extend_from_slice(&(c as u32).to_le_bytes());
                buf.extend_from_slice(&(m2 as u32).to_le_bytes());
                buf.extend_from_slice(&(s2 as u32).to_le_bytes());
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
        buf
    }

    fn serialize_t2_class_flat(map: &HashMap<u8, HashMap<(u16, u16), f32>>, totals: &HashMap<u8, f32>) -> Vec<u8> {
        let mut buf = Vec::new();
        for (&c, nexts) in map {
            let _total = totals.get(&c).copied().unwrap_or(0.0);
            for (&(m2, s2), &v) in nexts {
                buf.extend_from_slice(&(c as u32).to_le_bytes());
                buf.extend_from_slice(&(m2 as u32).to_le_bytes());
                buf.extend_from_slice(&(s2 as u32).to_le_bytes());
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
        buf
    }

    fn serialize_t3_flat(map: &HashMap<(u16, u8, u16), HashMap<u32, f32>>, totals: &HashMap<(u16, u8, u16), f32>) -> Vec<u8> {
        let mut buf = Vec::new();
        for (&(m, sf, st), nexts) in map {
            let _total = totals.get(&(m, sf, st)).copied().unwrap_or(0.0);
            for (&id, &v) in nexts {
                buf.extend_from_slice(&(m as u32).to_le_bytes());
                buf.extend_from_slice(&(sf as u32).to_le_bytes());
                buf.extend_from_slice(&(st as u32).to_le_bytes());
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
        buf
    }

    fn serialize_t3_css_flat(map: &HashMap<(u8, u8, u16), HashMap<u32, f32>>, totals: &HashMap<(u8, u8, u16), f32>) -> Vec<u8> {
        let mut buf = Vec::new();
        for (&(c, sf, st), nexts) in map {
            let _total = totals.get(&(c, sf, st)).copied().unwrap_or(0.0);
            for (&id, &v) in nexts {
                buf.extend_from_slice(&(c as u32).to_le_bytes());
                buf.extend_from_slice(&(sf as u32).to_le_bytes());
                buf.extend_from_slice(&(st as u32).to_le_bytes());
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
        buf
    }

    fn serialize_t3_cs_flat(map: &HashMap<(u8, u8), HashMap<u32, f32>>, totals: &HashMap<(u8, u8), f32>) -> Vec<u8> {
        let mut buf = Vec::new();
        for (&(c, sf), nexts) in map {
            let _total = totals.get(&(c, sf)).copied().unwrap_or(0.0);
            for (&id, &v) in nexts {
                buf.extend_from_slice(&(c as u32).to_le_bytes());
                buf.extend_from_slice(&(sf as u32).to_le_bytes());
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
        buf
    }

    fn serialize_t3_cst_flat(map: &HashMap<(u8, u16), HashMap<u32, f32>>, totals: &HashMap<(u8, u16), f32>) -> Vec<u8> {
        let mut buf = Vec::new();
        for (&(c, st), nexts) in map {
            let _total = totals.get(&(c, st)).copied().unwrap_or(0.0);
            for (&id, &v) in nexts {
                buf.extend_from_slice(&(c as u32).to_le_bytes());
                buf.extend_from_slice(&(st as u32).to_le_bytes());
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
        buf
    }

    fn serialize_t3_class_flat(map: &HashMap<u8, HashMap<u32, f32>>, totals: &HashMap<u8, f32>) -> Vec<u8> {
        let mut buf = Vec::new();
        for (&c, nexts) in map {
            let _total = totals.get(&c).copied().unwrap_or(0.0);
            for (&id, &v) in nexts {
                buf.extend_from_slice(&(c as u32).to_le_bytes());
                buf.extend_from_slice(&id.to_le_bytes());
                buf.extend_from_slice(&v.to_le_bytes());
            }
        }
        buf
    }

    /// Serializa o CUBO.
    ///
    /// Formato v2: a chave do contexto passou de `Vec<u128>` para `u64`
    /// canônico (ver `compact.rs`), então o registro encolheu de
    /// `ctx_len + n*16 + ...` para 8 bytes fixos. Isso corta o `cubo.clause.blob`
    /// de 721 MB para pouco mais da metade.
    fn serialize_cubo_blob(cube: &crate::amadeus_m::hypercube::HyperCube) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(&CUBO_BLOB_VERSION.to_le_bytes());
        // `table` e `pending` são disjuntos: com spill, `train()` escreve em
        // `pending` e `migrate_to_spill()` move a tabela para lá. Sem incluir
        // `pending`, os contextos ainda não descarregados se perdem no save.
        let n_ctx = cube.table.len() + cube.pending.len();
        buf.extend_from_slice(&(n_ctx as u32).to_le_bytes());
        for (ctx, nexts, total) in cube.table.iter().chain(cube.pending.iter()) {
            buf.extend_from_slice(&ctx.to_le_bytes());
            buf.extend_from_slice(&total.to_le_bytes());
            buf.extend_from_slice(&(nexts.len() as u32).to_le_bytes());
            for c in nexts {
                buf.extend_from_slice(&c.lex.to_le_bytes());
                buf.extend_from_slice(&c.count().to_le_bytes());
            }
        }
        buf.extend_from_slice(&(cube.unigram.len() as u32).to_le_bytes());
        buf.extend_from_slice(&cube.total_lex.to_le_bytes());
        for (&k, &v) in &cube.unigram {
            buf.extend_from_slice(&k.to_le_bytes());
            buf.extend_from_slice(&v.to_le_bytes());
        }
        buf.extend_from_slice(&(cube.lambda.len() as u32).to_le_bytes());
        for &l in &cube.lambda { buf.extend_from_slice(&l.to_le_bytes()); }
        // Bandas por contagem (opcional, após o lambda): blobs antigos
        // terminam no lambda — o leitor só lê bandas se houver bytes.
        // Flag u32: GGUF dimensiona por numel=len/4; 1 byte truncaria.
        match &cube.lambdas_by_band {
            Some(bands) => {
                buf.extend_from_slice(&1u32.to_le_bytes());
                for b in bands {
                    for &l in b { buf.extend_from_slice(&l.to_le_bytes()); }
                }
            }
            None => { buf.extend_from_slice(&0u32.to_le_bytes()); }
        }
        buf
    }

    fn read_cubo_blob(raw: &[u8], cube: &mut crate::amadeus_m::hypercube::HyperCube) {
        use crate::amadeus_m::ctx_table::Candidate;
        let mut off = 0;
        cube.table.clear();
        cube.unigram.clear();
        cube.total_lex = 0.0;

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
        off = 4;

        let n_contexts = u32::from_le_bytes(raw[off..off+4].try_into().unwrap()) as usize;
        off += 4;

        for _ in 0..n_contexts {
            if off + 16 > raw.len() { break; }
            // v2: chave u64 fixa, sem comprimento.
            let ctx = u64::from_le_bytes(raw[off..off+8].try_into().unwrap());
            off += 8;
            let sum = f32::from_le_bytes(raw[off..off+4].try_into().unwrap());
            off += 4;
            if off + 4 > raw.len() { break; }
            let n_next = u32::from_le_bytes(raw[off..off+4].try_into().unwrap()) as usize;
            off += 4;
            if off + n_next * 8 > raw.len() { break; }
            let mut cands: Vec<Candidate> = Vec::with_capacity(n_next);
            for _ in 0..n_next {
                let lex = u32::from_le_bytes(raw[off..off+4].try_into().unwrap()); off += 4;
                let cnt = f32::from_le_bytes(raw[off..off+4].try_into().unwrap()); off += 4;
                cands.push(Candidate::new(lex, cnt));
            }
            cube.table.insert_record(ctx, sum, &mut cands);
        }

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
        assert!(g.snn_context_dist(&[], &[], 0.0).is_none());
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
            .snn_context_dist(&toks[..40], &depths[..40], 0.5)
            .expect("com fatorado deve haver distribuição");
        assert_eq!(w, 1.0, "fatorado usa peso 1");
        assert!(!dist.is_empty(), "distribuição fatorada não pode ser vazia");
    }
}
