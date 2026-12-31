//! Desenho do jogo, overlay, menu e HUD (extraído na 0.19.5).
use super::*;

impl App {
    /// Retângulo de destino do jogo (task 58); quem escala é a GPU.
    pub(super) fn dst_rect(&self) -> SdlRect {
        let (lw, lh, _) = self.touch_layout_key;
        self.dst_rect_in(lw, lh)
    }

    pub(super) fn dst_rect_in(&self, logical_w: i32, logical_h: i32) -> SdlRect {
        let (gw, gh) = (self.sys.width(), self.sys.height());
        let (mut dw, mut dh) = match self.settings.scale {
            ScaleMode::Inteira => {
                let n = ((SCREEN_W / gw).min(SCREEN_H / gh)).max(1);
                (gw * n, gh * n)
            }
            ScaleMode::Preencher => {
                let scale = (SCREEN_W as f32 / gw as f32).min(SCREEN_H as f32 / gh as f32);
                ((gw as f32 * scale) as usize, (gh as f32 * scale) as usize)
            }
            ScaleMode::Original => (gw, gh),
            ScaleMode::Esticar => (SCREEN_W, SCREEN_H),
        };
        // Retrato dedicado (93): jogo no topo, proporção
        // ajustável sobre a escala, teto na largura do canvas.
        if logical_h > logical_w && logical_h >= 620 {
            let pct = usize::from(self.settings.touch_profile(self.kind).portrait_game_pct);
            // Recuo lateral pra moldura do corpo aparecer dos
            // dois lados da tela embutida (não colar na borda).
            dw = (dw * pct / 100).clamp(160, (logical_w - 44).max(160) as usize);
            dh = dw * gh / gw;
            // Nunca aperta os controles abaixo de ~300px.
            let max_h = (logical_h - 310).max(200) as usize;
            if dh > max_h {
                dh = max_h;
                dw = dh * gw / gh;
            }
            // Tela mais pra baixo, perto dos controles (sensação
            // Game Boy): encosta o fim do jogo no topo da área
            // de controles ancorada embaixo, sem vão grande.
            let anchor = (logical_h - 836 - dh as i32).max(56);
            let y = (anchor + self.settings.pos_y)
                .clamp(0, (logical_h - dh as i32).max(0));
            return SdlRect {
                x: ((logical_w - dw as i32) / 2) as c_int,
                y: y as c_int,
                w: dw as c_int,
                h: dh as c_int,
            };
        }
        let y = ((SCREEN_H as i32 - dh as i32) / 2 + self.settings.pos_y)
            .clamp(0, (SCREEN_H as i32 - dh as i32).max(0));
        SdlRect {
            x: ((SCREEN_W - dw) / 2) as c_int,
            y: y as c_int,
            w: dw as c_int,
            h: dh as c_int,
        }
    }

    pub(super) fn gray_pixel(px: u32) -> u32 {
        match px {
            0xE0F8D0 => 0xF8F8F8,
            0x88C070 => 0xA8A8A8,
            0x346856 => 0x585858,
            0x081820 => 0x080808,
            other => other,
        }
    }

    /// Framebuffer pronto pra textura + dimensões. Sem nenhum
    /// filtro, empresta o do core (custo zero). Com cor/ghosting
    /// converte no scratch nativo reutilizado; xBR/hqx gera a
    /// saída 2x em outro scratch reutilizado. Sem alocação por
    /// quadro depois que os buffers atingem o tamanho.
    pub(super) fn processed_fb(&mut self) -> (&[u32], usize, usize) {
        let (gw, gh) = (self.sys.width(), self.sys.height());
        let ghost = self.settings.ghosting;
        let upscale = self.settings.upscale;
        if ghost == 0 && upscale == UpscaleMode::Desligado
            && !self.settings.palette_gray && self.lut.is_none()
        {
            self.ghost_prev.clear();
            return (self.sys.framebuffer(), gw, gh);
        }
        {
            let fb = self.sys.framebuffer();
            self.fb_scratch.clear();
            match (&self.lut, self.settings.palette_gray) {
                (Some(lut), true) => self.fb_scratch.extend(fb.iter().map(|&px| lut.map(Self::gray_pixel(px)))),
                (Some(lut), false) => self.fb_scratch.extend(fb.iter().map(|&px| lut.map(px))),
                (None, true) => self.fb_scratch.extend(fb.iter().map(|&px| Self::gray_pixel(px))),
                (None, false) => self.fb_scratch.extend_from_slice(fb),
            }
        }
        apply_ghosting(&mut self.fb_scratch, &mut self.ghost_prev, ghost);
        if upscale == UpscaleMode::Desligado {
            (&self.fb_scratch, gw, gh)
        } else {
            // Split borrow: fonte é fb_scratch, destino outro Vec.
            let src = std::mem::take(&mut self.fb_scratch);
            upscale2x(&src, gw, gh, upscale, &mut self.upscale_scratch);
            self.fb_scratch = src;
            (&self.upscale_scratch, gw * 2, gh * 2)
        }
    }

