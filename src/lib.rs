//! Capixaba Emu — core GB/GBC/GBA em Rust puro, sem dependências.
//!
//! Meta: emulador standalone pro R36S no Arch-R (SDL2/Wayland no frontend),
//! com menu grande em PT-BR, sem passar pelo RetroArch.
//! Este crate é só o core + CLI headless; o frontend gráfico vem depois,
//! consumindo `framebuffer()` (RGB888) e `set_input()`.

// Lints que pedem APIs novas (is_multiple_of/div_ceil/as_chunks)
// ficam liberados pra não subir o Rust mínimo do projeto; loops
// por índice em registradores/FIFO são o formato natural aqui.
#![allow(clippy::manual_is_multiple_of)]
#![allow(clippy::manual_div_ceil)]
#![allow(clippy::chunks_exact_to_as_chunks)]
#![allow(clippy::needless_range_loop)]
#![allow(clippy::too_many_arguments)]

/// Versão exibida pelo emulador.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION_MAJOR"), ".", env!("CARGO_PKG_VERSION_MINOR"), ".",
    env!("CARGO_PKG_VERSION_PATCH"), env!("CARGO_PKG_VERSION_PRE"));

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub mod archive;
/// Capas (catálogo No-Intro + download), compartilhado entre
/// frontend SDL e eframe; fica em frontend/covers.rs por
/// história, mas não depende de SDL.
#[path = "frontend/covers.rs"]
pub mod covers;
/// Correção de cor/filtro LCD/ghosting/upscale 2x, compartilhado
/// entre frontend SDL e eframe (não depende de SDL).
#[path = "frontend/color.rs"]
pub mod color;
/// Banco de cheats/.cht, compartilhado entre SDL e eframe.
#[path = "frontend/cheats.rs"]
pub mod cheats;
pub(crate) mod lzma;
pub mod apu;
pub mod font;
#[cfg(feature = "frontend")]
pub mod frontend;
#[cfg(all(target_os = "android", feature = "frontend"))]
pub mod android;
pub mod gb;
pub mod gba;

/// Deslocamento do fuso horário local do sistema em segundos (task 37).
/// Usa localtime_r da libc (respeita TZ e /etc/localtime, inclusive
/// horário de verão); sem libc utilizável, cai para UTC-3.
pub fn local_offset_secs() -> i64 {
    #[cfg(windows)]
    {
        // MSVCRT/mingw sem localtime_r/gmtoff: GetTimeZoneInformation
        // do kernel32 (vale pra MSVC e mingw).
        #[repr(C)]
        struct SystemTime {
            year: u16, month: u16, day_of_week: u16, day: u16,
            hour: u16, minute: u16, second: u16, millis: u16,
        }
        #[repr(C)]
        struct TimeZoneInformation {
            bias: i32,
            standard_name: [u16; 32],
            standard_date: SystemTime,
            standard_bias: i32,
            daylight_name: [u16; 32],
            daylight_date: SystemTime,
            daylight_bias: i32,
        }
        extern "system" {
            fn GetTimeZoneInformation(info: *mut TimeZoneInformation) -> u32;
        }
        let mut info = TimeZoneInformation {
            bias: 0,
            standard_name: [0; 32],
            standard_date: SystemTime { year:0,month:0,day_of_week:0,day:0,hour:0,minute:0,second:0,millis:0 },
            standard_bias: 0,
            daylight_name: [0; 32],
            daylight_date: SystemTime { year:0,month:0,day_of_week:0,day:0,hour:0,minute:0,second:0,millis:0 },
            daylight_bias: 0,
        };
        // 0 desconhecido, 1 horário padrão, 2 horário de verão.
        let kind = unsafe { GetTimeZoneInformation(&mut info) };
        if kind <= 2 {
            let extra = if kind == 2 { info.daylight_bias } else { info.standard_bias };
            let offset = -i64::from(info.bias + extra) * 60;
            if (-12 * 3600..=14 * 3600).contains(&offset) {
                return offset;
            }
        }
        -3 * 3600
    }
    #[cfg(not(windows))]
    {
    #[repr(C)]
    struct Tm {
        sec: i32, min: i32, hour: i32, mday: i32, mon: i32, year: i32,
        wday: i32, yday: i32, isdst: i32,
        gmtoff: i64,
        zone: *const u8,
    }
    extern "C" { fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm; }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let mut tm = Tm { sec:0,min:0,hour:0,mday:0,mon:0,year:0,wday:0,yday:0,isdst:0,gmtoff:0,zone:std::ptr::null() };
    let ok = unsafe { !localtime_r(&now, &mut tm).is_null() };
    if ok && (-12*3600..=14*3600).contains(&tm.gmtoff) { tm.gmtoff } else { -3*3600 }
    }
}

