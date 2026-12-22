package amadeus.gui;

import javax.swing.*;
import java.awt.*;
import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.function.Supplier;

/**
 * Aba de conversa com o AMADEUS.
 *
 * Roda `target/release/chat` como processo interativo: o que você digita vai
 * para o stdin, e a resposta (stdout) entra na conversa. É inferência pura —
 * o binário nunca altera pesos.
 */
public final class ChatPanel extends JPanel {

    private static final long serialVersionUID = 1L;

    private final Supplier<File> raiz;
    private final Execucao execucao = new Execucao();

    private final JTextField modelo = new JTextField("training/wikipedia_v11.gguf", 26);
    private final JTextField shards = new JTextField("training/spills/v11", 20);
    private final JTextField n = new JTextField("40", 4);
    private final JTextField seed = new JTextField("7", 4);
    private final JTextField temp = new JTextField("", 4);
    private final JComboBox<String> modo = new JComboBox<>(
        new String[]{"SNN + coesão", "SNN + fatorado", "cascata", "duas fases"});
    private final JCheckBox hibrido = new JCheckBox("híbrido (instruct)");
    private final JTextField instruct = new JTextField("gemma4:e2b-it-qat", 18);
    private final JButton iniciar = new JButton("Iniciar");
    private final JButton parar = new JButton("Parar");
    private final JTextArea conversa = new JTextArea();
    private final JTextField entrada = new JTextField();
    private final JButton enviar = new JButton("Enviar");
    private final JLabel status = new JLabel("chat parado");

    public ChatPanel(Supplier<File> raiz) {
        this.raiz = raiz;
        setLayout(new BorderLayout(6, 6));
        setBorder(BorderFactory.createEmptyBorder(8, 8, 8, 8));

        conversa.setEditable(false);
        conversa.setLineWrap(true);
        conversa.setWrapStyleWord(true);
        conversa.setFont(new Font(Font.MONOSPACED, Font.PLAIN, 12));

        iniciar.addActionListener(e -> iniciarChat());
        parar.addActionListener(e -> pararChat());
        parar.setEnabled(false);
        enviar.addActionListener(e -> enviarTexto());
        enviar.setEnabled(false);
        entrada.addActionListener(e -> enviarTexto());
        entrada.setEnabled(false);
        entrada.setToolTipText("Enter envia");
        // O modo SNN puro foi julgado ruim pelo usuário (descarta o CUBO em
        // ~98% dos tokens); o fatorado é o que mediu melhor aderência ao
        // contexto. Os outros modos continuam no combo.
        modo.setSelectedIndex(1);
        instruct.setEnabled(false);
        instruct.setToolTipText("Modelo instruct do Ollama usado no modo híbrido");
        hibrido.addItemListener(e -> instruct.setEnabled(hibrido.isSelected()));

        add(configuracoes(), BorderLayout.NORTH);
        add(new JScrollPane(conversa), BorderLayout.CENTER);
        add(rodape(), BorderLayout.SOUTH);

        Runtime.getRuntime().addShutdownHook(new Thread(execucao::parar));
    }

    private JPanel configuracoes() {
        JPanel p = new JPanel(new GridBagLayout());
        p.setBorder(BorderFactory.createTitledBorder("AMADEUS chatting (inferência, sem alterar pesos)"));
        GridBagConstraints c = new GridBagConstraints();
        c.anchor = GridBagConstraints.WEST;
        c.insets = new Insets(2, 4, 2, 4);
        c.fill = GridBagConstraints.HORIZONTAL;

        int y = 0;
        c.gridy = y; c.gridx = 0; p.add(new JLabel("Modelo:"), c);
        c.gridx = 1; c.gridwidth = 3; p.add(modelo, c);
        c.gridwidth = 1;
        c.gridx = 4; p.add(new JLabel("Shards:"), c);
        c.gridx = 5; c.gridwidth = 2; p.add(shards, c);
        c.gridwidth = 1;

        y++;
        c.gridy = y; c.gridx = 0; p.add(new JLabel("Tokens:"), c);
        c.gridx = 1; p.add(n, c);
        c.gridx = 2; p.add(new JLabel("Seed:"), c);
        c.gridx = 3; p.add(seed, c);
        c.gridx = 4; p.add(new JLabel("Temp:"), c);
        c.gridx = 5; p.add(temp, c);
        c.gridx = 6; p.add(modo, c);

        y++;
        c.gridy = y; c.gridx = 0; p.add(hibrido, c);
        c.gridx = 1; c.gridwidth = 2; p.add(instruct, c);
        c.gridwidth = 1;

        y++;
        c.gridy = y; c.gridx = 0; c.gridwidth = 5; p.add(status, c);
        c.gridwidth = 1;
        c.gridx = 5; p.add(iniciar, c);
        c.gridx = 6; p.add(parar, c);
        return p;
    }

