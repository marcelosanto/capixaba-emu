//! Skins dos controles touch (task 92): temas prontos desenhados
//! por código (arte própria, sem terceiros) e PNGs do usuário
//! por botão, decodificados sem crate (inflate do `archive`).
//!
//! Busca dos PNGs (primeiro que decodificar vence, por botão;
//! faltou/quebrou = desenho Capixaba naquele botão, nunca erro):
//! `$CAPIXABA_SKINS_DIR` (no Android, pasta `skins` externa do
//! app, visível por USB), `<config global>/skins` e
//! `<pasta da ROM>/skins` (no Android a subpasta `skins` da pasta
//! concedida via SAF é copiada pra cá pela casca Java). Dentro de
//! cada uma, subpasta `gb`/`gbc`/`gba` varia por sistema.
//! Nomes: `cima.png`/`up.png`, `baixo.png`/`down.png`,
//! `esquerda.png`/`left.png`, `direita.png`/`right.png`, `a.png`,
//! `b.png`, `l.png`, `r.png`, `select.png`, `start.png`,
//! `menu.png` e opcionalmente `<nome>_pressionado.png`.
//! PNG com transparência é o ideal; a imagem é esticada pra zona
//! do botão e a opacidade do perfil multiplica o alfa.

use super::touch::{TouchButton, TouchTheme};
use capixaba_emu::Kind;
use std::path::{Path, PathBuf};

/// Imagem decodificada em ARGB8888 (`0xAARRGGBB`).
#[derive(Clone, Debug)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u32>,
}

/// PNGs carregados da skin personalizada (um por botão).
#[derive(Clone, Default, Debug)]
pub struct SkinImages {
    pub normal: [Option<Image>; 11],
    pub pressed: [Option<Image>; 11],
    /// Quantos botões vieram de PNG (0 = tudo fallback).
    pub count: usize,
}

impl SkinImages {
    pub fn image(&self, button: TouchButton, pressed: bool) -> Option<&Image> {
        let i = button.index();
        if pressed {
            self.pressed[i].as_ref().or(self.normal[i].as_ref())
        } else {
            self.normal[i].as_ref()
        }
    }
}

fn system_key(kind: Kind) -> &'static str {
    match kind {
        Kind::Gb => "gb",
        Kind::Gbc => "gbc",
        Kind::Gba => "gba",
    }
}

fn aliases(button: TouchButton) -> &'static [&'static str] {
    match button {
        TouchButton::Up => &["cima", "up", "dpad_cima"],
        TouchButton::Down => &["baixo", "down", "dpad_baixo"],
        TouchButton::Left => &["esquerda", "left", "dpad_esquerda"],
        TouchButton::Right => &["direita", "right", "dpad_direita"],
        TouchButton::A => &["a", "botao_a"],
        TouchButton::B => &["b", "botao_b"],
        TouchButton::L => &["l", "botao_l"],
        TouchButton::R => &["r", "botao_r"],
        TouchButton::Select => &["select", "selecionar"],
        TouchButton::Start => &["start", "iniciar"],
        TouchButton::Menu => &["menu"],
    }
}

