//! Entrada: controle, teclado, touch/skins e ações do menu
//! (extraído de frontend.rs na 0.19.5, sem mudar comportamento).
use super::*;

impl App {
    /// Controle conectado/desconectado (task 67). No Android
    /// (touch_allowed), controle conectado esconde o overlay
    /// touch; desconectar traz de volta. No desktop o touch nem
    /// existe, então nada muda. Nome/GUID alimentam o menu e o
    /// perfil de mapeamento.
    pub(super) fn set_pad_connected(&mut self, connected: bool, name: &str, guid: &str) {
        let changed = connected != self.pad_connected || guid != self.pad_guid;
        self.pad_connected = connected;
        self.pad_name = name.to_owned();
        self.pad_guid = guid.to_owned();
        if connected {
            self.refresh_pad();
            if self.touch_allowed {
                self.touch_visible = false;
                self.touch_fingers.clear();
                self.refresh_touch();
                self.touch_drawn_key = None;
            }
            if changed && !name.is_empty() {
                self.say(format!("Controle conectado: {name}"));
            }
        } else {
            self.controller_removed();
            if self.touch_allowed && !self.touch_edit {
                self.touch_visible = true;
                self.touch_drawn_key = None;
            }
            if changed {
                self.say("Controle desconectado");
            }
        }
        self.overlay_key = None;
    }

    /// Controle removido: zera botões/eixos pra não ficar botão
    /// preso; o fechamento do ponteiro é do Sdl.
    pub(super) fn controller_removed(&mut self) {
        self.pad = Input::default();
        self.pad_buttons_held = [false; 32];
        self.pad_hat = 0;
        self.pad_rewind = false;
        self.pad_capture = None;
        self.r2_held = false;
        self.r2_combo = false;
        self.axis_x = 0;
        self.axis_y = 0;
        self.axis_rx = 0;
        self.axis_ry = 0;
    }

    /// Recalcula o Input do controle a partir dos botões físicos
    /// segurados + mapa vigente (perfil do GUID). Aliases X/Y/
    /// Guide valem só se o botão não foi remapeado (e X/Y fora
    /// do turbo, que pulsa em current_input).
    pub(super) fn refresh_pad(&mut self) {
        let profile = self.settings.pad_profile(&self.pad_guid);
        let mut pad = Input::default();
        let mut rewind = false;
        for (button, held) in self.pad_buttons_held.iter().enumerate() {
            if !held {
                continue;
            }
            let button = button as u8;
            match profile.action_of(button) {
                Some(PadAction::A) => pad.a = true,
                Some(PadAction::B) => pad.b = true,
                Some(PadAction::L) => pad.l = true,
                Some(PadAction::R) => pad.r = true,
                Some(PadAction::Select) => pad.select = true,
                Some(PadAction::Start) => pad.start = true,
                Some(PadAction::Up) => pad.up = true,
                Some(PadAction::Down) => pad.down = true,
                Some(PadAction::Left) => pad.left = true,
                Some(PadAction::Right) => pad.right = true,
                Some(PadAction::Menu) => {}
                Some(PadAction::Rewind) => rewind = true,
                None => match button {
                    2 if profile.turbo & 1 == 0 => pad.a = true, // X
                    3 if profile.turbo & 2 == 0 => pad.b = true, // Y
                    _ => {}
                },
            }
        }
        // Hat de joystick genérico (1 cima, 2 dir, 4 baixo, 8 esq).
        pad.up |= self.pad_hat & 1 != 0;
        pad.right |= self.pad_hat & 2 != 0;
        pad.down |= self.pad_hat & 4 != 0;
        pad.left |= self.pad_hat & 8 != 0;
        self.pad = pad;
        self.pad_rewind = rewind;
    }

    pub(super) fn pad_hat_event(&mut self, value: u8) {
        self.pad_hat = value & 0x0F;
        self.refresh_pad();
    }

    /// Captura de remapeamento expira em 10 s sem botão.
    pub(super) fn pad_capture_tick(&mut self) {
        if let Some((_, since)) = self.pad_capture {
            if since.elapsed() > Duration::from_secs(10) {
                self.pad_capture = None;
                self.say("Remapeamento cancelado");
                self.overlay_key = None;
            }
        }
    }

