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

use super::config::{ColorProfile, Settings};

pub struct ColorLut {
    table: Box<[u32; 32768]>,
}

fn clamp255(v: f32) -> u32 {
    v.round().clamp(0.0, 255.0) as u32
}

impl ColorLut {
    pub fn build(s: &Settings) -> Self {
        // Matrizes aproximadas do LCD original: o painel do GBA/GBC
        // escurece e mistura os canais; o perfil compensa a imagem
        // crua (que em monitor parece lavada) na direção do painel.
        let (matrix, profile_gamma): ([[f32; 3]; 3], f32) = match s.color_profile {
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
