//! Frontend SDL2 com menu grande em PT-BR (640x480, pensado pro R36S).
//!
//! Sem crate externa: FFI direto pra libSDL2, que já existe no Arch-R.
//! O jogo vai numa textura em tamanho nativo (240x160 / 160x144) e a
//! GPU escala pro dst rect — no Cortex-A35 do R36S, escalar 640x480 por
//! software a cada quadro custava vários ms. Menu/FPS/mensagem vão num
//! overlay 640x480 transparente, reenviado só quando muda. O canvas
//! software 640x480 continua existindo pra screenshot.
//!
//! Controles:
//! - Menu: L3, Guide, Select+X, Select+Start ou Esc
//! - Estado: Select+R1 salva e Select+L1 carrega o slot atual
//! - Velocidade: segurar R2 acelera pra velocidade do menu
//!   (2x/4x; menu em 1x/0,5x usa 2x), soltar volta ao normal;
//!   Select+R2 fixa a velocidade aumentada (liga/desliga)
//!   (fora do menu; ao abrir, carrega o estado mais recente se
//!   a opção estiver ligada — nunca no hardcore)
//! - Jogo: D-pad/analógico, A/B/X/Y (X/Y = A/B turbo simples: mapeiam
//!   pra A/B), L/R, Select, Start
//! - Teclado: setas, X=A, Z=B, Q/W=L/R, Enter=Start, Shift=Select,
//!   Tab segurado = fast-forward, F5/F8 = salvar/carregar estado,
//!   Backspace ou R3 segurado = rewind (task 85; bloqueado no
//!   modo hardcore, task 84)
//! - No menu (abas Vídeo/Áudio/Controles/Jogo/Sistema): cima/baixo
//!   navega, esquerda/direita ajusta, L/R (ou Q/W) troca de aba,
//!   A/Enter confirma, B/Esc volta. Ajustes persistem por jogo
//!   (`<rom>.cfg`) ou no global, conforme a aba Sistema.

mod browser;
use capixaba_frontend::covers;
mod jpeg;
mod canvas;
use capixaba_frontend::{cheats, color};
mod config;
mod controls;
mod menu_draw;
mod sdl;
mod session;
mod skin;
mod storage;
mod touch;
use canvas::Canvas;
#[cfg(test)]
use controls::Action;
use sdl::*;
pub use session::{play, play_without_rom};
use session::{audio_ready_alvo, truncate_to_width};
#[cfg(test)]
use session::{audio_ready, auto_skip, frame_deadline, skip_render_for_step};
use touch::{Orientation, PortraitArt, PortraitHand, TouchButton, TouchTheme};
use color::{apply_ghosting, filter_pixels, upscale2x, ColorLut};
use config::{pad_button_label, PadAction, ScaleMode, Scope, Settings, Smoothing, UpscaleMode};
use cheats::CheatEntry;
use browser::{Browser, Library, Mode as BrowserMode};
use storage::{Battery, write_atomic};
use crate::font;
use capixaba_emu::{make_system_arc, title_of, Input, Kind, System};
use std::sync::Arc;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const SCREEN_W: usize = 640;
pub const SCREEN_H: usize = 480;

/// No R36S/Arch-R quem escolhe o jogo é o EmulationStation:
/// "Trocar de jogo" não pode aparecer no menu (pedido do
/// Marcelo). Detecção robusta, nesta ordem:
/// 1. `CAPIXABA_PLATFORM=r36s|archr` (launchers do instalador e
///    sessões PGO/LOG gravam isso) esconde; qualquer outro valor
///    explícito (`pc`, `android`, `windows`...) mostra — serve de
///    override pra testar no aparelho/PC.
/// 2. Sem a env: Linux não-Android + aarch64 + SDL kmsdrm é o
///    caminho do R36S (PC x86_64, Windows e Android nunca caem
///    aqui; Android é aarch64 mas `target_os` é "android").
fn hide_switch_game(platform: Option<&str>, video_driver: Option<&str>, os: &str, arch: &str) -> bool {
    if let Some(platform) = platform {
        let platform = platform.trim().to_ascii_lowercase();
        if !platform.is_empty() {
            return matches!(platform.as_str(), "r36s" | "archr" | "arch-r");
        }
    }
    os == "linux"
        && arch == "aarch64"
        && video_driver.is_some_and(|d| d.trim().eq_ignore_ascii_case("kmsdrm"))
}

fn hide_switch_game_env() -> bool {
    hide_switch_game(
        std::env::var("CAPIXABA_PLATFORM").ok().as_deref(),
        std::env::var("SDL_VIDEODRIVER").ok().as_deref(),
        std::env::consts::OS,
        std::env::consts::ARCH,
    )
}

// ---------- App / menu ----------
/// Frameskip: Auto por padrão em novas configurações. Auto pula a
/// renderização quando o quadro anterior estourou o orçamento
/// (máx. 2 seguidos); fixo pula N de cada N+1. Timing e áudio
/// rodam sempre — só a PPU não desenha.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Frameskip {
    #[default]
    Off,
    Auto,
    Fixed(u8),
}

impl Frameskip {
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "off" | "0" | "nao" | "não" => Some(Self::Off),
            "auto" => Some(Self::Auto),
            "1" => Some(Self::Fixed(1)),
            "2" => Some(Self::Fixed(2)),
            _ => None,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Off => "Desligado",
            Self::Auto => "Auto",
            Self::Fixed(1) => "1",
            _ => "2",
        }
    }
    fn cycle(self, dir: i32) -> Self {
        let all = [Self::Off, Self::Auto, Self::Fixed(1), Self::Fixed(2)];
        let i = all.iter().position(|&f| f == self).unwrap_or(0) as i32;
        all[(i + dir).rem_euclid(4) as usize]
    }
}

pub struct PlayOptions {
    pub fullscreen: bool,
    pub start_in_menu: bool,
    /// Aba inicial do menu: 0 Vídeo, 1 Áudio, 2 Controles, 3 Jogo, 4 Sistema.
    pub start_tab: usize,
    pub max_frames: Option<u64>,
    pub screenshot: Option<PathBuf>,
    pub fit_screen: bool,
    pub perf_log: Option<PathBuf>,
    pub frameskip: Frameskip,
    /// --frameskip foi passado explicitamente (sobrescreve o config).
    pub frameskip_set: bool,
    /// Pasta do config global (testes); None = resolução padrão.
    pub config_dir: Option<PathBuf>,
    /// Pasta inicial do navegador de ROMs (task 68).
    pub start_dir: Option<PathBuf>,
    /// --menu=cheats: abre direto na lista de cheats (0.19.3).
    pub start_cheat_list: bool,
    /// Mostra controles touch desde o início (Android sempre;
    /// --touch no PC/tablet pra testar o overlay).
    pub touch: bool,
}

impl Default for PlayOptions {
    fn default() -> Self {
        Self {
            fullscreen: false,
            start_in_menu: false,
            start_tab: TAB_JOGO,
            max_frames: None,
            screenshot: None,
            fit_screen: false,
            perf_log: None,
            frameskip: Frameskip::Auto,
            frameskip_set: false,
            config_dir: None,
            start_dir: None,
            start_cheat_list: false,
            touch: false,
        }
    }
}

#[derive(PartialEq, Clone)]
struct OverlayKey {
    menu_open: bool,
    tab: usize,
    selected: [usize; 5],
    menu_advanced: [bool; 5],
    settings_sig: u64,
    scope: Scope,
    cheat_index: usize,
    cheat_list_open: bool,
    cheat_scroll: usize,
    cheats_sig: u64,
    confirm_restore: bool,
    hardcore: bool,
    confirm_hardcore: bool,
    hide_switch_game: bool,
    pad_connected: bool,
    pad_name_sig: u64,
    pad_capture: Option<PadAction>,
    pad_remap_target: usize,
    touch_allowed: bool,
    touch_edit: bool,
    touch_edit_selected: usize,
    skin_count: usize,
    rewinding: bool,
    boost: Option<u32>,
    fps_bits: u64,
    message_sig: u64,
    message_visible: bool,
}

