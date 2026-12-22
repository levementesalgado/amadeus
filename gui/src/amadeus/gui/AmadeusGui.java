package amadeus.gui;

import javax.swing.*;
import java.awt.*;
import java.awt.datatransfer.StringSelection;
import java.awt.event.ComponentAdapter;
import java.awt.event.ComponentEvent;
import java.awt.event.WindowAdapter;
import java.awt.event.WindowEvent;
import java.io.File;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.prefs.Preferences;

/**
 * Interface Swing (Metal) para testar o AMADEUS à mão.
 *
 * Fluxo: escolher o binário → editar flags/ambiente/argumentos → (compilar) →
 * executar e ler a saída. Não automatiza julgamento: só deixa o experimento
 * atômico reproduzível e visível.
 */
public final class AmadeusGui {

    private static final Preferences PREFS = Preferences.userNodeForPackage(AmadeusGui.class);
    private static final String K_LARGURA = "janela.largura";
    private static final String K_ALTURA = "janela.altura";

    private final JFrame janela = new JFrame("AMADEUS · interface de testes");
    private final JComboBox<Catalogo.Bin> seletor = new JComboBox<>(Catalogo.BINS.toArray(new Catalogo.Bin[0]));
    private final JTextField raiz = new JTextField(40);
    private final JPanel areaFormulario = new JPanel(new BorderLayout());
    private final JTextArea comando = new JTextArea(3, 80);
    private final JTextArea saida = new JTextArea();
    private final JLabel status = new JLabel("pronto");
    private final Execucao execucao = new Execucao();
    private final JButton btExecutar = new JButton("Executar");
    private final JButton btParar = new JButton("Parar");
    private final JButton btCompilar = new JButton("Compilar");

    private Formulario formulario;
    /** Último tamanho "normal" (não maximizado), salvo no fechamento. */
    private volatile Dimension tamanhoPreferido;

    public AmadeusGui() {
        File inicial = new File(System.getProperty("user.dir"));
        if (!new File(inicial, "Cargo.toml").exists()) {
            inicial = new File(System.getProperty("user.home"), "repo/amadeus");
        }
        raiz.setText(inicial.getAbsolutePath());

        seletor.setRenderer(new DefaultListCellRenderer() {
            @Override
            public Component getListCellRendererComponent(JList<?> list, Object valor, int i,
                                                          boolean sel, boolean foco) {
                super.getListCellRendererComponent(list, valor, i, sel, foco);
                if (valor instanceof Catalogo.Bin b) {
                    setText(b.nome() + "  ·  " + b.resumo());
                }
                return this;
            }
        });
        seletor.addActionListener(e -> reconstruirFormulario());

        comando.setEditable(false);
        comando.setFont(new Font(Font.MONOSPACED, Font.PLAIN, 12));
        comando.setLineWrap(true);
        comando.setWrapStyleWord(true);
        saida.setEditable(false);
        saida.setFont(new Font(Font.MONOSPACED, Font.PLAIN, 12));

        btExecutar.addActionListener(e -> executar());
        btCompilar.addActionListener(e -> compilar());
        btParar.addActionListener(e -> parar());
        btParar.setEnabled(false);

        janela.setDefaultCloseOperation(JFrame.EXIT_ON_CLOSE);
        janela.setLayout(new BorderLayout(6, 6));
        janela.setJMenuBar(menu());
        janela.add(topo(), BorderLayout.NORTH);
        JTabbedPane abas = new JTabbedPane();
        abas.addTab("Execução", centro());
        abas.addTab("AMADEUS chatting", new ChatPanel(this::diretorio));
        janela.add(abas, BorderLayout.CENTER);
        janela.addWindowListener(new WindowAdapter() {
            @Override
            public void windowClosing(WindowEvent e) {
                salvarTamanho();
            }
        });
        janela.addComponentListener(new ComponentAdapter() {
            @Override
            public void componentResized(ComponentEvent e) {
                if ((janela.getExtendedState() & Frame.MAXIMIZED_BOTH) == 0) {
                    tamanhoPreferido = janela.getSize();
                }
            }
        });
        // Também salva se o processo for encerrado (SIGTERM), não só no X da janela.
        Runtime.getRuntime().addShutdownHook(new Thread(this::salvarTamanho));
        janela.setMinimumSize(new Dimension(720, 480));
        dimensionar();
        reconstruirFormulario();
    }

