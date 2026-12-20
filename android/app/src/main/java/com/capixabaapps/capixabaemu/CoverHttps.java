package com.capixabaapps.capixabaemu;

import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.net.URL;

import javax.net.ssl.HttpsURLConnection;

/**
 * HTTPS das capas no Android (espelho oficial libretro-thumbnails
 * no GitHub), chamado via JNI pela thread de download do Rust
 * (src/frontend/covers.rs). Android não tem curl/wget, então quem
 * faz TLS aqui é o HttpsURLConnection do sistema — validação de
 * certificado e hostname padrão da plataforma, sem crate nova.
 *
 * Mesmas regras do caminho curl/wget do PC: só a URL do espelho
 * oficial (montada no Rust, só com o título limpo do jogo),
 * prazo total de 6 s, teto de 4 MiB, sem seguir redirect (o raw
 * do GitHub responde direto; redirect sairia do espelho).
 * Qualquer falha devolve null e o Rust segue pro marcador
 * .sem-capa, igual offline.
 */
public final class CoverHttps {
    private static final String PREFIX =
            "https://raw.githubusercontent.com/libretro-thumbnails/";
    private static final int MAX_BYTES = 4 * 1024 * 1024;
    private static final long TIMEOUT_MS = 6000;

    private CoverHttps() {
    }

    /** Corpo da resposta 200, ou null em qualquer falha. */
    public static byte[] fetch(String url) {
        if (url == null || !url.startsWith(PREFIX)) {
            return null;
        }
        long deadline = System.currentTimeMillis() + TIMEOUT_MS;
        HttpsURLConnection conn = null;
        try {
            conn = (HttpsURLConnection) new URL(url).openConnection();
            conn.setConnectTimeout((int) TIMEOUT_MS);
            conn.setReadTimeout((int) TIMEOUT_MS);
            conn.setInstanceFollowRedirects(false);
            conn.setRequestProperty("User-Agent", "CapixabaEmu");
            conn.setRequestProperty("Accept", "image/png");
            if (conn.getResponseCode() != 200) {
                return null;
            }
            if (conn.getContentLength() > MAX_BYTES) {
                return null;
            }
            try (InputStream in = conn.getInputStream();
                 ByteArrayOutputStream out = new ByteArrayOutputStream()) {
                byte[] buf = new byte[8192];
                int n;
                while ((n = in.read(buf)) != -1) {
                    if (out.size() + n > MAX_BYTES) {
                        return null;
                    }
                    out.write(buf, 0, n);
                    // Prazo total igual ao --max-time 6 do curl:
                    // cada leitura só espera o que falta.
                    long remaining = deadline - System.currentTimeMillis();
                    if (remaining <= 0) {
                        return null;
                    }
                    conn.setReadTimeout((int) Math.max(1, remaining));
                }
                return out.size() == 0 ? null : out.toByteArray();
            }
        } catch (Exception e) {
            return null;
        } finally {
            if (conn != null) {
                conn.disconnect();
            }
        }
    }
}
