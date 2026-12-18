package com.capixabaapps.capixabaemu;

import org.libsdl.app.SDLActivity;

/**
 * SDLActivity oficial: carrega libSDL2.so + libmain.so (Rust)
 * e chama SDL_main. Ao pausar, devolve os saves pra pasta SAF
 * concedida (o Rust já grava o .sav ao entrar em background).
 */
public class MainActivity extends SDLActivity {
    @Override
    protected String[] getLibraries() {
        return new String[]{"SDL2", "main"};
    }

    @Override
    protected void onPause() {
        super.onPause();
        new Thread(() -> SafSync.exportSaves(this)).start();
    }
}
