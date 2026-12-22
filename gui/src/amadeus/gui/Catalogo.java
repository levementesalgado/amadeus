package amadeus.gui;

import java.util.List;

/**
 * Catálogo de binários, flags e variáveis de ambiente do AMADEUS.
 *
 * As flags e os padrões foram extraídos dos `src/bin/*.rs` e das tabelas de
 * `docs/ARQUITETURA.md`. Campo vazio = a flag não é passada (o binário usa o
 * próprio default).
 */
public final class Catalogo {

    public enum Tipo { BOOL, INTEIRO, DECIMAL, TEXTO, CAMINHO, DIRETORIO }

    public record Flag(String nome, Tipo tipo, String padrao, String ajuda) {}

    public record Env(String nome, String padrao, String ajuda) {}

    public record Bin(String nome, String resumo, List<Flag> flags,
                      String posicional, String posicionalAjuda) {}

    private Catalogo() {}

    /** Variáveis lidas pelo código Rust (grep de `env::var`). */
    public static final List<Env> ENVS = List.of(
        new Env("AMADEUS_SUBWORD", "0", "subword opt-in no treino e no prompt"),
        new Env("AMADEUS_MIN_DF", "0", "remove palavras com document frequency < N"),
        new Env("AMADEUS_MIN_SUPPORT", "500", "peso cheio só para contexto com suporte ≥ N"),
        new Env("AMADEUS_MIN_CAND", "2.0", "poda candidatos com contagem < N"),
        new Env("AMADEUS_SPILL_THRESHOLD", "2000000", "contextos por flush no modo spill"),
        new Env("AMADEUS_DIM_MASK", "", "dimensões da chave do clause (0x13 = LEX|MORPH|PUNCT)"),
        new Env("AMADEUS_KN_DISCOUNT", "0", "desconto KN absoluto (0 = Jelinek-Mercer)"),
        new Env("AMADEUS_KN_MOD", "0", "KN modificado por contagem"),
        new Env("AMADEUS_KN_CONT", "0", "usa contagens de continuação no KN"),
        new Env("AMADEUS_FREEZE_LAMBDA", "0", "não estima lambdas no treino online"),
        new Env("AMADEUS_UNIGRAM_WEIGHT", "0.10", "peso do unigram na interpolação"),
        new Env("AMADEUS_TEMP_BAND", "0", "temperatura por faixa de contagem"),
        new Env("AMADEUS_EXTRA_ROOTS", "", "arquivo de raízes extras (ex.: data/morfessor_roots.txt)"),
        new Env("AMADEUS_DIAG", "0", "diagnóstico de bigramas no gerar"),
        new Env("AMADEUS_DIAG_CORPUS", "training/wikipedia_resampled", "corpus do diagnóstico"),
        new Env("AMADEUS_DIAG_ARQUIVOS", "300", "arquivos lidos no diagnóstico"),
        new Env("AMADEUS_SNN_CTX", "0", "peso do contexto no modo SNN (0 a 1)"),
        new Env("AMADEUS_SNN_FATORADO", "0", "usa o cubo fatorado como contexto na SNN"),
        new Env("AMADEUS_FILTRO_RUIDO", "0", "filtra sentenças com números/código/markup no treino"),
        new Env("SHARD_DIR", "", "diretório de shards lido pelo mede_cubo")
    );

    private static Flag f(String nome, Tipo tipo, String padrao, String ajuda) {
        return new Flag(nome, tipo, padrao, ajuda);
    }

    private static Flag b(String nome, String ajuda) {
        return new Flag(nome, Tipo.BOOL, "", ajuda);
    }