    /// Canvas lógico maior que 640x480 (painéis de controle).
    pub(super) fn touch_dynamic(&self) -> bool {
        self.touch_layout_key.0 != SCREEN_W as i32
            || self.touch_layout_key.1 != SCREEN_H as i32
    }

    pub(super) fn overlay_visible(&self) -> bool {
        (self.touch_visible && !self.touch_dynamic())
            || self.touch_edit
            || self.menu_open
            || self.settings.show_fps
            || self.boost_active()
            || (self.message_frames > 0 && !self.message.is_empty())
    }

    /// Redesenha o overlay só se algo visível mudou; devolve true se
    /// a textura precisa ser reenviada.
    pub(super) fn draw_overlay(&mut self, canvas: &mut Canvas) -> bool {
        let key = OverlayKey {
            menu_open: self.menu_open,
            tab: self.tab,
            selected: self.selected,
            menu_advanced: self.menu_advanced,
            settings_sig: self.settings.signature(),
            scope: self.scope,
            cheat_index: self.cheat_index,
            cheat_list_open: self.cheat_list_open,
            cheat_scroll: self.cheat_scroll,
            cheats_sig: self.cheats.iter().fold(0u64, |h, c| h.wrapping_mul(31) ^ u64::from(c.on)),
            confirm_restore: self.confirm_restore,
            hardcore: self.hardcore,
            confirm_hardcore: self.confirm_hardcore,
            hide_switch_game: self.hide_switch_game,
            pad_connected: self.pad_connected,
            pad_name_sig: self.pad_name.bytes().fold(0u64, |h, b| h.wrapping_mul(31) ^ u64::from(b)),
            pad_capture: self.pad_capture.map(|(a, _)| a),
            pad_remap_target: self.pad_remap_target,
            touch_allowed: self.touch_allowed,
            touch_edit: self.touch_edit,
            touch_edit_selected: self.touch_edit_selected.index(),
            skin_count: self.skin_images.count,
            rewinding: self.rewind_held(),
            boost: self.boost_active().then(|| self.effective_speed()),
            fps_bits: self.fps_value.to_bits(),
            message_sig: self.message.bytes().fold(0u64, |h, b| h.wrapping_mul(31) ^ u64::from(b)),
            message_visible: self.message_frames > 0,
        };
        if self.overlay_key.as_ref() == Some(&key) {
            return false;
        }
        self.overlay_key = Some(key);
        canvas.alpha_mode = true;
        canvas.fill(0);
        self.draw_ui(canvas);
        true
    }

