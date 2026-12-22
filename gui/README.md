# Interface de testes (Swing)

GUI em Java Swing (Metal, sem dependências) para rodar o AMADEUS à mão com
todas as flags visíveis. Não automatiza julgamento: só torna cada experimento
atômico, reproduzível e legível.

## Rodar

```bash
gui/run.sh
```

ou:

```bash
cd gui
javac -encoding UTF-8 -d out $(find src -name '*.java')
java -cp out amadeus.gui.AmadeusGui
```

Requer JDK 17+.

## Abas

- **Execução**: escolhe um binário, edita todas as flags/ambiente e roda um
  processo com saída em streaming (a aba descrita abaixo).
- **AMADEUS chatting**: conversa com `target/release/chat` (inferência pura,
  sem alterar pesos). Escolhe modelo/shards/tokens/seed/temp/modo, inicia,
  digita e o histórico da conversa é mantido pelo processo. Marcando
  **híbrido (instruct)**, o AMADEUS recupera o contexto lexical e um modelo
  instruct do Ollama (`gemma4:e2b-it-qat` por padrão) responde.

## Fluxo

1. Escolha o **binário** (`gerar`, `mede_fase0`, `train_wikipedia`,
   `harness_medicao`, `mede_contexto`, `agnes_train`, …).
2. Edite as **flags** (checkbox para booleanas; vazio = não passa a flag, o
   binário usa o próprio default).
3. Marque **variáveis de ambiente** `AMADEUS_*` se quiser (valor vazio = `1`).
4. Ajuste o **argumento posicional** (ex.: prompt do `gerar`) e/ou
   **extras** (argumentos livres, com aspas).
5. **Compilar** roda `cargo build --release --bin <nome>`.
6. **Executar** roda `target/release/<nome>` com exatamente o que está no
   formulário; a saída aparece à direita, com código de saída e tempo.
7. **Parar** mata o processo.

O comando mostrado no topo é o mesmo que roda (e pode ser copiado). Variáveis
do catálogo não marcadas são **removidas** do ambiente herdado, para o teste
não depender do que está exportado no shell.

## Arquivos

| Arquivo | Papel |
|---|---|
| `src/amadeus/gui/AmadeusGui.java` | janela, fluxo, execução |
| `src/amadeus/gui/Formulario.java` | formulário dinâmico de flags/ambiente |
| `src/amadeus/gui/Catalogo.java` | binários, flags, defaults e envs |
| `src/amadeus/gui/Execucao.java` | processo, streaming de saída, stdin, parada |
| `src/amadeus/gui/ChatPanel.java` | aba de conversa com o binário `chat` |

Ao adicionar uma flag nova no Rust, registre-a em `Catalogo.java`.
