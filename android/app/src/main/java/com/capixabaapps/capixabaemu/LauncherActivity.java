package com.capixabaapps.capixabaemu;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.widget.TextView;

/**
 * Entrada do app: extrai o banco de cheats, pede a pasta de
 * ROMs via SAF na primeira vez (sem ROMs locais) e abre a
 * SDLActivity. Recusar o seletor abre mesmo assim — dá pra
 * copiar ROMs por USB pra Android/data/.../files/roms.
 */
public class LauncherActivity extends Activity {
    private static final int REQ_TREE = 89;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        TextView label = new TextView(this);
        label.setText("Capixaba Emu\n\nEscolha a pasta onde estão suas ROMs "
                + "(GB/GBC/GBA). Os saves ficam ao lado das ROMs.");
        label.setTextSize(18);
        label.setPadding(48, 48, 48, 48);
        setContentView(label);

        new Thread(() -> {
            SafSync.extractCheats(this);
            Uri tree = SafSync.savedTree(this);
            if (tree != null) {
                SafSync.importFromTree(this, tree);
            }
            runOnUiThread(() -> {
                if (SafSync.hasRoms(this)) {
                    openEmulator();
                } else {
                    Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE);
                    intent.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION
                            | Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                            | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION);
                    startActivityForResult(intent, REQ_TREE);
                }
            });
        }).start();
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode != REQ_TREE) return;
        Uri tree = (resultCode == RESULT_OK && data != null) ? data.getData() : null;
        if (tree == null) {
            openEmulator();
            return;
        }
        try {
            getContentResolver().takePersistableUriPermission(tree,
                    Intent.FLAG_GRANT_READ_URI_PERMISSION
                            | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
        } catch (SecurityException ignored) {
        }
        SafSync.saveTree(this, tree);
        new Thread(() -> {
            SafSync.importFromTree(this, tree);
            runOnUiThread(this::openEmulator);
        }).start();
    }

    private void openEmulator() {
        startActivity(new Intent(this, MainActivity.class));
        finish();
    }
}
