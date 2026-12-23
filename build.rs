//! Linka SDL2 mesmo sem pacote -dev (só a lib de runtime .so.0),
//! que é o caso do Arch-R e desta VM.
use std::path::Path;

fn main() {
    println!("cargo:rustc-check-cfg=cfg(r36s_sdl)");
    let target = std::env::var("TARGET").unwrap();
    if target != "aarch64-unknown-linux-gnu" || std::env::var_os("CARGO_FEATURE_R36S").is_none() {
        return;
    }
    println!("cargo:rustc-cfg=r36s_sdl");
    let host = std::env::var("HOST").unwrap();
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
        "/usr/lib/aarch64-linux-gnu",
        "/lib",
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
