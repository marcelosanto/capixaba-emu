//! Correção de cor por LUT (tasks 61–62) e padrão do filtro
//! LCD/scanlines (task 60).
//!
//! A LUT é indexada pela cor quantizada em RGB555 (o GBA já produz
//! cores de 15 bits; GB/GBC passam pela mesma quantização sem perda
//! visível) e só é remontada quando um ajuste muda — no quadro é
//! uma consulta por pixel nativo (240x160), sem float. Com tudo no
//! neutro o frontend nem converte: empresta o framebuffer do core.
//!
//! O filtro é uma textura ARGB preta com alfa em grade, gerada uma
//! vez por (tamanho de destino, intensidades) e composta pela GPU
//! sobre o jogo: custo de CPU ~0 por quadro.

/// Perfil de cor do LCD original (antes vivia em
/// frontend/config.rs; mudou pra cá pra o módulo ser
/// compartilhado com o frontend eframe sem arrastar o SDL —
/// config.rs re-exporta, comportamento igual).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ColorProfile {
    #[default]
    Desligada,
    Gba,
    Gbc,
}

impl ColorProfile {
    pub fn cycle(self, dir: i32) -> Self {
        let all = [Self::Desligada, Self::Gba, Self::Gbc];
        let i = all.iter().position(|&s| s == self).unwrap_or(0) as i32;
        all[(i + dir).rem_euclid(3) as usize]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Desligada => "Desligada",
            Self::Gba => "GBA",
            Self::Gbc => "GBC",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Desligada => "desligada",
            Self::Gba => "gba",
            Self::Gbc => "gbc",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "desligada" => Some(Self::Desligada),
            "gba" => Some(Self::Gba),
            "gbc" => Some(Self::Gbc),
            _ => None,
        }
    }
}

/// Filtro de escala 2x por software (task 78): roda no
/// framebuffer nativo com saída reutilizada; desligado = GPU
/// escala a textura nativa (custo zero de CPU).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum UpscaleMode {
    #[default]
    Desligado,
    Xbr2,
    Hqx2,
}
impl UpscaleMode {
    pub fn cycle(self, dir: i32) -> Self {
        let all = [Self::Desligado, Self::Xbr2, Self::Hqx2];
        let i = all.iter().position(|&m| m == self).unwrap_or(0) as i32;
        all[(i + dir).rem_euclid(3) as usize]
    }
    pub fn label(self) -> &'static str {
        match self { Self::Desligado => "Desligado", Self::Xbr2 => "xBR 2x", Self::Hqx2 => "hq2x" }
    }
    pub fn key(self) -> &'static str {
        match self { Self::Desligado => "desligado", Self::Xbr2 => "xbr", Self::Hqx2 => "hqx" }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s { "desligado" => Some(Self::Desligado), "xbr" => Some(Self::Xbr2), "hqx" => Some(Self::Hqx2), _ => None }
    }
}

/// Parâmetros da LUT de cor (o que o frontend SDL guarda no
/// Settings e o eframe guarda nas configurações dele).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ColorParams {
    pub profile: ColorProfile,
    /// Saturação em % (50..=150).
    pub saturation: u8,
    /// Brilho em % (50..=150).
    pub brightness: u8,
    /// Contraste em % (50..=150).
    pub contrast: u8,
    /// Gamma x10 (6..=16, 10 = 1.0).
    pub gamma_x10: u8,
}

impl Default for ColorParams {
    fn default() -> Self {
        Self { profile: ColorProfile::Desligada, saturation: 100,
               brightness: 100, contrast: 100, gamma_x10: 10 }
    }
}

impl ColorParams {
    /// Algum ajuste fora do neutro (vale montar a LUT)?
    pub fn active(&self) -> bool {
        *self != Self::default()
    }
}

pub struct ColorLut {
    table: Box<[u32; 32768]>,
}

fn clamp255(v: f32) -> u32 {
    v.round().clamp(0.0, 255.0) as u32
}