    /**
     * Tamanho inicial: o último usado (Preferences), limitado à área útil da
     * tela. Sem preferência salva, 92% da largura e 88% da altura.
     */
    private void dimensionar() {
        Rectangle area = GraphicsEnvironment.getLocalGraphicsEnvironment().getMaximumWindowBounds();
        int larguraPadrao = Math.min(1220, (int) (area.width * 0.92));
        int alturaPadrao = Math.min(860, (int) (area.height * 0.88));
        int largura = Math.max(720, Math.min(PREFS.getInt(K_LARGURA, larguraPadrao), area.width));
        int altura = Math.max(480, Math.min(PREFS.getInt(K_ALTURA, alturaPadrao), area.height));
        janela.setBounds(
            area.x + (area.width - largura) / 2,
            area.y + (area.height - altura) / 2,
            largura,
            altura);
    }

    /** Guarda o tamanho atual para o próximo lançamento. */
    private void salvarTamanho() {
        Dimension d = tamanhoPreferido;
        if (d == null) {
            d = janela.getSize();
        }
        if (d.width >= 720 && d.height >= 480) {
            PREFS.putInt(K_LARGURA, d.width);
            PREFS.putInt(K_ALTURA, d.height);
        }
    }

    public void mostrar() {
        janela.setVisible(true);
    }

    private JMenuBar menu() {
        JMenuBar mb = new JMenuBar();
        JMenu mArq = new JMenu("Arquivo");
        JMenuItem sair = new JMenuItem("Sair");
        sair.addActionListener(e -> janela.dispose());
        mArq.add(sair);
        JMenu mAjuda = new JMenu("Ajuda");
        JMenuItem sobre = new JMenuItem("Sobre");
        sobre.addActionListener(e -> JOptionPane.showMessageDialog(janela,
            "AMADEUS · interface de testes manuais\n\n"
            + "Cada execução usa exatamente as flags do formulário.\n"
            + "Binários: target/release/<nome>. Compile antes de executar.",
            "Sobre", JOptionPane.INFORMATION_MESSAGE));
        mAjuda.add(sobre);
        mb.add(mArq);
        mb.add(mAjuda);
        return mb;
    }

    private JComponent topo() {
        JPanel p = new JPanel(new BorderLayout(8, 4));
        p.setBorder(BorderFactory.createEmptyBorder(6, 8, 0, 8));

        JPanel linha1 = new JPanel(new BorderLayout(6, 0));
        linha1.add(new JLabel("Binário:"), BorderLayout.WEST);
        linha1.add(seletor, BorderLayout.CENTER);

        JPanel linha2 = new JPanel(new BorderLayout(6, 0));
        linha2.add(new JLabel("Raiz do projeto:"), BorderLayout.WEST);
        linha2.add(raiz, BorderLayout.CENTER);
        JButton procurar = new JButton("…");
        procurar.addActionListener(e -> {
            JFileChooser fc = new JFileChooser(new File(raiz.getText()));
            fc.setFileSelectionMode(JFileChooser.DIRECTORIES_ONLY);
            if (fc.showOpenDialog(janela) == JFileChooser.APPROVE_OPTION) {
                raiz.setText(fc.getSelectedFile().getAbsolutePath());
            }
        });
        linha2.add(procurar, BorderLayout.EAST);

        JPanel botoes = new JPanel(new FlowLayout(FlowLayout.RIGHT, 6, 0));
        botoes.add(btCompilar);
        botoes.add(btExecutar);
        botoes.add(btParar);

        JPanel coluna = new JPanel(new GridLayout(2, 1, 0, 4));
        coluna.add(linha1);
        coluna.add(linha2);
        p.add(coluna, BorderLayout.CENTER);
        p.add(botoes, BorderLayout.SOUTH);
        return p;
    }

    private JComponent centro() {
        areaFormulario.setBorder(BorderFactory.createEmptyBorder(6, 8, 0, 8));

        JPanel direita = new JPanel(new BorderLayout(4, 4));
        JPanel pc = new JPanel(new BorderLayout(4, 4));
        pc.setBorder(BorderFactory.createTitledBorder("Comando"));
        pc.add(new JScrollPane(comando), BorderLayout.CENTER);
        JButton copiar = new JButton("Copiar");
        copiar.addActionListener(e -> {
            Toolkit.getDefaultToolkit().getSystemClipboard()
                .setContents(new StringSelection(comando.getText()), null);
            status.setText("comando copiado");
        });
        JButton limpar = new JButton("Limpar saída");
        limpar.addActionListener(e -> saida.setText(""));
        JPanel pcBotoes = new JPanel(new FlowLayout(FlowLayout.RIGHT, 6, 0));
        pcBotoes.add(limpar);
        pcBotoes.add(copiar);
        pc.add(pcBotoes, BorderLayout.SOUTH);

        JPanel ps = new JPanel(new BorderLayout());
        ps.setBorder(BorderFactory.createTitledBorder("Saída"));
        ps.add(new JScrollPane(saida), BorderLayout.CENTER);

        direita.add(pc, BorderLayout.NORTH);
        direita.add(ps, BorderLayout.CENTER);
        direita.add(status, BorderLayout.SOUTH);

        JSplitPane split = new JSplitPane(
            JSplitPane.HORIZONTAL_SPLIT,
            new JScrollPane(areaFormulario),
            direita);
        split.setResizeWeight(0.52);
        split.setBorder(BorderFactory.createEmptyBorder(6, 8, 8, 8));
        return split;
    }

