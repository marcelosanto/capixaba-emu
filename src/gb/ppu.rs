//! PPU, timer e frame.

use super::*;

// ---------- PPU, timer e frame ----------
impl Gb {
    /// Sinal do timer: TAC ligado E bit selecionado do DIV em 1.
    /// TIMA incrementa na borda de descida desse sinal (task 21) —
    /// é isso que faz escrita em DIV/TAC gerar incremento espúrio,
    /// como no hardware (e nos testes de timer do Blargg/mooneye).
    pub(super) fn timer_signal(&self) -> bool {
        let tac = self.io[0x07];
        if tac & 0x04 == 0 {
            return false;
        }
        let bit = [9u32, 3, 5, 7][(tac & 3) as usize];
        self.div_counter & (1 << bit) != 0
    }

    pub(super) fn increment_tima(&mut self) {
        let (v, overflow) = self.io[0x05].overflowing_add(1);
        if overflow {
            self.io[0x05] = self.io[0x06]; // TMA
            self.io[0x0F] |= 0x04;
        } else {
            self.io[0x05] = v;
        }
    }

    pub(super) fn tick_timer(&mut self, cycles: u32) {
        // Ciclo a ciclo: os chunks são pequenos (acessos de 4 ciclos)
        // e a borda precisa ser exata.
        for _ in 0..cycles {
            let before = self.timer_signal();
            self.div_counter = self.div_counter.wrapping_add(1);
            if before && !self.timer_signal() {
                self.increment_tima();
            }
        }
        self.io[0x04] = (self.div_counter >> 8) as u8;
        // tima_counter mantido só pra compatibilidade de estado salvo
        self.tima_counter = self.div_counter % 1024;
    }

    pub(super) fn ppu_mode(&self) -> u8 {
        let ly = self.io[0x44];
        if self.io[0x40] & 0x80 == 0 {
            0
        } else if ly >= 144 {
            1
        } else if self.ppu_dot < 80 {
            2
        } else if self.ppu_dot < 252 {
            3
        } else {
            0
        }
    }

    pub(super) fn tick_ppu(&mut self, cycles: u32) {
        if self.io[0x40] & 0x80 == 0 {
            self.ppu_dot = 0;
            self.io[0x44] = 0;
            self.window_line = 0;
            self.update_stat();
            return;
        }
        let mut remaining = cycles;
        while remaining > 0 {
            let step = remaining.min(4);
            remaining -= step;
            let prev_dot = self.ppu_dot;
            self.ppu_dot += step;
            // Fim do desenho da linha -> renderiza a scanline
            if prev_dot < 252 && self.ppu_dot >= 252 && self.io[0x44] < 144 {
                let ly = self.io[0x44];
                if self.skip_render {
                    // Frameskip: mantém window_line como se desenhasse.
                    let lcdc = self.io[0x40];
                    if lcdc & 0x20 != 0 && ly >= self.io[0x4A] && self.io[0x4B] <= 166 {
                        self.window_line = self.window_line.wrapping_add(1);
                    }
                } else {
                    self.render_scanline(ly);
                }
                self.hdma_hblank();
            }
            if self.ppu_dot >= 456 {
                self.ppu_dot -= 456;
                self.io[0x44] += 1;
                if self.io[0x44] == 144 {
                    self.io[0x0F] |= 0x01; // VBlank
                }
                if self.io[0x44] > 153 {
                    self.io[0x44] = 0;
                    self.window_line = 0;
                }
            }
            self.update_stat();
        }
    }

    pub(super) fn update_stat(&mut self) {
        let mode = self.ppu_mode();
        let lyc_match = self.io[0x44] == self.io[0x45];
        self.io[0x41] = (self.io[0x41] & 0xF8) | mode | if lyc_match { 0x04 } else { 0 };
        let stat = self.io[0x41];
        let line = (stat & 0x40 != 0 && lyc_match)
            || (stat & 0x20 != 0 && mode == 2)
            || (stat & 0x10 != 0 && mode == 1)
            || (stat & 0x08 != 0 && mode == 0);
        if line && !self.stat_int_line {
            self.io[0x0F] |= 0x02;
        }
        self.stat_int_line = line;
    }

    pub(super) fn hdma_hblank(&mut self) {
        if let Some(remaining) = self.hdma_remaining {
            for i in 0..16u16 {
                let b = self.read(self.hdma_src.wrapping_add(i));
                let d = self.hdma_dst.wrapping_add(i);
                self.vram[self.vram_bank][(d - 0x8000) as usize & 0x1FFF] = b;
            }
            self.hdma_src = self.hdma_src.wrapping_add(16);
            self.hdma_dst = self.hdma_dst.wrapping_add(16);
            self.hdma_remaining = if remaining == 0 { None } else { Some(remaining - 1) };
        }
    }

    pub(super) fn cgb_color(&self, pal: &[u8; 64], palette: usize, idx: usize) -> u32 {
        let i = palette * 8 + idx * 2;
        let v = pal[i] as u32 | ((pal[i + 1] as u32) << 8);
        let r = (v & 0x1F) << 3;
        let g = ((v >> 5) & 0x1F) << 3;
        let b = ((v >> 10) & 0x1F) << 3;
        (r << 16) | (g << 8) | b
    }