    private JPanel rodape() {
        JPanel p = new JPanel(new BorderLayout(6, 0));
        p.add(entrada, BorderLayout.CENTER);
        p.add(enviar, BorderLayout.EAST);
        return p;
    }

    private void iniciarChat() {
        if (execucao.ativo()) return;
        File dir = raiz.get();
        File exe = new File(dir, "target/release/chat");
        if (!exe.canExecute()) {
            JOptionPane.showMessageDialog(this,
                "Binário não encontrado: " + exe + "\nCompile com: cargo build --release --bin chat",
                "Chat", JOptionPane.WARNING_MESSAGE);
            return;
        }
        List<String> cmd = new ArrayList<>();
        cmd.add(exe.getAbsolutePath());
        flag(cmd, "--modelo", modelo.getText());
        flag(cmd, "--shards", shards.getText());
        flag(cmd, "--n", n.getText());
        flag(cmd, "--seed", seed.getText());
        flag(cmd, "--temp", temp.getText());
        if (hibrido.isSelected()) {
            flag(cmd, "--instruct", instruct.getText());
        }
        switch (modo.getSelectedIndex()) {
            case 1 -> cmd.add("--snn-fatorado");
            case 2 -> cmd.add("--sem-snn");
            case 3 -> { cmd.add("--sem-snn"); cmd.add("--dois-fases"); }
            default -> { }
        }
        conversa.setText("");
        conversa.append("▸ iniciando chat (" + exe.getName() + ")…\n");
        definirOcupado(true);
        status.setText("carregando modelo…");
        execucao.rodar(cmd, dir, Map.of(),
            Catalogo.ENVS.stream().map(Catalogo.Env::nome).toList(), ouvinte());
    }

    private static void flag(List<String> cmd, String nome, String valor) {
        if (valor != null && !valor.isBlank()) {
            cmd.add(nome);
            cmd.add(valor.trim());
        }
    }

    private void enviarTexto() {
        String texto = entrada.getText().trim();
        if (texto.isEmpty()) return;
        if (!execucao.ativo()) iniciarChat();
        if (!execucao.ativo()) return;
        conversa.append("você: " + texto + "\n");
        execucao.enviar(texto);
        entrada.setText("");
        entrada.requestFocusInWindow();
    }

    private void pararChat() {
        execucao.parar();
        status.setText("parando…");
    }

    private void definirOcupado(boolean ocupado) {
        iniciar.setEnabled(!ocupado);
        parar.setEnabled(ocupado);
        enviar.setEnabled(ocupado);
        entrada.setEnabled(ocupado);
    }

    private Execucao.Ouvinte ouvinte() {
        return new Execucao.Ouvinte() {
            public void linha(String texto) {
                SwingUtilities.invokeLater(() -> {
                    conversa.append(texto + "\n");
                    conversa.setCaretPosition(conversa.getDocument().getLength());
                });
            }

            public void terminou(int codigo, double segundos) {
                SwingUtilities.invokeLater(() -> {
                    definirOcupado(false);
                    status.setText(String.format("chat encerrado (código %d) em %.1f s", codigo, segundos));
                    conversa.append("\n[chat encerrado]\n");
                });
            }
        };
    }
}