    private Catalogo.Bin binAtual() {
        return (Catalogo.Bin) seletor.getSelectedItem();
    }

    private void reconstruirFormulario() {
        Catalogo.Bin bin = binAtual();
        formulario = new Formulario(bin, this::atualizarComando);
        areaFormulario.removeAll();
        areaFormulario.add(formulario, BorderLayout.CENTER);
        areaFormulario.revalidate();
        areaFormulario.repaint();
        saida.setText("");
        atualizarComando();
    }

    private List<String> argumentosDoComando() {
        List<String> args = new ArrayList<>();
        args.add("target/release/" + binAtual().nome());
        args.addAll(formulario.argumentos());
        return args;
    }

    private void atualizarComando() {
        if (formulario == null) return;
        StringBuilder sb = new StringBuilder();
        formulario.ambiente().forEach((k, v) -> sb.append(k).append('=').append(v).append(' '));
        sb.append(Execucao.cotar(argumentosDoComando()));
        comando.setText(sb.toString());
    }

    private File diretorio() {
        return new File(raiz.getText().trim());
    }

    private void executar() {
        if (execucao.ativo()) return;
        File dir = diretorio();
        File exe = new File(dir, "target/release/" + binAtual().nome());
        if (!exe.canExecute()) {
            JOptionPane.showMessageDialog(janela,
                "Binário não encontrado: " + exe + "\nCompile primeiro.",
                "Executar", JOptionPane.WARNING_MESSAGE);
            return;
        }
        List<String> cmd = new ArrayList<>();
        cmd.add(exe.getAbsolutePath());
        cmd.addAll(formulario.argumentos());
        saida.setText("");
        prepararExecucao(true);
        status.setText("executando " + binAtual().nome() + "…");
        execucao.rodar(cmd, dir, formulario.ambiente(), varsDoCatalogo(), ouvinte());
    }

    private void compilar() {
        if (execucao.ativo()) return;
        File dir = diretorio();
        if (!new File(dir, "Cargo.toml").exists()) {
            JOptionPane.showMessageDialog(janela, "Não achei Cargo.toml em " + dir,
                "Compilar", JOptionPane.WARNING_MESSAGE);
            return;
        }
        List<String> cmd = List.of("cargo", "build", "--release", "--bin", binAtual().nome());
        saida.setText("");
        prepararExecucao(true);
        status.setText("compilando " + binAtual().nome() + "…");
        execucao.rodar(cmd, dir, Map.of(), varsDoCatalogo(), ouvinte());
    }

    private void parar() {
        if (execucao.ativo()) {
            status.setText("parando…");
            execucao.parar();
        }
    }

    private void prepararExecucao(boolean ocupado) {
        btExecutar.setEnabled(!ocupado);
        btCompilar.setEnabled(!ocupado);
        btParar.setEnabled(ocupado);
    }

    private Execucao.Ouvinte ouvinte() {
        return new Execucao.Ouvinte() {
            public void linha(String texto) {
                SwingUtilities.invokeLater(() -> {
                    saida.append(texto);
                    saida.append("\n");
                    saida.setCaretPosition(saida.getDocument().getLength());
                });
            }

            public void terminou(int codigo, double segundos) {
                SwingUtilities.invokeLater(() -> {
                    prepararExecucao(false);
                    status.setText(String.format("terminou (código %d) em %.1f s", codigo, segundos));
                });
            }
        };
    }

    private List<String> varsDoCatalogo() {
        return Catalogo.ENVS.stream().map(Catalogo.Env::nome).toList();
    }

    public static void main(String[] args) throws Exception {
        UIManager.setLookAndFeel("javax.swing.plaf.metal.MetalLookAndFeel");
        SwingUtilities.invokeLater(() -> new AmadeusGui().mostrar());
    }
}
