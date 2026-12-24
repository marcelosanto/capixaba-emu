package br.com.capixabaapps.retronox;

import android.app.NativeActivity;
import android.content.ContentResolver;
import android.content.Intent;
import android.database.Cursor;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.VibrationEffect;
import android.os.Vibrator;
import android.content.Context;
import android.provider.DocumentsContract;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

import java.io.ByteArrayOutputStream;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.HashSet;

/**
 * Activity do app: NativeActivity (eframe/egui em Rust) + SAF.
 *
 * O Rust chama os métodos públicos daqui via JNI (a classe vem do
 * objeto Activity, então não há problema de classloader de thread
 * nativa). O seletor de pasta é o do Android
 * (ACTION_OPEN_DOCUMENT_TREE): a pessoa concede a pasta no
 * "Arquivos" do sistema, a permissão fica persistida
 * (takePersistableUriPermission) e o resultado é escrito em
 * filesDir/saf-pasta.txt pro Rust ler ao voltar pra tela.
 *
 * Listar/ler/criar/escrever/renomear/apagar documentos da árvore
 * concedida também mora aqui (ContentResolver + DocumentsContract),
 * porque é a API do Android pra isso. Erros voltam como
 * "ERRO: <mensagem>" (String) ou null/false, nunca exceção pro JNI.
 */
public class MainActivity extends NativeActivity {
    private static final int REQ_PASTA = 4101;
    private static final int MAX_ITENS = 5000;
    private static final int MAX_BYTES = 96 * 1024 * 1024;

    /** Último erro dos helpers SAF (o Rust pode consultar). */
    public String ultimoErro = "";

