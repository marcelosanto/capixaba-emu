// O APK não tem diretório portátil. Inclua os cheats sem extrair milhares
// de arquivos durante a inicialização e sem depender de permissões do SAF.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_icon();
    }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("android") {
        return;
    }
    println!("cargo:rerun-if-changed=../cheats");
    let root = PathBuf::from("../cheats");
    let mut rows = String::from("&[\n");
    let mut files = std::collections::BTreeSet::new();
    for line in fs::read_to_string(root.join("indice.txt"))
        .expect("índice de cheats")
        .lines()
    {
        if let Some((_, file)) = line.split_once('\t') {
            files.insert(file.trim().to_owned());
        }
    }
    for file in files {
        let path = std::path::Path::new(&file);
        assert!(path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_))));
        let text =
            fs::read_to_string(root.join(&file)).expect("rode sh scripts/gerar-banco-cheats.sh");
        rows.push_str(&format!("({file:?}, {text:?}),\n"));
    }
    rows.push(']');
    fs::write(
        PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("banco.rs"),
        rows,
    )
    .unwrap();
}

// O ícone do executável é independente do ícone da janela do eframe.
fn windows_icon() {
    use std::process::Command;
    println!("cargo:rerun-if-changed=../packaging/retronox.ico");
    println!("cargo:rerun-if-changed=../packaging/retronox.rc");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let msvc = env::var("CARGO_CFG_TARGET_ENV").unwrap() == "msvc";
    let file = out.join(if msvc { "retronox.res" } else { "retronox.o" });
    let mut cmd = if msvc {
        let mut cmd = Command::new("llvm-rc");
        cmd.arg("/fo").arg(&file).arg("retronox.rc");
        cmd
    } else {
        let mut cmd = Command::new("x86_64-w64-mingw32-windres");
        cmd.args(["-i", "retronox.rc", "-O", "coff", "-o"])
            .arg(&file);
        cmd
    };
    let status = cmd
        .current_dir("../packaging")
        .status()
        .expect("compilador de recursos do Windows");
    assert!(status.success(), "falha ao incorporar o ícone Eclipse");
    println!(
        "cargo:rustc-link-arg-bin=capixaba-eframe-teste={}",
        file.display()
    );
}
