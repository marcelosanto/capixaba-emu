//! Banco de cheats (task 70): formato interno leve, um arquivo por
//! jogo + `indice.txt`, carregado só o arquivo do jogo aberto.
//!
//! Layout da pasta `cheats/` (ao lado do executável, da ROM, no cwd
//! ou em `$CAPIXABA_CHEATS_DIR`):
//! ```text
//! cheats/indice.txt        chave<TAB>arquivo (um por linha)
//! cheats/gba/AXVE.txt      nome<TAB>codigo1+codigo2
//! ```
//! Chaves de casamento, nesta ordem: código do cartucho GBA
//! (`gba:AXVE`), título+checksum GB/GBC (`gb:POKEMON RED:XX`),
//! CRC32 da ROM (`crc:1a2b3c4d`) e nome do arquivo sem extensão
//! (`nome:meu jogo`) como último recurso. O conversor
//! `scripts/converter-cheats.py` gera esse layout a partir dos
//! `.cht` do libretro-database (CC BY-SA 4.0; ver cheats/README.md).
//!
//! Só entram códigos que o motor atual executa: escrita direta e
//! CodeBreaker simples no GBA, GameShark `01VVLLHH` em WRAM no
//! GB/GBC. Criptografados/condicionais ficam pra task 71 — a
//! validação final é do próprio core (`configure_cheats`).

use crate::Kind;
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug)]
pub struct CheatEntry {
    pub name: String,
    pub codes: Vec<String>,
    pub on: bool,
    /// true = veio do `.cheats` manual ao lado da ROM (sobrescreve
    /// o banco: nome igual no manual descarta o do banco).
    pub manual: bool,
}

/// Normaliza um código solto pro formato que o core aceita.
/// GBA: 16 hex -> `XXXXXXXX YYYYYYYY`, 12 hex -> `XXXXXXXX YYYY`
/// (com ou sem espaço). GB/GBC: 8 hex GameShark. Game Genie
/// (`XXX-XXX-XXX`, patch de ROM) e o resto retornam None.
pub fn normalize_code(raw: &str, kind: Kind) -> Option<String> {
    let hex: String = raw
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_ascii_uppercase();
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    match kind {
        Kind::Gba => match hex.len() {
            16 => Some(format!("{} {}", &hex[..8], &hex[8..])),
            12 => Some(format!("{} {}", &hex[..8], &hex[8..])),
            _ => None,
        },
        _ => (hex.len() == 8).then_some(hex),
    }
}

/// Converte o texto de um `.cht` do libretro em entradas internas.
/// Formato: `cheatN_desc = "nome"`, `cheatN_code = "cod1+cod2"`.
/// Entrada com qualquer código não suportado é descartada inteira
/// (meio cheat é pior que nenhum).
pub fn parse_cht(text: &str, kind: Kind) -> Vec<CheatEntry> {
    let mut descs: Vec<(usize, String)> = Vec::new();
    let mut codes: Vec<(usize, String)> = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("cheat") else { continue };
        let Some((num, rest)) = rest.split_once('_') else { continue };
        let Ok(n) = num.parse::<usize>() else { continue };
        let Some((key, value)) = rest.split_once('=') else { continue };
        let value = value.trim().trim_matches('"').trim().to_owned();
        match key.trim() {
            "desc" => descs.push((n, value)),
            "code" => codes.push((n, value)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for (n, code_text) in codes {
        let name = descs
            .iter()
            .find(|(d, _)| *d == n)
            .map(|(_, d)| d.clone())
            .unwrap_or_else(|| format!("Cheat {}", n + 1));
        let parts: Vec<Option<String>> = code_text
            .split(['+', ';'])
            .map(|c| normalize_code(c.trim(), kind))
            .collect();
        if parts.is_empty() || parts.iter().any(Option::is_none) {
            continue;
        }
        out.push(CheatEntry {
            name,
            codes: parts.into_iter().flatten().collect(),
            on: false,
            manual: false,
        });
    }
    out
}

/// Formato interno do banco: `nome<TAB>cod1+cod2` por linha.
pub fn parse_bank_file(text: &str, kind: Kind) -> Vec<CheatEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, code_text)) = line.split_once('\t') else { continue };
        let parts: Vec<Option<String>> = code_text
            .split('+')
            .map(|c| normalize_code(c.trim(), kind))
            .collect();
        if parts.is_empty() || parts.iter().any(Option::is_none) {
            continue;
        }
        out.push(CheatEntry {
            name: name.trim().to_owned(),
            codes: parts.into_iter().flatten().collect(),
            on: false,
            manual: false,
        });
    }
    out
}

