use capixaba_emu::{cheats, Kind};
use std::path::Path;

pub(crate) fn buscar(rom: &[u8], kind: Kind, path: &Path) -> Vec<cheats::CheatEntry> {
    const INDEX: &str = include_str!("../../cheats/indice.txt");
    const FILES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/banco.rs"));
    for key in cheats::rom_keys(rom, kind, path) {
        for line in INDEX.lines() {
            let Some((k, file)) = line.split_once('\t') else {
                continue;
            };
            if k.trim().eq_ignore_ascii_case(&key) {
                if let Ok(i) = FILES.binary_search_by_key(&file.trim(), |item| item.0) {
                    return cheats::parse_bank_file(FILES[i].1, kind);
                }
            }
        }
    }
    Vec::new()
}
