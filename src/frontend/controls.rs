//! Entrada: controle, teclado, touch/skins e ações do menu
//! (extraído de frontend.rs na 0.19.5, sem mudar comportamento).
use super::*;

impl App {
    /// Controle removido: zera botões/eixos pra não ficar botão
    /// preso; o fechamento do ponteiro é do Sdl::close_controller.
    pub(super) fn controller_removed(&mut self) {
        self.pad = Input::default();
        self.pad_rewind = false;
        self.r2_held = false;
        self.r2_combo = false;
        self.axis_x = 0;
        self.axis_y = 0;
    }

    pub(super) fn current_input(&self) -> Input {
        let mut i = self.kb;
        let p = self.pad;
        i.a |= p.a; i.b |= p.b; i.select |= p.select; i.start |= p.start;
        i.right |= p.right || self.axis_x > 12000;
        i.left |= p.left || self.axis_x < -12000;
        i.down |= p.down || self.axis_y > 12000;
        i.up |= p.up || self.axis_y < -12000;
        i.l |= p.l; i.r |= p.r;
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
    pub(super) fn set_touch_layout(&mut self, logical_w: i32, logical_h: i32) {
        let profile = *self.settings.touch_profile(self.kind);
        let key = (logical_w, logical_h, profile.signature());
        if key != self.touch_layout_key {
            self.touch_layout_key = key;
            self.touch_zones = touch::layout_profile(logical_w, logical_h, &profile);
            self.touch_drawn_key = None;
        }
    }

    /// Desenha a camada touch se algo mudou; devolve true se a
    /// textura precisa ser reenviada.
    pub(super) fn draw_touch_layer(&mut self, canvas: &mut Canvas) -> bool {
        let (lw, lh, _) = self.touch_layout_key;
        canvas.resize(lw as usize, lh as usize);
        let key = TouchDrawnKey {
            pressed_mask: touch::mask(
                &self.touch_fingers.iter().map(|(_, b)| *b).collect::<Vec<_>>(),
            ),
            logical_w: lw,
            logical_h: lh,
            profile_signature: self.settings.touch_profile(self.kind).signature(),
            visible: self.touch_visible,
            skin_generation: self.skin_generation,
            editing: self.touch_edit,
            edit_selected: self.touch_edit_selected.index(),
        };
        if self.touch_drawn_key == Some(key) {
            return false;
        }
        self.touch_drawn_key = Some(key);
        canvas.alpha_mode = true;
        canvas.fill(0);
        if self.touch_visible {
            self.draw_touch(canvas);
        }
        true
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
        // L3=7 R3=8 L=9 R=10 Up11 Down12 Left13 Right14
        match button {
            0 | 2 => self.pad.a = down,   // A e X
            1 | 3 => self.pad.b = down,   // B e Y
            4 => self.pad.select = down,
            6 => self.pad.start = down,
            9 => self.pad.l = down,
            10 => self.pad.r = down,
            11 => self.pad.up = down,
            12 => self.pad.down = down,
            13 => self.pad.left = down,
            14 => self.pad.right = down,
            8 => {                               // R3 = rewind
                if down && !self.pad_rewind && !self.menu_open {
                    if self.hardcore {
                        self.say("Hardcore: rewind bloqueado");
                    } else if !self.settings.rewind {
                        self.say("Rewind desligado (aba Controles)");
                    }
                }
                self.pad_rewind = down;
            }
            _ => {}
        }
        if !down {
            return;
        }
        // Combos estilo DraStic-KK / Arch-R
        let combo_menu = (self.pad.select && (button == 2 || button == 6))
            || button == 7   // L3
            || button == 5;  // Guide/FN
        if combo_menu {
            self.handle_action(Action::Menu, canvas);
            return;
        }
        // Select+R1 salva / Select+L1 carrega o slot atual, só no
        // jogo: no menu, L/R continua trocando de aba. O combo é
        // consumido (Select/L/R não chegam ao jogo enquanto
        // segurados) e o retorno é a mensagem na tela do
        // save/load (slot, vazio ou bloqueado no hardcore).
        if !self.menu_open && self.pad.select && matches!(button, 9 | 10) {
            self.pad.select = false;
            self.pad.l = false;
            self.pad.r = false;
            self.handle_action(
                if button == 10 { Action::Save } else { Action::Load },
                canvas,
            );
            return;
        }
        if self.menu_open || self.touch_edit {
            let action = match button {
                11 => Some(Action::Up),
                12 => Some(Action::Down),
                13 => Some(Action::Left),
                14 => Some(Action::Right),
                9 => Some(Action::TabPrev),
                10 => Some(Action::TabNext),
                0 => Some(Action::Confirm),
                1 => Some(Action::Back),
                _ => None,
            };
            if let Some(a) = action {
                self.handle_action(a, canvas);
            }
        }
    }
}