    /// Composição completa 640x480 (screenshot), com a mesma escala,
    /// suavização, filtro e cor da tela.
    pub(super) fn draw(&self, canvas: &mut Canvas) {
        canvas.fill(0x101418);
        let (gw, gh) = (self.sys.width(), self.sys.height());
        let dst = self.dst_rect();
        let (dw, dh) = (dst.w as usize, dst.h as usize);
        let (ox, oy) = (dst.x as usize, dst.y as usize);
        let fb = self.sys.framebuffer();
        let convert = |px: u32| {
            let px = if self.settings.palette_gray {
                Self::gray_pixel(px)
            } else {
                px
            };
            match &self.lut {
                Some(lut) => lut.map(px),
                None => px,
            }
        };
        let sample = |sx: f32, sy: f32| -> u32 {
            if self.settings.smoothing == Smoothing::Nearest {
                let x = (sx.floor() as usize).min(gw - 1);
                let y = (sy.floor() as usize).min(gh - 1);
                return convert(fb[y * gw + x]);
            }
            let x0 = sx.floor();
            let y0 = sy.floor();
            let (fx, fy) = (sx - x0, sy - y0);
            let px = |x: i32, y: i32| {
                convert(fb[y.clamp(0, gh as i32 - 1) as usize * gw
                    + x.clamp(0, gw as i32 - 1) as usize])
            };
            let mix = |a: u32, b: u32, t: f32| (a as f32 + (b as f32 - a as f32) * t) as u32;
            let chan = |shift: u32| {
                let top = mix(
                    (px(x0 as i32, y0 as i32) >> shift) & 0xFF,
                    (px(x0 as i32 + 1, y0 as i32) >> shift) & 0xFF,
                    fx,
                );
                let bottom = mix(
                    (px(x0 as i32, y0 as i32 + 1) >> shift) & 0xFF,
                    (px(x0 as i32 + 1, y0 as i32 + 1) >> shift) & 0xFF,
                    fx,
                );
                mix(top, bottom, fy) << shift
            };
            chan(16) | chan(8) | chan(0)
        };
        for y in 0..dh {
            let sy = (y as f32 + 0.5) * gh as f32 / dh as f32 - 0.5;
            for x in 0..dw {
                let sx = (x as f32 + 0.5) * gw as f32 / dw as f32 - 0.5;
                canvas.px[(oy + y) * SCREEN_W + ox + x] = sample(sx, sy);
            }
        }
        // Filtro LCD/scanlines por cima, igual à textura da GPU.
        if self.settings.lcd_grid > 0 || self.settings.scanlines > 0 {
            let filter = filter_pixels(
                dw, dh, gw, gh,
                self.settings.lcd_grid, self.settings.scanlines,
            );
            for y in 0..dh {
                for x in 0..dw {
                    let alpha = filter[y * dw + x] >> 24;
                    if alpha > 0 {
                        canvas.blend_pixel((ox + x) as i32, (oy + y) as i32, 0, alpha);
                    }
                }
            }
        }
        self.draw_ui(canvas);
    }

    /// Tela de lista de cheats (0.19.3): todos os nomes, ✓ nos
    /// ligados, rolagem de 12 linhas no mesmo visual do menu.
    pub(super) fn draw_cheat_list(&self, canvas: &mut Canvas) {
        canvas.blend_rect(0, 0, SCREEN_W as i32, SCREEN_H as i32, 0x000000, 150);
        let (x, y, w, h) = (44, 14, 552, 452);
        canvas.rounded(x, y + 6, w, h, 20, Some((0x000000, 90)), None);
            canvas.rounded(x, y, w, h, 20, Some((0x17242F, 248)), Some(0x2A4A52));
            canvas.rounded(x + 18, y + 14, w - 36, 64, 14, Some((0x1C2E3A, 255)), None);
        canvas.text_centered_h(
            y + 14,
            30,
            0xFFFFFF,
            &format!("CAPIXABA EMU {}", capixaba_emu::VERSION),
        );
        let on = self.cheats.iter().filter(|c| c.on).count();
        let subtitle = format!("Cheats  •  {on}/{} ligados  •  {}", self.cheats.len(), self.game_title);
        let subtitle: String = subtitle.chars().take(52).collect();
        canvas.text_centered_h(y + 50, 16, 0x9AD1C8, &subtitle);
        let list_y = y + 88;
        let row_h = 26;
        let visible = Self::CHEAT_LIST_ROWS;
        let start = self.cheat_scroll.min(self.cheats.len().saturating_sub(visible));
        for (i, entry) in self.cheats.iter().enumerate().skip(start).take(visible) {
            let iy = list_y + (i - start) as i32 * row_h;
            let selected = i == self.cheat_index;
            if selected {
                canvas.rounded(x + 20, iy - 4, w - 40, 25, 8, Some((0x1D4A44, 255)), None);
                canvas.text_h(x + 32, iy, 19, 0x2EC4B6, ">");
            }
            // Caixa de seleção + ✓ desenhado quando ligado.
            canvas.rounded(x + 58, iy + 1, 18, 18, 4, None, Some(if entry.on { 0x2EC4B6 } else { 0x5A7378 }));
            if entry.on {
                canvas.check(x + 60, iy + 3, 0x2EC4B6);
            }
            let name = truncate_to_width(&entry.name, 19, w - 190);
            let color = if selected {
                0xFFFFFF
            } else if entry.on {
                0xDCE8EA
            } else {
                0x9FB4B8
            };
            canvas.text_h(x + 90, iy, 19, color, &name);
            if entry.manual {
                canvas.text_right_h(x + w - 44, iy + 2, 14, 0x7FA8A0, "manual");
            }
        }
        // Barra de rolagem quando a lista não cabe.
        if self.cheats.len() > visible {
            let track_y = list_y - 4;
            let track_h = visible as i32 * row_h;
            canvas.rounded(x + w - 30, track_y, 6, track_h, 2, Some((0x27555C, 255)), None);
            let thumb_h = (track_h * visible as i32 / self.cheats.len() as i32).max(24);
            let max_scroll = self.cheats.len() - visible;
            let thumb_y = track_y + (track_h - thumb_h) * start as i32 / max_scroll.max(1) as i32;
            canvas.rounded(x + w - 30, thumb_y, 6, thumb_h, 2, Some((0x2EC4B6, 255)), None);
        }
        let pos = format!("{}/{}", self.cheat_index + 1, self.cheats.len());
        canvas.text_h(x + 24, y + h - 52, 14, 0x7FA8A0, &pos);
        canvas.text_centered_h(
            y + h - 28,
            15,
            0x7FA8A0,
            "Cima/baixo escolhe    A liga/desliga    B volta",
        );
    }