/// Botões compartilhados entre GB/GBC/GBA (L/R só existem no GBA).
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Input {
    pub a: bool,
    pub b: bool,
    pub select: bool,
    pub start: bool,
    pub right: bool,
    pub left: bool,
    pub up: bool,
    pub down: bool,
    pub l: bool,
    pub r: bool,
}

/// Interface comum dos cores, pro frontend não saber qual sistema é.
pub trait System {
    fn profile(&mut self) -> Option<&mut CoreProfile> { None }
    fn run_frame(&mut self);
    /// Frameskip (0.15.0): roda o quadro inteiro (CPU, timers, DMA,
    /// IRQ, áudio) pulando só a renderização da PPU. O framebuffer
    /// mantém a imagem anterior. Padrão: ignora o pedido.
    fn run_frame_skip_render(&mut self, skip_render: bool) {
        let _ = skip_render;
        self.run_frame();
    }
    fn framebuffer(&self) -> &[u32]; // RGB888, linha a linha
    fn width(&self) -> usize;
    fn height(&self) -> usize;
    fn set_input(&mut self, input: Input);
    /// RAM de save do cartucho (.sav), se houver.
    fn save_ram(&self) -> &[u8];
    fn accepts_save_size(&self, size: usize) -> bool {
        size == self.save_ram().len()
    }
    fn configure_cheats(&mut self, codes: &[&str]) -> bool;

    fn load_save_ram(&mut self, data: &[u8]);
    /// Savestate completo (formato próprio, versionado por magic).
    fn save_state(&self) -> Vec<u8>;
    fn load_state(&mut self, data: &[u8]) -> bool;
    /// Descarta as amostras mantendo a capacidade do buffer quando possível.
    fn discard_audio(&mut self) { drop(self.take_audio()); }
    /// Devolve o buffer de `take_audio` pro core reutilizar a
    /// capacidade no próximo quadro (evita alocação por quadro).
    fn recycle_audio(&mut self, _buf: Vec<i16>) {}
    /// Amostras de áudio estéreo i16 intercaladas a 44,1 kHz geradas
    /// desde a última chamada (vazio se o core ainda não tem som).
    fn take_audio(&mut self) -> Vec<i16> {
        Vec::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Gb,
    Gbc,
    Gba,
}

/// Detecta o sistema pelo header (logo Nintendo), sem depender da extensão.
pub fn detect(rom: &[u8]) -> Option<Kind> {
    const GB_LOGO: [u8; 8] = [0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B];
    const GBA_LOGO: [u8; 8] = [0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21];
    if rom.len() >= 0x150 && rom[0x104..0x10C] == GB_LOGO {
        return Some(if rom[0x143] & 0x80 != 0 {
            Kind::Gbc
        } else {
            Kind::Gb
        });
    }
    if rom.len() >= 0xC0 && rom[0x04..0x0C] == GBA_LOGO {
        return Some(Kind::Gba);
    }
    None
}

pub fn title_of(rom: &[u8], kind: Kind) -> String {
    let (start, len) = match kind {
        Kind::Gba => (0xA0, 12),
        _ => (0x134, 16),
    };
    if rom.len() < start + len {
        return String::new();
    }
    rom[start..start + len]
        .iter()
        .take_while(|&&b| b != 0)
        .map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '?' })
        .collect::<String>()
        .trim()
        .to_string()
}

