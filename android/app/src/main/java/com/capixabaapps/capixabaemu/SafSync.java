package com.capixabaapps.capixabaemu;

import android.content.Context;
import android.content.SharedPreferences;
import android.net.Uri;
import android.provider.DocumentsContract;
import android.util.Log;

import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.util.Locale;

/**
 * Ponte SAF (task 89): o usuário concede uma pasta de ROMs uma
 * vez; copiamos ROMs/saves pra pasta externa do app
 * (Android/data/.../files/roms), onde o navegador Rust lê como
 * filesystem comum, e devolvemos saves/estados pra pasta
 * concedida ao pausar. Assim o save continua portável e a
 * importação .srm do RetroArch funciona igual ao desktop.
 */
final class SafSync {
    private static final String TAG = "capixaba-emu";
    private static final String PREFS = "saf";
    private static final String KEY_TREE = "tree_uri";

    private SafSync() {}

    static File romsDir(Context ctx) {
        File base = ctx.getExternalFilesDir(null);
        if (base == null) base = ctx.getFilesDir();
        File dir = new File(base, "roms");
        //noinspection ResultOfMethodCallIgnored
        dir.mkdirs();
        return dir;
    }

    static boolean hasRoms(Context ctx) {
        File[] files = romsDir(ctx).listFiles();
        if (files == null) return false;
        for (File f : files) if (isRom(f.getName())) return true;
        return false;
    }

    static void saveTree(Context ctx, Uri tree) {
        prefs(ctx).edit().putString(KEY_TREE, tree.toString()).apply();
    }

    static Uri savedTree(Context ctx) {
        String s = prefs(ctx).getString(KEY_TREE, null);
        return s == null ? null : Uri.parse(s);
    }

    private static SharedPreferences prefs(Context ctx) {
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    static boolean isRom(String name) {
        String n = name.toLowerCase(Locale.ROOT);
        return n.endsWith(".gb") || n.endsWith(".gbc") || n.endsWith(".gba")
                || n.endsWith(".zip") || n.endsWith(".7z");
    }

    /** PNG de skin touch (task 92): dentro de skins/ (e skins/<sistema>/). */
    private static boolean isSkinPng(String name, File destDir) {
        String n = name.toLowerCase(Locale.ROOT);
        if (!n.endsWith(".png")) return false;
        String parent = destDir.getName().toLowerCase(Locale.ROOT);
        String grand = destDir.getParentFile() == null ? ""
                : destDir.getParentFile().getName().toLowerCase(Locale.ROOT);
        return parent.equals("skins") || grand.equals("skins");
    }

    private static boolean isSaveSidecar(String name) {
        String n = name.toLowerCase(Locale.ROOT);
        return n.endsWith(".sav") || n.endsWith(".srm") || n.endsWith(".cfg")
                || n.endsWith(".cheats") || n.endsWith(".cheats-on")
                || n.contains(".state");
    }

    /** Copia ROMs + saves da pasta concedida (raiz e 1 nível). */
    static int importFromTree(Context ctx, Uri tree) {
        int copied = 0;
        try {
            String rootId = DocumentsContract.getTreeDocumentId(tree);
            copied += importChildren(ctx, tree, rootId, romsDir(ctx), 0);
        } catch (Exception e) {
            Log.w(TAG, "import SAF falhou", e);
        }
        return copied;
    }

    private static int importChildren(Context ctx, Uri tree, String parentId,
                                      File destDir, int depth) {
        int copied = 0;
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId);
        try (android.database.Cursor c = ctx.getContentResolver().query(children,
                new String[]{DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                        DocumentsContract.Document.COLUMN_DISPLAY_NAME,
                        DocumentsContract.Document.COLUMN_MIME_TYPE},
                null, null, null)) {
            if (c == null) return 0;
            while (c.moveToNext()) {
                String id = c.getString(0);
                String name = c.getString(1);
                String mime = c.getString(2);
                if (name == null) continue;
                if (DocumentsContract.Document.MIME_TYPE_DIR.equals(mime)) {
                    // skins/<sistema>/ precisa de um nível a mais.
                    boolean skinTree = name.equalsIgnoreCase("skins")
                            || destDir.getName().equalsIgnoreCase("skins");
                    if (depth < 1 || (skinTree && depth < 2)) {
                        File sub = new File(destDir, name);
                        //noinspection ResultOfMethodCallIgnored
                        sub.mkdirs();
                        copied += importChildren(ctx, tree, id, sub, depth + 1);
                    }
                } else if (isRom(name) || isSaveSidecar(name) || isSkinPng(name, destDir)) {
                    File dest = new File(destDir, name);
                    // Save local mais novo não é sobrescrito na importação.
                    if (dest.exists() && isSaveSidecar(name)) continue;
                    Uri doc = DocumentsContract.buildDocumentUriUsingTree(tree, id);
                    if (copy(ctx, doc, dest)) copied++;
                }
            }
        } catch (Exception e) {
            Log.w(TAG, "listar SAF falhou", e);
        }
        return copied;
    }