    pub(super) fn render_scanline(&mut self, ly: u8) {
        let lcdc = self.io[0x40];
        let mut bg_idx = [0u8; WIDTH];
        let mut bg_prio = [false; WIDTH];
        let bg_enabled = lcdc & 0x01 != 0 || self.cgb;
        let win_enabled = lcdc & 0x20 != 0 && ly >= self.io[0x4A] && self.io[0x4B] <= 166;
        let mut used_window = false;

        for x in 0..WIDTH {
            let mut color = DMG_SHADES[0];
            if bg_enabled {
                let in_window = win_enabled && x as i32 >= self.io[0x4B] as i32 - 7;
                let (px, py, map_bit) = if in_window {
                    used_window = true;
                    (x as i32 - (self.io[0x4B] as i32 - 7), self.window_line as i32, 0x40)
                } else {
                    (x as i32 + self.io[0x43] as i32, ly as i32 + self.io[0x42] as i32, 0x08)
                };
                let map_base = if lcdc & map_bit != 0 { 0x1C00 } else { 0x1800 };
                let tile_x = ((px & 0xFF) / 8) as usize;
                let tile_y = ((py & 0xFF) / 8) as usize;
                let map_i = map_base + tile_y * 32 + tile_x;
                let tile_id = self.vram[0][map_i];
                let attr = if self.cgb { self.vram[1][map_i] } else { 0 };
                let mut tx = (px & 7) as usize;
                let mut ty = (py & 7) as usize;
                if attr & 0x20 != 0 { tx = 7 - tx; }
                if attr & 0x40 != 0 { ty = 7 - ty; }
                let bank = if attr & 0x08 != 0 { 1 } else { 0 };
                let tile_addr = if lcdc & 0x10 != 0 {
                    tile_id as usize * 16
                } else {
                    (0x1000i32 + (tile_id as i8 as i32) * 16) as usize
                };
                let lo = self.vram[bank][tile_addr + ty * 2];
                let hi = self.vram[bank][tile_addr + ty * 2 + 1];
                let bit = 7 - tx;
                let idx = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
                bg_idx[x] = idx;
                bg_prio[x] = attr & 0x80 != 0;
                color = if self.cgb {
                    self.cgb_color(&self.bg_pal, (attr & 7) as usize, idx as usize)
                } else {
                    DMG_SHADES[((self.io[0x47] >> (idx * 2)) & 3) as usize]
                };
            }
            self.fb[ly as usize * WIDTH + x] = color;
        }
        if used_window {
            self.window_line = self.window_line.wrapping_add(1);
        }

        // Sprites (máx. 10 por linha, desenhados de trás pra frente)
        if lcdc & 0x02 == 0 {
            return;
        }
        let height: i32 = if lcdc & 0x04 != 0 { 16 } else { 8 };
        // Sem Vec por linha: array fixo de até 10 sprites.
        let mut sprites = [0usize; 10];
        let mut n = 0;
        for i in 0..40 {
            let sy = self.oam[i * 4] as i32 - 16;
            if ly as i32 >= sy && (ly as i32) < sy + height {
                sprites[n] = i;
                n += 1;
                if n == 10 { break; }
            }
        }
        if !self.cgb {
            // DMG: menor X fica na frente; empate mantém ordem da OAM
            // (sort estável). Desenhamos de trás pra frente abaixo.
            sprites[..n].sort_by_key(|&i| self.oam[i * 4 + 1]);
        }
        for &i in sprites[..n].iter().rev() {
            let sy = self.oam[i * 4] as i32 - 16;
            let sx = self.oam[i * 4 + 1] as i32 - 8;
            let mut tile = self.oam[i * 4 + 2];
            let attr = self.oam[i * 4 + 3];
            if height == 16 { tile &= 0xFE; }
            let mut row = ly as i32 - sy;
            if attr & 0x40 != 0 { row = height - 1 - row; }
            let bank = if self.cgb && attr & 0x08 != 0 { 1 } else { 0 };
            let addr = tile as usize * 16 + row as usize * 2;
            let lo = self.vram[bank][addr];
            let hi = self.vram[bank][addr + 1];
            for px in 0..8i32 {
                let x = sx + px;
                if !(0..WIDTH as i32).contains(&x) { continue; }
                let bit = if attr & 0x20 != 0 { px } else { 7 - px };
                let idx = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
                if idx == 0 { continue; }
                let behind = attr & 0x80 != 0;
                if bg_idx[x as usize] != 0 && (behind || bg_prio[x as usize]) {
                    continue;
                }
                self.fb[ly as usize * WIDTH + x as usize] = if self.cgb {
                    self.cgb_color(&self.obj_pal, (attr & 7) as usize, idx as usize)
                } else {
                    let pal = if attr & 0x10 != 0 { self.io[0x49] } else { self.io[0x48] };
                    DMG_SHADES[((pal >> (idx * 2)) & 3) as usize]
                };
            }
        }
    }
}