    pub(super) fn current_input(&self) -> Input {
        let mut i = self.kb;
        let p = self.pad;
        i.a |= p.a; i.b |= p.b; i.select |= p.select; i.start |= p.start;
        i.right |= p.right; i.left |= p.left; i.down |= p.down; i.up |= p.up;
        i.l |= p.l; i.r |= p.r;
        let profile = self.settings.pad_profile(&self.pad_guid);
        if profile.analog_dpad {
            let dz = profile.deadzone;
            i.right |= self.axis_x > dz || self.axis_rx > dz;
            i.left |= self.axis_x < -dz || self.axis_rx < -dz;
            i.down |= self.axis_y > dz || self.axis_ry > dz;
            i.up |= self.axis_y < -dz || self.axis_ry < -dz;
        }
        // Turbo X/Y: pulsa ~7,5 Hz (4 quadros ligado, 4 desligado)
        // enquanto segurado, só se X/Y não foram remapeados.
        let pulse = (self.frames / 4) % 2 == 0;
        if pulse && profile.turbo & 1 != 0
            && self.pad_buttons_held[2] && profile.action_of(2).is_none() {
            i.a = true;
        }
        if pulse && profile.turbo & 2 != 0
            && self.pad_buttons_held[3] && profile.action_of(3).is_none() {
            i.b = true;
        }
        let t = self.touch;
        i.a |= t.a; i.b |= t.b; i.select |= t.select; i.start |= t.start;
        i.right |= t.right; i.left |= t.left; i.down |= t.down; i.up |= t.up;
        i.l |= t.l; i.r |= t.r;
        i
    }

    /// Recalcula o Input touch a partir dos dedos ativos.
    pub(super) fn refresh_touch(&mut self) {
        let mut t = Input::default();
        for (_, b) in &self.touch_fingers {
            match b {
                TouchButton::Up => t.up = true,
                TouchButton::Down => t.down = true,
                TouchButton::Left => t.left = true,
                TouchButton::Right => t.right = true,
                TouchButton::A => t.a = true,
                TouchButton::B => t.b = true,
                TouchButton::L => t.l = true,
                TouchButton::R => t.r = true,
                TouchButton::Select => t.select = true,
                TouchButton::Start => t.start = true,
                TouchButton::Menu => {}
            }
        }
        self.touch = t;
    }

    pub(super) fn reload_skin(&mut self) {
        self.skin_images = skin::load(
            &skin::skin_dirs(&self.global_cfg, &self.rom_path),
            self.kind,
        );
        self.skin_generation += 1;
        self.touch_drawn_key = None;
    }

    /// Entra no modo de edição touch: menu fecha, jogo pausa,
    /// arrastar move o botão (grade de 4px), segundo dedo no
    /// botão muda o tamanho dele, MENU/B/Esc sai gravando.
    pub(super) fn enter_touch_edit(&mut self) {
        if !self.touch_allowed {
            return;
        }
        self.reload_skin();
        self.touch_visible = true;
        self.touch_edit = true;
        self.menu_open = false;
        self.touch_fingers.clear();
        self.refresh_touch();
        self.touch_drawn_key = None;
        self.overlay_key = None;
        self.say("Arraste os botões — MENU ou B sai e grava");
    }

    pub(super) fn exit_touch_edit(&mut self) {
        self.touch_edit = false;
        self.touch_edit_drag = None;
        self.persist_settings();
        self.touch_drawn_key = None;
        self.overlay_key = None;
        self.say("Layout touch gravado");
    }