    private static boolean copy(Context ctx, Uri src, File dest) {
        try (InputStream in = ctx.getContentResolver().openInputStream(src);
             OutputStream out = new java.io.FileOutputStream(dest)) {
            if (in == null) return false;
            byte[] buf = new byte[64 * 1024];
            int n;
            while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
            return true;
        } catch (IOException e) {
            Log.w(TAG, "copiar " + dest.getName() + " falhou", e);
            return false;
        }
    }

    /** Devolve saves/estados/config pra pasta concedida. */
    static void exportSaves(Context ctx) {
        Uri tree = savedTree(ctx);
        if (tree == null) return;
        try {
            String rootId = DocumentsContract.getTreeDocumentId(tree);
            exportDir(ctx, tree, rootId, romsDir(ctx));
        } catch (Exception e) {
            Log.w(TAG, "export SAF falhou", e);
        }
    }

    private static void exportDir(Context ctx, Uri tree, String parentId, File dir) {
        File[] files = dir.listFiles();
        if (files == null) return;
        for (File f : files) {
            if (f.isDirectory()) continue; // saves da raiz; subpastas depois
            if (!isSaveSidecar(f.getName())) continue;
            try {
                String existing = findChild(ctx, tree, parentId, f.getName());
                Uri doc;
                if (existing != null) {
                    doc = DocumentsContract.buildDocumentUriUsingTree(tree, existing);
                } else {
                    Uri parent = DocumentsContract.buildDocumentUriUsingTree(tree, parentId);
                    doc = DocumentsContract.createDocument(ctx.getContentResolver(),
                            parent, "application/octet-stream", f.getName());
                }
                if (doc == null) continue;
                try (InputStream in = new FileInputStream(f);
                     OutputStream out = ctx.getContentResolver()
                             .openOutputStream(doc, "wt")) {
                    if (out == null) continue;
                    byte[] buf = new byte[64 * 1024];
                    int n;
                    while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
                }
            } catch (Exception e) {
                Log.w(TAG, "exportar " + f.getName() + " falhou", e);
            }
        }
    }

    private static String findChild(Context ctx, Uri tree, String parentId, String name) {
        Uri children = DocumentsContract.buildChildDocumentsUriUsingTree(tree, parentId);
        try (android.database.Cursor c = ctx.getContentResolver().query(children,
                new String[]{DocumentsContract.Document.COLUMN_DOCUMENT_ID,
                        DocumentsContract.Document.COLUMN_DISPLAY_NAME},
                null, null, null)) {
            if (c == null) return null;
            while (c.moveToNext()) {
                if (name.equals(c.getString(1))) return c.getString(0);
            }
        } catch (Exception ignored) {
        }
        return null;
    }

    /** Extrai o banco de cheats dos assets pra memória interna. */
    static void extractCheats(Context ctx) {
        File dest = new File(ctx.getFilesDir(), "cheats");
        if (new File(dest, "indice.txt").exists()) return;
        try {
            extractAssetDir(ctx, "cheats", dest);
        } catch (IOException e) {
            Log.w(TAG, "extrair cheats falhou (segue sem banco)", e);
        }
    }

    private static void extractAssetDir(Context ctx, String asset, File dest)
            throws IOException {
        String[] children = ctx.getAssets().list(asset);
        if (children == null || children.length == 0) {
            // Arquivo folha.
            File parent = dest.getParentFile();
            if (parent != null) //noinspection ResultOfMethodCallIgnored
                parent.mkdirs();
            try (InputStream in = ctx.getAssets().open(asset);
                 OutputStream out = new java.io.FileOutputStream(dest)) {
                byte[] buf = new byte[64 * 1024];
                int n;
                while ((n = in.read(buf)) > 0) out.write(buf, 0, n);
            }
            return;
        }
        //noinspection ResultOfMethodCallIgnored
        dest.mkdirs();
        for (String child : children) {
            extractAssetDir(ctx, asset + "/" + child, new File(dest, child));
        }
    }
}
