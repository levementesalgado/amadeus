package amadeus.gui;

import java.io.BufferedReader;
import java.io.BufferedWriter;
import java.io.File;
import java.io.OutputStreamWriter;
import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Map;

/** Executa um processo e entrega a saída linha a linha, em outra thread. */
public final class Execucao {

    public interface Ouvinte {
        void linha(String texto);
        void terminou(int codigo, double segundos);
    }

    private Process processo;
    private Thread leitor;
    private BufferedWriter entrada;

    public boolean ativo() {
        return processo != null && processo.isAlive();
    }

    /**
     * Roda {@code comando} em {@code dir} com o ambiente dado. Variáveis do
     * catálogo que não estiverem no mapa são removidas do ambiente herdado,
     * para o teste não depender do que está exportado no shell.
     */
    public void rodar(List<String> comando, File dir, Map<String, String> ambiente,
                      List<String> varsDoCatalogo, Ouvinte ouvinte) {
        if (ativo()) {
            throw new IllegalStateException("já existe um processo rodando");
        }
        ProcessBuilder pb = new ProcessBuilder(comando);
        pb.directory(dir);
        pb.redirectErrorStream(true);
        for (String v : varsDoCatalogo) pb.environment().remove(v);
        pb.environment().putAll(ambiente);
        final long inicio = System.nanoTime();
        try {
            processo = pb.start();
            entrada = new BufferedWriter(new OutputStreamWriter(processo.getOutputStream(), StandardCharsets.UTF_8));
        } catch (Exception e) {
            ouvinte.linha("erro ao iniciar: " + e.getMessage());
            ouvinte.terminou(-1, 0);
            return;
        }
        leitor = new Thread(() -> {
            try (BufferedReader br = new BufferedReader(
                    new java.io.InputStreamReader(processo.getInputStream(), StandardCharsets.UTF_8))) {
                String l;
                while ((l = br.readLine()) != null) {
                    ouvinte.linha(l);
                }
            } catch (Exception e) {
                ouvinte.linha("(leitura encerrada: " + e.getMessage() + ")");
            }
            int codigo;
            try {
                codigo = processo.waitFor();
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                codigo = -1;
            }
            double segundos = (System.nanoTime() - inicio) / 1e9;
            processo = null;
            entrada = null;
            ouvinte.terminou(codigo, segundos);
        }, "leitor-processo");
        leitor.setDaemon(true);
        leitor.start();
    }

    /** Envia uma linha para o stdin do processo (modo interativo). */
    public void enviar(String linha) {
        if (entrada == null || !ativo()) {
            return;
        }
        try {
            entrada.write(linha);
            entrada.newLine();
            entrada.flush();
        } catch (Exception e) {
            // processo morreu entre o envio e a escrita: o leitor reporta o fim
        }
    }

    public void parar() {
        if (processo != null) {
            processo.destroy();
            try {
                if (!processo.waitFor(3, java.util.concurrent.TimeUnit.SECONDS)) {
                    processo.destroyForcibly();
                }
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                processo.destroyForcibly();
            }
        }
    }

    /** Representação copiável do comando (aspas só quando necessário). */
    public static String cotar(List<String> args) {
        StringBuilder sb = new StringBuilder();
        for (String a : args) {
            if (sb.length() > 0) sb.append(' ');
            if (a.matches("[A-Za-z0-9_./:=@%+,-]+")) {
                sb.append(a);
            } else {
                sb.append('\'').append(a.replace("'", "'\\''")).append('\'');
            }
        }
        return sb.toString();
    }
}