pub const TAB_JOGO: usize = 0;
pub const TAB_VIDEO: usize = 1;
pub const TAB_AUDIO: usize = 2;
pub const TAB_CONTROLES: usize = 3;
pub const TAB_SISTEMA: usize = 4;
const TABS: [&str; 5] = ["JOGO", "VÍDEO", "ÁUDIO", "CONTROLES", "SISTEMA"];
/// Linha sentinela do expansor "Avançado" (não é ajuste lógico).
const MENU_ADVANCED_ROW: usize = usize::MAX;
// Vídeo: Escala, Posição vertical, Suavização, Filtro LCD, Scanlines,
// Correção de cor, Saturação, Brilho, Contraste, Gamma, Paleta GB
// Áudio: Som, Volume, Canais, Latência alvo
// Controles: controle conectado (nome/GUID), remapeamento por
// GUID, zona morta, analógico, turbo, informações, Rewind
// ligado/intervalo (task 85), touch (task 92)
// Jogo: Continuar, Trocar de jogo (task 68; oculta no
// R36S/Arch-R — quem lança é o EmulationStation), Salvar estado,
// Carregar estado, Slot, Carregar estado ao iniciar, Velocidade,
// Frameskip, Frameskip 2x/4x, Cheats, Tirar foto, Reiniciar
// jogo, Modo hardcore
// (task 84), Restaurar backup
// Sistema: Salvar ajustes em, Mostrar FPS,
// Restaurar padrões, Sair (capas sempre automáticas)

/// Teto de RAM do anel de rewind (task 85): estado GBA ~400 KB,
/// então ~60 capturas; GB/GBC bem mais, limitado também em nº.
const REWIND_MAX_BYTES: usize = 24 * 1024 * 1024;
const REWIND_MAX_STATES: usize = 240;

/// Chave do cache da camada touch (task 92).
#[derive(Clone, Copy, PartialEq)]
struct TouchDrawnKey {
    pressed_mask: u16,
    logical_w: i32,
    logical_h: i32,
    profile_signature: u64,
    visible: bool,
    skin_generation: u64,
    editing: bool,
    edit_selected: usize,
    menu_open: bool,
}

struct App {
    battery: Option<Battery>,
    save_rx: Option<std::sync::mpsc::Receiver<(Battery, std::io::Result<()>)>>,
    confirm_restore: bool,
    /// Modo hardcore ativo nesta sessão (task 84). Só muda com
    /// reset confirmado no menu; `settings.hardcore` é o desejo
    /// persistido por jogo.
    hardcore: bool,
    confirm_hardcore: bool,
    /// Anel de estados do rewind (task 85), só em memória.
    rewind_ring: std::collections::VecDeque<Vec<u8>>,
    rewind_bytes: usize,
    rewind_since: u32,
    kb_rewind: bool,
    pad_rewind: bool,
    rewind_pop_wait: u32,
    /// Alterna quadro sim/não na câmera lenta 0,5×.
    slow_toggle: bool,
    cheats: Vec<CheatEntry>,
    cheat_index: usize,
    /// Tela de lista de cheats aberta sobre o menu (0.19.3).
    cheat_list_open: bool,
    /// Primeira linha visível da lista de cheats (rolagem).
    cheat_scroll: usize,
    /// Backup pré-cheat já feito nesta sessão (task 70).
    cheat_backup_done: bool,
    sys: Box<dyn System>,
    rom: Arc<[u8]>,
    kind: Kind,
    rom_path: PathBuf,
    game_title: String,
    menu_open: bool,
    tab: usize,
    selected: [usize; 5],
    /// "Avançado" expandido por aba (só sessão, não persiste).
    menu_advanced: [bool; 5],
    settings: Settings,
    scope: Scope,
    global_cfg: PathBuf,
    /// Global reserva (XDG/HOME) se o destino principal não
    /// aceitar escrita (pasta do exe/ROM somente leitura).
    fallback_cfg: PathBuf,
    lut: Option<ColorLut>,
    message: String,
    message_frames: u32,
    kb: Input,
    pad: Input,
    /// Touch (task 89): botões atuais + dedo->botão, pra multitouch.
    touch: Input,
    touch_fingers: Vec<(i64, TouchButton)>,
    /// Touch só existe no Android ou com --touch explícito;
    /// clique de mouse no Linux/Windows não liga o overlay.
    touch_allowed: bool,
    touch_visible: bool,
    /// Zonas do layout vigente (canvas lógico dinâmico).
    touch_zones: Vec<touch::Zone>,
    /// (largura, altura, assinatura do perfil) do layout vigente.
    touch_layout_key: (i32, i32, u64),
    /// Chave da camada touch desenhada por último (cache: sem
    /// mudança, nenhum redesenho/reenvio por quadro).
    touch_drawn_key: Option<TouchDrawnKey>,
    /// PNGs da skin personalizada (task 92), decodificados uma vez.
    skin_images: skin::SkinImages,
    skin_generation: u64,
    /// Modo de edição das posições touch (arrastar botões).
    touch_edit: bool,
    touch_edit_selected: TouchButton,
    /// (dedo, deslocamento do centro) do arrasto em curso.
    touch_edit_drag: Option<(i64, i32, i32)>,
    /// Toque duplo no MENU sai do modo de edição (só touch).
    touch_edit_menu_tap: Option<Instant>,
    /// App em segundo plano (Android): loop suspenso, save gravado.
    suspended: bool,
    axis_x: i16,
    axis_y: i16,
    axis_rx: i16,
    axis_ry: i16,
    /// Controle conectado (task 67): nome/GUID do SDL, botões
    /// físicos segurados (recalcula o Input pelo mapa vigente,
    /// sem botão preso ao remapear/desconectar) e captura de
    /// remapeamento em curso.
    pad_connected: bool,
    pad_name: String,
    pad_guid: String,
    pad_buttons_held: [bool; 32],
    pad_hat: u8,
    pad_remap_target: usize,
    pad_capture: Option<(PadAction, Instant)>,
    fast_forward: bool,
    /// R2 (gatilho direito) segurado: acelera enquanto segurar.
    r2_held: bool,
    /// R2 veio de combo Select+R2: não conta como segurar até soltar.
    r2_combo: bool,
    /// Velocidade aumentada fixa (Select+R2 alterna).
    speed_fixed: bool,
    resync: bool,
    quit: bool,
    /// Menu pediu o navegador pra trocar de jogo (task 68).
    open_browser: bool,
    /// R36S/Arch-R: sem "Trocar de jogo" no menu.
    hide_switch_game: bool,
    frames: u64,
    /// Framebuffer convertido (paleta cinza/LUT) em tamanho nativo.
    fb_scratch: Vec<u32>,
    /// Ghosting LCD (63): quadro anterior, reutilizado.
    ghost_prev: Vec<u32>,
    /// Saída xBR/hqx 2x (78), reutilizada.
    upscale_scratch: Vec<u32>,
    /// Capa local/cache pra área livre do retrato (93),
    /// decodificada uma vez na abertura — nunca por quadro.
    portrait_cover: Option<skin::Image>,
    /// Assinatura do overlay desenhado por último (evita redesenhar/
    /// reenviar 640x480 quando nada mudou).
    overlay_key: Option<OverlayKey>,
    fps_value: f64,
    fps_count: u32,
    fps_since: Instant,
}

