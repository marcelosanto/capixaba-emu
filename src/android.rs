//! Entrada Android (task 89): a SDLActivity oficial carrega
//! libSDL2.so + libmain.so (este crate como cdylib) e chama
//! SDL_main. Reaproveita core, menu, navegador e touch.
//!
//! Pastas: config/biblioteca/cheats na memória interna do app
//! (SDL_AndroidGetInternalStoragePath); ROMs/saves na pasta
//! externa do app (`Android/data/<pkg>/files/roms`, visível por
//! USB/gerenciador de arquivos), pra onde a casca Java copia o
//! conteúdo da pasta concedida via SAF e devolve os saves.

use crate::frontend::{play_without_rom, PlayOptions};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;

extern "C" {
    fn SDL_AndroidGetInternalStoragePath() -> *const c_char;
    fn SDL_AndroidGetExternalStoragePath() -> *const c_char;
}

fn storage_path(f: unsafe extern "C" fn() -> *const c_char) -> Option<PathBuf> {
    let p = unsafe { f() };
    if p.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    (!s.is_empty()).then(|| PathBuf::from(s))
}

/// Ponto de entrada chamado pela SDLActivity (libmain.so).
#[no_mangle]
pub extern "C" fn SDL_main(_argc: c_int, _argv: *mut *mut c_char) -> c_int {
    let internal = storage_path(SDL_AndroidGetInternalStoragePath);
    let roms = storage_path(SDL_AndroidGetExternalStoragePath)
        .map(|p| p.join("roms"))
        .or_else(|| internal.as_ref().map(|p| p.join("roms")));
    if let Some(dir) = &roms {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Some(dir) = &internal {
        // Banco de cheats extraído dos assets pela casca Java.
        std::env::set_var("CAPIXABA_CONFIG_DIR", dir);
    }
    // Skins touch (task 92): pasta externa visível por USB
    // (Android/data/<pkg>/files/skins); PNGs também chegam pela
    // subpasta skins da pasta de ROMs concedida via SAF.
    if let Some(skins) = storage_path(SDL_AndroidGetExternalStoragePath)
        .map(|p| p.join("skins"))
        .or_else(|| internal.as_ref().map(|p| p.join("skins")))
    {
        let _ = std::fs::create_dir_all(&skins);
        std::env::set_var("CAPIXABA_SKINS_DIR", skins);
    }
    // Capas HTTPS (espelho GitHub) via CoverHttps.java/JNI:
    // resolver a classe aqui, na thread criada pela Java, onde
    // o classloader é o do app (na thread de download não é).
    crate::frontend::init_android_cover_https();
    let opts = PlayOptions {
        fullscreen: true,
        config_dir: internal,
        start_dir: roms,
        ..PlayOptions::default()
    };
    match play_without_rom(opts) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("capixaba-emu: {e}");
            1
        }
    }
}