    public static final List<Bin> BINS = List.of(
        new Bin("gerar", "Geração de texto a partir do GGUF + shards", List.of(
            f("--modelo", Tipo.CAMINHO, "training/wikipedia_grammar.gguf", "GGUF do modelo"),
            f("--shards", Tipo.DIRETORIO, "", "diretório de shards do CUBO"),
            f("--n", Tipo.INTEIRO, "30", "tokens novos"),
            f("--reps", Tipo.INTEIRO, "1", "repetições do mesmo prompt"),
            f("--seed", Tipo.INTEIRO, "7", "semente da amostragem"),
            f("--temp", Tipo.DECIMAL, "", "temperatura (default do modelo)"),
            f("--explore", Tipo.DECIMAL, "", "taxa de exploração (0 = desligada)"),
            f("--ctx", Tipo.DECIMAL, "0", "peso do contexto no modo SNN (0 a 1)"),
            f("--top-p", Tipo.DECIMAL, "0", "amostragem nucleus (0 = desligada)"),
            b("--sem-snn", "usa só a cascata, sem a SNN"),
            b("--comparar", "imprime cascata e SNN lado a lado"),
            b("--dois-fases", "geração em duas fases (exige --sem-snn)"),
            b("--continuar", "segue após o fim de frase até n tokens"),
            b("--snn-fatorado", "usa o cubo fatorado como contexto na SNN"),
            b("--restrito", "só aceita transições existentes no contexto de ordem 2"),
            b("--verboso", "imprime ids/morph por token")
        ), "prompt", "Texto de entrada (sem aspas; a GUI escapa)"),

        new Bin("mede_fase0", "PPL held-out, ablações, SNN, fatorado e KN", List.of(
            f("--max-train-tokens", Tipo.INTEIRO, "300000", "tokens de treino no clone"),
            f("--ablate-tokens", Tipo.INTEIRO, "60000", "tokens da ablação"),
            f("--heldout-frac", Tipo.DECIMAL, "0.1", "fração held-out (por artigo)"),
            f("--order", Tipo.INTEIRO, "9", "ordem do CUBO clause"),
            f("--wiki-dir", Tipo.DIRETORIO, "training/wikipedia", "corpus de artigos"),
            f("--gguf", Tipo.CAMINHO, "training/wikipedia_grammar.gguf", "GGUF para prompt/cobertura"),
            b("--quick", "mede só o essencial"),
            b("--no-ablate", "pula a ablação de dimensões")
        ), "", ""),

        new Bin("train_wikipedia", "Treino completo (fases 1–12)", List.of(
            f("--max-tokens", Tipo.INTEIRO, "300000", "teto de tokens compilados"),
            f("--holdout-frac", Tipo.DECIMAL, "0.1", "fração held-out (máx. 0.5)"),
            f("--wiki-dir", Tipo.DIRETORIO, "training/wikipedia", "corpus de artigos"),
            f("--narrative-dir", Tipo.DIRETORIO, "training/narrative", "corpus narrativo"),
            f("--spill-dir", Tipo.DIRETORIO, "", "diretório dos shards (spill)"),
            f("--out-bin", Tipo.CAMINHO, "training/wikipedia_grammar.bin", "saída .bin"),
            f("--out-gguf", Tipo.CAMINHO, "training/wikipedia_grammar.gguf", "saída .gguf")
        ), "", ""),

        new Bin("harness_medicao", "Afinidade, RAM/disco e sondas", List.of(
            f("--modelo", Tipo.CAMINHO, "", "GGUF do modelo"),
            f("--shards", Tipo.DIRETORIO, "", "diretório de shards"),
            f("--iters", Tipo.INTEIRO, "", "iterações"),
            f("--reps", Tipo.INTEIRO, "", "repetições"),
            b("--cpu", "mede afinidade de CPU"),
            b("--sem-sintetico", "não gera corpus sintético"),
            b("--so-pegada", "mede só a pegada de memória"),
            b("--tabela", "imprime tabela")
        ), "", ""),

        new Bin("mede_contexto", "Acerto de contexto do CUBO por ordem", List.of(
            f("--modelo", Tipo.CAMINHO, "", "GGUF do modelo"),
            f("--shards", Tipo.DIRETORIO, "", "diretório de shards"),
            f("--corpus", Tipo.DIRETORIO, "", "corpus de referência"),
            f("--arquivos", Tipo.INTEIRO, "30", "arquivos lidos"),
            f("--linhas", Tipo.INTEIRO, "8", "linhas por arquivo")
        ), "", ""),

        new Bin("agnes_train", "LLM pedagoga via API", List.of(
            b("--auto", "modo automático"),
            b("--manual", "modo manual"),
            b("--train-morphology", "treina morfologia")
        ), "", ""),

        new Bin("chat", "Chat interativo (somente inferência, sem alterar pesos)", List.of(
            f("--modelo", Tipo.CAMINHO, "training/wikipedia_grammar.gguf", "GGUF do modelo"),
            f("--shards", Tipo.DIRETORIO, "", "diretório de shards do CUBO"),
            f("--n", Tipo.INTEIRO, "40", "tokens por resposta"),
            f("--seed", Tipo.INTEIRO, "7", "semente da amostragem"),
            f("--temp", Tipo.DECIMAL, "", "temperatura (default do modelo)"),
            f("--explore", Tipo.DECIMAL, "", "taxa de exploração"),
            f("--ctx", Tipo.DECIMAL, "0", "peso do contexto no modo SNN"),
            f("--historico", Tipo.INTEIRO, "256", "tokens de histórico mantidos"),
            f("--instruct", Tipo.TEXTO, "", "modelo instruct do Ollama (liga o modo híbrido)"),
            b("--snn-fatorado", "usa o cubo fatorado como contexto na SNN"),
            b("--restrito", "só aceita transições existentes no contexto de ordem 2"),
            b("--sem-snn", "usa só a cascata, sem a SNN"),
            b("--dois-fases", "geração em duas fases (exige --sem-snn)")
        ), "", ""),

        new Bin("benchmark_wikipedia", "Avaliação do modelo", List.of(), "", ""),
        new Bin("controle_ngram", "Baseline n-gram honesta", List.of(), "", ""),
        new Bin("diagnose_chave", "Diagnóstico da chave canônica", List.of(), "", ""),
        new Bin("gen_underworld_gguf", "Gera o modelo-demo PCFG", List.of(), "", ""),
        new Bin("mede_compiler", "Origem/raiz, round-trip e vizinhança do compilador", List.of(), "", ""),
        new Bin("mede_cubo", "Custo do CUBO", List.of(), "", ""),
        new Bin("ollama_ls", "Lista modelos .gguf do Ollama", List.of(), "", ""),
        new Bin("test_compiler", "Decompõe uma frase em Token7", List.of(), "", ""),
        new Bin("train_iterative", "Treino iterativo", List.of(), "", "")
    );

    public static Bin buscar(String nome) {
        return BINS.stream().filter(b -> b.nome().equals(nome)).findFirst().orElse(BINS.get(0));
    }
}