impl App {
    fn new(rom: Arc<[u8]>, kind: Kind, rom_path: PathBuf, opts: &PlayOptions) -> std::io::Result<Self> {
        let game_title = {
            let t = title_of(&rom, kind);
            if t.is_empty() {
                rom_path.file_stem().map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "JOGO".into())
            } else {
                t
            }
        };
        let mut sys = make_system_arc(rom.clone(), kind);
        let (battery, notice) = Battery::open(&rom_path, sys.as_mut())?;
        // Ajustes: global, depois por jogo; CLI explícita por cima
        // (sem gravar — só o menu persiste).
        let global_cfg = match &opts.config_dir {
            Some(dir) => dir.join("capixaba-emu.cfg"),
            None => config::global_path(),
        };
        let fallback_cfg = config::fallback_global_path();
        let mut settings = config::load(&rom_path, &global_cfg, &fallback_cfg);
        if opts.fit_screen {
            settings.scale = ScaleMode::Preencher;
        }
        if opts.frameskip_set {
            settings.frameskip = opts.frameskip;
        }
        let skin_images = skin::load(&skin::skin_dirs(&global_cfg, &rom_path), kind);
        let touch_profile = *settings.touch_profile(kind);
        sys.set_solar_level(settings.solar_level);
        let hardcore = settings.hardcore;
        if hardcore && settings.speed == 0 {
            settings.speed = 1; // câmera lenta é bloqueada (task 84)
        }
        let lut = settings.color_active().then(|| ColorLut::build(&settings.color_params()));
        // Cheats (task 70): banco por código/CRC/nome + manual
        // `.cheats` ao lado da ROM, que sobrescreve o banco em
        // nome igual. Cada entrada é validada pelo core; código
        // que o motor não executa (criptografado/condicional,
        // task 71) descarta a entrada inteira.
        let mut cheats: Vec<CheatEntry> = Vec::new();
        for entry in cheats::load_bank(&rom, kind, &rom_path) {
            let codes: Vec<&str> = entry.codes.iter().map(String::as_str).collect();
            if sys.configure_cheats(&codes) {
                cheats.push(entry);
            }
        }
        match std::fs::read_to_string(rom_path.with_extension("cheats")) {
            Ok(file) => {
                for (i,line) in file.lines().enumerate() {
                    let (code, name) = match line.split_once('#') {
                        Some((c, n)) if !n.trim().is_empty() => (c.trim(), n.trim()),
                        _ => (line.trim(), line.trim()),
                    };
                    if code.is_empty() { continue; }
                    let Some(normalized) = cheats::normalize_code(code, kind) else {
                        eprintln!("Cheat inválido na linha {}", i+1);
                        continue;
                    };
                    if sys.configure_cheats(&[&normalized]) {
                        cheats.retain(|c| c.name != name);
                        cheats.push(CheatEntry {
                            name: name.to_owned(),
                            codes: vec![normalized],
                            on: false,
                            manual: true,
                        });
                    } else {
                        eprintln!("Cheat inválido na linha {}", i+1);
                    }
                }
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => eprintln!("Cheats: {e}"),
            _ => {}
        }
        sys.configure_cheats(&[]);
        // Persistência por jogo: nomes ligados na última sessão.
        let enabled = cheats::load_enabled(&rom_path);
        for entry in &mut cheats {
            entry.on = enabled.iter().any(|n| n == &entry.name);
        }
        let portrait_cover = {
            let cache = global_cfg.parent().map(|d| d.join("capas"));
            browser::cover_path(&rom_path)
                .or_else(|| cache.as_deref().and_then(|c| covers::cached_path(c, &rom_path)))
                .and_then(|p| browser::decode_cover(&p))
                .map(|(w, h, px)| skin::Image {
                    w, h,
                    px: px.into_iter().map(|v| v | 0xFF00_0000).collect(),
                })
        };
        let mut app = Self {
            battery: Some(battery),
            save_rx: None,
            confirm_restore: false,
            hardcore,
            confirm_hardcore: false,
            rewind_ring: std::collections::VecDeque::new(),
            rewind_bytes: 0,
            rewind_since: 0,
            kb_rewind: false,
            pad_rewind: false,
            rewind_pop_wait: 0,
            slow_toggle: false,
            cheats,
            cheat_index: 0,
            cheat_list_open: false,
            cheat_scroll: 0,
            cheat_backup_done: false,
            sys,
            rom,
            kind,
            rom_path,
            game_title,
            menu_open: opts.start_in_menu,
            tab: opts.start_tab.min(4),
            selected: [0; 5],
            menu_advanced: [false; 5],
            scope: settings.scope,
            settings,
            global_cfg,
            fallback_cfg,
            lut,
            message: notice.to_owned(),
            message_frames: 180,
            kb: Input::default(),
            pad: Input::default(),
            touch: Input::default(),
            touch_fingers: Vec::new(),
            touch_allowed: cfg!(target_os = "android") || opts.touch,
            touch_visible: cfg!(target_os = "android") || opts.touch,
            touch_zones: touch::layout_profile(640, 480, &touch_profile),
            touch_layout_key: (640, 480, touch_profile.signature()),
            touch_drawn_key: None,
            skin_images,
            skin_generation: 0,
            touch_edit: false,
            touch_edit_selected: TouchButton::A,
            touch_edit_drag: None,
            touch_edit_menu_tap: None,
            suspended: false,
            axis_x: 0,
            axis_y: 0,
            axis_rx: 0,
            axis_ry: 0,
            pad_connected: false,
            pad_name: String::new(),
            pad_guid: String::new(),
            pad_buttons_held: [false; 32],
            pad_hat: 0,
            pad_remap_target: 0,
            pad_capture: None,
            fast_forward: false,
            r2_held: false,
            r2_combo: false,
            speed_fixed: false,
            resync: false,
            quit: false,
            open_browser: false,
            hide_switch_game: hide_switch_game_env(),
            fb_scratch: Vec::new(),
            ghost_prev: Vec::new(),
            upscale_scratch: Vec::new(),
            portrait_cover,
            overlay_key: None,
            fps_value: 0.0,
            fps_count: 0,
            fps_since: Instant::now(),
            frames: 0,
        };
        if opts.start_cheat_list {
            app.tab = TAB_JOGO;
            app.selected[TAB_JOGO] = 6; // Cheats, recolhido
            app.open_cheat_list();
        }
        // Continuar de onde parou: estado mais recente ao abrir
        // (configurável; hardcore nunca carrega). Antes da
        // primeira captura do rewind, pra ele nascer já no ponto
        // restaurado — e sem gravar nada no .sav.
        let auto_notice = app.auto_load_state();
        if !auto_notice.is_empty() {
            if app.message.is_empty() {
                app.say(auto_notice);
            } else {
                // Não esconder aviso do save (.srm/backup/inválido).
                let combined = format!("{} • {auto_notice}", app.message);
                app.say(combined);
            }
        }
        // Primeira captura: dá pra voltar até a abertura do jogo.
        app.rewind_push();
        if app.hardcore {
            app.say("Modo hardcore: sem load, cheats, rewind ou câmera lenta");
        }
        Ok(app)
    }

    fn say(&mut self, msg: impl Into<String>) {
        self.message = msg.into();
        self.message_frames = 180;
    }

    fn state_path(&self) -> PathBuf {
        self.state_path_slot(self.settings.slot)
    }

    fn state_path_slot(&self, slot: u8) -> PathBuf {
        self.rom_path.with_extension(format!("state{slot}"))
    }

    /// Carrega o savestate mais recente (maior mtime entre os
    /// slots 1–4) ao abrir o jogo, se a opção estiver ligada.
    /// Hardcore nunca carrega. A bateria atual é preservada por
    /// cima do estado (igual ao load manual) e nada é gravado no
    /// .sav aqui. Devolve o aviso pra tela ("" = silêncio: opção
    /// desligada, hardcore ou nenhum estado guardado).
    fn auto_load_state(&mut self) -> String {
        if !self.settings.auto_load_state || self.hardcore {
            return String::new();
        }
        let mut candidates: Vec<(std::time::SystemTime, bool, u8, PathBuf)> =
            (1..=4u8)
                .filter_map(|slot| {
                    let path = self.state_path_slot(slot);
                    let modified = std::fs::metadata(&path)
                        .ok()
                        .filter(|m| m.is_file())?
                        .modified()
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    // Empate de mtime: o slot atual (último usado) vence.
                    Some((modified, slot == self.settings.slot, slot, path))
                })
                .collect();
        if candidates.is_empty() {
            return String::new();
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(b.2.cmp(&a.2)));
        // Igual ao load manual: bateria da sessão por cima do
        // estado. Sem .sav válido, a bateria do estado é a que
        // vale (recupera save apagado, como no load manual).
        let battery = self
            .battery
            .as_ref()
            .map(|b| b.has_current_save())
            .unwrap_or(false)
            .then(|| self.sys.save_ram().to_vec());
        for (_, _, slot, path) in candidates {
            let Ok(data) = std::fs::read(&path) else { continue };
            if self.sys.load_state(&data) {
                if let Some(bytes) = &battery {
                    self.sys.load_save_ram(bytes);
                }
                // Atalhos/menu continuam no slot que foi carregado.
                self.settings.slot = slot;
                self.resync = true;
                return format!("Estado {slot} carregado ao iniciar");
            }
        }
        "Estado guardado inválido — início normal".into()
    }