    /** Callback do voltar (API 33+); guardado pra não sumir. */
    private OnBackInvokedCallback voltarCallback;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        // Voltar do Android NÃO fecha a Activity direto: quem
        // decide é o Rust (diálogo "Sair do jogo?" jogando,
        // fechar painel/busca, voltar pra Início, ou sair de
        // verdade na home via fecharApp()). Sem isto, o gesto/
        // botão voltar matava o app sem a proteção pedida.
        //
        // Sem disparo duplo: com
        // android:enableOnBackInvokedCallback="true" no
        // manifest, em API 33+ o sistema entrega o voltar (botão
        // e gesto preditivo) ao OnBackInvokedCallback registrado
        // e NÃO chama onBackPressed(); abaixo de API 33 (ou sem
        // o atributo) quem recebe é o onBackPressed(). Um toque,
        // um caminho só — os dois gravam o mesmo voltar.txt.
        if (Build.VERSION.SDK_INT >= 33) {
            voltarCallback = this::gravarVoltar;
            getOnBackInvokedDispatcher().registerOnBackInvokedCallback(
                    OnBackInvokedDispatcher.PRIORITY_DEFAULT, voltarCallback);
        }
    }

    /** Voltar em API < 33: grava o aviso, sem fechar (sem super). */
    @Override
    public void onBackPressed() {
        gravarVoltar();
    }

    /** Avisa o Rust do voltar: filesDir/voltar.txt (timestamp). */
    private void gravarVoltar() {
        try {
            File f = new File(getFilesDir(), "voltar.txt");
            try (FileOutputStream out = new FileOutputStream(f)) {
                out.write(Long.toString(System.currentTimeMillis())
                        .getBytes(StandardCharsets.UTF_8));
            }
        } catch (Exception ignored) {
            // Sem o arquivo o Rust não vê o voltar; a Activity
            // continua aberta (nunca fecha por descuido).
        }
    }

    /** Vibração tátil curta nos botões (Rust chama via JNI). */
    public void vibrar(long ms) {
        try {
            Vibrator v = (Vibrator) getSystemService(Context.VIBRATOR_SERVICE);
            if (v != null && v.hasVibrator()) {
                v.vibrate(VibrationEffect.createOneShot(Math.max(1, ms),
                        VibrationEffect.DEFAULT_AMPLITUDE));
            }
        } catch (Exception ignored) {}
    }

    /** Fecha o app de verdade (Rust chama na home). */
    public void fecharApp() {
        runOnUiThread(this::finish);
    }

    /** Abre o seletor de pasta do Android (Arquivos). */
    public void abrirSeletorPasta() {
        runOnUiThread(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
                intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION
                        | Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                        | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
                        | Intent.FLAG_GRANT_PREFIX_URI_PERMISSION);
                startActivityForResult(intent, REQ_PASTA);
            } catch (Exception e) {
                ultimoErro = "não consegui abrir o seletor de pasta: " + e.getMessage();
                escreverResultado("ERRO\n" + ultimoErro);
            }
        });
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQ_PASTA) {
            return;
        }
        if (resultCode != RESULT_OK || data == null || data.getData() == null) {
            escreverResultado("CANCELADO");
            return;
        }
        Uri uri = data.getData();
        try {
            int flags = data.getFlags()
                    & (Intent.FLAG_GRANT_READ_URI_PERMISSION
                    | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            // Permissão persistida: a pasta continua concedida
            // depois de fechar e reabrir o app.
            getContentResolver().takePersistableUriPermission(uri, flags);
        } catch (Exception e) {
            ultimoErro = "permissão da pasta não persistiu: " + e.getMessage();
        }
        escreverResultado(uri.toString() + "\n" + nomeArvore(uri.toString()));
    }

    private void escreverResultado(String texto) {
        try {
            File f = new File(getFilesDir(), "saf-pasta.txt");
            try (FileOutputStream out = new FileOutputStream(f)) {
                out.write(texto.getBytes(StandardCharsets.UTF_8));
            }
        } catch (Exception ignored) {
            // Sem resultado gravado o Rust mantém a pasta anterior.
        }
    }

    /** Nome amigável da pasta concedida (pra UI, sem path cru). */
    public String nomeArvore(String treeUri) {
        try {
            Uri uri = Uri.parse(treeUri);
            String docId = DocumentsContract.getTreeDocumentId(uri);
            Uri docUri = DocumentsContract.buildDocumentUriUsingTree(uri, docId);
            String nome = consultarNome(docUri);
            if (nome != null && !nome.isEmpty()) {
                return nome;
            }
            // Ex.: "primary:ROMs/GBA" -> "GBA"
            String caminho = docId.contains(":")
                    ? docId.substring(docId.indexOf(':') + 1) : docId;
            int barra = caminho.lastIndexOf('/');
            return barra >= 0 ? caminho.substring(barra + 1) : caminho;
        } catch (Exception e) {
            return "Pasta de jogos";
        }
    }

    private String consultarNome(Uri docUri) {
        try (Cursor c = getContentResolver().query(docUri,
                new String[]{DocumentsContract.Document.COLUMN_DISPLAY_NAME},
                null, null, null)) {
            if (c != null && c.moveToFirst()) {
                return c.getString(0);
            }
        } catch (Exception ignored) {
        }
        return null;
    }

    /**
     * Lista recursiva da árvore concedida. Uma linha por item:
     * docId \t nome \t mime \t tamanho \t parentDocId
     */
    public String listarArvore(String treeUri) {
        ultimoErro = "";
        try {
            Uri tree = Uri.parse(treeUri);
            String raiz = DocumentsContract.getTreeDocumentId(tree);
            StringBuilder sb = new StringBuilder();
            ArrayDeque<String> pilha = new ArrayDeque<>();
            HashSet<String> vistos = new HashSet<>();
            pilha.push(raiz);
            int total = 0;
            ContentResolver resolver = getContentResolver();
            String[] colunas = {
                    DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                    DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                    DocumentsContract.Document.COLUMN_MIME_TYPE,
                    DocumentsContract.Document.COLUMN_SIZE,
            };
            while (!pilha.isEmpty() && total < MAX_ITENS) {
                String pai = pilha.pop();
                if (!vistos.add(pai)) {
                    continue;
                }
                Uri filhos = DocumentsContract.buildChildDocumentsUriUsingTree(tree, pai);
                try (Cursor c = resolver.query(filhos, colunas, null, null, null)) {
                    if (c == null) {
                        continue;
                    }
                    while (c.moveToNext() && total < MAX_ITENS) {
                        String docId = c.getString(0);
                        String nome = c.getString(1);
                        String mime = c.getString(2);
                        long tamanho = c.isNull(3) ? -1 : c.getLong(3);
                        if (docId == null || nome == null) {
                            continue;
                        }
                        sb.append(docId.replace('\t', ' ').replace('\n', ' '))
                                .append('\t')
                                .append(nome.replace('\t', ' ').replace('\n', ' '))
                                .append('\t')
                                .append(mime == null ? "" : mime)
                                .append('\t').append(tamanho)
                                .append('\t').append(pai)
                                .append('\n');
                        total++;
                        if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                            pilha.push(docId);
                        }
                    }
                }
            }
            return sb.toString();
        } catch (Exception e) {
            ultimoErro = "não consegui listar a pasta concedida: " + e.getMessage();
            return "ERRO: " + ultimoErro;
        }
    }

    /** URI de documento dentro da árvore (pro Rust guardar). */
    public String uriDocumento(String treeUri, String docId) {
        try {
            return DocumentsContract
                    .buildDocumentUriUsingTree(Uri.parse(treeUri), docId)
                    .toString();
        } catch (Exception e) {
            ultimoErro = e.getMessage();
            return "ERRO: " + ultimoErro;
        }
    }

    /** Lê um documento inteiro (ROM/save). null em erro. */
    public byte[] lerDocumento(String docUri, int limite) {
        ultimoErro = "";
        try (InputStream in = getContentResolver().openInputStream(Uri.parse(docUri))) {
            if (in == null) {
                ultimoErro = "o Android não abriu o arquivo";
                return null;
            }
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] buf = new byte[64 * 1024];
            int n;
            while ((n = in.read(buf)) > 0) {
                if (out.size() + n > Math.min(limite, MAX_BYTES)) {
                    ultimoErro = "arquivo grande demais";
                    return null;
                }
                out.write(buf, 0, n);
            }
            return out.toByteArray();
        } catch (Exception e) {
            ultimoErro = "não consegui ler o arquivo: " + e.getMessage();
            return null;
        }
    }

    /** Cria documento na pasta (parentDocId) e devolve a URI. */
    public String criarDocumento(String treeUri, String parentDocId,
                                  String mime, String nome) {
        ultimoErro = "";
        try {
            Uri pai = DocumentsContract.buildDocumentUriUsingTree(
                    Uri.parse(treeUri), parentDocId);
            Uri novo = DocumentsContract.createDocument(
                    getContentResolver(), pai, mime, nome);
            if (novo == null) {
                ultimoErro = "o Android não criou o arquivo " + nome;
                return "ERRO: " + ultimoErro;
            }
            return novo.toString();
        } catch (Exception e) {
            ultimoErro = "não consegui criar " + nome + ": " + e.getMessage();
            return "ERRO: " + ultimoErro;
        }
    }

    /** Escreve (trunca e grava) um documento existente. */
    public boolean escreverDocumento(String docUri, byte[] dados) {
        ultimoErro = "";
        try (OutputStream out = getContentResolver()
                .openOutputStream(Uri.parse(docUri), "wt")) {
            if (out == null) {
                ultimoErro = "o Android não abriu o arquivo pra escrita";
                return false;
            }
            out.write(dados);
            out.flush();
            return true;
        } catch (Exception e) {
            ultimoErro = "não consegui gravar o arquivo: " + e.getMessage();
            return false;
        }
    }

    /** Renomeia documento; devolve a nova URI. */
    public String renomearDocumento(String docUri, String novoNome) {
        ultimoErro = "";
        try {
            Uri novo = DocumentsContract.renameDocument(
                    getContentResolver(), Uri.parse(docUri), novoNome);
            if (novo == null) {
                ultimoErro = "o Android não renomeou pra " + novoNome;
                return "ERRO: " + ultimoErro;
            }
            return novo.toString();
        } catch (Exception e) {
            ultimoErro = "não consegui renomear: " + e.getMessage();
            return "ERRO: " + ultimoErro;
        }
    }

    public boolean apagarDocumento(String docUri) {
        ultimoErro = "";
        try {
            return DocumentsContract.deleteDocument(
                    getContentResolver(), Uri.parse(docUri));
        } catch (Exception e) {
            ultimoErro = "não consegui apagar: " + e.getMessage();
            return false;
        }
    }
}