    /// Move/redimensiona o botão selecionado no modo de edição
    /// (teclado/controle: setas movem, L/R muda o tamanho,
    /// A troca de botão, B/MENU sai).
    pub(super) fn touch_edit_action(&mut self, action: Action) {
        let (lw, lh, _) = self.touch_layout_key;
        let orientation = Orientation::of(lw, lh);
        let kind = self.kind;
        let selected = self.touch_edit_selected;
        match action {
            Action::Back | Action::Menu => self.exit_touch_edit(),
            Action::Confirm => {
                let i = (selected.index() + 1) % TouchButton::ALL.len();
                self.touch_edit_selected = TouchButton::ALL[i];
            }
            Action::TabPrev | Action::TabNext => {
                let dir = if action == Action::TabNext { 10 } else { -10 };
                let adjust = &mut self
                    .settings
                    .touch_profile_mut(kind)
                    .adjusts_mut(orientation)[selected.index()];
                adjust.size_pct = (i32::from(adjust.size_pct) + dir).clamp(60, 160) as u8;
            }
            Action::Up | Action::Down | Action::Left | Action::Right => {
                let (dx, dy) = match action {
                    Action::Up => (0, -4),
                    Action::Down => (0, 4),
                    Action::Left => (-4, 0),
                    _ => (4, 0),
                };
                let adjust = &mut self
                    .settings
                    .touch_profile_mut(kind)
                    .adjusts_mut(orientation)[selected.index()];
                adjust.dx = (adjust.dx + dx).clamp(-320, 320);
                adjust.dy = (adjust.dy + dy).clamp(-320, 320);
            }
            _ => {}
        }
        // Layout/desenho acompanham na hora (cache invalida pela
        // assinatura do perfil).
        self.set_touch_layout(lw, lh);
        self.touch_drawn_key = None;
        self.overlay_key = None;
    }

    /// Recalcula as zonas se o canvas lógico ou o perfil do
    /// sistema mudaram (rotação, tema, ajuste no menu/edição).
    /// Rotação não reinicia sessão nem perde save/input físico:
    /// só solta os dedos touch (zonas mudaram de lugar).
    pub(super) fn set_touch_layout(&mut self, logical_w: i32, logical_h: i32) {
        let profile = *self.settings.touch_profile(self.kind);
        let key = (logical_w, logical_h, profile.signature());
        if key != self.touch_layout_key {
            let rotated = Orientation::of(logical_w, logical_h)
                != Orientation::of(self.touch_layout_key.0, self.touch_layout_key.1);
            self.touch_layout_key = key;
            let dst = self.dst_rect_in(logical_w, logical_h);
            self.touch_zones = touch::layout_profile_game_bottom(
                logical_w, logical_h, &profile, dst.y + dst.h + 54,
            );
            if rotated && !self.touch_fingers.is_empty() {
                self.touch_fingers.clear();
                self.refresh_touch();
            }
            self.touch_drawn_key = None;
        }
    }

    /// Desenha a camada touch se algo mudou; devolve a região
    /// suja pra reenvio parcial da textura (None = cache limpo,
    /// custo zero). Só o botão que acendeu/apagou redesenha.
    pub(super) fn draw_touch_layer(&mut self, canvas: &mut Canvas) -> Option<touch::Rect> {
        let (lw, lh, _) = self.touch_layout_key;
        canvas.resize(lw as usize, lh as usize);
        let key = TouchDrawnKey {
            pressed_mask: touch::mask_iter(self.touch_fingers.iter().map(|(_, b)| *b)),
            logical_w: lw,
            logical_h: lh,
            profile_signature: self.settings.touch_profile(self.kind).signature(),
            visible: self.touch_visible,
            skin_generation: self.skin_generation,
            editing: self.touch_edit,
            edit_selected: self.touch_edit_selected.index(),
            menu_open: self.menu_open,
        };
        let prev = self.touch_drawn_key;
        if prev == Some(key) {
            return None;
        }
        self.touch_drawn_key = Some(key);
        canvas.alpha_mode = true;
        // Parcial: só a máscara de pressionados mudou.
        if let Some(prev) = prev {
            let only_pressed = prev.logical_w == key.logical_w
                && prev.logical_h == key.logical_h
                && prev.profile_signature == key.profile_signature
                && prev.visible == key.visible
                && prev.skin_generation == key.skin_generation
                && prev.editing == key.editing
                && prev.edit_selected == key.edit_selected
                && prev.menu_open == key.menu_open;
            if only_pressed && self.touch_visible {
                let changed = prev.pressed_mask ^ key.pressed_mask;
                let mut dirty: Option<touch::Rect> = None;
                for z in &self.touch_zones {
                    if changed & (1 << (z.button as u16)) != 0 {
                        let r = touch::Rect { x: z.x, y: z.y, w: z.w, h: z.h }
                            .expanded_clamped(8, lw, lh);
                        dirty = Some(dirty.map_or(r, |d| d.union(r)));
                    }
                }
                if let Some(r) = dirty {
                    canvas.clear_rect(r.x, r.y, r.w, r.h);
                    self.draw_touch_region(canvas, Some(r));
                    return Some(r);
                }
                return None;
            }
        }
        canvas.fill(0);
        if self.touch_visible {
            self.draw_touch(canvas);
        }
        Some(touch::Rect { x: 0, y: 0, w: lw, h: lh })
    }