/// Leitor sequencial pra savestates.
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    pub cur: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, cur: 0 }
    }
    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.data.get(self.cur..self.cur.checked_add(n)?)?;
        self.cur += n;
        Some(s)
    }
    pub fn u32(&mut self) -> Option<u32> {
        let v = self.take(4)?;
        Some(u32::from_le_bytes([v[0], v[1], v[2], v[3]]))
    }
    pub fn remaining(&self) -> usize {
        self.data.len() - self.cur
    }
}

/// Cria o core certo pro tipo detectado (usado pela CLI e pelo lab).
pub fn make_system(rom: Vec<u8>, kind: Kind) -> Box<dyn System> {
    make_system_arc(rom.into(), kind)
}

/// Igual a `make_system`, mas compartilhando a ROM via `Arc` (sem
/// clonar os bytes ao reiniciar/trocar de sistema).
pub fn make_system_arc(rom: std::sync::Arc<[u8]>, kind: Kind) -> Box<dyn System> {
    match kind {
        Kind::Gba => Box::new(gba::Gba::new_arc(rom)),
        _ => Box::new(gb::Gb::new_arc(rom)),
    }
}

// FNV-1a detecta corrupção acidental e evita misturar traduções da mesma ROM.
// Calculado uma vez na abertura do core e guardado (ROM de 32 MB
// custava dezenas de ms a cada salvar/carregar estado).
pub(crate) fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
    })
}

/// Hash de integridade do selo, por palavra de 8 bytes: o FNV
/// byte a byte custava ~0,4 ms num estado GBA de 430 KB e o
/// rewind (task 85) captura a cada 30 quadros. Só detecta
/// corrupção acidental, como o FNV.
fn seal_hash(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    let mut chunks = bytes.chunks_exact(8);
    for c in &mut chunks {
        h = (h ^ u64::from_le_bytes(c.try_into().unwrap()))
            .wrapping_mul(0x100000001b3)
            .rotate_left(5);
    }
    for &b in chunks.remainder() {
        h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
    }
    h ^ (bytes.len() as u64).wrapping_mul(0x9e3779b97f4a7c15)
}

pub(crate) fn seal_state(out: &mut Vec<u8>, rom_fingerprint: u64) {
    out.extend_from_slice(&rom_fingerprint.to_le_bytes());
    out.extend_from_slice(&seal_hash(out).to_le_bytes());
}

pub(crate) fn verify_state<'a>(data: &'a [u8], rom_fingerprint: u64, magic: &[u8; 8]) -> Option<&'a [u8]> {
    if !data.starts_with(magic) { return Some(data); } // formatos legados
    let n = data.len().checked_sub(16)?;
    // Aceita o selo novo (por palavra) e o antigo (FNV byte a
    // byte, até a 0.19.0) pra não quebrar savestates existentes.
    if (data[n+8..] != seal_hash(&data[..n+8]).to_le_bytes()
        && data[n+8..] != fingerprint(&data[..n+8]).to_le_bytes())
        || data[n..n+8] != rom_fingerprint.to_le_bytes() {
        return None;
    }
    Some(&data[..n])
}

mod profile;
pub use profile::CoreProfile;
#[cfg(feature = "frontend")]
pub(crate) use profile::read_sysinfo;
pub(crate) use profile::{DMA, PPU, SOUND, TIMERS};

/// Escrita atômica (temporário + rename + sync), compartilhada
/// entre o frontend SDL e os módulos públicos (cheats).
/// Rename que substitui o destino. No Unix é o rename comum; no
/// Windows `fs::rename` falha se o destino existe, então usa
/// MoveFileExW com REPLACE_EXISTING (atômico no mesmo volume).
pub(crate) fn rename_replace(from: &Path, to: &Path) -> io::Result<()> {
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