    /// Recolhe o save periódico em thread, se houver (espera ele
    /// terminar: caminho síncrono nunca corre com o assíncrono).
    fn collect_save_thread(&mut self) -> bool {
        let Some(rx) = self.save_rx.take() else { return true };
        match rx.recv() {
            Ok((battery, result)) => {
                self.battery = Some(battery);
                if let Err(e) = result {
                    eprintln!("Save: {e}");
                    self.say(format!("Erro ao gravar save: {e}"));
                    return false;
                }
                true
            }
            Err(_) => {
                // Thread morreu sem devolver a Battery: sem ela não
                // dá pra gravar com segurança nesta sessão.
                self.say("Erro ao gravar save (thread interrompida)");
                false
            }
        }
    }

    /// Recolhe o save em thread sem bloquear (try_recv): chamado
    /// a cada quadro pelo loop e antes de cada save periódico.
    /// Antes ninguém recolhia até um save síncrono: a Battery
    /// ficava presa na thread, os saves periódicos seguintes eram
    /// pulados pra sempre e o rewind não preservava a bateria.
    fn poll_save_thread(&mut self) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.save_rx else { return };
        match rx.try_recv() {
            Ok((battery, result)) => {
                self.save_rx = None;
                self.battery = Some(battery);
                if let Err(e) = result {
                    eprintln!("Save: {e}");
                    self.say(format!("Erro ao gravar save: {e}"));
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.save_rx = None;
                self.say("Erro ao gravar save (thread interrompida)");
            }
        }
    }

    fn save_battery(&mut self) -> bool {
        if !self.collect_save_thread() {
            return false;
        }
        let Some(battery) = &mut self.battery else { return false };
        if let Err(e) = battery.flush(self.sys.as_ref()) {
            eprintln!("Save: {e}");
            self.say(format!("Erro ao gravar save: {e}"));
            return false;
        }
        true
    }

