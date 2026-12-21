// O APK não tem diretório portátil. Inclua os cheats sem extrair milhares
// de arquivos durante a inicialização e sem depender de permissões do SAF.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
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