    /// Botões touch com skin (task 92): tema pronto ou PNG do
    /// usuário por botão (fallback por botão), pressionado
    /// acende. Roda só no redesenho da camada cacheada.
    pub(super) fn draw_touch(&self, canvas: &mut Canvas) {
        self.draw_touch_region(canvas, None);
    }

    /// Desenha só a região suja (None = tudo): botão que acende
    /// não redesenha a camada inteira (performance, task 93).
    /// Corpo do console (retrato estilo Game Boy / painéis
    /// laterais na paisagem): desenhado na camada touch
    /// cacheada, ao redor da tela — nunca sobre o jogo.
    /// Região parcial redesenha só a interseção (botão que
    /// acende não apaga o corpo nem cobre os vizinhos).
    pub(super) fn draw_console_body(&self, canvas: &mut Canvas, region: Option<touch::Rect>) {
        let (lw, lh) = (canvas.w as i32, canvas.h as i32);
        let rect = |canvas: &mut Canvas, x: i32, y: i32, w: i32, h: i32, color: u32| {
            let (mut x, mut y, mut w, mut h) = (x, y, w, h);
            if let Some(r) = region {
                let x2 = (x + w).min(r.x + r.w);
                let y2 = (y + h).min(r.y + r.h);
                x = x.max(r.x); y = y.max(r.y);
                w = x2 - x; h = y2 - y;
            }
            if w > 0 && h > 0 {
                canvas.blend_rect(x, y, w, h, color, 255);
            }
        };
        if lh > lw && lh >= 620 {
            // Retrato: corpo único do topo da tela até a base.
            let dst = self.dst_rect();
            let (bx, by, bw) = (8, (dst.y - 34).max(44), lw - 16);
            let bh = lh - by - 8;
            if region.is_none() {
                canvas.rounded(bx, by, bw, bh, 28, Some((0x07333B, 255)), Some(0x146B6B));
                canvas.rounded(bx + 10, by + 10, bw - 20, 54, 18, Some((0xFFFFFF, 14)), None);
                // Moldura da tela embutida.
                canvas.rounded(dst.x - 14, dst.y - 14, dst.w + 28, dst.h + 68, 18,
                    Some((0x062A32, 255)), Some(0x146B6B));
                // Recorte transparente da tela: a camada touch é
                // composta SOBRE o jogo, então corpo/moldura não
                // podem pintar o interior do dst (regressão
                // 0.20.0a: tela preta, só MENU/FPS visíveis).
                canvas.clear_rect(dst.x, dst.y, dst.w, dst.h);
                // Menu aberto mora no overlay (640x480 no topo),
                // composto ANTES desta camada: recorta o painel
                // pra ele não sumir atrás do corpo (0.20.0a).
                if self.menu_open {
                    canvas.clear_rect(44, 14, 552, 452);
                }
                // Faixa do jogo dentro da moldura (concepção 1):
                // título + salvamento automático abaixo da tela.
                let title = truncate_to_width(&self.game_title, 17, dst.w - 90);
                canvas.text_h(dst.x + 2, dst.y + dst.h + 10, 17, 0xD9FFF6, &title);
                canvas.text_h(dst.x + 2, dst.y + dst.h + 32, 13, 0x1FE8C9,
                    "Salvamento automático");
                // Alto-falante decorativo (canto inferior).
                for i in 0..5 {
                    canvas.blend_rect(lw - 92 + i * 14, lh - 34, 7, 18, 0x0E2A2E, 255);
                }
            } else {
                // Recompõe o corpo ao redor da tela na região suja.
                rect(canvas, bx, by, bw, dst.y - 14 - by, 0x07333B);
                rect(canvas, bx, dst.y + dst.h + 54, bw, by + bh - (dst.y + dst.h + 54), 0x07333B);
                rect(canvas, bx, dst.y - 14, dst.x - 14 - bx, dst.h + 28, 0x07333B);
                rect(canvas, dst.x + dst.w + 14, dst.y - 14,
                    bx + bw - (dst.x + dst.w + 14), dst.h + 28, 0x07333B);
                // Moldura nos 4 lados, nunca o interior da tela.
                rect(canvas, dst.x - 14, dst.y - 14, dst.w + 28, 14, 0x062A32);
                rect(canvas, dst.x - 14, dst.y + dst.h, dst.w + 28, 54, 0x062A32);
                rect(canvas, dst.x - 14, dst.y, 14, dst.h, 0x062A32);
                rect(canvas, dst.x + dst.w, dst.y, 14, dst.h, 0x062A32);
                if self.menu_open {
                    // Parcial não repinta por cima do painel.
                    if let Some(r) = region {
                        let x = r.x.max(44);
                        let y = r.y.max(14);
                        let w = (r.x + r.w).min(44 + 552) - x;
                        let h = (r.y + r.h).min(14 + 452) - y;
                        if w > 0 && h > 0 {
                            canvas.clear_rect(x, y, w, h);
                        }
                    }
                }
            }
        } else if lw > SCREEN_W as i32 {
            // Paisagem larga: painéis integrados atrás dos
            // controles laterais, jogo livre no centro.
            let side = (lw - SCREEN_W as i32) / 2;
            if region.is_none() {
                canvas.rounded(4, 4, side - 8, lh - 8, 22, Some((0x18242E, 235)), Some(0x27555C));
                canvas.rounded(lw - side + 4, 4, side - 8, lh - 8, 22, Some((0x18242E, 235)), Some(0x27555C));
            } else {
                rect(canvas, 4, 4, side - 8, lh - 8, 0x07333B);
                rect(canvas, lw - side + 4, 4, side - 8, lh - 8, 0x07333B);
            }
        }
    }