    /// Evento touch em coordenada lógica. No menu, os botões
    /// viram navegação; no jogo, alimentam o Input (multitouch).
    /// `held` = dedo continua na tela (down/motion); `pressed` =
    /// só o toque inicial dispara ação de menu — motion arrastando
    /// o dedo não pode repetir navegação/confirmar sem parar.
    pub(super) fn touch_event(&mut self, finger: i64, x: i32, y: i32, held: bool, pressed: bool, canvas: &Canvas) {
        // Fora do Android/--touch, dedo/mouse não liga o overlay
        // nem alimenta o jogo (Linux/Windows: clique é clique).
        if !self.touch_allowed {
            return;
        }
        // Controle conectado: toque não ressuscita o overlay
        // (só o modo de edição, aberto pelo menu, mostra).
        if self.pad_connected && !self.touch_edit {
            return;
        }
        self.touch_visible = true;
        if self.touch_edit {
            self.touch_edit_event(finger, x, y, held, pressed);
            return;
        }
        self.touch_fingers.retain(|(id, _)| *id != finger);
        let button = if held { touch::hit_zones(&self.touch_zones, x, y) } else { None };
        if let Some(b) = button {
            self.touch_fingers.push((finger, b));
        }
        self.refresh_touch();
        if !pressed {
            return;
        }
        match button {
            // Select segurado + L/R = carregar/salvar estado,
            // igual ao controle físico (só no jogo; no menu L/R
            // troca de aba). Combo consumido.
            Some(b @ (TouchButton::L | TouchButton::R))
                if !self.menu_open && self.touch.select =>
            {
                self.touch_fingers.retain(|(_, f)| {
                    !matches!(f, TouchButton::Select | TouchButton::L | TouchButton::R)
                });
                self.refresh_touch();
                self.handle_action(
                    if b == TouchButton::R { Action::Save } else { Action::Load },
                    canvas,
                );
            }
            Some(TouchButton::Menu) => self.handle_action(Action::Menu, canvas),
            Some(b) if self.menu_open => {
                let action = match b {
                    TouchButton::Up => Some(Action::Up),
                    TouchButton::Down => Some(Action::Down),
                    TouchButton::Left => Some(Action::Left),
                    TouchButton::Right => Some(Action::Right),
                    TouchButton::A => Some(Action::Confirm),
                    TouchButton::B => Some(Action::Back),
                    TouchButton::L => Some(Action::TabPrev),
                    TouchButton::R => Some(Action::TabNext),
                    _ => None,
                };
                if let Some(a) = action {
                    self.handle_action(a, canvas);
                }
            }
            _ => {}
        }
    }