impl ColorLut {
    pub fn build(s: &ColorParams) -> Self {
        // Matrizes aproximadas do LCD original: o painel do GBA/GBC
        // escurece e mistura os canais; o perfil compensa a imagem
        // crua (que em monitor parece lavada) na direção do painel.
        let (matrix, profile_gamma): ([[f32; 3]; 3], f32) = match s.profile {
            ColorProfile::Desligada => ([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], 1.0),
            ColorProfile::Gba => (
                [[0.86, 0.10, 0.04], [0.08, 0.84, 0.08], [0.02, 0.10, 0.88]],
                1.15,
            ),
            ColorProfile::Gbc => (
                [[0.90, 0.07, 0.03], [0.05, 0.90, 0.05], [0.02, 0.07, 0.91]],
                1.08,
            ),
        };
        let saturation = s.saturation as f32 / 100.0;
        let brightness = s.brightness as f32 / 100.0;
        let contrast = s.contrast as f32 / 100.0;
        // Gamma maior clareia (expoente 1/gamma), como o usuário espera.
        let gamma_exp = 10.0 / s.gamma_x10 as f32;
        let mut table = Box::new([0u32; 32768]);
        for (i, out) in table.iter_mut().enumerate() {
            // RGB555 -> RGB888 expandindo os bits baixos.
            let expand = |v: u32| (v << 3) | (v >> 2);
            let rgb = [
                expand((i >> 10) as u32 & 31) as f32,
                expand((i >> 5) as u32 & 31) as f32,
                expand(i as u32 & 31) as f32,
            ];
            let mut v = [0f32; 3];
            for (row, slot) in matrix.iter().zip(v.iter_mut()) {
                let mixed = row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2];
                *slot = 255.0 * (mixed / 255.0).clamp(0.0, 1.0).powf(profile_gamma);
            }
            let luma = 0.299 * v[0] + 0.587 * v[1] + 0.114 * v[2];
            for c in v.iter_mut() {
                *c = luma + (*c - luma) * saturation;
                *c = (*c - 128.0) * contrast + 128.0;
                *c *= brightness;
                *c = 255.0 * (*c / 255.0).clamp(0.0, 1.0).powf(gamma_exp);
            }
            *out = (clamp255(v[0]) << 16) | (clamp255(v[1]) << 8) | clamp255(v[2]);
        }
        Self { table }
    }

    #[inline]
    pub fn map(&self, px: u32) -> u32 {
        let i = (((px >> 19) & 31) << 10) | (((px >> 11) & 31) << 5) | ((px >> 3) & 31);
        self.table[i as usize]
    }
}

/// Alfa do filtro num eixo: escuro na primeira fatia de cada pixel
/// de origem. `pos`/`dst`/`src` em pixels de destino/origem.
/// Escala menor que 2x não tem onde desenhar a grade: alfa 0.
fn axis_alpha(pos: usize, dst: usize, src: usize, intensity: u8) -> u32 {
    if intensity == 0 || dst < src * 2 {
        return 0;
    }
    // Posição dentro do pixel de origem, 0..1 (0 = borda esquerda).
    let phase = (pos * src) % dst;
    // Largura da linha: 1 px de destino a partir da borda do pixel
    // de origem, desvanecendo quando a borda cai no meio do pixel.
    let dist = phase as f32 / src as f32; // px de destino desde a borda
    let falloff = (1.0 - dist).clamp(0.0, 1.0);
    (intensity as f32 / 100.0 * 255.0 * falloff) as u32
}

/// Textura do filtro (ARGB preto com alfa) do tamanho do destino.
/// Grade LCD escurece os dois eixos; scanlines só o horizontal.
pub fn filter_pixels(
    dst_w: usize,
    dst_h: usize,
    src_w: usize,
    src_h: usize,
    lcd_grid: u8,
    scanlines: u8,
) -> Vec<u32> {
    let col: Vec<u32> = (0..dst_w)
        .map(|x| axis_alpha(x, dst_w, src_w, lcd_grid))
        .collect();
    let row: Vec<u32> = (0..dst_h)
        .map(|y| {
            let grid = axis_alpha(y, dst_h, src_h, lcd_grid);
            let scan = axis_alpha(y, dst_h, src_h, scanlines);
            grid.max(scan)
        })
        .collect();
    let mut px = Vec::with_capacity(dst_w * dst_h);
    for &ay in &row {
        for &ax in &col {
            // Combina os eixos sem passar de 255.
            let alpha = ax + ay - ax * ay / 255;
            px.push(alpha << 24);
        }
    }
    px
}

