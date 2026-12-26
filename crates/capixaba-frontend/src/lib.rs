//! Lógica de frontend compartilhada entre o RetroNox do R36S
//! (SDL, crate `retronox-r36s`) e o RetroNox Android/desktop
//! (eframe, repo `retronox`): ROMs compactadas, capas, cor,
//! cheats e escrita atômica de saves/configs.
//!
//! Não emula nada e não desenha tela: depende só do core
//! `capixaba-emu` (tipos como `Kind`) e da std.
#![allow(clippy::manual_is_multiple_of)]
#![allow(clippy::manual_div_ceil)]
#![allow(clippy::chunks_exact_to_as_chunks)]
#![allow(clippy::needless_range_loop)]
#![allow(clippy::too_many_arguments)]

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub mod archive;
/// Capas (catálogo No-Intro + download).
pub mod cheats;
/// Correção de cor/filtro LCD/ghosting/upscale 2x.
pub mod color;
pub mod covers;
pub(crate) mod lzma;

/// Escrita atômica (temporário + rename + sync), compartilhada
/// entre o frontend SDL e os módulos públicos (cheats).
/// Rename que substitui o destino. No Unix é o rename comum; no
/// Windows `fs::rename` falha se o destino existe, então usa
/// MoveFileExW com REPLACE_EXISTING (atômico no mesmo volume).
pub fn rename_replace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        extern "system" {
            fn MoveFileExW(existing: *const u16, new_name: *const u16, flags: u32) -> i32;
        }
        let wide = |p: &Path| -> Vec<u16> {
            p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
        };
        // MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
        let ok = unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), 0x1 | 0x8) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(name);
    // Temporário velho do mesmo pid (queda de energia/sessão
    // anterior) não pode bloquear a gravação pra sempre.
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&tmp) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            fs::remove_file(&tmp)?;
            OpenOptions::new().write(true).create_new(true).open(&tmp)?
        }
        Err(e) => return Err(e),
    };
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        rename_replace(&tmp, path)?;
        // Sincroniza o diretório pra rename sobreviver a queda de
        // energia (exFAT do R36S); onde não der, é best-effort.
        if let Some(dir) = path.parent() {
            if let Ok(dir) = fs::File::open(dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