    /// Toque no modo de edição: pressionar seleciona e arrasta
    /// (grade de 4px); segundo dedo sobre o selecionado cicla o
    /// tamanho dele; soltar grava. MENU arrastado também move —
    /// sair é pelo botão MENU físico/B/Esc ou toque duplo nele
    /// sem arrastar (ver `touch_edit_tap_menu`).
    pub(super) fn touch_edit_event(&mut self, finger: i64, x: i32, y: i32, held: bool, pressed: bool) {
        let (lw, lh, _) = self.touch_layout_key;
        let orientation = Orientation::of(lw, lh);
        let kind = self.kind;
        if pressed {
            if let Some(button) = touch::hit_zones(&self.touch_zones, x, y) {
                if button == TouchButton::Menu
                    && self.touch_edit_selected == TouchButton::Menu
                    && self
                        .touch_edit_menu_tap
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(700))
                {
                    self.touch_edit_menu_tap = None;
                    self.exit_touch_edit();
                    return;
                }
                if button == TouchButton::Menu {
                    self.touch_edit_menu_tap = Some(Instant::now());
                }
                if self.touch_edit_drag.is_some() && button == self.touch_edit_selected {
                    // Segundo dedo no mesmo botão: tamanho +10%
                    // (volta pra 60% depois de 160%).
                    let adjust = &mut self
                        .settings
                        .touch_profile_mut(kind)
                        .adjusts_mut(orientation)[button.index()];
                    adjust.size_pct = if adjust.size_pct >= 160 {
                        60
                    } else {
                        adjust.size_pct + 10
                    };
                    self.set_touch_layout(lw, lh);
                    self.touch_drawn_key = None;
                    self.overlay_key = None;
                    return;
                }
                self.touch_edit_selected = button;
                if let Some(zone) = self.touch_zones.iter().find(|z| z.button == button) {
                    self.touch_edit_drag =
                        Some((finger, zone.x + zone.w / 2 - x, zone.y + zone.h / 2 - y));
                }
            }
            self.touch_drawn_key = None;
            self.overlay_key = None;
            return;
        }
        if held {
            if let Some((drag_finger, grab_dx, grab_dy)) = self.touch_edit_drag {
                if drag_finger == finger {
                    let selected = self.touch_edit_selected;
                    // Centro desejado com snap de 4px; o ajuste é
                    // o delta pro centro base (sem ajuste).
                    let base_profile = {
                        let mut p = *self.settings.touch_profile(kind);
                        p.adjusts_mut(orientation)[selected.index()] =
                            touch::TouchAdjust::default();
                        p
                    };
                    let base = touch::layout_profile(lw, lh, &base_profile)
                        .into_iter()
                        .find(|z| z.button == selected);
                    if let Some(base) = base {
                        // Snap no deslocamento (não na grade
                        // absoluta, que dependeria da paridade do
                        // centro base).
                        let snap = |v: i32| (v as f32 / 4.0).round() as i32 * 4;
                        let cx = base.x + base.w / 2
                            + snap(x + grab_dx - (base.x + base.w / 2));
                        let cy = base.y + base.h / 2
                            + snap(y + grab_dy - (base.y + base.h / 2));
                        let adjust = &mut self
                            .settings
                            .touch_profile_mut(kind)
                            .adjusts_mut(orientation)[selected.index()];
                        adjust.dx = (cx - (base.x + base.w / 2)).clamp(-320, 320);
                        adjust.dy = (cy - (base.y + base.h / 2)).clamp(-320, 320);
                        self.set_touch_layout(lw, lh);
                        self.touch_drawn_key = None;
                        self.overlay_key = None;
                    }
                }
            }
            return;
        }
        // Soltou: fim do arrasto grava o layout.
        if matches!(self.touch_edit_drag, Some((f, _, _)) if f == finger) {
            self.touch_edit_drag = None;
            self.persist_settings();
        }
    }

    /// Segundo plano (Android): grava save e suspende o loop.
    pub(super) fn enter_background(&mut self) {
        if !self.suspended {
            self.suspended = true;
            self.touch_fingers.clear();
            self.refresh_touch();
            self.kb = Input::default();
            self.pad = Input::default();
            self.save_battery();
        }
    }

    pub(super) fn enter_foreground(&mut self) {
        if self.suspended {
            self.suspended = false;
            self.resync = true;
        }
    }
}

// ---------- Entrada e loop principal ----------
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    Up, Down, Left, Right, Confirm, Back, Menu, Save, Load, Shot, TabPrev, TabNext,
}