fn blend_px(a: u32, b: u32, b_pct: u32) -> u32 {
    let a_pct = 100 - b_pct;
    let ch = |shift: u32| {
        ((((a >> shift) & 0xFF) * a_pct + ((b >> shift) & 0xFF) * b_pct) / 100) << shift
    };
    ch(16) | ch(8) | ch(0)
}

/// Ghosting/persistência LCD (task 63): mistura `pct`% do
/// quadro já apresentado no atual, no tamanho nativo e com
/// buffer reutilizado — sem alocação depois do primeiro quadro.
/// Primeiro quadro/troca de tamanho só semeia o anterior.
pub fn apply_ghosting(cur: &mut [u32], prev: &mut Vec<u32>, pct: u8) {
    let pct = u32::from(pct.min(80));
    if pct == 0 {
        prev.clear();
        return;
    }
    if prev.len() != cur.len() {
        prev.clear();
        prev.extend_from_slice(cur);
        return;
    }
    for (c, p) in cur.iter_mut().zip(prev.iter_mut()) {
        *c = blend_px(*c, *p, pct);
        *p = *c;
    }
}

fn dist2(a: u32, b: u32) -> u32 {
    let d = |shift: u32| {
        let v = ((a >> shift) & 0xFF) as i32 - ((b >> shift) & 0xFF) as i32;
        (v * v) as u32
    };
    d(16) + d(8) + d(0)
}

/// xBR/hqx 2x simplificados e rápidos (task 78): vizinhança
/// sólida (maioria das cenas) é cópia direta 2x2; só borda
/// interpola. Saída reutilizada, sem alocação por quadro.
/// Não é o algoritmo completo de referência — é a versão
/// enxuta pro orçamento do R36S/Android, desligada por padrão.
pub fn upscale2x(src: &[u32], w: usize, h: usize, mode: UpscaleMode, dst: &mut Vec<u32>) {
    dst.clear();
    dst.resize(w * 2 * h * 2, 0);
    if w == 0 || h == 0 || src.len() < w * h {
        return;
    }
    let at = |x: i32, y: i32| {
        src[y.clamp(0, h as i32 - 1) as usize * w + x.clamp(0, w as i32 - 1) as usize]
    };
    for y in 0..h as i32 {
        for x in 0..w as i32 {
            let c = at(x, y);
            let (n, s, e, west) = (at(x, y - 1), at(x, y + 1), at(x + 1, y), at(x - 1, y));
            let (ne, nw, se, sw) = (at(x + 1, y - 1), at(x - 1, y - 1), at(x + 1, y + 1), at(x - 1, y + 1));
            let base = (y as usize * 2) * (w * 2) + x as usize * 2;
            let mut out = [c, c, c, c]; // TL TR BL BR
            if !(n == c && s == c && e == c && west == c) {
                match mode {
                    UpscaleMode::Desligado => {}
                    UpscaleMode::Xbr2 => {
                        // Canto puxa pra diagonal mais parecida com
                        // o centro quando ela forma a aresta.
                        let corner = |diag: u32, a: u32, b: u32| {
                            if diag != c && (diag == a || diag == b) {
                                blend_px(c, diag, 35)
                            } else {
                                c
                            }
                        };
                        out[0] = corner(nw, n, west);
                        out[1] = corner(ne, n, e);
                        out[2] = corner(sw, s, west);
                        out[3] = corner(se, s, e);
                    }
                    UpscaleMode::Hqx2 => {
                        // hq2x enxuto: canto mistura com os dois
                        // vizinhos ortogonais que diferem do centro.
                        let corner = |a: u32, b: u32| {
                            let mut v = c;
                            let mut n_mix = 0;
                            if dist2(a, c) > 900 { v = blend_px(v, a, 25); n_mix += 1; }
                            if dist2(b, c) > 900 { v = blend_px(v, b, 25); n_mix += 1; }
                            let _ = n_mix;
                            v
                        };
                        out[0] = corner(n, west);
                        out[1] = corner(n, e);
                        out[2] = corner(s, west);
                        out[3] = corner(s, e);
                    }
                }
            }
            dst[base] = out[0];
            dst[base + 1] = out[1];
            dst[base + w * 2] = out[2];
            dst[base + w * 2 + 1] = out[3];
        }
    }
}