/// Chaves de casamento da ROM, da mais forte pra mais fraca.
pub fn rom_keys(rom: &[u8], kind: Kind, rom_path: &Path) -> Vec<String> {
    let mut keys = Vec::new();
    match kind {
        Kind::Gba => {
            if rom.len() >= 0xB0 {
                let code: String = rom[0xAC..0xB0]
                    .iter()
                    .map(|&b| b as char)
                    .collect::<String>()
                    .trim()
                    .to_ascii_uppercase();
                if code.len() == 4 && code.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    keys.push(format!("gba:{code}"));
                }
            }
        }
        _ => {
            if rom.len() >= 0x14E {
                let title: String = rom[0x134..0x144]
                    .iter()
                    .take_while(|&&b| b != 0)
                    .map(|&b| b as char)
                    .collect::<String>()
                    .trim()
                    .to_ascii_uppercase();
                if !title.is_empty() {
                    keys.push(format!("gb:{title}:{:02X}", rom[0x14D]));
                }
            }
        }
    }
    keys.push(format!("crc:{:08x}", crate::archive::crc32(rom)));
    if let Some(stem) = rom_path.file_stem() {
        let stem = stem.to_string_lossy().trim().to_ascii_lowercase();
        // ROM compactada: "jogo.gba.7z" -> stem "jogo.gba"; tira a
        // extensão interna também pra casar com o nome do .cht.
        let stem = stem
            .strip_suffix(".gba")
            .or_else(|| stem.strip_suffix(".gbc"))
            .or_else(|| stem.strip_suffix(".gb"))
            .unwrap_or(&stem)
            .to_owned();
        if !stem.is_empty() {
            keys.push(format!("nome:{stem}"));
        }
    }
    keys
}

/// Pastas candidatas do banco, nesta ordem.
pub fn bank_dirs(rom_path: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("CAPIXABA_CHEATS_DIR") {
        dirs.push(PathBuf::from(dir));
    }
    // Android: banco extraído dos assets pra memória interna.
    if let Some(dir) = std::env::var_os("CAPIXABA_CONFIG_DIR") {
        dirs.push(PathBuf::from(dir).join("cheats"));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            dirs.push(dir.join("cheats"));
            // AppImage/instalado: usr/bin -> usr/share/capixaba-emu/cheats
            dirs.push(dir.join("../share/capixaba-emu/cheats"));
        }
    }
    if let Some(dir) = rom_path.parent() {
        dirs.push(dir.join("cheats"));
    }
    dirs.push(PathBuf::from("cheats"));
    dirs.dedup();
    dirs
}

/// Procura o jogo no índice e carrega só o arquivo dele.
/// Devolve vazio se não houver banco ou o jogo não estiver nele.
pub fn load_bank(rom: &[u8], kind: Kind, rom_path: &Path) -> Vec<CheatEntry> {
    load_bank_from(&bank_dirs(rom_path), rom, kind, rom_path)
}

pub fn load_bank_from(
    dirs: &[PathBuf],
    rom: &[u8],
    kind: Kind,
    rom_path: &Path,
) -> Vec<CheatEntry> {
    let keys = rom_keys(rom, kind, rom_path);
    for dir in dirs {
        let Ok(index) = std::fs::read_to_string(dir.join("indice.txt")) else {
            continue;
        };
        // Índice é texto leve (uma linha por jogo); só o arquivo do
        // jogo casado é lido — nada de carregar o banco inteiro.
        let mut found: Option<PathBuf> = None;
        for key in &keys {
            for line in index.lines() {
                let Some((k, file)) = line.split_once('\t') else { continue };
                if k.trim().eq_ignore_ascii_case(key) {
                    found = Some(dir.join(file.trim()));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        if let Some(path) = found {
            if let Ok(text) = std::fs::read_to_string(&path) {
                // Índice pode apontar pro formato interno ou pra
                // um .cht do libretro direto (conversão na carga).
                return if path.extension().is_some_and(|e| e == "cht") {
                    parse_cht(&text, kind)
                } else {
                    parse_bank_file(&text, kind)
                };
            }
        }
    }
    Vec::new()
}

/// Arquivo de persistência dos cheats ligados, por jogo:
/// `<rom>.cheats-on`, um nome por linha.
pub fn enabled_path(rom_path: &Path) -> PathBuf {
    rom_path.with_extension("cheats-on")
}

pub fn load_enabled(rom_path: &Path) -> Vec<String> {
    std::fs::read_to_string(enabled_path(rom_path))
        .map(|text| {
            text.lines()
                .map(|l| l.trim().to_owned())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

pub fn save_enabled(rom_path: &Path, cheats: &[CheatEntry]) -> std::io::Result<()> {
    let names: Vec<&str> = cheats
        .iter()
        .filter(|c| c.on)
        .map(|c| c.name.as_str())
        .collect();
    let path = enabled_path(rom_path);
    if names.is_empty() {
        return match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
    }
    super::storage::write_atomic(&path, names.join("\n").as_bytes())
}