impl App {
    pub(super) fn handle_action(&mut self, action: Action, canvas: &Canvas) {
        if self.touch_edit {
            self.touch_edit_action(action);
            return;
        }
        if self.menu_open {
            if self.confirm_restore && (!matches!(action,Action::Confirm) || self.message_frames == 0) {
                self.confirm_restore = false;
                self.message_frames = 0;
            }
            if self.confirm_hardcore && !matches!(action, Action::Confirm) {
                self.confirm_hardcore = false;
            }
            if self.cheat_list_open {
                match action {
                    Action::Up => self.cheat_list_move(-1),
                    Action::Down => self.cheat_list_move(1),
                    Action::Left => self.cheat_list_move(-(Self::CHEAT_LIST_ROWS as i32)),
                    Action::Right => self.cheat_list_move(Self::CHEAT_LIST_ROWS as i32),
                    Action::Confirm => self.toggle_cheat(),
                    Action::Back => self.cheat_list_open = false,
                    Action::Menu => {
                        self.cheat_list_open = false;
                        self.menu_open = false;
                    }
                    _ => {}
                }
                return;
            }
            let rows = self.menu_rows(self.tab);
            match action {
                Action::Up => {
                    self.selected[self.tab] = (self.selected[self.tab] + rows - 1) % rows
                }
                Action::Down => self.selected[self.tab] = (self.selected[self.tab] + 1) % rows,
                Action::Left => self.menu_adjust(-1),
                Action::Right => self.menu_adjust(1),
                Action::TabPrev => self.tab = (self.tab + 4) % 5,
                Action::TabNext => self.tab = (self.tab + 1) % 5,
                Action::Confirm => self.menu_confirm(canvas),
                Action::Back | Action::Menu => {
                    self.cheat_list_open = false;
                    self.menu_open = false;
                }
                _ => {}
            }
        } else {
            match action {
                Action::Menu => {
                    self.menu_open = true;
                    self.tab = TAB_JOGO;
                    self.selected[TAB_JOGO] = 0;
                    self.save_battery();
                }
                Action::Save => self.save_state(),
                Action::Load => self.load_state(),
                Action::Shot => { let _ = canvas; self.screenshot() }
                _ => {}
            }
        }
    }

    pub(super) fn key(&mut self, sym: i32, down: bool, repeat: bool, canvas: &Canvas) {
        if down && sym == 27 && self.pad_capture.is_some() {
            self.pad_capture = None;
            self.say("Remapeamento cancelado");
            self.overlay_key = None;
            return;
        }
        // Teclas de jogo (estado)
        match sym {
            1073741903 => self.kb.right = down,
            1073741904 => self.kb.left = down,
            1073741905 => self.kb.down = down,
            1073741906 => self.kb.up = down,
            120 => self.kb.a = down,
            122 => self.kb.b = down,
            113 => self.kb.l = down,
            119 => self.kb.r = down,
            13 => self.kb.start = down,          // Enter
            1073742049 | 1073742053 => self.kb.select = down, // Shift
            9 => {                               // Tab = R2 do teclado
                if down && !repeat && !self.menu_open && self.kb.select {
                    self.kb.select = false;
                    self.toggle_speed_fixed();
                } else {
                    self.fast_forward = down;
                }
            }
            8 => {                               // Backspace = rewind
                if down && !self.kb_rewind && !self.menu_open {
                    if self.hardcore {
                        self.say("Hardcore: rewind bloqueado");
                    } else if !self.settings.rewind {
                        self.say("Rewind desligado (aba Controles)");
                    }
                }
                self.kb_rewind = down;
            }
            _ => {}
        }
        if !down || repeat {
            return;
        }
        // Shift+W/Q = Select+R1/L1 (salvar/carregar estado), só
        // no jogo; no menu Q/W troca de aba. Combo consumido.
        if !self.menu_open && self.kb.select && matches!(sym, 113 | 119) {
            self.kb.select = false;
            self.kb.l = false;
            self.kb.r = false;
            self.handle_action(
                if sym == 119 { Action::Save } else { Action::Load },
                canvas,
            );
            return;
        }
        let action = match sym {
            27 => Some(if self.menu_open || self.touch_edit { Action::Back } else { Action::Menu }), // Esc
            1073741906 => Some(Action::Up),
            1073741905 => Some(Action::Down),
            1073741904 => Some(Action::Left),
            1073741903 => Some(Action::Right),
            13 | 120 => Some(Action::Confirm),
            122 => Some(Action::Back),
            1073741886 => Some(Action::Save),  // F5
            1073741889 => Some(Action::Load),  // F8
            1073741882 => Some(Action::Shot),  // F1
            1073741883 => { self.settings.show_fps = !self.settings.show_fps; self.persist_settings(); None } // F2
            112 => Some(Action::Menu),
            113 => Some(Action::TabPrev), // Q
            119 => Some(Action::TabNext), // W
            _ => None,
        };
        if let Some(a) = action {
            // No jogo, setas/X/Z/Enter são do jogo, não do menu
            if self.menu_open || self.touch_edit || matches!(a, Action::Menu | Action::Save | Action::Load | Action::Shot) {
                self.handle_action(a, canvas);
            }
        }
    }

