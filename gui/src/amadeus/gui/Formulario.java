package amadeus.gui;

import javax.swing.*;
import javax.swing.event.DocumentEvent;
import javax.swing.event.DocumentListener;
import java.awt.*;
import java.io.File;
import java.util.*;
import java.util.List;

/** Formulário dinâmico gerado a partir de um {@link Catalogo.Bin}. */
public final class Formulario extends JPanel {

    private static final long serialVersionUID = 1L;

    private final Catalogo.Bin bin;
    private final Runnable aoMudar;

    private final Map<Catalogo.Flag, JCheckBox> caixas = new LinkedHashMap<>();
    private final Map<Catalogo.Flag, JTextField> textos = new LinkedHashMap<>();
    private final Map<Catalogo.Env, JCheckBox> envAtivos = new LinkedHashMap<>();
    private final Map<Catalogo.Env, JTextField> envValores = new LinkedHashMap<>();

    private final JTextField posicional = new JTextField(30);
    private final JTextField extras = new JTextField(30);

    public Formulario(Catalogo.Bin bin, Runnable aoMudar) {
        this.bin = bin;
        this.aoMudar = aoMudar;
        setLayout(new BoxLayout(this, BoxLayout.Y_AXIS));
        setBorder(BorderFactory.createEmptyBorder(8, 8, 8, 8));

        add(secaoFlags());
        add(Box.createVerticalStrut(8));
        add(secaoAmbiente());
        add(Box.createVerticalStrut(8));
        add(secaoArgumentos());
        add(Box.createVerticalGlue());
    }

    // ── construção das seções ────────────────────────────────────────────

    private JPanel comTitulo(String titulo) {
        JPanel p = new JPanel(new GridBagLayout());
        p.setBorder(BorderFactory.createTitledBorder(titulo));
        p.setAlignmentX(LEFT_ALIGNMENT);
        return p;
    }

    private static GridBagConstraints gbc(int x, int y) {
        GridBagConstraints c = new GridBagConstraints();
        c.gridx = x;
        c.gridy = y;
        c.anchor = GridBagConstraints.WEST;
        c.insets = new Insets(2, 4, 2, 4);
        c.fill = GridBagConstraints.HORIZONTAL;
        return c;
    }

    private JPanel secaoFlags() {
        JPanel p = comTitulo("Flags de " + bin.nome());
        int lin = 0;
        for (Catalogo.Flag fl : bin.flags()) {
            JLabel nome = new JLabel(fl.nome());
            nome.setFont(nome.getFont().deriveFont(Font.BOLD));
            nome.setPreferredSize(new Dimension(190, 22));
            p.add(nome, gbc(0, lin));

            if (fl.tipo() == Catalogo.Tipo.BOOL) {
                JCheckBox cb = new JCheckBox("ligar");
                cb.addItemListener(e -> aoMudar.run());
                caixas.put(fl, cb);
                p.add(cb, gbc(1, lin));
            } else {
                JTextField tf = new JTextField(28);
                if (!fl.padrao().isEmpty()) {
                    tf.setToolTipText("padrão: " + fl.padrao());
                }
                tf.getDocument().addDocumentListener(ouvinte());
                textos.put(fl, tf);
                if (fl.tipo() == Catalogo.Tipo.CAMINHO || fl.tipo() == Catalogo.Tipo.DIRETORIO) {
                    p.add(campoComEscolha(tf, fl.tipo() == Catalogo.Tipo.DIRETORIO), gbc(1, lin));
                } else {
                    p.add(tf, gbc(1, lin));
                }
            }
            JLabel ajuda = new JLabel(fl.ajuda() + (fl.padrao().isEmpty() ? "" : "  (padrão: " + fl.padrao() + ")"));
            ajuda.setForeground(new Color(0x666666));
            p.add(ajuda, gbc(2, lin));
            lin++;
        }
        if (bin.flags().isEmpty()) {
            JLabel vazio = new JLabel("Este binário não tem flags; use os argumentos abaixo.");
            vazio.setForeground(new Color(0x666666));
            p.add(vazio, gbc(0, 0));
        }
        return p;
    }

    private JPanel campoComEscolha(JTextField tf, boolean diretorio) {
        JPanel p = new JPanel(new BorderLayout(4, 0));
        p.add(tf, BorderLayout.CENTER);
        JButton bt = new JButton("…");
        bt.setMargin(new Insets(0, 6, 0, 6));
        bt.setToolTipText(diretorio ? "Escolher diretório" : "Escolher arquivo");
        bt.addActionListener(e -> escolher(tf, diretorio));
        p.add(bt, BorderLayout.EAST);
        return p;
    }

    private void escolher(JTextField tf, boolean diretorio) {
        JFileChooser fc = new JFileChooser(caminhoInicial(tf.getText()));
        fc.setFileSelectionMode(diretorio ? JFileChooser.DIRECTORIES_ONLY : JFileChooser.FILES_AND_DIRECTORIES);
        if (fc.showOpenDialog(this) == JFileChooser.APPROVE_OPTION) {
            tf.setText(fc.getSelectedFile().getPath());
        }
    }

    private static File caminhoInicial(String atual) {
        if (!atual.isBlank()) {
            File f = new File(atual);
            if (f.exists()) return f.isDirectory() ? f : f.getParentFile();
        }
        return new File(System.getProperty("user.dir"));
    }

