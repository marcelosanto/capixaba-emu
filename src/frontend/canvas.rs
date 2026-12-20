//! Canvas software 640x480: menu, overlay, touch e screenshot (extraído na 0.19.5).
use super::*;

pub(super) struct Canvas {
    pub(super) px: Vec<u32>,
    pub(super) w: usize,
    pub(super) h: usize,
    /// Overlay transparente: pixels carregam alfa (ARGB) pra textura
    /// com blend. Canvas de screenshot continua RGB opaco.
    pub(super) alpha_mode: bool,
}

impl Canvas {
    pub(super) fn new() -> Self {
        Self::sized(SCREEN_W, SCREEN_H)
    }
    pub(super) fn sized(w: usize, h: usize) -> Self {
        Self { px: vec![0x101418; w * h], w, h, alpha_mode: false }
    }
    pub(super) fn resize(&mut self, w: usize, h: usize) {
        if (self.w, self.h) != (w, h) {
            self.w = w;
            self.h = h;
            self.px = vec![0; w * h];
        }
    }
    pub(super) fn fill(&mut self, color: u32) {
        let v = if self.alpha_mode && color != 0 { color | 0xFF00_0000 } else { color };
        self.px.iter_mut().for_each(|p| *p = v);
    }
    /// Limpa só um retângulo (redesenho parcial da camada touch).
    pub(super) fn clear_rect(&mut self, x: i32, y: i32, w: i32, h: i32) {
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            let row = yy as usize * self.w;
            for xx in x.max(0)..(x + w).min(self.w as i32) {
                self.px[row + xx as usize] = 0;
            }
        }
    }
    pub(super) fn blend_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, alpha: u32) {
        // alpha 0..=255 do color sobre o fundo
        let (r, g, b) = ((color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF);
        let inv = 255 - alpha;
        for yy in y.max(0)..(y + h).min(self.h as i32) {
            for xx in x.max(0)..(x + w).min(self.w as i32) {
                let i = yy as usize * self.w + xx as usize;
                let bg = self.px[i];
                let mix = |fg: u32, bgc: u32| (fg * alpha + bgc * inv) / 255;
                let mut v = (mix(r, (bg >> 16) & 0xFF) << 16)
                    | (mix(g, (bg >> 8) & 0xFF) << 8)
                    | mix(b, bg & 0xFF);
                if self.alpha_mode {
                    let ba = bg >> 24;
                    let out_a = alpha + ba * inv / 255;
                    v |= out_a << 24;
                }
                self.px[i] = v;
            }
        }
    }
    /// Mistura `color` com alfa 0..=255 num pixel (texto antialiasado).
    pub(super) fn blend_pixel(&mut self, x: i32, y: i32, color: u32, alpha: u32) {
        if alpha == 0 || x < 0 || y < 0 || x >= self.w as i32 || y >= self.h as i32 {
            return;
        }
        let i = y as usize * self.w + x as usize;
        let bg = self.px[i];
        let inv = 255 - alpha;
        let mix = |fg: u32, bgc: u32| (fg * alpha + bgc * inv) / 255;
        let mut v = (mix((color >> 16) & 0xFF, (bg >> 16) & 0xFF) << 16)
            | (mix((color >> 8) & 0xFF, (bg >> 8) & 0xFF) << 8)
            | mix(color & 0xFF, bg & 0xFF);
        if self.alpha_mode {
            let ba = bg >> 24;
            v |= (alpha + ba * inv / 255) << 24;
        }
        self.px[i] = v;
    }
    /// Retângulo de cantos arredondados (painel/pílula do menu),
    /// com preenchimento translúcido opcional e borda.
    pub(super) fn rounded(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, fill: Option<(u32, u32)>, border: Option<u32>) {
        // Raio maior que metade do lado quebra o clamp dos cantos.
        let r = r.clamp(0, (w.min(h) - 1).max(0) / 2);
        for yy in y..y + h {
            for xx in x..x + w {
                // Distância ao retângulo interno (centros dos cantos).
                let cx = xx.clamp(x + r, x + w - r - 1);
                let cy = yy.clamp(y + r, y + h - r - 1);
                let d2 = (xx - cx) * (xx - cx) + (yy - cy) * (yy - cy);
                if d2 > r * r {
                    continue;
                }
                if let Some((color, alpha)) = fill {
                    self.blend_pixel(xx, yy, color, alpha);
                }
                if let Some(color) = border {
                    if d2 > (r - 3) * (r - 3)
                        || xx < x + 3 || xx >= x + w - 3 || yy < y + 3 || yy >= y + h - 3
                    {
                        self.blend_pixel(xx, yy, color, 255);
                    }
                }
            }
        }
    }
    /// Elipse preenchida translúcida + anel (botões A/B das skins).
    pub(super) fn ellipse(&mut self, x: i32, y: i32, w: i32, h: i32, fill: (u32, u32), border: u32) {
        let (cx, cy) = (x as f32 + w as f32 / 2.0, y as f32 + h as f32 / 2.0);
        let (rx, ry) = ((w as f32 / 2.0).max(1.0), (h as f32 / 2.0).max(1.0));
        for yy in y..y + h {
            for xx in x..x + w {
                let d = ((xx as f32 + 0.5 - cx) / rx).powi(2)
                    + ((yy as f32 + 0.5 - cy) / ry).powi(2);
                if d <= 1.0 {
                    self.blend_pixel(xx, yy, fill.0, fill.1);
                    if d > 0.82 {
                        self.blend_pixel(xx, yy, border, 255);
                    }
                }
            }
        }
    }

    /// Imagem ARGB esticada pra zona (skin PNG, task 92), com a
    /// opacidade do perfil multiplicando o alfa. Só roda no
    /// redesenho da camada cacheada, nunca por quadro.
    pub(super) fn draw_image(&mut self, img: &skin::Image, x: i32, y: i32, w: i32, h: i32, opacity: u32) {
        if w <= 0 || h <= 0 || img.w == 0 || img.h == 0 {
            return;
        }
        for dy in 0..h {
            let sy = (dy as usize * img.h / h as usize).min(img.h - 1);
            for dx in 0..w {
                let sx = (dx as usize * img.w / w as usize).min(img.w - 1);
                let px = img.px[sy * img.w + sx];
                let alpha = (px >> 24) * opacity / 255;
                if alpha > 0 {
                    self.blend_pixel(x + dx, y + dy, px & 0x00FF_FFFF, alpha);
                }
            }
        }
    }

    /// Texto com a fonte bitmap proporcional nova: `height` é a
    /// altura da célula em px; o alfa do glifo é amostrado bilinear.
    /// Só roda quando o overlay muda (cacheado), custo fora do loop.
    pub(super) fn text_h(&mut self, x: i32, y: i32, height: usize, color: u32, text: &str) {
        let scale = height as f32 / font::CELL_H as f32;
        let mut pen = x as f32;
        for ch in text.chars() {
            let Some(g) = font::glyph(ch) else {
                pen += 9.0 * scale;
                continue;
            };
            if g.width > 0 {
                let gw = (g.width as f32 * scale).ceil() as i32;
                let gh = (g.height as f32 * scale).ceil() as i32;
                let gx = pen + g.x_off as f32 * scale;
                let gy = y as f32 + g.y_off as f32 * scale;
                for dy in 0..gh {
                    // Centro do pixel de destino no espaço do glifo.
                    let sy = (dy as f32 + 0.5) / scale - 0.5;
                    let y0 = sy.floor();
                    let fy = sy - y0;
                    for dx in 0..gw {
                        let sx = (dx as f32 + 0.5) / scale - 0.5;
                        let x0 = sx.floor();
                        let fx = sx - x0;
                        let sample = |xx: i32, yy: i32| -> f32 {
                            if xx < 0 || yy < 0 || xx >= g.width as i32 || yy >= g.height as i32 {
                                0.0
                            } else {
                                g.alpha_at(xx as usize, yy as usize) as f32 / 15.0
                            }
                        };
                        let a = sample(x0 as i32, y0 as i32) * (1.0 - fx) * (1.0 - fy)
                            + sample(x0 as i32 + 1, y0 as i32) * fx * (1.0 - fy)
                            + sample(x0 as i32, y0 as i32 + 1) * (1.0 - fx) * fy
                            + sample(x0 as i32 + 1, y0 as i32 + 1) * fx * fy;
                        if a > 0.02 {
                            self.blend_pixel(
                                gx as i32 + dx,
                                gy as i32 + dy,
                                color,
                                (a * 255.0) as u32,
                            );
                        }
                    }
                }
            }
            pen += g.advance as f32 * scale;
        }
    }
    /// Marca de seleção desenhada à mão (a fonte não tem ✓).
    pub(super) fn check(&mut self, x: i32, y: i32, color: u32) {
        // Dois traços grossos: descida curta e subida longa.
        for t in 0..=10 {
            let px = x + t * 5 / 10;
            let py = y + 6 + t * 5 / 10;
            for d in -1..=1 {
                self.blend_pixel(px, py + d, color, 255);
            }
        }
        for t in 0..=16 {
            let px = x + 5 + t * 9 / 16;
            let py = y + 11 - t * 10 / 16;
            for d in -1..=1 {
                self.blend_pixel(px, py + d, color, 255);
            }
        }
    }
    pub(super) fn text_centered_h(&mut self, y: i32, height: usize, color: u32, text: &str) {
        let w = font::text_width(text, height) as i32;
        self.text_h((self.w as i32 - w) / 2, y, height, color, text);
    }
    pub(super) fn text_right_h(&mut self, x_right: i32, y: i32, height: usize, color: u32, text: &str) {
        let w = font::text_width(text, height) as i32;
        self.text_h(x_right - w, y, height, color, text);
    }
}