    pub(super) fn pad_button(&mut self, button: u8, down: bool, canvas: &Canvas) {
        // SDL_GameControllerButton: A0 B1 X2 Y3 Back4 Guide5 Start6
        // L3=7 R3=8 L=9 R=10 Up11 Down12 Left13 Right14 (+15..20)
        if (button as usize) < self.pad_buttons_held.len() {
            self.pad_buttons_held[button as usize] = down;
        }
        // Captura de remapeamento: o próximo botão apertado vira
        // o botão da ação; conflito avisa e mantém o anterior.
        if down {
            if let Some((target, _)) = self.pad_capture.take() {
                let guid = self.pad_guid.clone();
                match self.settings.pad_profile_mut(&guid).assign(target, button) {
                    Ok(()) => {
                        self.refresh_pad();
                        self.persist_settings();
                        self.say(format!(
                            "{} = {}", target.label(), pad_button_label(button as i16)
                        ));
                    }
                    Err(owner) => self.say(format!(
                        "{} já é {} — mapeamento mantido",
                        pad_button_label(button as i16), owner.label()
                    )),
                }
                self.overlay_key = None;
                return;
            }
        }
        let profile = self.settings.pad_profile(&self.pad_guid);
        let action = profile.action_of(button);
        let was_rewind = self.pad_rewind;
        self.refresh_pad();
        if down && self.pad_rewind && !was_rewind && !self.menu_open {
            if self.hardcore {
                self.say("Hardcore: rewind bloqueado");
            } else if !self.settings.rewind {
                self.say("Rewind desligado (aba Controles)");
            }
        }
        if !down {
            return;
        }
        // Combos estilo DraStic-KK / Arch-R: botão de Menu do mapa,
        // Guide (se não remapeado), Select+X ou Select+Start.
        let combo_menu = action == Some(PadAction::Menu)
            || (button == 5 && action.is_none())
            || (self.pad.select && (button == 2 || action == Some(PadAction::Start)));
        if combo_menu && !self.touch_edit {
            self.handle_action(Action::Menu, canvas);
            return;
        }
        // Select+R salva / Select+L carrega o slot atual, só no
        // jogo: no menu, L/R continua trocando de aba. O combo é
        // consumido (Select/L/R não chegam ao jogo enquanto
        // segurados) e o retorno é a mensagem na tela.
        if !self.menu_open && self.pad.select
            && matches!(action, Some(PadAction::L) | Some(PadAction::R)) {
            self.pad.select = false;
            self.pad.l = false;
            self.pad.r = false;
            self.handle_action(
                if action == Some(PadAction::R) { Action::Save } else { Action::Load },
                canvas,
            );
            return;
        }
        if self.menu_open || self.touch_edit {
            let menu_action = match action {
                Some(PadAction::Up) => Some(Action::Up),
                Some(PadAction::Down) => Some(Action::Down),
                Some(PadAction::Left) => Some(Action::Left),
                Some(PadAction::Right) => Some(Action::Right),
                Some(PadAction::L) => Some(Action::TabPrev),
                Some(PadAction::R) => Some(Action::TabNext),
                Some(PadAction::A) => Some(Action::Confirm),
                Some(PadAction::B) => Some(Action::Back),
                // Aliases de navegação quando A/B foram remapeados
                // pra longe: X confirma, Y volta (se livres).
                None if button == 2 => Some(Action::Confirm),
                None if button == 3 => Some(Action::Back),
                _ => None,
            };
            if let Some(a) = menu_action {
                self.handle_action(a, canvas);
            }
        }
    }
}