/// Pastas candidatas na ordem de prioridade.
pub fn skin_dirs(global_cfg: &Path, rom_path: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(dir) = std::env::var_os("CAPIXABA_SKINS_DIR") {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(dir) = global_cfg.parent() {
        dirs.push(dir.join("skins"));
    }
    if let Some(dir) = rom_path.parent() {
        dirs.push(dir.join("skins"));
    }
    dirs.dedup();
    dirs
}

fn load_one(dirs: &[PathBuf], kind: Kind, button: TouchButton, pressed: bool) -> Option<Image> {
    let suffixes: &[&str] = if pressed {
        &["_pressionado", "_pressed", "-pressionado", "-pressed"]
    } else {
        &[""]
    };
    for dir in dirs {
        for sub in [Some(system_key(kind)), None] {
            let base = match sub {
                Some(s) => dir.join(s),
                None => dir.clone(),
            };
            for alias in aliases(button) {
                for suffix in suffixes {
                    let path = base.join(format!("{alias}{suffix}.png"));
                    if let Ok(data) = std::fs::read(&path) {
                        if data.len() <= 8 * 1024 * 1024 {
                            if let Some(img) = decode_png(&data) {
                                return Some(img);
                            }
                        }
                        // Arquivo existe mas não decodifica: segue
                        // procurando (outra pasta pode ter um bom).
                    }
                }
            }
        }
    }
    None
}

/// Carrega a skin personalizada do sistema. Nunca falha: botão
/// sem PNG válido fica `None` e desenha o tema padrão.
pub fn load(dirs: &[PathBuf], kind: Kind) -> SkinImages {
    let mut skin = SkinImages::default();
    for button in TouchButton::ALL {
        let i = button.index();
        skin.normal[i] = load_one(dirs, kind, button, false);
        skin.pressed[i] = load_one(dirs, kind, button, true);
        if skin.normal[i].is_some() || skin.pressed[i].is_some() {
            skin.count += 1;
        }
    }
    skin
}

// ---------- Temas prontos ----------

/// Cores de um botão num tema (RGB888).
#[derive(Clone, Copy, Debug)]
pub struct ButtonColors {
    pub fill: u32,
    pub border: u32,
    pub text: u32,
    pub pressed_fill: u32,
    pub pressed_text: u32,
}

const fn colors(fill: u32, border: u32, text: u32, pressed_fill: u32, pressed_text: u32) -> ButtonColors {
    ButtonColors { fill, border, text, pressed_fill, pressed_text }
}

/// Paleta do tema pro botão/sistema. `Personalizado` sem PNG cai
/// no Capixaba (fallback por botão).
pub fn theme_colors(theme: TouchTheme, kind: Kind, button: TouchButton) -> ButtonColors {
    let ab = matches!(button, TouchButton::A | TouchButton::B);
    let dpad = matches!(
        button,
        TouchButton::Up | TouchButton::Down | TouchButton::Left | TouchButton::Right
    );
    match theme {
        TouchTheme::Capixaba | TouchTheme::Personalizado => {
            // Concepção 1: fundo #042329, superfície #0A4A52,
            // destaque #1FE8C9, texto #D9FFF6. A é o botão
            // turquesa cheio; B/D-pad foscos escuros.
            if button == TouchButton::A {
                colors(0x1FE8C9, 0x1FE8C9, 0x042329, 0xD9FFF6, 0x042329)
            } else if button == TouchButton::B {
                colors(0x0A4A52, 0x146B6B, 0xD9FFF6, 0x1FE8C9, 0x042329)
            } else if dpad {
                colors(0x07333B, 0x146B6B, 0x9AD1C8, 0x0A4A52, 0xD9FFF6)
            } else {
                colors(0x0A3A42, 0x146B6B, 0xD9FFF6, 0x1FE8C9, 0x042329)
            }
        }
        TouchTheme::Classico => {
            // Cinza claro de portátil clássico, A/B vermelhos,
            // D-pad escuro — desenho genérico próprio.
            if ab {
                colors(0xB03A48, 0x6E1F2A, 0xFFFFFF, 0xE0566B, 0xFFFFFF)
            } else if dpad {
                colors(0x2B2B30, 0x101014, 0xE8E8EC, 0x4A4A52, 0xFFFFFF)
            } else {
                colors(0xC9C9CE, 0x7A7A82, 0x2B2B30, 0xEDEDF0, 0x101014)
            }
        }
        TouchTheme::Escuro => {
            colors(0x0A0A0C, 0xF2F2F5, 0xF2F2F5, 0xF2F2F5, 0x0A0A0C)
        }
        TouchTheme::Colorido => {
            // Um sotaque por sistema + A/B distintos.
            let (accent, deep) = match kind {
                Kind::Gb => (0x88C070, 0x346856),
                Kind::Gbc => (0x9B5DE5, 0x4A2A7A),
                Kind::Gba => (0x5B7FE8, 0x2A3F7A),
            };
            if button == TouchButton::A {
                colors(0xE84A5F, 0x8F2436, 0xFFFFFF, 0xFF7A8C, 0xFFFFFF)
            } else if button == TouchButton::B {
                colors(0xF2A93B, 0x9A6414, 0xFFFFFF, 0xFFC46B, 0x4A2E00)
            } else if dpad {
                colors(deep, accent, 0xFFFFFF, accent, 0x101418)
            } else {
                colors(0x1B2432, accent, 0xFFFFFF, accent, 0x101418)
            }
        }
    }
}

// ---------- Decodificador PNG (sem crate) ----------

/// Decodifica PNG (cinza, RGB, paleta, com/sem alfa; 1/2/4/8/16
/// bits; entrelaçado Adam7 ou não) pra ARGB8888. Qualquer coisa
/// fora disso devolve `None` e quem chamou usa o fallback.
pub fn decode_png(data: &[u8]) -> Option<Image> {
    const SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];
    if data.len() < 8 || data[..8] != SIGNATURE {
        return None;
    }
    let (mut w, mut h) = (0usize, 0usize);
    let (mut bit_depth, mut color_type, mut interlace) = (0u8, 0u8, 0u8);
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns: Vec<u8> = Vec::new();
    let mut trns_gray: Option<u16> = None;
    let mut trns_rgb: Option<[u16; 3]> = None;
    let mut idat: Vec<u8> = Vec::new();
    let mut pos = 8usize;
    let mut seen_ihdr = false;
    while pos + 12 <= data.len() {
        let len = u32::from_be_bytes(data[pos..pos + 4].try_into().ok()?) as usize;
        let kind = &data[pos + 4..pos + 8];
        let body = data.get(pos + 8..pos + 8 + len)?;
        let crc = u32::from_be_bytes(data.get(pos + 8 + len..pos + 12 + len)?.try_into().ok()?);
        if capixaba_frontend::archive::crc32(&data[pos + 4..pos + 8 + len]) != crc {
            return None;
        }
        match kind {
            b"IHDR" => {
                if len != 13 || seen_ihdr {
                    return None;
                }
                seen_ihdr = true;
                w = u32::from_be_bytes(body[0..4].try_into().ok()?) as usize;
                h = u32::from_be_bytes(body[4..8].try_into().ok()?) as usize;
                bit_depth = body[8];
                color_type = body[9];
                if body[10] != 0 || body[11] != 0 || body[12] > 1 {
                    return None;
                }
                interlace = body[12];
            }
            b"PLTE" => {
                if len % 3 != 0 {
                    return None;
                }
                palette = body.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect();
            }
            b"tRNS" => match color_type {
                3 => trns = body.to_vec(),
                0 if len >= 2 => trns_gray = Some(u16::from_be_bytes([body[0], body[1]])),
                2 if len >= 6 => {
                    trns_rgb = Some([
                        u16::from_be_bytes([body[0], body[1]]),
                        u16::from_be_bytes([body[2], body[3]]),
                        u16::from_be_bytes([body[4], body[5]]),
                    ]);
                }
                _ => {}
            },
            b"IDAT" => idat.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        pos += 12 + len;
    }
    if !seen_ihdr || w == 0 || h == 0 || w > 1024 || h > 1024 || w * h > 1024 * 1024 {
        return None;
    }
    let channels = match color_type {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    let depth_ok = match color_type {
        0 => matches!(bit_depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(bit_depth, 1 | 2 | 4 | 8),
        _ => matches!(bit_depth, 8 | 16),
    };
    if !depth_ok || (color_type == 3 && palette.is_empty()) {
        return None;
    }
    // Passes Adam7 (x0, y0, dx, dy); sem entrelace é um passe só.
    let passes: &[(usize, usize, usize, usize)] = if interlace == 1 {
        &[
            (0, 0, 8, 8), (4, 0, 8, 8), (0, 4, 4, 8), (2, 0, 4, 4),
            (0, 2, 2, 4), (1, 0, 2, 2), (0, 1, 1, 2),
        ]
    } else {
        &[(0, 0, 1, 1)]
    };
    let pass_size = |pw: usize, ph: usize| -> usize {
        let row = (pw * channels * usize::from(bit_depth)).div_ceil(8);
        ph * (1 + row)
    };
    let mut expected = 0usize;
    for &(x0, y0, dx, dy) in passes {
        let pw = w.saturating_sub(x0).div_ceil(dx);
        let ph = h.saturating_sub(y0).div_ceil(dy);
        if pw > 0 && ph > 0 {
            expected += pass_size(pw, ph);
        }
    }
    let raw = capixaba_frontend::archive::inflate_zlib(&idat, expected)?;
    let mut px = vec![0u32; w * h];
    let mut offset = 0usize;
    for &(x0, y0, dx, dy) in passes {
        let pw = w.saturating_sub(x0).div_ceil(dx);
        let ph = h.saturating_sub(y0).div_ceil(dy);
        if pw == 0 || ph == 0 {
            continue;
        }
        let row_bytes = (pw * channels * usize::from(bit_depth)).div_ceil(8);
        let bpp = (channels * usize::from(bit_depth)).div_ceil(8).max(1);
        let mut prev = vec![0u8; row_bytes];
        for row in 0..ph {
            let filter = *raw.get(offset)?;
            let line = raw.get(offset + 1..offset + 1 + row_bytes)?;
            offset += 1 + row_bytes;
            let mut cur = vec![0u8; row_bytes];
            for i in 0..row_bytes {
                let left = if i >= bpp { cur[i - bpp] } else { 0 };
                let up = prev[i];
                let up_left = if i >= bpp { prev[i - bpp] } else { 0 };
                let recon = match filter {
                    0 => line[i],
                    1 => line[i].wrapping_add(left),
                    2 => line[i].wrapping_add(up),
                    3 => line[i].wrapping_add(((u16::from(left) + u16::from(up)) / 2) as u8),
                    4 => line[i].wrapping_add(paeth(left, up, up_left)),
                    _ => return None,
                };
                cur[i] = recon;
            }
            for col in 0..pw {
                let samples = samples(&cur, col, channels, bit_depth)?;
                let rgba = to_rgba(
                    &samples, color_type, bit_depth, &palette, &trns, trns_gray, trns_rgb,
                )?;
                px[(y0 + row * dy) * w + (x0 + col * dx)] = rgba;
            }
            prev = cur;
        }
    }
    Some(Image { w, h, px })
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let (a, b, c) = (i32::from(a), i32::from(b), i32::from(c));
    let p = a + b - c;
    let (pa, pb, pc) = ((p - a).abs(), (p - b).abs(), (p - c).abs());
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

/// Amostras brutas de um pixel (valores na profundidade do arquivo).
fn samples(row: &[u8], col: usize, channels: usize, bit_depth: u8) -> Option<Vec<u16>> {
    let depth = usize::from(bit_depth);
    let mut out = Vec::with_capacity(channels);
    for ch in 0..channels {
        let bit = (col * channels + ch) * depth;
        let value = if depth == 16 {
            let i = bit / 8;
            u16::from_be_bytes([*row.get(i)?, *row.get(i + 1)?])
        } else if depth == 8 {
            u16::from(*row.get(bit / 8)?)
        } else {
            let byte = *row.get(bit / 8)?;
            let shift = 8 - depth - (bit % 8);
            u16::from((byte >> shift) & ((1u8 << depth) - 1))
        };
        out.push(value);
    }
    Some(out)
}

fn scale_sample(v: u16, bit_depth: u8) -> u8 {
    match bit_depth {
        16 => (v >> 8) as u8,
        8 => v as u8,
        4 => (v * 17) as u8,
        2 => (v * 85) as u8,
        _ => (v * 255) as u8,
    }
}

#[allow(clippy::too_many_arguments)]
fn to_rgba(
    s: &[u16],
    color_type: u8,
    bit_depth: u8,
    palette: &[[u8; 3]],
    trns: &[u8],
    trns_gray: Option<u16>,
    trns_rgb: Option<[u16; 3]>,
) -> Option<u32> {
    let argb = |a: u8, r: u8, g: u8, b: u8| {
        (u32::from(a) << 24) | (u32::from(r) << 16) | (u32::from(g) << 8) | u32::from(b)
    };
    Some(match color_type {
        0 => {
            let g = scale_sample(s[0], bit_depth);
            let a = if trns_gray == Some(s[0]) { 0 } else { 255 };
            argb(a, g, g, g)
        }
        2 => {
            let a = if trns_rgb == Some([s[0], s[1], s[2]]) { 0 } else { 255 };
            argb(
                a,
                scale_sample(s[0], bit_depth),
                scale_sample(s[1], bit_depth),
                scale_sample(s[2], bit_depth),
            )
        }
        3 => {
            let i = s[0] as usize;
            let [r, g, b] = *palette.get(i)?;
            argb(trns.get(i).copied().unwrap_or(255), r, g, b)
        }
        4 => {
            let g = scale_sample(s[0], bit_depth);
            argb(scale_sample(s[1], bit_depth), g, g, g)
        }
        6 => argb(
            scale_sample(s[3], bit_depth),
            scale_sample(s[0], bit_depth),
            scale_sample(s[1], bit_depth),
            scale_sample(s[2], bit_depth),
        ),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(body);
        let crc = capixaba_frontend::archive::crc32(&out[4..]);
        out.extend_from_slice(&crc.to_be_bytes());
        out
    }

    fn zlib_stored(data: &[u8]) -> Vec<u8> {
        // zlib com bloco deflate "stored" (sem compressão).
        let mut out = vec![0x78, 0x01, 0x01];
        out.extend_from_slice(&(data.len() as u16).to_le_bytes());
        out.extend_from_slice(&(!(data.len() as u16)).to_le_bytes());
        out.extend_from_slice(data);
        let (mut a, mut b) = (1u32, 0u32);
        for &byte in data {
            a = (a + u32::from(byte)) % 65521;
            b = (b + a) % 65521;
        }
        out.extend_from_slice(&((b << 16) | a).to_be_bytes());
        out
    }

    fn png(w: u32, h: u32, depth: u8, color: u8, extra: &[Vec<u8>], raw: &[u8]) -> Vec<u8> {
        let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
        let mut ihdr = w.to_be_bytes().to_vec();
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.extend_from_slice(&[depth, color, 0, 0, 0]);
        out.extend(chunk(b"IHDR", &ihdr));
        for e in extra {
            out.extend_from_slice(e);
        }
        out.extend(chunk(b"IDAT", &zlib_stored(raw)));
        out.extend(chunk(b"IEND", &[]));
        out
    }

    #[test]
    fn png_rgba_com_filtro_sub_e_alpha() {
        // 2x1 RGBA: vermelho opaco, verde 50% (filtro Sub na linha).
        let raw = [1, 255, 0, 0, 255, 0u8.wrapping_sub(255), 255, 0, 128u8.wrapping_sub(255)];
        let img = decode_png(&png(2, 1, 8, 6, &[], &raw)).unwrap();
        assert_eq!((img.w, img.h), (2, 1));
        assert_eq!(img.px, [0xFFFF0000, 0x8000FF00]);
    }

    #[test]
    fn png_paleta_com_trns_e_cinza_1bit() {
        let plte = chunk(b"PLTE", &[255, 0, 0, 0, 0, 255]);
        let trns = chunk(b"tRNS", &[255, 0]);
        let img = decode_png(&png(2, 1, 8, 3, &[plte, trns], &[0, 0, 1])).unwrap();
        assert_eq!(img.px, [0xFFFF0000, 0x000000FF]);
        // Cinza 1 bit: 0b10100000 = branco, preto, branco... (4px)
        let img = decode_png(&png(4, 1, 1, 0, &[], &[0, 0b1010_0000])).unwrap();
        assert_eq!(img.px[0], 0xFFFFFFFF);
        assert_eq!(img.px[1], 0xFF000000);
    }

    #[test]
    fn png_invalido_cai_no_fallback() {
        assert!(decode_png(&[]).is_none());
        assert!(decode_png(b"nao e png").is_none());
        let mut bad = png(1, 1, 8, 6, &[], &[0, 1, 2, 3, 4]);
        let n = bad.len();
        bad[n - 1] ^= 0xFF; // CRC do IEND
        assert!(decode_png(&bad).is_none());
        // Skin sem arquivos: count 0, tudo fallback, sem erro.
        let skin = load(&[PathBuf::from("/nao/existe/skins")], Kind::Gba);
        assert_eq!(skin.count, 0);
        assert!(skin.image(TouchButton::A, false).is_none());
    }

    #[test]
    fn skin_carrega_por_sistema_com_pressionado() {
        let dir = std::env::temp_dir().join(format!("capixaba-skin-{}", std::process::id()));
        let gba = dir.join("gba");
        std::fs::create_dir_all(&gba).unwrap();
        let red = png(1, 1, 8, 6, &[], &[0, 255, 0, 0, 255]);
        let blue = png(1, 1, 8, 6, &[], &[0, 0, 0, 255, 255]);
        std::fs::write(gba.join("a.png"), &red).unwrap();
        std::fs::write(gba.join("a_pressionado.png"), &blue).unwrap();
        std::fs::write(dir.join("b.png"), &blue).unwrap();
        std::fs::write(dir.join("l.png"), b"quebrado").unwrap();
        let skin = load(std::slice::from_ref(&dir), Kind::Gba);
        assert_eq!(skin.count, 2); // A (sistema) + B (geral); L quebrado = fallback
        assert_eq!(skin.image(TouchButton::A, false).unwrap().px[0], 0xFFFF0000);
        assert_eq!(skin.image(TouchButton::A, true).unwrap().px[0], 0xFF0000FF);
        assert!(skin.image(TouchButton::L, false).is_none());
        // GB não pega o A da pasta gba, mas pega o B geral.
        let skin = load(std::slice::from_ref(&dir), Kind::Gb);
        assert_eq!(skin.count, 1);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn temas_tem_paleta_por_botao_e_sistema() {
        let a = theme_colors(TouchTheme::Classico, Kind::Gba, TouchButton::A);
        let up = theme_colors(TouchTheme::Classico, Kind::Gba, TouchButton::Up);
        assert_ne!(a.fill, up.fill);
        let gb = theme_colors(TouchTheme::Colorido, Kind::Gb, TouchButton::Up);
        let gba = theme_colors(TouchTheme::Colorido, Kind::Gba, TouchButton::Up);
        assert_ne!(gb.fill, gba.fill);
        // Personalizado sem PNG = Capixaba.
        assert_eq!(
            theme_colors(TouchTheme::Personalizado, Kind::Gba, TouchButton::A).fill,
            theme_colors(TouchTheme::Capixaba, Kind::Gba, TouchButton::A).fill
        );
    }
}