    /// Save periódico (~10 s) fora do loop principal: o sync_all
    /// no cartão SD não engasga mais o quadro. Atomicidade e
    /// backup iguais; se já houver um em andamento, pula.
    fn save_battery_periodic(&mut self) {
        self.poll_save_thread();
        if self.save_rx.is_some() {
            return;
        }
        let Some(mut battery) = self.battery.take() else { return };
        let data = self.sys.save_ram().to_vec();
        let old_ok = battery.disk_len().map(|n| self.sys.accepts_save_size(n));
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = battery.flush_bytes(&data, old_ok);
            let _ = tx.send((battery, result));
        });
        self.save_rx = Some(rx);
    }

    // ---------- Rewind (task 85) e hardcore (task 84) ----------

    fn rewind_held(&self) -> bool {
        (self.kb_rewind || self.pad_rewind) && !self.menu_open
    }

    /// Velocidade alvo do R2: a escolhida no menu (2x/4x); menu
    /// em 1x ou câmera lenta usa 2x. Fast-forward segue permitido
    /// no hardcore (só câmera lenta/rewind/load/cheat bloqueiam).
    fn boost_speed(&self) -> u32 {
        match self.settings.speed {
            0 | 1 => 2,
            n => n,
        }
    }

    fn boost_active(&self) -> bool {
        self.speed_fixed || self.fast_forward || (self.r2_held && !self.r2_combo)
    }

    /// 0 = câmera lenta 0,5x; sem boost o jogo roda normal (1x),
    /// mesmo com 2x/4x escolhido no menu — o menu é o alvo do R2.
    fn effective_speed(&self) -> u32 {
        if self.boost_active() {
            self.boost_speed()
        } else if self.settings.speed == 0 {
            0
        } else {
            1
        }
    }

    fn toggle_speed_fixed(&mut self) {
        self.speed_fixed = !self.speed_fixed;
        if self.speed_fixed {
            self.say(format!(
                "Velocidade {}× fixa — Select+R2 desliga",
                self.boost_speed()
            ));
        } else {
            self.say("Velocidade fixa desligada — normal");
        }
    }

    /// Eixo do controle: 0/1 analógico esquerdo, 5 = gatilho
    /// direito (R2). Histerese pra não oscilar no limiar.
    fn pad_axis(&mut self, axis: u8, value: i16) {
        match axis {
            0 => self.axis_x = value,
            1 => self.axis_y = value,
            2 => self.axis_rx = value,
            3 => self.axis_ry = value,
            5 => {
                let held = if self.r2_held { value > 8000 } else { value > 12000 };
                if held == self.r2_held {
                    return;
                }
                self.r2_held = held;
                if held {
                    if !self.menu_open && self.pad.select {
                        // Select+R2: fixa/desfixa. Combo consumido
                        // (Select não chega ao jogo) e este aperto
                        // não vira "segurar" ao desfixar.
                        self.pad.select = false;
                        self.r2_combo = true;
                        self.toggle_speed_fixed();
                    } else {
                        self.r2_combo = false;
                        if !self.menu_open && !self.speed_fixed {
                            self.say(format!(
                                "Velocidade {}× — solte o R2 pra voltar",
                                self.boost_speed()
                            ));
                        }
                    }
                } else {
                    let era_combo = self.r2_combo;
                    self.r2_combo = false;
                    if !era_combo && !self.menu_open && !self.speed_fixed
                        && !self.fast_forward
                    {
                        self.say("Velocidade normal");
                    }
                }
            }
            _ => {}
        }
    }

    fn rewind_clear(&mut self) {
        self.rewind_ring.clear();
        self.rewind_bytes = 0;
        self.rewind_since = 0;
        self.rewind_pop_wait = 0;
    }

    /// Captura o estado atual no anel (respeita teto de RAM).
    /// Desligado/hardcore = custo zero.
    fn rewind_push(&mut self) {
        if !self.settings.rewind || self.hardcore {
            return;
        }
        let state = self.sys.save_state();
        self.rewind_bytes += state.len();
        self.rewind_ring.push_back(state);
        while self.rewind_bytes > REWIND_MAX_BYTES
            || self.rewind_ring.len() > REWIND_MAX_STATES
        {
            match self.rewind_ring.pop_front() {
                Some(old) => self.rewind_bytes -= old.len(),
                None => break,
            }
        }
    }

    /// Conta quadros emulados e captura a cada intervalo.
    fn rewind_tick(&mut self, frames_run: u32) {
        if !self.settings.rewind || self.hardcore || frames_run == 0 {
            return;
        }
        self.rewind_since += frames_run;
        if self.rewind_since >= u32::from(self.settings.rewind_interval) {
            self.rewind_since = 0;
            self.rewind_push();
        }
    }

    /// Volta um passo do anel. A bateria atual é preservada (o
    /// rewind não toca no .sav, igual ao load de slot). Roda um
    /// quadro pra redesenhar a imagem do estado restaurado.
    fn rewind_pop(&mut self) -> bool {
        if self.hardcore || !self.settings.rewind {
            return false;
        }
        let Some(state) = self.rewind_ring.pop_back() else {
            self.say("Rewind: sem estados guardados");
            return false;
        };
        self.rewind_bytes -= state.len();
        // Sempre preserva a RAM de bateria atual: rewind não toca
        // no save. (Antes dependia de self.battery, que fica None
        // enquanto o save periódico está na thread — aí o estado
        // antigo revertia a bateria.)
        let battery = (!self.sys.save_ram().is_empty())
            .then(|| self.sys.save_ram().to_vec());
        if !self.sys.load_state(&state) {
            self.say("Rewind: estado inválido descartado");
            return false;
        }
        if let Some(bytes) = battery {
            self.sys.load_save_ram(&bytes);
        }
        self.sys.set_input(Input::default());
        self.sys.run_frame();
        self.sys.discard_audio();
        self.resync = true;
        self.say("Voltando no tempo… solte pra continuar");
        true
    }

    /// Entrar/sair do hardcore só com reset (task 84), em duas
    /// confirmações. Persiste sempre no config por jogo.
    fn toggle_hardcore(&mut self) {
        if !self.confirm_hardcore {
            self.confirm_hardcore = true;
            self.say(if self.hardcore {
                "A confirma sair do hardcore e reiniciar"
            } else {
                "A confirma hardcore (sem load/cheat/rewind) e reinicia"
            });
            return;
        }
        self.confirm_hardcore = false;
        if !self.save_battery() {
            return;
        }
        let target = !self.hardcore;
        self.settings.hardcore = target;
        if let Err(e) = config::save_hardcore(&self.rom_path, target) {
            eprintln!("Ajustes: {e}");
            self.say("Erro ao gravar ajustes");
            return;
        }
        self.hardcore = target;
        if target {
            self.rewind_clear();
            if self.settings.speed == 0 {
                self.settings.speed = 1;
            }
        }
        let bytes = self.sys.save_ram().to_vec();
        self.restart_with(&bytes);
        self.say(if target {
            "Modo hardcore ligado — jogo reiniciado"
        } else {
            "Modo hardcore desligado — jogo reiniciado"
        });
    }

    fn apply_cheats(&mut self) {
        if self.hardcore {
            // Hardcore: nenhum cheat roda, mesmo os ligados de antes.
            self.sys.configure_cheats(&[]);
            return;
        }
        let active: Vec<&str> = self.cheats.iter().filter(|c| c.on)
            .flat_map(|c| c.codes.iter().map(String::as_str)).collect();
        self.sys.configure_cheats(&active);
    }

    /// Liga/desliga o cheat selecionado (task 70). Antes de ligar
    /// o primeiro cheat da sessão, grava o save e guarda uma
    /// cópia `.sav.antes-cheat` (uma vez, sem sobrescrever a de
    /// sessões anteriores se ela já existir de hoje... na verdade
    /// sobrescreve: ela é o ponto de retorno desta sessão).
    /// Persiste os nomes ligados por jogo.
    /// Linhas visíveis na tela de lista de cheats.
    const CHEAT_LIST_ROWS: usize = 12;

    /// Abre a lista de cheats (0.19.3). Hardcore e jogo sem
    /// códigos só avisam — a lista não abre.
    fn open_cheat_list(&mut self) {
        if self.hardcore {
            self.say("Hardcore: cheats bloqueados");
            return;
        }
        if self.cheats.is_empty() {
            self.say("Sem cheats pra este jogo");
            return;
        }
        self.cheat_index = self.cheat_index.min(self.cheats.len() - 1);
        self.cheat_list_open = true;
        self.cheat_list_ensure_visible();
    }

    fn cheat_list_ensure_visible(&mut self) {
        if self.cheat_index < self.cheat_scroll {
            self.cheat_scroll = self.cheat_index;
        } else if self.cheat_index >= self.cheat_scroll + Self::CHEAT_LIST_ROWS {
            self.cheat_scroll = self.cheat_index + 1 - Self::CHEAT_LIST_ROWS;
        }
        let max_scroll = self.cheats.len().saturating_sub(Self::CHEAT_LIST_ROWS);
        self.cheat_scroll = self.cheat_scroll.min(max_scroll);
    }

    /// Move a seleção da lista com volta nas pontas e rolagem.
    fn cheat_list_move(&mut self, dir: i32) {
        if self.cheats.is_empty() {
            return;
        }
        self.cheat_index =
            (self.cheat_index as i32 + dir).rem_euclid(self.cheats.len() as i32) as usize;
        self.cheat_list_ensure_visible();
    }

    fn toggle_cheat(&mut self) {
        if self.hardcore {
            self.say("Hardcore: cheats bloqueados");
            return;
        }
        let Some(entry) = self.cheats.get(self.cheat_index) else {
            self.say("Sem cheats pra este jogo");
            return;
        };
        let turning_on = !entry.on;
        if turning_on && !self.cheat_backup_done {
            if !self.save_battery() {
                return;
            }
            let sav = self.rom_path.with_extension("sav");
            // .sav pode ainda não existir (save nunca mudou): o
            // backup é do conteúdo atual da RAM do cartucho.
            let bytes = std::fs::read(&sav)
                .unwrap_or_else(|_| self.sys.save_ram().to_vec());
            if !bytes.is_empty() {
                let backup = self.rom_path.with_extension("sav.antes-cheat");
                if write_atomic(&backup, &bytes).is_ok() {
                    self.say("Backup do save guardado (.antes-cheat)");
                }
            }
            self.cheat_backup_done = true;
        }
        if let Some(entry) = self.cheats.get_mut(self.cheat_index) {
            entry.on = turning_on;
        }
        self.apply_cheats();
        if let Err(e) = cheats::save_enabled(&self.rom_path, &self.cheats) {
            eprintln!("Cheats ligados: {e}");
        }
    }

    fn restore_backup(&mut self) {
        if self.hardcore {
            self.say("Hardcore: restaurar backup bloqueado");
            return;
        }
        if !self.confirm_restore {
            if !self.save_battery() { return; }
            self.confirm_restore = true;
            self.say("A confirma restaurar e reiniciar");
            return;
        }
        self.confirm_restore = false;
        let Some(battery) = &mut self.battery else { return };
        match battery.restore(self.sys.as_ref()) {
            Ok(bytes) => {
                self.restart_with(&bytes);
                self.say("Backup restaurado");
            }
            Err(e) => {
                eprintln!("Backup: {e}");
                self.say("Backup indisponível");
            }
        }
    }

    fn save_state(&mut self) {
        let path = self.state_path();
        match write_atomic(&path, &self.sys.save_state()) {
            Ok(()) => self.say(format!("Estado salvo no slot {}", self.settings.slot)),
            Err(e) => self.say(format!("Erro ao salvar: {e}")),
        }
        self.save_battery();
    }

    fn load_state(&mut self) {
        if self.hardcore {
            self.say("Hardcore: carregar estado bloqueado");
            return;
        }
        if !self.save_battery() { return; }
        let battery = self.battery.as_ref().map(|b| b.has_current_save()).unwrap_or(false).then(|| self.sys.save_ram().to_vec());
        let path = self.state_path();
        match std::fs::read(&path) {
            Ok(data) if self.sys.load_state(&data) => {
                // Restaurar CPU e periféricos sem reverter a bateria da sessão.
                if let Some(bytes) = battery { self.sys.load_save_ram(&bytes); }
                self.resync = true;
                self.rewind_clear();
                self.rewind_push();
                self.say(format!("Estado {} carregado", self.settings.slot));
                self.menu_open = false;
            }
            Ok(_) => self.say("Arquivo de estado inválido"),
            Err(_) => self.say(format!("Slot {} vazio", self.settings.slot)),
        }
    }

    fn screenshot(&mut self) {
        let mut canvas = Canvas::new();
        self.draw(&mut canvas);
        let canvas = &canvas;
        let path = self.rom_path.with_extension(format!("foto{}.ppm", self.frames));
        let mut ppm = format!("P6\n{SCREEN_W} {SCREEN_H}\n255\n").into_bytes();
        for px in &canvas.px {
            ppm.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        match std::fs::write(&path, ppm) {
            Ok(()) => self.say("Foto salva"),
            Err(e) => self.say(format!("Erro na foto: {e}")),
        }
    }

    fn restart_with(&mut self, battery: &[u8]) {
        self.ghost_prev.clear();
        self.resync = true;
        self.sys = make_system_arc(self.rom.clone(), self.kind);
        self.sys.load_save_ram(battery);
        self.sys.set_solar_level(self.settings.solar_level);
        self.apply_cheats();
        self.cheat_list_open = false;
        self.menu_open = false;
        // Reset/troca de ponto: o anel antigo não atravessa.
        self.rewind_clear();
        self.rewind_push();
    }

    fn reset(&mut self) {
        if !self.save_battery() { return; }
        let bytes = self.sys.save_ram().to_vec();
        self.restart_with(&bytes);
        self.say("Jogo reiniciado");
    }

    /// Linhas lógicas visíveis, na ordem da tela. O menu abre
    /// enxuto: Jogo/Vídeo/Controles recolhem o restante atrás de
    /// "Avançado" (sentinela MENU_ADVANCED_ROW), sem remover
    /// recurso nem chave de config. Condicionais: Trocar de jogo
    /// fora do R36S, Sensor solar só com sensor, Paleta GB só em
    /// GB/GBC e linhas touch só com touch_allowed. As antigas
    /// linhas informativas de atalhos (Controles lógicas 6–9 e
    /// 20) saíram da lista; os atalhos seguem valendo.
    fn menu_visible_rows(&self, tab: usize) -> Vec<usize> {
        let advanced = self.menu_advanced[tab];
        let mut rows: Vec<usize> = match tab {
            TAB_JOGO => vec![0, 2, 3, 4, 6, 7, 9, MENU_ADVANCED_ROW],
            TAB_VIDEO => vec![0, 1, 2, 3, 5, MENU_ADVANCED_ROW],
            TAB_AUDIO => vec![0, 1, 2, 3],
            TAB_CONTROLES => vec![0, 1, 4, 10, MENU_ADVANCED_ROW],
            _ => vec![0, 1, 2, 3],
        };
        if advanced {
            match tab {
                TAB_JOGO => {
                    if !self.hide_switch_game {
                        rows.push(1);
                    }
                    rows.extend([5, 8, 10, 11, 12, 13]);
                    if self.sys.has_solar_sensor() {
                        rows.push(14);
                    }
                }
                TAB_VIDEO => {
                    rows.extend([4, 6, 7, 8, 9, 11, 12]);
                    if self.kind != Kind::Gba {
                        rows.push(10);
                    }
                }
                TAB_CONTROLES => {
                    rows.extend([2, 3, 5, 11]);
                    if self.touch_allowed {
                        rows.extend(12..=19);
                    }
                }
                _ => {}
            }
        }
        rows
    }

    fn menu_rows(&self, tab: usize) -> usize {
        self.menu_visible_rows(tab).len()
    }

    /// Linha visível -> linha lógica (índices de menu_row/adjust/
    /// confirm), ou MENU_ADVANCED_ROW no expansor.
    fn menu_logical_row(&self, tab: usize, visible: usize) -> usize {
        self.menu_visible_rows(tab)
            .get(visible)
            .copied()
            .unwrap_or(0)
    }

    fn toggle_menu_advanced(&mut self) {
        self.menu_advanced[self.tab] = !self.menu_advanced[self.tab];
        // A seleção fica no expansor, cujo índice visível não
        // muda ao expandir/recolher; clamp por segurança.
        let rows = self.menu_rows(self.tab);
        self.selected[self.tab] = self.selected[self.tab].min(rows - 1);
    }

    /// Linha do menu: (rótulo, valor). Valor vazio = ação/informação
    /// sem ‹ ›; com valor, esquerda/direita ajusta. `row` é a linha
    /// visível; a tradução pra lógica é interna.
    fn menu_row(&self, tab: usize, row: usize) -> (String, String) {
        let row = self.menu_logical_row(tab, row);
        if row == MENU_ADVANCED_ROW {
            return (
                "Avançado".into(),
                if self.menu_advanced[tab] { "Ocultar".into() } else { "Mostrar".into() },
            );
        }
        let s = &self.settings;
        let pct = |v: u8| {
            if v == 0 { "Desligado".into() } else { format!("{v}%") }
        };
        match (tab, row) {
            (TAB_VIDEO, 0) => ("Escala".into(), match s.scale {
                ScaleMode::Inteira => {
                    let n = (SCREEN_W / self.sys.width()).min(SCREEN_H / self.sys.height());
                    format!("Inteira {n}×")
                }
                ScaleMode::Preencher => "Preencher".into(),
                ScaleMode::Original => "Original 1×".into(),
                ScaleMode::Esticar => "Esticar".into(),
            }),
            (TAB_VIDEO, 1) => ("Posição vertical".into(), match s.pos_y {
                0 => "Centro".into(),
                n if n > 0 => format!("+{n}"),
                n => format!("{n}"),
            }),
            (TAB_VIDEO, 2) => ("Suavização".into(), s.smoothing.label().into()),
            (TAB_VIDEO, 3) => ("Filtro LCD".into(),
                if s.lcd_grid == 0 { "Desligado".into() } else { format!("Grid {}%", s.lcd_grid) }),
            (TAB_VIDEO, 4) => ("Scanlines".into(), pct(s.scanlines)),
            (TAB_VIDEO, 5) => ("Correção de cor".into(), s.color_profile.label().into()),
            (TAB_VIDEO, 6) => ("Saturação".into(), format!("{}%", s.saturation)),
            (TAB_VIDEO, 7) => ("Brilho".into(), format!("{}%", s.brightness)),
            (TAB_VIDEO, 8) => ("Contraste".into(), format!("{}%", s.contrast)),
            (TAB_VIDEO, 9) => ("Gamma".into(), format!("{}.{}", s.gamma_x10 / 10, s.gamma_x10 % 10)),
            (TAB_VIDEO, 10) => ("Paleta GB".into(),
                if s.palette_gray { "Cinza".into() } else { "Verde".into() }),
            (TAB_VIDEO, 11) => ("Ghosting LCD".into(), pct(s.ghosting)),
            (TAB_VIDEO, _) => ("Filtro de escala".into(), s.upscale.label().into()),
            (TAB_AUDIO, 0) => ("Som".into(),
                if s.sound_on { "Ligado".into() } else { "Desligado".into() }),
            (TAB_AUDIO, 1) => ("Volume".into(), format!("{}%", s.volume)),
            (TAB_AUDIO, 2) => ("Canais".into(),
                if s.mono { "Mono".into() } else { "Estéreo".into() }),
            (TAB_AUDIO, _) => ("Latência alvo".into(),
                format!("{} ms", s.audio_latency_ms)),
            (TAB_CONTROLES, 0) => ("Controle".into(), if self.pad_connected {
                if self.pad_name.is_empty() { "Conectado".into() }
                else { self.pad_name.chars().take(24).collect() }
            } else { "Nenhum".into() }),
            (TAB_CONTROLES, 1) => ("Remapear botão".into(), {
                let target = PadAction::ALL[self.pad_remap_target];
                if self.pad_capture.is_some() {
                    format!("{}: aperte um botão…", target.label())
                } else {
                    let profile = s.pad_profile(&self.pad_guid);
                    format!("{} = {}", target.label(),
                            pad_button_label(profile.map[target.index()]))
                }
            }),
            (TAB_CONTROLES, 2) => ("Zona morta do analógico".into(),
                format!("{}%", s.pad_profile(&self.pad_guid).deadzone as i32 * 100 / 32767)),
            (TAB_CONTROLES, 3) => ("Analógico como D-pad".into(),
                if s.pad_profile(&self.pad_guid).analog_dpad { "Ligado".into() }
                else { "Desligado".into() }),
            (TAB_CONTROLES, 4) => ("Turbo X/Y".into(), match s.pad_profile(&self.pad_guid).turbo {
                1 => "X pulsa A".into(), 2 => "Y pulsa B".into(),
                3 => "X/Y pulsam A/B".into(), _ => "Desligado".into(),
            }),
            (TAB_CONTROLES, 5) => ("Restaurar mapeamento".into(), String::new()),
            (TAB_CONTROLES, 6) => ("Menu: L3, Select+X ou Esc".into(), String::new()),
            (TAB_CONTROLES, 7) => ("Abas: L/R ou Q/W".into(), String::new()),
            (TAB_CONTROLES, 8) => ("Rewind: segurar R3 ou Backspace".into(), String::new()),
            (TAB_CONTROLES, 9) => ("Select+R1/L1 estado · R2 acelera".into(), String::new()),
            (TAB_CONTROLES, 10) => ("Rewind".into(), match (self.hardcore, s.rewind) {
                (true, _) => "Bloqueado (hardcore)".into(),
                (false, true) => "Ligado".into(),
                (false, false) => "Desligado".into(),
            }),
            (TAB_CONTROLES, 11) => ("Intervalo do rewind".into(),
                format!("{} quadros", s.rewind_interval)),
            (TAB_CONTROLES, 12) => ("Skin touch".into(), {
                let profile = s.touch_profile(self.kind);
                if profile.theme == TouchTheme::Personalizado {
                    format!("{} ({}/11 PNG)", profile.theme.label(), self.skin_images.count)
                } else {
                    profile.theme.label().into()
                }
            }),
            (TAB_CONTROLES, 13) => ("Botões touch: opacidade".into(),
                format!("{}%", s.touch_profile(self.kind).opacity)),
            (TAB_CONTROLES, 14) => ("Botões touch: tamanho".into(),
                format!("{}%", s.touch_profile(self.kind).size)),
            (TAB_CONTROLES, 15) => ("Retrato: mão".into(),
                s.touch_profile(self.kind).portrait_hand.label().into()),
            (TAB_CONTROLES, 16) => ("Retrato: tamanho do jogo".into(),
                format!("{}%", s.touch_profile(self.kind).portrait_game_pct)),
            (TAB_CONTROLES, 17) => ("Retrato: área livre".into(),
                s.touch_profile(self.kind).portrait_art.label().into()),
            (TAB_CONTROLES, 18) => ("Editar posições touch".into(), String::new()),
            (TAB_CONTROLES, 19) => ("Restaurar layout touch".into(), String::new()),
            (TAB_CONTROLES, _) => ("Select+R2 fixa velocidade".into(), String::new()),
            (TAB_JOGO, 0) => ("Continuar".into(), String::new()),
            (TAB_JOGO, 1) => ("Trocar de jogo".into(), String::new()),
            (TAB_JOGO, 2) => ("Salvar estado".into(), String::new()),
            (TAB_JOGO, 3) => ("Carregar estado".into(), String::new()),
            (TAB_JOGO, 4) => ("Slot".into(), format!("{}", s.slot)),
            (TAB_JOGO, 5) => ("Carregar estado ao iniciar".into(),
                match (self.hardcore, s.auto_load_state) {
                    (true, true) => "Ligado (bloqueado)".into(),
                    (true, false) => "Desligado (bloqueado)".into(),
                    (false, true) => "Ligado".into(),
                    (false, false) => "Desligado".into(),
                }),
            (TAB_JOGO, 6) => ("Velocidade (R2)".into(), match s.speed {
                0 => "0,5× (câmera lenta)".into(),
                n => format!("{n}×"),
            }),
            (TAB_JOGO, 7) => ("Frameskip".into(), s.frameskip.label().into()),
            (TAB_JOGO, 8) => ("Frameskip 2x/4x".into(),
                if s.speed_frameskip { "Ligado".into() }
                else { "Desligado".into() }),
            (TAB_JOGO, 9) => ("Cheats".into(), if self.hardcore {
                "Bloqueado (hardcore)".into()
            } else if self.cheats.is_empty() {
                "Sem códigos".into()
            } else {
                format!(
                    "{}/{} ligados",
                    self.cheats.iter().filter(|c| c.on).count(),
                    self.cheats.len()
                )
            }),
            (TAB_JOGO, 10) => ("Tirar foto".into(), String::new()),
            (TAB_JOGO, 11) => ("Reiniciar jogo".into(), String::new()),
            (TAB_JOGO, 12) => ("Modo hardcore".into(),
                if self.hardcore { "Ligado".into() } else { "Desligado".into() }),
            (TAB_JOGO, 13) => ("Restaurar backup".into(), String::new()),
            (TAB_JOGO, _) => ("Sensor solar (Boktai)".into(),
                if s.solar_level == 0 { "Escuro".into() }
                else { format!("{}/10", s.solar_level) }),
            (TAB_SISTEMA, 0) => ("Salvar ajustes em".into(), match self.scope {
                Scope::PorJogo => "Por jogo".into(),
                Scope::Global => "Global".into(),
            }),
            (TAB_SISTEMA, 1) => ("Mostrar FPS".into(),
                if s.show_fps { "Sim".into() } else { "Não".into() }),
            (TAB_SISTEMA, 2) => ("Restaurar padrões".into(), String::new()),
            _ => ("Sair".into(), String::new()),
        }
    }

    /// Grava os ajustes no escopo escolhido. No global, apaga o
    /// arquivo por jogo pra ele não sobrescrever na próxima abertura.
    fn persist_settings(&mut self) {
        // Destino principal; se a pasta não aceitar escrita
        // (ROM/exe somente leitura, exFAT montado ro), cai pro
        // próximo destino em vez de perder o ajuste em silêncio:
        // por jogo -> global -> global reserva (XDG/HOME), que
        // vira o global da sessão e é lido na próxima abertura
        // (config::load confere o reserva se o principal faltar).
        let per_game = config::per_game_path(&self.rom_path);
        let mut global = self.settings.clone();
        global.hardcore = false; // hardcore nunca vai pro global
        let result = match self.scope {
            Scope::PorJogo => config::save(&per_game, &self.settings).or_else(|e| {
                eprintln!("Ajustes por jogo: {e}; gravando no global");
                self.say("Pasta do jogo sem escrita — ajustes no global");
                config::save(&self.global_cfg, &global)
            }),
            Scope::Global => config::save(&self.global_cfg, &global)
                .and_then(|()| {
                    match std::fs::remove_file(&per_game) {
                        Ok(()) => Ok(()),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                        Err(e) => Err(e),
                    }
                })
                .and_then(|()| {
                    // Apagar o por-jogo não pode levar o hardcore.
                    if self.settings.hardcore {
                        config::save_hardcore(&self.rom_path, true)
                    } else {
                        Ok(())
                    }
                }),
        };
        if self.scope == Scope::PorJogo && result.is_ok() {
            // A preferência de escopo mora no global: voltar pra
            // por-jogo também vira padrão, sem mexer nos ajustes
            // globais já gravados.
            let mut pref = config::load_global(&self.global_cfg, &self.fallback_cfg);
            if pref.scope != Scope::PorJogo {
                pref.scope = Scope::PorJogo;
                let _ = config::save(&self.global_cfg, &pref)
                    .or_else(|_| config::save(&self.fallback_cfg, &pref));
            }
        }
        let result = result.or_else(|e| {
            if self.fallback_cfg == self.global_cfg {
                return Err(e);
            }
            eprintln!("Ajustes: {e}; gravando no reserva {:?}", self.fallback_cfg);
            config::save(&self.fallback_cfg, &global).map(|()| {
                self.global_cfg = self.fallback_cfg.clone();
                self.say("Ajustes gravados na pasta do usuário");
            })
        });
        if let Err(e) = result {
            eprintln!("Ajustes: {e}");
            self.say("Erro ao gravar ajustes");
        }
    }

    fn refresh_lut(&mut self) {
        self.lut = self.settings.color_active().then(|| ColorLut::build(&self.settings.color_params()));
    }

    fn menu_adjust(&mut self, dir: i32) {
        let row = self.menu_logical_row(self.tab, self.selected[self.tab]);
        if row == MENU_ADVANCED_ROW {
            self.toggle_menu_advanced();
            return;
        }
        let kind = self.kind;
        let s = &mut self.settings;
        let step_pct = |v: &mut u8, dir: i32, min: i32, max: i32, step: i32| {
            *v = (*v as i32 + dir * step).clamp(min, max) as u8;
        };
        let mut changed = true;
        match (self.tab, row) {
            (TAB_VIDEO, 0) => s.scale = s.scale.cycle(dir),
            (TAB_VIDEO, 1) => s.pos_y = (s.pos_y + dir * 4).clamp(-60, 60),
            (TAB_VIDEO, 2) => {
                s.smoothing = match s.smoothing {
                    Smoothing::Nearest => Smoothing::Bilinear,
                    Smoothing::Bilinear => Smoothing::Nearest,
                }
            }
            (TAB_VIDEO, 3) => step_pct(&mut s.lcd_grid, dir, 0, 60, 10),
            (TAB_VIDEO, 4) => step_pct(&mut s.scanlines, dir, 0, 60, 10),
            (TAB_VIDEO, 5) => s.color_profile = s.color_profile.cycle(dir),
            (TAB_VIDEO, 6) => step_pct(&mut s.saturation, dir, 50, 150, 10),
            (TAB_VIDEO, 7) => step_pct(&mut s.brightness, dir, 50, 150, 5),
            (TAB_VIDEO, 8) => step_pct(&mut s.contrast, dir, 50, 150, 5),
            (TAB_VIDEO, 9) => step_pct(&mut s.gamma_x10, dir, 6, 16, 1),
            (TAB_VIDEO, 10) => s.palette_gray = !s.palette_gray,
            (TAB_VIDEO, 11) => step_pct(&mut s.ghosting, dir, 0, 80, 10),
            (TAB_VIDEO, _) => s.upscale = s.upscale.cycle(dir),
            (TAB_AUDIO, 0) => s.sound_on = !s.sound_on,
            (TAB_AUDIO, 1) => step_pct(&mut s.volume, dir, 0, 100, 5),
            (TAB_AUDIO, 2) => s.mono = !s.mono,
            (TAB_AUDIO, _) => {
                s.audio_latency_ms =
                    (s.audio_latency_ms as i32 + dir * 10).clamp(20, 150) as u16;
            }
            (TAB_JOGO, 4) => {
                s.slot = ((s.slot as i32 - 1 + dir).rem_euclid(4) + 1) as u8;
            }
            (TAB_JOGO, 5) => {
                s.auto_load_state = !s.auto_load_state;
            }
            (TAB_JOGO, 6) => {
                // Câmera lenta (0) fora do hardcore (task 84).
                let speeds: &[u32] = if self.hardcore { &[1, 2, 4] } else { &[0, 1, 2, 4] };
                let i = speeds.iter().position(|&v| v == s.speed).unwrap_or(0) as i32;
                s.speed = speeds[(i + dir).rem_euclid(speeds.len() as i32) as usize];
            }
            (TAB_CONTROLES, 1) => {
                self.pad_remap_target =
                    (self.pad_remap_target as i32 + dir).rem_euclid(12) as usize;
                changed = false; // só escolhe o alvo; A captura
            }
            (TAB_CONTROLES, 2) => {
                let guid = self.pad_guid.clone();
                let profile = s.pad_profile_mut(&guid);
                profile.deadzone = (profile.deadzone as i32 + dir * 2000)
                    .clamp(0, 24000) as i16;
            }
            (TAB_CONTROLES, 3) => {
                let guid = self.pad_guid.clone();
                let profile = s.pad_profile_mut(&guid);
                profile.analog_dpad = !profile.analog_dpad;
            }
            (TAB_CONTROLES, 4) => {
                let guid = self.pad_guid.clone();
                let profile = s.pad_profile_mut(&guid);
                profile.turbo = (profile.turbo as i32 + dir).rem_euclid(4) as u8;
            }
            (TAB_CONTROLES, 10) => {
                s.rewind = !s.rewind;
            }
            (TAB_CONTROLES, 11) => {
                let all = [15u16, 30, 60, 120];
                let i = all.iter().position(|&v| v == s.rewind_interval).unwrap_or(1) as i32;
                s.rewind_interval = all[(i + dir).rem_euclid(4) as usize];
            }
            (TAB_CONTROLES, 12) => {
                let profile = s.touch_profile_mut(kind);
                profile.theme = profile.theme.cycle(dir);
            }
            (TAB_CONTROLES, 13) => {
                step_pct(&mut s.touch_profile_mut(kind).opacity, dir, 20, 90, 5)
            }
            (TAB_CONTROLES, 14) => {
                step_pct(&mut s.touch_profile_mut(kind).size, dir, 80, 130, 10)
            }
            (TAB_CONTROLES, 15) => {
                let profile = s.touch_profile_mut(kind);
                profile.portrait_hand = profile.portrait_hand.cycle(dir);
            }
            (TAB_CONTROLES, 16) => {
                step_pct(&mut s.touch_profile_mut(kind).portrait_game_pct, dir, 70, 140, 10)
            }
            (TAB_CONTROLES, 17) => {
                let profile = s.touch_profile_mut(kind);
                profile.portrait_art = profile.portrait_art.cycle(dir);
            }
            (TAB_JOGO, 7) => s.frameskip = s.frameskip.cycle(dir),
            (TAB_JOGO, 8) => s.speed_frameskip = !s.speed_frameskip,
            (TAB_JOGO, 14) => {
                s.solar_level = (s.solar_level as i32 + dir).clamp(0, 10) as u8;
            }
            // Cheats: A abre a lista (0.19.3); ‹ › não ajusta.
            (TAB_JOGO, 9) => changed = false,
            (TAB_SISTEMA, 0) => {
                // Mudar o escopo grava na hora: Global vira o
                // padrão persistente (e leva os ajustes atuais
                // junto, apagando o por-jogo que sobrescrevia).
                self.scope = match self.scope {
                    Scope::PorJogo => Scope::Global,
                    Scope::Global => Scope::PorJogo,
                };
                s.scope = self.scope;
            }
            (TAB_SISTEMA, 1) => s.show_fps = !s.show_fps,
            _ => changed = false,
        }
        if changed {
            if self.tab == TAB_CONTROLES && row == 12 {
                // Recarrega os PNGs: usuário pode ter acabado de
                // copiar a skin pra pasta (SAF/USB).
                self.reload_skin();
                if self.settings.touch_profile(self.kind).theme == TouchTheme::Personalizado
                    && self.skin_images.count == 0
                {
                    self.say("Nenhum PNG em skins/ — usando desenho padrão");
                }
            }
            if !self.settings.rewind {
                self.rewind_clear();
            }
            self.sys.set_solar_level(self.settings.solar_level);
            self.refresh_lut();
            self.persist_settings();
        }
    }

    fn menu_confirm(&mut self, canvas: &Canvas) {
        let row = self.menu_logical_row(self.tab, self.selected[self.tab]);
        if row == MENU_ADVANCED_ROW {
            self.toggle_menu_advanced();
            return;
        }
        match (self.tab, row) {
            (TAB_JOGO, 0) => self.menu_open = false,
            (TAB_JOGO, 1) if !self.hide_switch_game => {
                // Trocar de jogo (task 68): grava o save e volta
                // pro navegador sem sair do emulador.
                if self.save_battery() {
                    self.open_browser = true;
                    self.menu_open = false;
                }
            }
            (TAB_JOGO, 2) => self.save_state(),
            (TAB_JOGO, 3) => self.load_state(),
            (TAB_JOGO, 9) => self.open_cheat_list(),
            (TAB_JOGO, 10) => {
                let _ = canvas;
                self.screenshot()
            }
            (TAB_JOGO, 11) => self.reset(),
            (TAB_JOGO, 12) => self.toggle_hardcore(),
            (TAB_JOGO, 13) => self.restore_backup(),
            (TAB_SISTEMA, 2) => {
                let hardcore = self.settings.hardcore;
                let scope = self.settings.scope;
                let pad_profiles = std::mem::take(&mut self.settings.pad_profiles);
                self.settings = Settings::default();
                self.settings.pad_profiles = pad_profiles;
                // Padrões não desligam o hardcore sem reset (task 84).
                self.settings.hardcore = hardcore;
                self.settings.scope = scope;
                if self.hardcore && self.settings.speed == 0 {
                    self.settings.speed = 1;
                }
                self.rewind_clear();
                self.refresh_lut();
                self.persist_settings();
                self.say("Ajustes restaurados");
            }
            (TAB_SISTEMA, 3) => self.quit = true,
            (TAB_CONTROLES, 1) => {
                let target = PadAction::ALL[self.pad_remap_target];
                self.pad_capture = Some((target, Instant::now()));
                self.say(format!(
                    "Aperte o botão pra {} (Esc cancela)", target.label()
                ));
            }
            (TAB_CONTROLES, 5) => {
                let guid = self.pad_guid.clone();
                self.settings.pad_profile_reset(&guid);
                self.refresh_pad();
                self.persist_settings();
                self.say("Mapeamento restaurado");
            }
            (TAB_CONTROLES, 18) => self.enter_touch_edit(),
            (TAB_CONTROLES, 19) => {
                let kind = self.kind;
                let profile = self.settings.touch_profile_mut(kind);
                profile.landscape = [touch::TouchAdjust::default(); 11];
                profile.portrait = [touch::TouchAdjust::default(); 11];
                profile.portrait_hand = PortraitHand::Duas;
                profile.portrait_game_pct = 100;
                profile.portrait_art = PortraitArt::Desligada;
                self.persist_settings();
                self.say("Layout touch restaurado");
            }
            // Linhas ajustáveis (incl. Controles: rewind/skin/
            // opacidade/tamanho): confirmar avança um passo e
            // persiste, igual a esquerda/direita. As linhas de
            // informação caem no menu_adjust sem mudança.
            _ => self.menu_adjust(1),
        }
    }

}

#[cfg(test)]
mod tests;