    pub(super) fn draw_touch_region(&self, canvas: &mut Canvas, region: Option<touch::Rect>) {
        // Corpo/moldura atrás dos botões (cacheado; região
        // parcial recompõe só a interseção).
        if canvas.w == self.touch_layout_key.0 as usize
            && canvas.h == self.touch_layout_key.1 as usize
            && self.touch_dynamic()
        {
            self.draw_console_body(canvas, region);
        }
        // Screenshot (canvas 640x480) usa o layout clássico do
        // perfil; a camada ao vivo usa as zonas do canvas dinâmico.
        let classic;
        let zones: &[touch::Zone] = if canvas.w == SCREEN_W && canvas.h == SCREEN_H
            && self.touch_dynamic()
        {
            classic = touch::layout_profile(
                640, 480, self.settings.touch_profile(self.kind),
            );
            &classic
        } else {
            &self.touch_zones
        };
        let profile = self.settings.touch_profile(self.kind);
        let base_alpha = (profile.opacity as u32 * 255 / 100).max(30);
        // Área livre do retrato (93): moldura/capa na camada
        // cacheada — só redesenha com o layout, custo zero/quadro.
        if canvas.w == self.touch_layout_key.0 as usize
            && canvas.h == self.touch_layout_key.1 as usize
            && self.touch_layout_key.1 >= 620
            && profile.portrait_art != PortraitArt::Desligada
        {
            let dst = self.dst_rect();
            let layout = touch::portrait_layout(
                canvas.w as i32, canvas.h as i32, profile, dst.y + dst.h + 54,
            );
            if let Some(art) = layout.art {
                if region.is_none_or(|r| r.intersects(art)) {
                    canvas.rounded(art.x, art.y, art.w, art.h, 14,
                        Some((0x14202A, 235)), Some(0x2EC4B6));
                    if profile.portrait_art == PortraitArt::Capa {
                        if let Some(img) = &self.portrait_cover {
                            let scale = ((art.w - 16) as f32 / img.w as f32)
                                .min((art.h - 16) as f32 / img.h as f32);
                            let w = ((img.w as f32 * scale) as i32).max(1);
                            let h = ((img.h as f32 * scale) as i32).max(1);
                            canvas.draw_image(img, art.x + (art.w - w) / 2,
                                art.y + (art.h - h) / 2, w, h, 255);
                        } else {
                            canvas.text_centered_h(art.y + art.h / 2 - 10, 18,
                                0x9AD1C8, &self.game_title);
                        }
                    } else {
                        canvas.text_centered_h(art.y + art.h / 2 - 16, 22,
                            0xFFFFFF, &self.game_title);
                        canvas.text_centered_h(art.y + art.h / 2 + 14, 15,
                            0x7FA8A0, "CAPIXABA EMU");
                    }
                }
            }
        }
        // D-pad em cruz única (concepção 1): fundo em + ligando
        // os braços; zonas/toque continuam os mesmos.
        if profile.theme == TouchTheme::Capixaba && self.touch_dynamic() {
            let arm = |b: TouchButton| zones.iter().find(|z| z.button == b);
            if let (Some(u), Some(d), Some(l), Some(r)) =
                (arm(TouchButton::Up), arm(TouchButton::Down),
                 arm(TouchButton::Left), arm(TouchButton::Right))
            {
                canvas.rounded(u.x, u.y, u.w, d.y + d.h - u.y, 14,
                    Some((0x07333B, base_alpha)), Some(0x146B6B));
                canvas.rounded(l.x, l.y, r.x + r.w - l.x, l.h, 14,
                    Some((0x07333B, base_alpha)), Some(0x146B6B));
            }
        }
        for z in zones {
            if let Some(r) = region {
                let zr = touch::Rect { x: z.x, y: z.y, w: z.w, h: z.h }
                    .expanded_clamped(6, canvas.w as i32, canvas.h as i32);
                if !r.intersects(zr) {
                    continue;
                }
            }
            let pressed = self.touch_fingers.iter().any(|(_, b)| *b == z.button)
                || (self.touch_edit && self.touch_edit_drag.is_some()
                    && self.touch_edit_selected == z.button);
            // PNG do usuário (tema Personalizado): imagem manda,
            // sem rótulo por cima; opacidade multiplica o alfa.
            if profile.theme == TouchTheme::Personalizado {
                if let Some(img) = self.skin_images.image(z.button, pressed) {
                    let alpha = if pressed {
                        (base_alpha + 90).min(255)
                    } else {
                        base_alpha
                    };
                    canvas.draw_image(img, z.x, z.y, z.w, z.h, alpha);
                    if self.touch_edit && self.touch_edit_selected == z.button {
                        canvas.rounded(z.x - 3, z.y - 3, z.w + 6, z.h + 6, 12, None, Some(0xFFD166));
                    }
                    continue;
                }
            }
            let c = skin::theme_colors(profile.theme, self.kind, z.button);
            let (fill, alpha, text) = if pressed {
                (c.pressed_fill, (base_alpha + 90).min(235), c.pressed_text)
            } else {
                (c.fill, base_alpha, c.text)
            };
            let round = matches!(z.button, TouchButton::A | TouchButton::B);
            if round {
                canvas.ellipse(z.x, z.y, z.w, z.h, (fill, alpha), c.border);
            } else {
                let radius = (z.w.min(z.h) / 2).min(28);
                canvas.rounded(z.x, z.y, z.w, z.h, radius, Some((fill, alpha)), Some(c.border));
                // Brilho superior sutil (temas prontos mais bonitos
                // que o retângulo chapado de antes).
                if profile.theme != TouchTheme::Escuro && z.h >= 40 {
                    canvas.rounded(
                        z.x + 4, z.y + 4, z.w - 8, (z.h / 3).max(8),
                        radius.min(16), Some((0xFFFFFF, 28)), None,
                    );
                }
            }
            if self.touch_edit && self.touch_edit_selected == z.button {
                canvas.rounded(z.x - 3, z.y - 3, z.w + 6, z.h + 6, 12, None, Some(0xFFD166));
            }
            let size = if z.label.len() > 2 { 14 } else { 22 };
            let tw = font::text_width(z.label, size) as i32;
            canvas.text_h(
                z.x + (z.w - tw) / 2,
                z.y + (z.h - size as i32) / 2,
                size,
                text,
                z.label,
            );
        }
        if self.touch_edit {
            // Faixa de instruções no topo do canvas (jogo pausado).
            let label = "EDITANDO: arraste • 2º dedo = tamanho • 2x MENU sai";
            let w = (font::text_width(label, 15) as i32 + 28).min(canvas.w as i32 - 8);
            let x = (canvas.w as i32 - w) / 2;
            canvas.rounded(x, 56, w, 30, 8, Some((0x14202A, 238)), Some(0xFFD166));
            let tw = font::text_width(label, 15) as i32;
            canvas.text_h(x + (w - tw) / 2, 63, 15, 0xFFD166, label);
        }
    }

