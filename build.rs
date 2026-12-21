//! Linka SDL2 mesmo sem pacote -dev (só a lib de runtime .so.0),
//! que é o caso do Arch-R e desta VM.
use std::path::Path;

fn main() {
    // Só o frontend SDL precisa linkar SDL2; quem consome só o
    // core (ex.: frontend eframe) compila sem a lib.
    if std::env::var_os("CARGO_FEATURE_FRONTEND").is_none() {
        return;
    }
    // Cross-compile (ex.: x86_64 -> aarch64 R36S): não usar SDL2 do host.
    // Aponte SDL2_STUB_DIR para um stub aarch64 libSDL2-2.0.so.0 (só para
    // linkar); em runtime vale a SDL2 do aparelho.
    let target = std::env::var("TARGET").unwrap_or_default();
    let host = std::env::var("HOST").unwrap_or_default();
    // Windows (task 90): linka SDL2.dll via import lib do pacote
    // devel oficial (mingw ou VC). Aponte SDL2_LIB_DIR (ou
    // SDL2_STUB_DIR) pra pasta com libSDL2.dll.a/SDL2.lib;
    // scripts/build-windows.sh e o CI fazem isso. Em runtime a
    // SDL2.dll vai ao lado do executável (zip portátil).
    // Android (task 89): linka libSDL2.so do build NDK da SDL2.
    // scripts/build-android.sh aponta SDL2_LIB_DIR pra pasta da
    // .so aarch64; em runtime ela vai dentro do APK.
    if target.contains("android") {
        for var in ["SDL2_LIB_DIR", "SDL2_STUB_DIR"] {
            if let Ok(dir) = std::env::var(var) {
                println!("cargo:rustc-link-search=native={dir}");
            }
            println!("cargo:rerun-if-env-changed={var}");
        }
        println!("cargo:rustc-link-lib=dylib=SDL2");
        return;
    }
    if target.contains("windows") {
        for var in ["SDL2_LIB_DIR", "SDL2_STUB_DIR"] {
            if let Ok(dir) = std::env::var(var) {
                println!("cargo:rustc-link-search=native={dir}");
            }
            println!("cargo:rerun-if-env-changed={var}");
        }
        println!("cargo:rustc-link-lib=dylib=SDL2");
        return;
    }
    if target != host {
        if let Ok(dir) = std::env::var("SDL2_STUB_DIR") {
            println!("cargo:rustc-link-search=native={dir}");
        }
        println!("cargo:rustc-link-lib=dylib:+verbatim=libSDL2-2.0.so.0");
        println!("cargo:rerun-if-env-changed=SDL2_STUB_DIR");
        return;
    }
    let dirs = [
        "/usr/lib",
        "/usr/lib64",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/lib",
        "/lib/x86_64-linux-gnu",
        "/lib/aarch64-linux-gnu",
    ];
    for dir in dirs {
        if Path::new(dir).join("libSDL2.so").exists() {
            println!("cargo:rustc-link-search=native={dir}");
            println!("cargo:rustc-link-lib=dylib=SDL2");
            return;
        }
    }
    for dir in dirs {
        if Path::new(dir).join("libSDL2-2.0.so.0").exists() {
            println!("cargo:rustc-link-search=native={dir}");
            println!("cargo:rustc-link-lib=dylib:+verbatim=libSDL2-2.0.so.0");
            return;
        }
    }
    // Último recurso: deixa o linker procurar no caminho padrão
    println!("cargo:rustc-link-lib=dylib=SDL2");
}