    private JPanel secaoAmbiente() {
        JPanel p = comTitulo("Variáveis de ambiente (desmarcado = não define)");
        int lin = 0;
        for (Catalogo.Env env : Catalogo.ENVS) {
            JCheckBox ativo = new JCheckBox(env.nome());
            ativo.setPreferredSize(new Dimension(230, 22));
            JTextField valor = new JTextField(18);
            valor.setEnabled(false);
            valor.setToolTipText(env.ajuda() + (env.padrao().isEmpty() ? "" : "  (padrão: " + env.padrao() + ")"));
            ativo.addItemListener(e -> {
                valor.setEnabled(ativo.isSelected());
                aoMudar.run();
            });
            valor.getDocument().addDocumentListener(ouvinte());
            envAtivos.put(env, ativo);
            envValores.put(env, valor);

            p.add(ativo, gbc(0, lin));
            p.add(valor, gbc(1, lin));
            JLabel ajuda = new JLabel(env.ajuda() + (env.padrao().isEmpty() ? "" : "  (padrão: " + env.padrao() + ")"));
            ajuda.setForeground(new Color(0x666666));
            p.add(ajuda, gbc(2, lin));
            lin++;
        }
        return p;
    }

    private JPanel secaoArgumentos() {
        JPanel p = comTitulo("Argumentos");
        int lin = 0;
        if (bin.posicional() != null && !bin.posicional().isEmpty()) {
            JLabel nome = new JLabel(bin.posicional());
            nome.setFont(nome.getFont().deriveFont(Font.BOLD));
            nome.setPreferredSize(new Dimension(190, 22));
            posicional.getDocument().addDocumentListener(ouvinte());
            p.add(nome, gbc(0, lin));
            p.add(posicional, gbc(1, lin));
            JLabel ajuda = new JLabel(bin.posicionalAjuda());
            ajuda.setForeground(new Color(0x666666));
            p.add(ajuda, gbc(2, lin));
            lin++;
        }
        JLabel nome = new JLabel("extras");
        nome.setFont(nome.getFont().deriveFont(Font.BOLD));
        nome.setPreferredSize(new Dimension(190, 22));
        extras.getDocument().addDocumentListener(ouvinte());
        p.add(nome, gbc(0, lin));
        p.add(extras, gbc(1, lin));
        JLabel ajuda = new JLabel("argumentos livres, separados por espaço (aceita aspas)");
        ajuda.setForeground(new Color(0x666666));
        p.add(ajuda, gbc(2, lin));
        return p;
    }

    private DocumentListener ouvinte() {
        return new DocumentListener() {
            public void insertUpdate(DocumentEvent e) { aoMudar.run(); }
            public void removeUpdate(DocumentEvent e) { aoMudar.run(); }
            public void changedUpdate(DocumentEvent e) { aoMudar.run(); }
        };
    }

    // ── saída ────────────────────────────────────────────────────────────

    /** Flags marcadas/preenchidas, na ordem do catálogo, + posicional + extras. */
    public List<String> argumentos() {
        List<String> args = new ArrayList<>();
        for (Catalogo.Flag fl : bin.flags()) {
            if (fl.tipo() == Catalogo.Tipo.BOOL) {
                if (caixas.get(fl).isSelected()) args.add(fl.nome());
            } else {
                String v = textos.get(fl).getText().trim();
                if (!v.isEmpty()) {
                    args.add(fl.nome());
                    args.add(v);
                }
            }
        }
        if (bin.posicional() != null && !bin.posicional().isEmpty() && !posicional.getText().isBlank()) {
            args.add(posicional.getText().trim());
        }
        args.addAll(dividir(extras.getText()));
        return args;
    }

    /** Variáveis marcadas; valor vazio vira "1" (convenção dos flags AMADEUS). */
    public Map<String, String> ambiente() {
        Map<String, String> m = new LinkedHashMap<>();
        for (Catalogo.Env env : Catalogo.ENVS) {
            if (envAtivos.get(env).isSelected()) {
                String v = envValores.get(env).getText().trim();
                m.put(env.nome(), v.isEmpty() ? "1" : v);
            }
        }
        return m;
    }

    /** Volta tudo ao estado inicial. */
    public void reiniciar() {
        caixas.values().forEach(c -> c.setSelected(false));
        textos.values().forEach(t -> t.setText(""));
        envAtivos.forEach((env, c) -> {
            c.setSelected(false);
            envValores.get(env).setEnabled(false);
            envValores.get(env).setText("");
        });
        posicional.setText("");
        extras.setText("");
        aoMudar.run();
    }

    /** Divide uma linha em argumentos respeitando aspas simples/duplas. */
    public static List<String> dividir(String linha) {
        List<String> out = new ArrayList<>();
        StringBuilder atual = new StringBuilder();
        char aspas = 0;
        boolean tem = false;
        for (char c : linha.toCharArray()) {
            if (aspas != 0) {
                if (c == aspas) aspas = 0; else atual.append(c);
            } else if (c == '"' || c == '\'') {
                aspas = c;
                tem = true;
            } else if (Character.isWhitespace(c)) {
                if (tem || atual.length() > 0) {
                    out.add(atual.toString());
                    atual.setLength(0);
                    tem = false;
                }
            } else {
                atual.append(c);
            }
        }
        if (tem || atual.length() > 0) out.add(atual.toString());
        return out;
    }
}