    pub(super) fn draw_ui(&self, canvas: &mut Canvas) {
        if self.menu_open && self.cheat_list_open {
            self.draw_cheat_list(canvas);
        } else if self.menu_open {
            canvas.blend_rect(0, 0, SCREEN_W as i32, SCREEN_H as i32, 0x000000, 150);
            let (x, y, w, h) = (44, 14, 552, 452);
            canvas.rounded(x, y + 6, w, h, 20, Some((0x000000, 90)), None);
            canvas.rounded(x, y, w, h, 20, Some((0x17242F, 248)), Some(0x2A4A52));
            canvas.rounded(x + 18, y + 14, w - 36, 64, 14, Some((0x1C2E3A, 255)), None);
            canvas.text_centered_h(
                y + 14,
                30,
                0xFFFFFF,
                &format!("CAPIXABA EMU {}", capixaba_emu::VERSION),
            );
            let scope = match self.scope {
                Scope::PorJogo => "por jogo",
                Scope::Global => "global",
            };
            let subtitle = format!(
                "Configurações  •  {scope}{}  •  {}",
                if self.hardcore { "  •  HARDCORE" } else { "" },
                self.game_title
            );
            let subtitle: String = subtitle.chars().take(44).collect();
            canvas.text_centered_h(y + 50, 16, 0x9AD1C8, &subtitle);
            // Abas
            let tab_y = y + 76;
            let widths: Vec<i32> = TABS
                .iter()
                .map(|t| font::text_width(t, 16) as i32 + 24)
                .collect();
            let total: i32 = widths.iter().sum::<i32>() + 8 * 4;
            let mut tx = x + (w - total) / 2;
            for (i, tab) in TABS.iter().enumerate() {
                if i == self.tab {
                    canvas.rounded(tx, tab_y, widths[i], 30, 15, Some((0x1E5A52, 255)), None);
                }
                let color = if i == self.tab { 0xFFFFFF } else { 0x8FA8AE };
                let tw = font::text_width(tab, 16) as i32;
                canvas.text_h(tx + (widths[i] - tw) / 2, tab_y + 5, 16, color, tab);
                tx += widths[i] + 8;
            }
            // Linhas da aba (janela de 13 com rolagem: Controles
            // tem 18 linhas e não cabe inteira).
            let total_rows = self.menu_rows(self.tab);
            let visible_rows = total_rows.min(13);
            let start_row = self.selected[self.tab]
                .saturating_sub(6)
                .min(total_rows - visible_rows);
            for row in start_row..start_row + visible_rows {
                let iy = y + 110 + (row - start_row) as i32 * 24;
                let selected = row == self.selected[self.tab];
                if selected {
                    canvas.rounded(x + 20, iy - 4, w - 40, 27, 10, Some((0x1E3D46, 255)), None);
                    canvas.rounded(x + 20, iy - 4, 5, 27, 2, Some((0x2EC4B6, 255)), None);
                    canvas.text_h(x + 32, iy, 19, 0x2EC4B6, ">");
                }
                let (label, value) = self.menu_row(self.tab, row);
                let color = if selected { 0xFFFFFF } else { 0xC8D6DA };
                canvas.text_h(x + 64, iy, 19, color, &label);
                if !value.is_empty() {
                    let vcolor = if selected { 0x2EC4B6 } else { 0xDCE8EA };
                    canvas.text_right_h(x + w - 64, iy, 19, vcolor, &value);
                    if !(self.tab == TAB_JOGO && self.menu_logical_row(self.tab, row) == 9) {
                        let vw = font::text_width(&value, 19) as i32;
                        canvas.text_h(x + w - 64 - vw - 26, iy, 19, 0x7FA8A0, "‹");
                        canvas.text_h(x + w - 48, iy, 19, 0x7FA8A0, "›");
                    }
                }
            }
            let jogo_row = self.menu_logical_row(TAB_JOGO, self.selected[TAB_JOGO]);
            let help = if self.tab == TAB_JOGO && jogo_row == 12 {
                "A confirma: entra/sai só reiniciando o jogo"
            } else if self.tab == TAB_JOGO && jogo_row == 5 {
                if self.hardcore {
                    "Hardcore nunca carrega estado ao iniciar"
                } else {
                    "Ao abrir, carrega o estado mais recente guardado"
                }
            } else if self.tab == TAB_CONTROLES && self.pad_capture.is_some() {
                "Aperte o botão do controle; Esc cancela"
            } else if self.tab == TAB_CONTROLES && self.selected[TAB_CONTROLES] == 1 {
                "‹ › escolhe a ação; A captura o próximo botão"
            } else if self.tab == TAB_CONTROLES
                && self.menu_logical_row(TAB_CONTROLES, self.selected[TAB_CONTROLES]) == 12 {
                "Skin por sistema; PNGs na pasta skins (ver LEIA-ME)"
            } else if self.tab == TAB_CONTROLES
                && self.menu_logical_row(TAB_CONTROLES, self.selected[TAB_CONTROLES]) == 18 {
                "A abre: arraste os botões; MENU/B sai e grava"
            } else if self.tab == TAB_JOGO && jogo_row == 9 {
                if self.hardcore {
                    "Hardcore: cheats bloqueados"
                } else if self.cheats.is_empty() {
                    "Sem cheats no banco pra este jogo"
                } else {
                    "A abre a lista de cheats"
                }
            } else {
                "‹ › ajusta    A confirma    B volta    L3 fecha"
            };
            canvas.text_centered_h(y + h - 28, 15, 0x7FA8A0, help);
        }

        if self.touch_visible && canvas.w == SCREEN_W && canvas.h == SCREEN_H
            && !self.touch_dynamic()
        {
            // Overlay 640x480 clássico; em canvas dinâmico quem
            // desenha é a camada touch própria (draw_touch_layer).
            self.draw_touch(canvas);
        }

        if self.boost_active() && !self.menu_open {
            let label = format!("» {}×", self.effective_speed());
            let w = font::text_width(&label, 15) as i32 + 16;
            canvas.blend_rect(SCREEN_W as i32 - w - 6, 6, w, 24, 0x000000, 180);
            canvas.text_h(SCREEN_W as i32 - w + 2, 10, 15, 0xFFD166, &label);
        }

        if self.settings.show_fps {
            let label = format!("FPS {:.1}", self.fps_value);
            let w = font::text_width(&label, 15) as i32 + 16;
            canvas.blend_rect(6, 6, w, 24, 0x000000, 180);
            canvas.text_h(14, 10, 15, 0x2EC4B6, &label);
        }

        if self.message_frames > 0 && !self.message.is_empty() {
            let w = font::text_width(&self.message, 16) as i32 + 28;
            let x = (SCREEN_W as i32 - w) / 2;
            canvas.rounded(x, SCREEN_H as i32 - 46, w, 32, 8, Some((0x14202A, 235)), Some(0x2EC4B6));
            canvas.text_centered_h(SCREEN_H as i32 - 38, 16, 0xFFFFFF, &self.message);
        }
    }

}
