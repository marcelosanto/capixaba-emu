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
mod cheats;
mod color;
mod config;
mod storage;
mod touch;
use touch::TouchButton;
use color::{filter_pixels, ColorLut};
use config::{ScaleMode, Scope, Settings, Smoothing};
use cheats::CheatEntry;
use browser::{Browser, Library, Mode as BrowserMode};
use storage::{Battery, write_atomic};
use crate::font;
use crate::{make_system_arc, title_of, Input, Kind, System};
use std::sync::Arc;
use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const SCREEN_W: usize = 640;
pub const SCREEN_H: usize = 480;

// ---------- FFI SDL2 (só o que usamos) ----------
extern "C" {
    fn SDL_Init(flags: u32) -> c_int;
    fn SDL_Quit();
    fn SDL_SetHint(name: *const c_char, value: *const c_char) -> c_int;
    fn SDL_GetError() -> *const c_char;
    fn SDL_CreateWindow(
        title: *const c_char, x: c_int, y: c_int, w: c_int, h: c_int, flags: u32,
    ) -> *mut c_void;
    fn SDL_DestroyWindow(w: *mut c_void);
    fn SDL_CreateRenderer(w: *mut c_void, index: c_int, flags: u32) -> *mut c_void;
    fn SDL_DestroyRenderer(r: *mut c_void);
    fn SDL_CreateTexture(
        r: *mut c_void, format: u32, access: c_int, w: c_int, h: c_int,
    ) -> *mut c_void;
    fn SDL_DestroyTexture(t: *mut c_void);
    fn SDL_UpdateTexture(
        t: *mut c_void, rect: *const c_void, pixels: *const c_void, pitch: c_int,
    ) -> c_int;
    fn SDL_RenderClear(r: *mut c_void) -> c_int;
    fn SDL_RenderCopy(
        r: *mut c_void, t: *mut c_void, src: *const c_void, dst: *const c_void,
    ) -> c_int;
    fn SDL_RenderPresent(r: *mut c_void);
    fn SDL_SetTextureBlendMode(t: *mut c_void, mode: c_int) -> c_int;
    fn SDL_SetTextureScaleMode(t: *mut c_void, mode: c_int) -> c_int;
    fn SDL_PollEvent(event: *mut u8) -> c_int;
    fn SDL_RenderSetLogicalSize(r: *mut c_void, w: c_int, h: c_int) -> c_int;
    fn SDL_GetWindowSize(w: *mut c_void, width: *mut c_int, height: *mut c_int);
    fn SDL_NumJoysticks() -> c_int;
    fn SDL_IsGameController(index: c_int) -> c_int;
    fn SDL_GameControllerOpen(index: c_int) -> *mut c_void;
    fn SDL_GameControllerClose(c: *mut c_void);
    fn SDL_ShowCursor(toggle: c_int) -> c_int;
    fn SDL_OpenAudioDevice(
        device: *const c_char, iscapture: c_int,
        desired: *const AudioSpec, obtained: *mut AudioSpec, allowed: c_int,
    ) -> u32;
    fn SDL_PauseAudioDevice(dev: u32, pause_on: c_int);
    fn SDL_QueueAudio(dev: u32, data: *const c_void, len: u32) -> c_int;
    fn SDL_GetQueuedAudioSize(dev: u32) -> u32;
    fn SDL_ClearQueuedAudio(dev: u32);
    fn SDL_CloseAudioDevice(dev: u32);
}

#[repr(C)]
struct AudioSpec {
    freq: c_int,
    format: u16,
    channels: u8,
    silence: u8,
    samples: u16,
    padding: u16,
    size: u32,
    callback: *mut c_void,
    userdata: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SdlRect {
    x: c_int,
    y: c_int,
    w: c_int,
    h: c_int,
}

const SDL_INIT_AUDIO: u32 = 0x10;
const SDL_INIT_VIDEO: u32 = 0x20;
const SDL_INIT_JOYSTICK: u32 = 0x200;
const SDL_INIT_GAMECONTROLLER: u32 = 0x2000;
const SDL_WINDOW_SHOWN: u32 = 0x4;
const SDL_WINDOW_FULLSCREEN_DESKTOP: u32 = 0x1001;
const SDL_RENDERER_SOFTWARE: u32 = 0x1;
const SDL_RENDERER_ACCELERATED: u32 = 0x2;
const SDL_TEXTUREACCESS_STREAMING: c_int = 1;
const SDL_PIXELFORMAT_ARGB8888: u32 = 372_645_892;

const EV_QUIT: u32 = 0x100;
const EV_KEYDOWN: u32 = 0x300;
const EV_KEYUP: u32 = 0x301;
const EV_CONTROLLER_AXIS: u32 = 0x650;
const EV_CONTROLLER_BUTTONDOWN: u32 = 0x651;
const EV_CONTROLLER_BUTTONUP: u32 = 0x652;
const EV_CONTROLLER_DEVICEADDED: u32 = 0x653;
const EV_CONTROLLER_DEVICEREMOVED: u32 = 0x654;
// Ciclo de vida (Android, task 89) e touch.
const EV_APP_TERMINATING: u32 = 0x101;
const EV_APP_WILLENTERBACKGROUND: u32 = 0x103;
const EV_APP_DIDENTERBACKGROUND: u32 = 0x104;
const EV_APP_WILLENTERFOREGROUND: u32 = 0x105;
const EV_APP_DIDENTERFOREGROUND: u32 = 0x106;
const EV_FINGERDOWN: u32 = 0x700;
const EV_FINGERUP: u32 = 0x701;
const EV_FINGERMOTION: u32 = 0x702;
const EV_MOUSEMOTION: u32 = 0x400;
const EV_MOUSEBUTTONDOWN: u32 = 0x401;
const EV_MOUSEBUTTONUP: u32 = 0x402;
/// `which` dos eventos de mouse sintetizados a partir de toque;
/// ignorados pra não duplicar a ação do dedo (hints também
/// desligam a síntese, isto é cinto e suspensório).
const SDL_TOUCH_MOUSEID: u32 = 0xFFFF_FFFF;
/// FingerId reservado pro mouse real (PC --touch, mouse BT).
const MOUSE_FINGER: i64 = i64::MIN;

/// Extrai (fingerId, x, y normalizados 0..1) de um evento touch SDL.
/// SDL_TouchFingerEvent: type, timestamp, touchId, fingerId, x, y...
fn finger_event(event: &[u8; 56]) -> (i64, f32, f32) {
    let id = i64::from_le_bytes(event[16..24].try_into().unwrap());
    let x = f32::from_le_bytes(event[24..28].try_into().unwrap());
    let y = f32::from_le_bytes(event[28..32].try_into().unwrap());
    (id, x, y)
}

/// Extrai (x, y em pixels da janela) de evento de mouse real;
/// None se for mouse sintetizado de toque ou botão != esquerdo.
/// SDL_MouseButtonEvent/MotionEvent: type, timestamp, windowID,
/// which, [button/state...], x em 20, y em 24.
fn mouse_event(event: &[u8; 56], button_event: bool) -> Option<(i32, i32)> {
    let which = u32::from_le_bytes(event[12..16].try_into().unwrap());
    if which == SDL_TOUCH_MOUSEID {
        return None;
    }
    if button_event && event[16] != 1 {
        return None; // só botão esquerdo
    }
    if !button_event && event[16] & 1 == 0 {
        return None; // motion só com esquerdo segurado
    }
    let x = i32::from_le_bytes(event[20..24].try_into().unwrap());
    let y = i32::from_le_bytes(event[24..28].try_into().unwrap());
    Some((x, y))
}

fn sdl_error() -> String {
    unsafe {
        let p = SDL_GetError();
        if p.is_null() {
            return "erro SDL desconhecido".into();
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// RSS do processo em KiB via /proc (Linux/R36S); 0 se indisponível.
fn rss_kb() -> u64 {
    let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
        return 0;
    };
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return rest.trim().trim_end_matches(" kB").trim().parse().unwrap_or(0);
        }
    }
    0
}

/// Correção de deriva áudio/vídeo: mira ~50 ms de fila com
/// reamostragem linear de no máximo ±0,5% (fila longa acelera,
/// fila curta segura) — sem descartar/duplicar amostras, que
/// mudava o tom de forma audível. Escreve em `out` reutilizado;
/// na faixa ideal copia intacto.
#[cfg(test)]
fn ajustar_audio(samples: &[i16], fila_ms: f64, out: &mut Vec<i16>) {
    ajustar_audio_alvo(samples, fila_ms, 50.0, out)
}

/// Igual, com a latência alvo configurável (task 66): a fila mira
/// `alvo_ms`; desvio de até um alvo inteiro vira o teto de 0,5%.
fn ajustar_audio_alvo(samples: &[i16], fila_ms: f64, alvo_ms: f64, out: &mut Vec<i16>) {
    out.clear();
    let pares = samples.len() / 2;
    if pares == 0 {
        return;
    }
    let alvo = alvo_ms.max(1.0);
    let desvio = ((fila_ms - alvo) / alvo).clamp(-1.0, 1.0);
    if desvio.abs() < 0.2 {
        out.extend_from_slice(samples);
        return;
    }
    let ratio = 1.0 - desvio * 0.005; // pares de saída por par de entrada
    let out_pares = if ratio < 1.0 {
        (pares as f64 * ratio).floor() as usize
    } else {
        (pares as f64 * ratio).ceil() as usize
    }.max(1);
    out.reserve(out_pares * 2);
    for i in 0..out_pares {
        let pos = i as f64 / ratio;
        let j = (pos.floor() as usize).min(pares - 1);
        let frac = pos - j as f64;
        let k = (j + 1).min(pares - 1);
        for ch in 0..2 {
            let a = samples[j * 2 + ch] as f64;
            let b = samples[k * 2 + ch] as f64;
            out.push((a + (b - a) * frac).round() as i16);
        }
    }
}

/// Fila usada no ajuste de deriva: acima do teto a fila real é
/// limpa, então o ajuste enxerga a meta neutra (o alvo).
#[cfg(test)]
fn fila_para_ajuste(fila_ms: f64) -> f64 {
    fila_para_ajuste_alvo(fila_ms, 50.0)
}

fn fila_para_ajuste_alvo(fila_ms: f64, alvo_ms: f64) -> f64 {
    if fila_ms > teto_fila_ms(alvo_ms) { alvo_ms } else { fila_ms }
}

/// Acima disto a fila é absurda (suspensão etc.) e é limpa.
fn teto_fila_ms(alvo_ms: f64) -> f64 {
    (alvo_ms * 5.0).max(250.0)
}

/// Volume (0..=100) e mono aplicados no buffer já reamostrado
/// (task 66). Volume 100 + estéreo = nenhum toque (custo zero).
fn aplicar_volume_mono(samples: &mut [i16], volume: u8, mono: bool) {
    if volume == 100 && !mono {
        return;
    }
    let ganho = volume as i32;
    for par in samples.chunks_exact_mut(2) {
        let (mut l, mut r) = (par[0] as i32, par[1] as i32);
        if mono {
            let m = (l + r) / 2;
            l = m;
            r = m;
        }
        par[0] = (l * ganho / 100).clamp(-32768, 32767) as i16;
        par[1] = (r * ganho / 100).clamp(-32768, 32767) as i16;
    }
}

struct Sdl {
    window: *mut c_void,
    renderer: *mut c_void,
    game_texture: *mut c_void,
    overlay_texture: *mut c_void,
    /// Camada dos botões touch no canvas lógico dinâmico
    /// (painéis laterais/inferior fora do jogo, task 89).
    touch_texture: *mut c_void,
    logical: (i32, i32),
    /// Grade LCD/scanlines (task 60): textura ARGB do tamanho do
    /// destino, recriada só quando destino/intensidade mudam.
    filter_texture: *mut c_void,
    filter_size: (usize, usize),
    smoothing: Smoothing,
    game_w: usize,
    controller: *mut c_void,
    audio_device: u32,
    audio_priming: bool,
    audio_scratch: Vec<i16>,
    /// Ajustes da task 66, espelhados do Settings a cada quadro.
    volume: u8,
    mono: bool,
    audio_latency_ms: u16,
}

impl Sdl {
    fn new(fullscreen: bool, game_w: usize, game_h: usize) -> Result<Self, String> {
        unsafe {
            // Toque vira só evento de dedo e mouse só evento de
            // mouse: sem síntese cruzada duplicando ações.
            for hint in ["SDL_TOUCH_MOUSE_EVENTS", "SDL_MOUSE_TOUCH_EVENTS"] {
                let name = CString::new(hint).unwrap();
                let value = CString::new("0").unwrap();
                SDL_SetHint(name.as_ptr(), value.as_ptr());
            }
            if SDL_Init(SDL_INIT_VIDEO | SDL_INIT_AUDIO | SDL_INIT_JOYSTICK | SDL_INIT_GAMECONTROLLER) != 0 {
                return Err(format!("SDL_Init: {}", sdl_error()));
            }
            let title = CString::new("Capixaba Emu").unwrap();
            let flags = SDL_WINDOW_SHOWN
                | if fullscreen { SDL_WINDOW_FULLSCREEN_DESKTOP } else { 0 };
            let window = SDL_CreateWindow(
                title.as_ptr(), 0x2FFF_0000, 0x2FFF_0000,
                SCREEN_W as c_int, SCREEN_H as c_int, flags,
            );
            if window.is_null() {
                return Err(format!("SDL_CreateWindow: {}", sdl_error()));
            }
            let mut renderer = SDL_CreateRenderer(window, -1, SDL_RENDERER_ACCELERATED);
            if renderer.is_null() {
                renderer = SDL_CreateRenderer(window, -1, SDL_RENDERER_SOFTWARE);
            }
            if renderer.is_null() {
                return Err(format!("SDL_CreateRenderer: {}", sdl_error()));
            }
            // Canvas lógico fixo 640x480: no Android (tela maior,
            // fullscreen) a GPU letterboxa e escala; no R36S é 1:1.
            SDL_RenderSetLogicalSize(renderer, SCREEN_W as c_int, SCREEN_H as c_int);
            let game_texture = SDL_CreateTexture(
                renderer, SDL_PIXELFORMAT_ARGB8888, SDL_TEXTUREACCESS_STREAMING,
                game_w as c_int, game_h as c_int,
            );
            if game_texture.is_null() {
                return Err(format!("SDL_CreateTexture jogo: {}", sdl_error()));
            }
            // Framebuffer é RGB888 (alfa=0): sem isto, renderer acelerado
            // mistura com o fundo preto e a tela fica preta.
            SDL_SetTextureBlendMode(game_texture, 0); // SDL_BLENDMODE_NONE
            SDL_SetTextureScaleMode(game_texture, 0); // nearest
            let overlay_texture = SDL_CreateTexture(
                renderer, SDL_PIXELFORMAT_ARGB8888, SDL_TEXTUREACCESS_STREAMING,
                SCREEN_W as c_int, SCREEN_H as c_int,
            );
            if overlay_texture.is_null() {
                return Err(format!("SDL_CreateTexture overlay: {}", sdl_error()));
            }
            SDL_SetTextureBlendMode(overlay_texture, 1); // SDL_BLENDMODE_BLEND
            let touch_texture = SDL_CreateTexture(
                renderer, SDL_PIXELFORMAT_ARGB8888, SDL_TEXTUREACCESS_STREAMING,
                SCREEN_W as c_int, SCREEN_H as c_int,
            );
            if !touch_texture.is_null() {
                SDL_SetTextureBlendMode(touch_texture, 1);
            }
            SDL_ShowCursor(0);
            let spec = AudioSpec {
                freq: 44_100, format: 0x8010, channels: 2, silence: 0,
                samples: 1024, padding: 0, size: 0,
                callback: std::ptr::null_mut(), userdata: std::ptr::null_mut(),
            };
            let audio_device = SDL_OpenAudioDevice(
                std::ptr::null(), 0, &spec, std::ptr::null_mut(), 0,
            );
            let mut sdl = Self {
                window, renderer, game_texture, overlay_texture, touch_texture,
                logical: (SCREEN_W as i32, SCREEN_H as i32),
                filter_texture: std::ptr::null_mut(),
                filter_size: (0, 0),
                smoothing: Smoothing::Nearest,
                game_w,
                controller: std::ptr::null_mut(), audio_device,
                audio_scratch: Vec::new(),
                audio_priming: true,
                volume: 100,
                mono: false,
                audio_latency_ms: 50,
            };
            sdl.open_controller();
            Ok(sdl)
        }
    }

    fn open_controller(&mut self) {
        unsafe {
            if !self.controller.is_null() {
                return;
            }
            for i in 0..SDL_NumJoysticks() {
                if SDL_IsGameController(i) == 1 {
                    self.controller = SDL_GameControllerOpen(i);
                    if !self.controller.is_null() {
                        break;
                    }
                }
            }
        }
    }

    /// Fecha o controle removido e anula o ponteiro, pra um
    /// reconectado poder ser aberto de novo (DEVICEADDED).
    fn close_controller(&mut self) {
        if !self.controller.is_null() {
            unsafe { SDL_GameControllerClose(self.controller) };
            self.controller = std::ptr::null_mut();
        }
    }

    /// Enfileira com correção de deriva; devolve (fila_ms antes, underrun).
    fn queue_audio(&mut self, samples: &[i16]) -> (f64, bool) {
        if self.audio_device == 0 || samples.is_empty() {
            return (0.0, false);
        }
        unsafe {
            let queued = SDL_GetQueuedAudioSize(self.audio_device);
            // 44,1 kHz estéreo i16 = 176.400 bytes/s
            let fila_ms = queued as f64 * 1000.0 / 176_400.0;
            let underrun = !self.audio_priming && queued == 0;
            // Latência absurda (ex.: voltou de suspensão): limpa tudo
            // e trata a fila como neutra (50 ms) no ajuste — usar o
            // valor antigo punia o bloco novo sem motivo.
            let alvo = self.audio_latency_ms as f64;
            if fila_ms > teto_fila_ms(alvo) {
                self.clear_audio();
            }
            let fila_ajuste = fila_para_ajuste_alvo(fila_ms, alvo);
            ajustar_audio_alvo(samples, fila_ajuste, alvo, &mut self.audio_scratch);
            aplicar_volume_mono(&mut self.audio_scratch, self.volume, self.mono);
            let result = SDL_QueueAudio(
                self.audio_device,
                self.audio_scratch.as_ptr() as *const c_void,
                (self.audio_scratch.len() * 2) as u32,
            );
            // A SDL abre pausada. Encher com áudio real antes de consumir
            // evita iniciar com menos de um buffer de 1024 pares.
            if self.audio_priming && result == 0
                && audio_ready_alvo(
                    SDL_GetQueuedAudioSize(self.audio_device),
                    self.audio_latency_ms,
                )
            {
                SDL_PauseAudioDevice(self.audio_device, 0);
                self.audio_priming = false;
            }
            (fila_ms, underrun)
        }
    }

    fn clear_audio(&mut self) {
        if self.audio_device != 0 {
            unsafe {
                if !self.audio_priming { SDL_PauseAudioDevice(self.audio_device, 1); }
                SDL_ClearQueuedAudio(self.audio_device);
            }
            self.audio_priming = true;
        }
    }

    /// Suavização da escala (task 59): nearest ou bilinear na GPU.
    fn set_smoothing(&mut self, smoothing: Smoothing) {
        if self.smoothing != smoothing {
            self.smoothing = smoothing;
            unsafe { SDL_SetTextureScaleMode(self.game_texture, smoothing.sdl_mode()) };
        }
    }

    /// Sobe o padrão do filtro LCD/scanlines (task 60). Chamado só
    /// quando destino ou intensidade mudam; por quadro é um
    /// RenderCopy extra na GPU.
    fn set_filter(&mut self, px: &[u32], w: usize, h: usize) {
        unsafe {
            if self.filter_size != (w, h) {
                if !self.filter_texture.is_null() {
                    SDL_DestroyTexture(self.filter_texture);
                }
                self.filter_texture = SDL_CreateTexture(
                    self.renderer, SDL_PIXELFORMAT_ARGB8888,
                    SDL_TEXTUREACCESS_STREAMING, w as c_int, h as c_int,
                );
                if !self.filter_texture.is_null() {
                    SDL_SetTextureBlendMode(self.filter_texture, 1); // BLEND
                    SDL_SetTextureScaleMode(self.filter_texture, 0); // nearest
                }
                self.filter_size = (w, h);
            }
            if !self.filter_texture.is_null() {
                SDL_UpdateTexture(
                    self.filter_texture, std::ptr::null(),
                    px.as_ptr() as *const c_void, (w * 4) as c_int,
                );
            }
        }
    }

    /// Troca o tamanho da textura do jogo ao trocar de sistema
    /// pelo navegador (GB 160x144 <-> GBA 240x160).
    fn resize_game(&mut self, game_w: usize, game_h: usize) {
        if self.game_w == game_w {
            return;
        }
        unsafe {
            if !self.game_texture.is_null() {
                SDL_DestroyTexture(self.game_texture);
            }
            self.game_texture = SDL_CreateTexture(
                self.renderer, SDL_PIXELFORMAT_ARGB8888,
                SDL_TEXTUREACCESS_STREAMING, game_w as c_int, game_h as c_int,
            );
            if !self.game_texture.is_null() {
                SDL_SetTextureBlendMode(self.game_texture, 0);
                SDL_SetTextureScaleMode(self.game_texture, self.smoothing.sdl_mode());
            }
        }
        self.game_w = game_w;
    }

    fn window_size(&self) -> (i32, i32) {
        unsafe {
            let (mut ww, mut wh) = (SCREEN_W as c_int, SCREEN_H as c_int);
            SDL_GetWindowSize(self.window, &mut ww, &mut wh);
            (ww, wh)
        }
    }

    /// Converte coordenada normalizada do touch (0..1 da janela)
    /// pra coordenada lógica 640x480, descontando o letterbox.
    /// (SDL_RenderGetViewport NÃO serve aqui: com logical size
    /// ele devolve o viewport em coordenadas lógicas, não em
    /// pixels — ver touch::window_to_logical.)
    fn to_logical(&self, nx: f32, ny: f32) -> (i32, i32) {
        let (ww, wh) = self.window_size();
        touch::normalized_to_logical_in(nx, ny, ww, wh, self.logical.0, self.logical.1)
    }

    /// Mouse real: pixels da janela -> canvas lógico dinâmico.
    fn mouse_to_logical(&self, px: i32, py: i32) -> (i32, i32) {
        let (ww, wh) = self.window_size();
        touch::window_to_logical_in(px as f32, py as f32, ww, wh, self.logical.0, self.logical.1)
    }

    /// Ajusta o tamanho lógico ao aspecto da janela (painéis de
    /// controle fora do jogo em telas largas/altas). Devolve o
    /// tamanho lógico vigente; recria a textura touch se mudou.
    fn sync_logical(&mut self) -> (i32, i32) {
        let (ww, wh) = self.window_size();
        let want = touch::logical_size(ww, wh);
        if want != self.logical {
            self.logical = want;
            unsafe {
                SDL_RenderSetLogicalSize(self.renderer, want.0, want.1);
                if !self.touch_texture.is_null() {
                    SDL_DestroyTexture(self.touch_texture);
                }
                self.touch_texture = SDL_CreateTexture(
                    self.renderer, SDL_PIXELFORMAT_ARGB8888,
                    SDL_TEXTUREACCESS_STREAMING, want.0, want.1,
                );
                if !self.touch_texture.is_null() {
                    SDL_SetTextureBlendMode(self.touch_texture, 1);
                }
            }
        }
        self.logical
    }

    fn origin(&self) -> (i32, i32) {
        touch::origin(self.logical.0, self.logical.1)
    }

    /// Apresenta só o canvas 640x480 (navegador de ROMs, task 68).
    fn present_browser(&self, canvas: &[u32]) {
        unsafe {
            // Canvas do navegador é opaco (alfa 0): sem blend.
            SDL_SetTextureBlendMode(self.overlay_texture, 0);
            SDL_UpdateTexture(
                self.overlay_texture, std::ptr::null(),
                canvas.as_ptr() as *const c_void, (SCREEN_W * 4) as c_int,
            );
            SDL_RenderClear(self.renderer);
            let (ox, oy) = self.origin();
            let dst = SdlRect { x: ox, y: oy, w: SCREEN_W as c_int, h: SCREEN_H as c_int };
            SDL_RenderCopy(
                self.renderer, self.overlay_texture,
                std::ptr::null(), &dst as *const SdlRect as *const c_void,
            );
            SDL_RenderPresent(self.renderer);
            SDL_SetTextureBlendMode(self.overlay_texture, 1); // volta pro overlay do jogo
        }
    }

    /// Sobe o framebuffer nativo e apresenta escalado pela GPU.
    /// `overlay` Some(canvas) reenvia o overlay; None reutiliza a
    /// textura anterior (menu/FPS/mensagem não mudaram).
    fn present_frame(
        &self,
        fb: &[u32],
        dst_in: SdlRect,
        overlay: Option<&[u32]>,
        show_overlay: bool,
        show_filter: bool,
        touch: Option<&[u32]>,
        show_touch: bool,
    ) {
        let (ox, oy) = self.origin();
        let dst = SdlRect { x: dst_in.x + ox, y: dst_in.y + oy, ..dst_in };
        unsafe {
            SDL_UpdateTexture(
                self.game_texture, std::ptr::null(),
                fb.as_ptr() as *const c_void, (self.game_w * 4) as c_int,
            );
            if let Some(canvas) = overlay {
                SDL_UpdateTexture(
                    self.overlay_texture, std::ptr::null(),
                    canvas.as_ptr() as *const c_void, (SCREEN_W * 4) as c_int,
                );
            }
            SDL_RenderClear(self.renderer);
            SDL_RenderCopy(
                self.renderer, self.game_texture,
                std::ptr::null(), &dst as *const SdlRect as *const c_void,
            );
            if show_filter && !self.filter_texture.is_null() {
                SDL_RenderCopy(
                    self.renderer, self.filter_texture,
                    std::ptr::null(), &dst as *const SdlRect as *const c_void,
                );
            }
            if show_overlay {
                let od = SdlRect { x: ox, y: oy, w: SCREEN_W as c_int, h: SCREEN_H as c_int };
                SDL_RenderCopy(
                    self.renderer, self.overlay_texture,
                    std::ptr::null(), &od as *const SdlRect as *const c_void,
                );
            }
            if show_touch && !self.touch_texture.is_null() {
                if let Some(px) = touch {
                    SDL_UpdateTexture(
                        self.touch_texture, std::ptr::null(),
                        px.as_ptr() as *const c_void, self.logical.0 * 4,
                    );
                }
                SDL_RenderCopy(
                    self.renderer, self.touch_texture,
                    std::ptr::null(), std::ptr::null(),
                );
            }
            SDL_RenderPresent(self.renderer);
        }
    }
}

impl Drop for Sdl {
    fn drop(&mut self) {
        unsafe {
            if self.audio_device != 0 { SDL_CloseAudioDevice(self.audio_device); }
            if !self.controller.is_null() { SDL_GameControllerClose(self.controller); }
            if !self.game_texture.is_null() { SDL_DestroyTexture(self.game_texture); }
            if !self.overlay_texture.is_null() { SDL_DestroyTexture(self.overlay_texture); }
            if !self.touch_texture.is_null() { SDL_DestroyTexture(self.touch_texture); }
            if !self.filter_texture.is_null() { SDL_DestroyTexture(self.filter_texture); }
            if !self.renderer.is_null() { SDL_DestroyRenderer(self.renderer); }
            if !self.window.is_null() { SDL_DestroyWindow(self.window); }
            SDL_Quit();
        }
    }
}

// ---------- Canvas / desenho ----------
struct Canvas {
    px: Vec<u32>,
    w: usize,
    h: usize,
    /// Overlay transparente: pixels carregam alfa (ARGB) pra textura
    /// com blend. Canvas de screenshot continua RGB opaco.
    alpha_mode: bool,
}

impl Canvas {
    fn new() -> Self {
        Self::sized(SCREEN_W, SCREEN_H)
    }
    fn sized(w: usize, h: usize) -> Self {
        Self { px: vec![0x101418; w * h], w, h, alpha_mode: false }
    }
    fn resize(&mut self, w: usize, h: usize) {
        if (self.w, self.h) != (w, h) {
            self.w = w;
            self.h = h;
            self.px = vec![0; w * h];
        }
    }
    fn fill(&mut self, color: u32) {
        let v = if self.alpha_mode && color != 0 { color | 0xFF00_0000 } else { color };
        self.px.iter_mut().for_each(|p| *p = v);
    }
    fn blend_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32, alpha: u32) {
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
    fn blend_pixel(&mut self, x: i32, y: i32, color: u32, alpha: u32) {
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
    fn rounded(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, fill: Option<(u32, u32)>, border: Option<u32>) {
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
    /// Texto com a fonte bitmap proporcional nova: `height` é a
    /// altura da célula em px; o alfa do glifo é amostrado bilinear.
    /// Só roda quando o overlay muda (cacheado), custo fora do loop.
    fn text_h(&mut self, x: i32, y: i32, height: usize, color: u32, text: &str) {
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
    fn check(&mut self, x: i32, y: i32, color: u32) {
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
    fn text_centered_h(&mut self, y: i32, height: usize, color: u32, text: &str) {
        let w = font::text_width(text, height) as i32;
        self.text_h((self.w as i32 - w) / 2, y, height, color, text);
    }
    fn text_right_h(&mut self, x_right: i32, y: i32, height: usize, color: u32, text: &str) {
        let w = font::text_width(text, height) as i32;
        self.text_h(x_right - w, y, height, color, text);
    }
}

// ---------- App / menu ----------
/// Frameskip (0.15.0): desligado por padrão. Auto pula a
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
            frameskip: Frameskip::Off,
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
    settings: Settings,
    scope: Scope,
    cheat_index: usize,
    cheat_list_open: bool,
    cheat_scroll: usize,
    cheats_on: Vec<bool>,
    confirm_restore: bool,
    hardcore: bool,
    confirm_hardcore: bool,
    rewinding: bool,
    fps_bits: u64,
    message: String,
    message_visible: bool,
}

pub const TAB_VIDEO: usize = 0;
pub const TAB_AUDIO: usize = 1;
pub const TAB_CONTROLES: usize = 2;
pub const TAB_JOGO: usize = 3;
pub const TAB_SISTEMA: usize = 4;
const TABS: [&str; 5] = ["VÍDEO", "ÁUDIO", "CONTROLES", "JOGO", "SISTEMA"];
/// Linhas por aba (ver menu_row).
const TAB_ROWS: [usize; 5] = [11, 4, 9, 12, 4];
// Vídeo: Escala, Posição vertical, Suavização, Filtro LCD, Scanlines,
// Correção de cor, Saturação, Brilho, Contraste, Gamma, Paleta GB
// Áudio: Som, Volume, Canais, Latência alvo
// Controles: informações, Rewind ligado/intervalo (task 85;
// remapeamento é a task 67)
// Jogo: Continuar, Trocar de jogo (task 68), Salvar estado,
// Carregar estado, Slot, Velocidade,
// Frameskip, Cheats, Tirar foto, Reiniciar jogo, Modo hardcore
// (task 84), Restaurar backup
// Sistema: Salvar ajustes em, Mostrar FPS, Restaurar padrões, Sair

/// Teto de RAM do anel de rewind (task 85): estado GBA ~400 KB,
/// então ~60 capturas; GB/GBC bem mais, limitado também em nº.
const REWIND_MAX_BYTES: usize = 24 * 1024 * 1024;
const REWIND_MAX_STATES: usize = 240;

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
    settings: Settings,
    scope: Scope,
    global_cfg: PathBuf,
    lut: Option<ColorLut>,
    message: String,
    message_frames: u32,
    kb: Input,
    pad: Input,
    /// Touch (task 89): botões atuais + dedo->botão, pra multitouch.
    touch: Input,
    touch_fingers: Vec<(i64, TouchButton)>,
    touch_visible: bool,
    /// Zonas do layout vigente (canvas lógico dinâmico).
    touch_zones: Vec<touch::Zone>,
    /// (largura, altura, tamanho%) do layout já calculado.
    touch_layout_key: (i32, i32, u8),
    /// Chave da camada touch desenhada por último.
    touch_drawn_key: Option<(u16, i32, i32, u8, u8, bool)>,
    /// App em segundo plano (Android): loop suspenso, save gravado.
    suspended: bool,
    axis_x: i16,
    axis_y: i16,
    fast_forward: bool,
    resync: bool,
    quit: bool,
    /// Menu pediu o navegador pra trocar de jogo (task 68).
    open_browser: bool,
    frames: u64,
    /// Framebuffer convertido (paleta cinza/LUT) em tamanho nativo.
    fb_scratch: Vec<u32>,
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
        let mut settings = config::load(&rom_path, &global_cfg);
        if opts.fit_screen {
            settings.scale = ScaleMode::Preencher;
        }
        if opts.frameskip_set {
            settings.frameskip = opts.frameskip;
        }
        let hardcore = settings.hardcore;
        if hardcore && settings.speed == 0 {
            settings.speed = 1; // câmera lenta é bloqueada (task 84)
        }
        let lut = settings.color_active().then(|| ColorLut::build(&settings));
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
            settings,
            scope: Scope::PorJogo,
            global_cfg,
            lut,
            message: notice.to_owned(),
            message_frames: 180,
            kb: Input::default(),
            pad: Input::default(),
            touch: Input::default(),
            touch_fingers: Vec::new(),
            touch_visible: cfg!(target_os = "android") || opts.touch,
            touch_zones: touch::layout(640, 480, 100),
            touch_layout_key: (640, 480, 100),
            touch_drawn_key: None,
            suspended: false,
            axis_x: 0,
            axis_y: 0,
            fast_forward: false,
            resync: false,
            quit: false,
            open_browser: false,
            fb_scratch: Vec::new(),
            overlay_key: None,
            fps_value: 0.0,
            fps_count: 0,
            fps_since: Instant::now(),
            frames: 0,
        };
        if opts.start_cheat_list {
            app.tab = TAB_JOGO;
            app.selected[TAB_JOGO] = 7;
            app.open_cheat_list();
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
        self.rom_path.with_extension(format!("state{}", self.settings.slot))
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
                    self.say("Erro ao gravar save");
                    return false;
                }
                true
            }
            Err(_) => {
                // Thread morreu sem devolver a Battery: sem ela não
                // dá pra gravar com segurança nesta sessão.
                self.say("Erro ao gravar save");
                false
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
            self.say("Erro ao gravar save");
            return false;
        }
        true
    }

    /// Save periódico (~10 s) fora do loop principal: o sync_all
    /// no cartão SD não engasga mais o quadro. Atomicidade e
    /// backup iguais; se já houver um em andamento, pula.
    fn save_battery_periodic(&mut self) {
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
        let battery = self.battery.as_ref().map(|b| b.has_current_save()).unwrap_or(false)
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
        self.resync = true;
        self.sys = make_system_arc(self.rom.clone(), self.kind);
        self.sys.load_save_ram(battery);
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

    /// Linha do menu: (rótulo, valor). Valor vazio = ação/informação
    /// sem ‹ ›; com valor, esquerda/direita ajusta.
    fn menu_row(&self, tab: usize, row: usize) -> (String, String) {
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
            (TAB_VIDEO, _) => ("Paleta GB".into(),
                if s.palette_gray { "Cinza".into() } else { "Verde".into() }),
            (TAB_AUDIO, 0) => ("Som".into(),
                if s.sound_on { "Ligado".into() } else { "Desligado".into() }),
            (TAB_AUDIO, 1) => ("Volume".into(), format!("{}%", s.volume)),
            (TAB_AUDIO, 2) => ("Canais".into(),
                if s.mono { "Mono".into() } else { "Estéreo".into() }),
            (TAB_AUDIO, _) => ("Latência alvo".into(),
                format!("{} ms", s.audio_latency_ms)),
            (TAB_CONTROLES, 0) => ("Menu: L3, Select+X ou Esc".into(), String::new()),
            (TAB_CONTROLES, 1) => ("Abas: L/R ou Q/W".into(), String::new()),
            (TAB_CONTROLES, 2) => ("Rewind: segurar R3 ou Backspace".into(), String::new()),
            (TAB_CONTROLES, 3) => ("Turbo: X/Y viram A/B".into(), String::new()),
            (TAB_CONTROLES, 4) => ("Rewind".into(), match (self.hardcore, s.rewind) {
                (true, _) => "Bloqueado (hardcore)".into(),
                (false, true) => "Ligado".into(),
                (false, false) => "Desligado".into(),
            }),
            (TAB_CONTROLES, 5) => ("Intervalo do rewind".into(),
                format!("{} quadros", s.rewind_interval)),
            (TAB_CONTROLES, 6) => ("Botões touch: opacidade".into(),
                format!("{}%", s.touch_opacity)),
            (TAB_CONTROLES, 7) => ("Botões touch: tamanho".into(),
                format!("{}%", s.touch_size)),
            (TAB_CONTROLES, _) => ("Teclado: setas, X, Z, Q/W, Enter".into(), String::new()),
            (TAB_JOGO, 0) => ("Continuar".into(), String::new()),
            (TAB_JOGO, 1) => ("Trocar de jogo".into(), String::new()),
            (TAB_JOGO, 2) => ("Salvar estado".into(), String::new()),
            (TAB_JOGO, 3) => ("Carregar estado".into(), String::new()),
            (TAB_JOGO, 4) => ("Slot".into(), format!("{}", s.slot)),
            (TAB_JOGO, 5) => ("Velocidade".into(), match s.speed {
                0 => "0,5× (câmera lenta)".into(),
                n => format!("{n}×"),
            }),
            (TAB_JOGO, 6) => ("Frameskip".into(), s.frameskip.label().into()),
            (TAB_JOGO, 7) => ("Cheats".into(), if self.hardcore {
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
            (TAB_JOGO, 8) => ("Tirar foto".into(), String::new()),
            (TAB_JOGO, 9) => ("Reiniciar jogo".into(), String::new()),
            (TAB_JOGO, 10) => ("Modo hardcore".into(),
                if self.hardcore { "Ligado".into() } else { "Desligado".into() }),
            (TAB_JOGO, _) => ("Restaurar backup".into(), String::new()),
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
        let result = match self.scope {
            Scope::PorJogo => config::save(&config::per_game_path(&self.rom_path), &self.settings),
            Scope::Global => {
                // Hardcore nunca vai pro global (task 84).
                let mut global = self.settings.clone();
                global.hardcore = false;
                config::save(&self.global_cfg, &global)
            }.and_then(|()| {
                match std::fs::remove_file(config::per_game_path(&self.rom_path)) {
                    Ok(()) => Ok(()),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    Err(e) => Err(e),
                }
            }).and_then(|()| {
                // Apagar o por-jogo não pode levar o hardcore junto.
                if self.settings.hardcore {
                    config::save_hardcore(&self.rom_path, true)
                } else {
                    Ok(())
                }
            }),
        };
        if let Err(e) = result {
            eprintln!("Ajustes: {e}");
            self.say("Erro ao gravar ajustes");
        }
    }

    fn refresh_lut(&mut self) {
        self.lut = self.settings.color_active().then(|| ColorLut::build(&self.settings));
    }

    fn menu_adjust(&mut self, dir: i32) {
        let row = self.selected[self.tab];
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
            (TAB_VIDEO, _) => s.palette_gray = !s.palette_gray,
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
                // Câmera lenta (0) fora do hardcore (task 84).
                let speeds: &[u32] = if self.hardcore { &[1, 2, 4] } else { &[0, 1, 2, 4] };
                let i = speeds.iter().position(|&v| v == s.speed).unwrap_or(0) as i32;
                s.speed = speeds[(i + dir).rem_euclid(speeds.len() as i32) as usize];
            }
            (TAB_CONTROLES, 4) => {
                s.rewind = !s.rewind;
            }
            (TAB_CONTROLES, 5) => {
                let all = [15u16, 30, 60, 120];
                let i = all.iter().position(|&v| v == s.rewind_interval).unwrap_or(1) as i32;
                s.rewind_interval = all[(i + dir).rem_euclid(4) as usize];
            }
            (TAB_CONTROLES, 6) => step_pct(&mut s.touch_opacity, dir, 20, 90, 5),
            (TAB_CONTROLES, 7) => step_pct(&mut s.touch_size, dir, 80, 130, 10),
            (TAB_JOGO, 6) => s.frameskip = s.frameskip.cycle(dir),
            // Cheats: A abre a lista (0.19.3); ‹ › não ajusta.
            (TAB_JOGO, 7) => changed = false,
            (TAB_SISTEMA, 0) => {
                self.scope = match self.scope {
                    Scope::PorJogo => Scope::Global,
                    Scope::Global => Scope::PorJogo,
                };
                changed = false; // o escopo vale pro próximo ajuste
            }
            (TAB_SISTEMA, 1) => s.show_fps = !s.show_fps,
            _ => changed = false,
        }
        if changed {
            if !self.settings.rewind {
                self.rewind_clear();
            }
            self.refresh_lut();
            self.persist_settings();
        }
    }

    fn menu_confirm(&mut self, canvas: &Canvas) {
        let row = self.selected[self.tab];
        match (self.tab, row) {
            (TAB_JOGO, 0) => self.menu_open = false,
            (TAB_JOGO, 1) => {
                // Trocar de jogo (task 68): grava o save e volta
                // pro navegador sem sair do emulador.
                if self.save_battery() {
                    self.open_browser = true;
                    self.menu_open = false;
                }
            }
            (TAB_JOGO, 2) => self.save_state(),
            (TAB_JOGO, 3) => self.load_state(),
            (TAB_JOGO, 7) => self.open_cheat_list(),
            (TAB_JOGO, 8) => {
                let _ = canvas;
                self.screenshot()
            }
            (TAB_JOGO, 9) => self.reset(),
            (TAB_JOGO, 10) => self.toggle_hardcore(),
            (TAB_JOGO, 11) => self.restore_backup(),
            (TAB_SISTEMA, 2) => {
                let hardcore = self.settings.hardcore;
                self.settings = Settings::default();
                // Padrões não desligam o hardcore sem reset (task 84).
                self.settings.hardcore = hardcore;
                if self.hardcore && self.settings.speed == 0 {
                    self.settings.speed = 1;
                }
                self.rewind_clear();
                self.refresh_lut();
                self.persist_settings();
                self.say("Ajustes restaurados");
            }
            (TAB_SISTEMA, 3) => self.quit = true,
            (TAB_CONTROLES, _) => {}
            // Linhas ajustáveis: confirmar avança um passo.
            _ => self.menu_adjust(1),
        }
    }

    /// Controle removido: zera botões/eixos pra não ficar botão
    /// preso; o fechamento do ponteiro é do Sdl::close_controller.
    fn controller_removed(&mut self) {
        self.pad = Input::default();
        self.pad_rewind = false;
        self.axis_x = 0;
        self.axis_y = 0;
    }

    fn current_input(&self) -> Input {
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
    fn refresh_touch(&mut self) {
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

    /// Recalcula as zonas se o canvas lógico ou o tamanho
    /// configurado mudaram (rotação, ajuste no menu).
    fn set_touch_layout(&mut self, logical_w: i32, logical_h: i32) {
        let key = (logical_w, logical_h, self.settings.touch_size);
        if key != self.touch_layout_key {
            self.touch_layout_key = key;
            self.touch_zones = touch::layout(logical_w, logical_h, self.settings.touch_size);
            self.touch_drawn_key = None;
        }
    }

    /// Desenha a camada touch se algo mudou; devolve true se a
    /// textura precisa ser reenviada.
    fn draw_touch_layer(&mut self, canvas: &mut Canvas) -> bool {
        let (lw, lh, _) = self.touch_layout_key;
        canvas.resize(lw as usize, lh as usize);
        let key = (
            touch::mask(&self.touch_fingers.iter().map(|(_, b)| *b).collect::<Vec<_>>()),
            lw,
            lh,
            self.settings.touch_opacity,
            self.settings.touch_size,
            self.touch_visible,
        );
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
    fn touch_event(&mut self, finger: i64, x: i32, y: i32, held: bool, pressed: bool, canvas: &Canvas) {
        self.touch_visible = true;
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

    /// Segundo plano (Android): grava save e suspende o loop.
    fn enter_background(&mut self) {
        if !self.suspended {
            self.suspended = true;
            self.touch_fingers.clear();
            self.refresh_touch();
            self.kb = Input::default();
            self.pad = Input::default();
            self.save_battery();
        }
    }

    fn enter_foreground(&mut self) {
        if self.suspended {
            self.suspended = false;
            self.resync = true;
        }
    }

    /// Retângulo de destino do jogo (task 58); quem escala é a GPU.
    fn dst_rect(&self) -> SdlRect {
        let (gw, gh) = (self.sys.width(), self.sys.height());
        let (dw, dh) = match self.settings.scale {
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
        let y = ((SCREEN_H as i32 - dh as i32) / 2 + self.settings.pos_y)
            .clamp(0, (SCREEN_H as i32 - dh as i32).max(0));
        SdlRect {
            x: ((SCREEN_W - dw) / 2) as c_int,
            y: y as c_int,
            w: dw as c_int,
            h: dh as c_int,
        }
    }

    fn gray_pixel(px: u32) -> u32 {
        match px {
            0xE0F8D0 => 0xF8F8F8,
            0x88C070 => 0xA8A8A8,
            0x346856 => 0x585858,
            0x081820 => 0x080808,
            other => other,
        }
    }

    /// Framebuffer nativo pronto pra textura. Sem paleta cinza nem
    /// correção de cor, empresta o do core (custo zero); com ajuste,
    /// converte num scratch reutilizado via LUT (tasks 61–62).
    fn native_fb(&mut self) -> &[u32] {
        if !self.settings.palette_gray && self.lut.is_none() {
            return self.sys.framebuffer();
        }
        let fb = self.sys.framebuffer();
        self.fb_scratch.clear();
        match (&self.lut, self.settings.palette_gray) {
            (Some(lut), true) => self
                .fb_scratch
                .extend(fb.iter().map(|&px| lut.map(Self::gray_pixel(px)))),
            (Some(lut), false) => self.fb_scratch.extend(fb.iter().map(|&px| lut.map(px))),
            (None, _) => self.fb_scratch.extend(fb.iter().map(|&px| Self::gray_pixel(px))),
        }
        &self.fb_scratch
    }

    /// Canvas lógico maior que 640x480 (painéis de controle).
    fn touch_dynamic(&self) -> bool {
        self.touch_layout_key.0 != SCREEN_W as i32
            || self.touch_layout_key.1 != SCREEN_H as i32
    }

    fn overlay_visible(&self) -> bool {
        (self.touch_visible && !self.touch_dynamic())
            || self.menu_open
            || self.settings.show_fps
            || (self.message_frames > 0 && !self.message.is_empty())
    }

    /// Redesenha o overlay só se algo visível mudou; devolve true se
    /// a textura precisa ser reenviada.
    fn draw_overlay(&mut self, canvas: &mut Canvas) -> bool {
        let key = OverlayKey {
            menu_open: self.menu_open,
            tab: self.tab,
            selected: self.selected,
            settings: self.settings.clone(),
            scope: self.scope,
            cheat_index: self.cheat_index,
            cheat_list_open: self.cheat_list_open,
            cheat_scroll: self.cheat_scroll,
            cheats_on: self.cheats.iter().map(|c| c.on).collect(),
            confirm_restore: self.confirm_restore,
            hardcore: self.hardcore,
            confirm_hardcore: self.confirm_hardcore,
            rewinding: self.rewind_held(),
            fps_bits: self.fps_value.to_bits(),
            message: self.message.clone(),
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
    fn draw(&self, canvas: &mut Canvas) {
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
    fn draw_cheat_list(&self, canvas: &mut Canvas) {
        canvas.blend_rect(0, 0, SCREEN_W as i32, SCREEN_H as i32, 0x000000, 150);
        let (x, y, w, h) = (44, 14, 552, 452);
        canvas.rounded(x, y, w, h, 14, Some((0x14202A, 242)), Some(0x2EC4B6));
        canvas.text_centered_h(
            y + 14,
            30,
            0xFFFFFF,
            concat!("CAPIXABA EMU ", env!("CARGO_PKG_VERSION")),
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
                canvas.rounded(x + 20, iy - 4, w - 40, 27, 8, Some((0x1D4A44, 255)), None);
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

    /// Botões touch translúcidos (task 89); pressionado acende.
    fn draw_touch(&self, canvas: &mut Canvas) {
        // Screenshot (canvas 640x480) usa o layout clássico;
        // a camada ao vivo usa as zonas do canvas dinâmico.
        let classic;
        let zones: &[touch::Zone] = if canvas.w == SCREEN_W && canvas.h == SCREEN_H
            && self.touch_dynamic()
        {
            classic = touch::layout(640, 480, self.settings.touch_size);
            &classic
        } else {
            &self.touch_zones
        };
        let base_alpha = (self.settings.touch_opacity as u32 * 255 / 100).max(30);
        for z in zones {
            let pressed = self.touch_fingers.iter().any(|(_, b)| *b == z.button);
            let (fill, alpha) = if pressed {
                (0x2EC4B6, (base_alpha + 90).min(235))
            } else {
                (0x14202A, base_alpha)
            };
            let radius = (z.w.min(z.h) / 2).min(28);
            canvas.rounded(z.x, z.y, z.w, z.h, radius, Some((fill, alpha)), Some(0x2EC4B6));
            let size = if z.label.len() > 2 { 14 } else { 22 };
            let tw = font::text_width(z.label, size) as i32;
            canvas.text_h(
                z.x + (z.w - tw) / 2,
                z.y + (z.h - size as i32) / 2,
                size,
                0xFFFFFF,
                z.label,
            );
        }
    }

    fn draw_ui(&self, canvas: &mut Canvas) {
        if self.menu_open && self.cheat_list_open {
            self.draw_cheat_list(canvas);
        } else if self.menu_open {
            canvas.blend_rect(0, 0, SCREEN_W as i32, SCREEN_H as i32, 0x000000, 150);
            let (x, y, w, h) = (44, 14, 552, 452);
            canvas.rounded(x, y, w, h, 14, Some((0x14202A, 242)), Some(0x2EC4B6));
            canvas.text_centered_h(
                y + 14,
                30,
                0xFFFFFF,
                concat!("CAPIXABA EMU ", env!("CARGO_PKG_VERSION")),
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
                    canvas.rounded(tx, tab_y, widths[i], 28, 8, Some((0x1D4A44, 255)), Some(0x2EC4B6));
                }
                let color = if i == self.tab { 0xFFFFFF } else { 0x8FA8AE };
                let tw = font::text_width(tab, 16) as i32;
                canvas.text_h(tx + (widths[i] - tw) / 2, tab_y + 5, 16, color, tab);
                tx += widths[i] + 8;
            }
            // Linhas da aba
            for row in 0..TAB_ROWS[self.tab] {
                let iy = y + 112 + row as i32 * 26;
                let selected = row == self.selected[self.tab];
                if selected {
                    canvas.rounded(x + 20, iy - 4, w - 40, 27, 8, Some((0x1D4A44, 255)), None);
                    canvas.text_h(x + 32, iy, 19, 0x2EC4B6, ">");
                }
                let (label, value) = self.menu_row(self.tab, row);
                let color = if selected { 0xFFFFFF } else { 0xC8D6DA };
                canvas.text_h(x + 64, iy, 19, color, &label);
                if !value.is_empty() {
                    let vcolor = if selected { 0x2EC4B6 } else { 0xDCE8EA };
                    canvas.text_right_h(x + w - 64, iy, 19, vcolor, &value);
                    if !(self.tab == TAB_JOGO && row == 7) {
                        let vw = font::text_width(&value, 19) as i32;
                        canvas.text_h(x + w - 64 - vw - 26, iy, 19, 0x7FA8A0, "‹");
                        canvas.text_h(x + w - 48, iy, 19, 0x7FA8A0, "›");
                    }
                }
            }
            let help = if self.tab == TAB_JOGO && self.selected[TAB_JOGO] == 10 {
                "A confirma: entra/sai só reiniciando o jogo"
            } else if self.tab == TAB_CONTROLES && self.selected[TAB_CONTROLES] >= 4 {
                "Segure R3 ou Backspace no jogo pra voltar no tempo"
            } else if self.tab == TAB_JOGO && self.selected[TAB_JOGO] == 7 {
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

// ---------- Entrada e loop principal ----------
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Up, Down, Left, Right, Confirm, Back, Menu, Save, Load, Shot, TabPrev, TabNext,
}

impl App {
    fn handle_action(&mut self, action: Action, canvas: &Canvas) {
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
            let rows = TAB_ROWS[self.tab];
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

    fn key(&mut self, sym: i32, down: bool, repeat: bool, canvas: &Canvas) {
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
            9 => self.fast_forward = down,       // Tab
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
        let action = match sym {
            27 => Some(if self.menu_open { Action::Back } else { Action::Menu }), // Esc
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
            if self.menu_open || matches!(a, Action::Menu | Action::Save | Action::Load | Action::Shot) {
                self.handle_action(a, canvas);
            }
        }
    }

    fn pad_button(&mut self, button: u8, down: bool, canvas: &Canvas) {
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
        if self.menu_open {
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

#[cfg(test)]
fn audio_ready(bytes: u32) -> bool {
    bytes >= 2 * 1024 * 4 // dois buffers estéreo i16, cerca de 46 ms
}

/// Reserva inicial conforme a latência alvo (task 66): enche até
/// o alvo (mínimo um buffer SDL, máximo ~150 ms) antes de tocar.
fn audio_ready_alvo(bytes: u32, alvo_ms: u16) -> bool {
    let alvo_bytes = (alvo_ms as u32 * 176_400 / 1000).clamp(4096, 26_460);
    bytes >= alvo_bytes
}

fn frame_deadline(previous: Instant, period: Duration, now: Instant) -> Instant {
    let deadline = previous + period;
    if now.saturating_duration_since(deadline) > Duration::from_millis(50) {
        now
    } else {
        deadline
    }
}

// Não sacrificar uma imagem por um pico isolado. Só permitir o segundo
// salto quando o atraso já exceder um quadro inteiro.
fn auto_skip(lag: Duration, work: Duration, period: Duration, streak: u32) -> bool {
    match streak {
        0 => lag >= period / 2 || (lag >= period / 6 && work > period),
        1 => lag >= period,
        _ => false,
    }
}


// ---------- Sessão: navegador <-> jogo (task 68) ----------

enum Outcome {
    Quit,
    Browser,
}

/// Carrega ROM (solto/zip/7z) e detecta o sistema, igual à CLI.
fn load_game(path: &Path) -> Result<(Arc<[u8]>, Kind), String> {
    let loaded = crate::archive::load(path)?;
    let kind = crate::detect(&loaded.bytes).unwrap_or_else(|| {
        let lower = path.to_string_lossy().to_ascii_lowercase();
        if lower.ends_with(".gba") {
            Kind::Gba
        } else if lower.ends_with(".gbc") {
            Kind::Gbc
        } else {
            Kind::Gb
        }
    });
    Ok((loaded.bytes, kind))
}

fn library_path(opts: &PlayOptions) -> PathBuf {
    let global = match &opts.config_dir {
        Some(dir) => dir.join("capixaba-emu.cfg"),
        None => config::global_path(),
    };
    global.with_file_name("capixaba-biblioteca.txt")
}

/// Abre direto num jogo; pelo menu dá pra trocar pelo navegador.
pub fn play(rom: Arc<[u8]>, kind: Kind, rom_path: PathBuf, opts: PlayOptions) -> Result<(), String> {
    session(Some((rom, kind, rom_path)), opts)
}

/// Abre sem ROM: cai no navegador de ROMs (task 68).
pub fn play_without_rom(opts: PlayOptions) -> Result<(), String> {
    session(None, opts)
}

/// Mensagem curta pro rodapé do navegador (cabe na largura).
fn truncate_notice(msg: &str) -> String {
    let mut out: String = msg.chars().take(64).collect();
    if msg.chars().count() > 64 {
        out.push('…');
    }
    out
}

fn session(
    first: Option<(Arc<[u8]>, Kind, PathBuf)>,
    opts: PlayOptions,
) -> Result<(), String> {
    let mut sdl = Sdl::new(opts.fullscreen, 240, 160)?;
    let lib_path = library_path(&opts);
    let mut next = first;
    // Erro ao abrir ROM/save NÃO fecha o app (no Android, .7z sem
    // decodificador fechava tudo): volta pro navegador avisando.
    let mut notice: Option<String> = None;
    loop {
        let (rom, kind, rom_path) = match next.take() {
            Some(game) => game,
            None => {
                let Some(path) =
                    run_browser(&mut sdl, &opts, &lib_path, notice.take())?
                else {
                    return Ok(());
                };
                match load_game(&path) {
                    Ok((rom, kind)) => (rom, kind, path),
                    Err(e) => {
                        eprintln!("Abrir ROM: {e}");
                        notice = Some(truncate_notice(&e));
                        continue;
                    }
                }
            }
        };
        // Recentes/última pasta do navegador (task 68).
        let mut library = Library::load(lib_path.clone());
        library.touch_recent(&rom_path);
        if let Err(e) = library.save() {
            eprintln!("Biblioteca: {e}");
        }
        let app = match App::new(rom, kind, rom_path, &opts) {
            Ok(app) => app,
            Err(e) => {
                eprintln!("Abrir save: {e}");
                notice = Some(truncate_notice(&format!("Erro ao abrir save: {e}")));
                continue;
            }
        };
        sdl.resize_game(app.sys.width(), app.sys.height());
        sdl.clear_audio();
        match run_game(app, &mut sdl, &opts)? {
            Outcome::Quit => return Ok(()),
            Outcome::Browser => continue,
        }
    }
}

/// Toque/clique no navegador (coordenada lógica): botão Voltar,
/// abas trocam o modo, linha seleciona e toque de novo abre.
/// Devolve (ROM escolhida, sair).
fn browser_tap(browser: &mut Browser, x: i32, y: i32) -> (Option<PathBuf>, bool) {
    if (36..120).contains(&x) && (22..52).contains(&y) {
        return (None, !browser.back());
    }
    if (62..90).contains(&y) && (150..490).contains(&x) {
        let modes = [BrowserMode::Pastas, BrowserMode::Recentes, BrowserMode::Favoritos];
        browser.set_mode(modes[((x - 150) / 114).clamp(0, 2) as usize]);
    } else if (40..412).contains(&x) && y >= 119 {
        let row = ((y - 119) / 26) as usize;
        if row < 12 {
            let start = browser
                .selected
                .saturating_sub(11)
                .min(browser.entries.len().saturating_sub(12));
            let idx = start + row;
            if idx < browser.entries.len() {
                if idx == browser.selected {
                    return (browser.activate(), false);
                }
                browser.selected = idx;
            }
        }
    }
    (None, false)
}

/// Loop do navegador: desenha no canvas 640x480 e apresenta pela
/// textura de overlay. Devolve a ROM escolhida ou None (sair).
fn run_browser(
    sdl: &mut Sdl,
    opts: &PlayOptions,
    lib_path: &Path,
    notice: Option<String>,
) -> Result<Option<PathBuf>, String> {
    let library = Library::load(lib_path.to_path_buf());
    let mut browser = Browser::new(library, opts.start_dir.clone());
    if let Some(msg) = notice {
        browser.message = msg;
    }
    let mut canvas = Canvas::new();
    let frame_time = Duration::from_secs_f64(1.0 / 59.73);
    let mut next_frame = Instant::now();
    let mut frames = 0u64;
    let mut axis_cooldown = 0u32;
    let mut axis_x = 0i16;
    let mut axis_y = 0i16;
    // Capa decodificada só quando a seleção muda.
    let mut cover_cache: Option<(PathBuf, Option<browser::Cover>)> = None;
    loop {
        let mut chosen: Option<PathBuf> = None;
        let mut quit = false;
        loop {
            let mut event = [0u8; 56];
            let has = unsafe { SDL_PollEvent(event.as_mut_ptr()) };
            if has == 0 {
                break;
            }
            let ev_type = u32::from_le_bytes(event[0..4].try_into().unwrap());
            match ev_type {
                EV_QUIT => quit = true,
                EV_KEYDOWN => {
                    let sym = i32::from_le_bytes(event[20..24].try_into().unwrap());
                    match sym {
                        27 => {
                            if !browser.back() {
                                quit = true;
                            }
                        }
                        1073741906 => browser.move_selection(-1), // cima
                        1073741905 => browser.move_selection(1),  // baixo
                        1073741904 => browser.move_selection(-12), // esquerda: página
                        1073741903 => browser.move_selection(12),  // direita: página
                        1073741898 => browser.selected = 0,        // Home
                        1073741901 => browser.move_selection(i32::MAX / 2), // End
                        13 => chosen = browser.activate(),          // Enter
                        9 => {
                            // Tab: Pastas -> Recentes -> Favoritos
                            let mode = browser.mode.cycle(1);
                            browser.set_mode(mode);
                        }
                        1073741883 => browser.toggle_favorite_selected(), // F2
                        8 => {
                            // Backspace apaga a busca; sem busca, volta.
                            if browser.query.is_empty() {
                                if !browser.back() {
                                    quit = true;
                                }
                            } else {
                                browser.erase_query();
                            }
                        }
                        // Digitar filtra (busca por nome, sem acento).
                        32..=126 => {
                            if let Some(ch) = char::from_u32(sym as u32) {
                                browser.type_query(ch);
                            }
                        }
                        _ => {}
                    }
                }
                EV_CONTROLLER_BUTTONDOWN => match event[12] {
                    11 => browser.move_selection(-1),
                    12 => browser.move_selection(1),
                    13 => browser.move_selection(-12),
                    14 => browser.move_selection(12),
                    0 | 6 => chosen = browser.activate(), // A/Start
                    1 => {
                        if !browser.back() {
                            quit = true;
                        }
                    }
                    2 => browser.toggle_favorite_selected(), // X
                    3 => browser.query.clear(),              // Y limpa busca
                    9 => {
                        let mode = browser.mode.cycle(-1);
                        browser.set_mode(mode);
                    }
                    10 => {
                        let mode = browser.mode.cycle(1);
                        browser.set_mode(mode);
                    }
                    _ => {}
                },
                EV_CONTROLLER_AXIS => {
                    let value = i16::from_le_bytes(event[16..18].try_into().unwrap());
                    match event[12] {
                        0 => axis_x = value,
                        1 => axis_y = value,
                        _ => {}
                    }
                }
                EV_CONTROLLER_DEVICEADDED => sdl.open_controller(),
                EV_CONTROLLER_DEVICEREMOVED => sdl.close_controller(),
                EV_FINGERDOWN => {
                    let (_, nx, ny) = finger_event(&event);
                    let (x, y) = sdl.to_logical(nx, ny);
                    let (ox, oy) = sdl.origin();
                    let (c, q) = browser_tap(&mut browser, x - ox, y - oy);
                    chosen = c;
                    quit = quit || q;
                }
                EV_MOUSEBUTTONDOWN => {
                    if let Some((px, py)) = mouse_event(&event, true) {
                        let (x, y) = sdl.mouse_to_logical(px, py);
                        let (ox, oy) = sdl.origin();
                        let (c, q) = browser_tap(&mut browser, x - ox, y - oy);
                        chosen = c;
                        quit = quit || q;
                    }
                }
                EV_APP_TERMINATING => quit = true,
                _ => {}
            }
        }
        // Analógico navega com pausa entre passos.
        if axis_cooldown > 0 {
            axis_cooldown -= 1;
        } else if axis_y > 16000 {
            browser.move_selection(1);
            axis_cooldown = 9;
        } else if axis_y < -16000 {
            browser.move_selection(-1);
            axis_cooldown = 9;
        } else if axis_x > 16000 {
            browser.move_selection(12);
            axis_cooldown = 12;
        } else if axis_x < -16000 {
            browser.move_selection(-12);
            axis_cooldown = 12;
        }
        if let Some(path) = chosen {
            if let Some(dir) = path.parent() {
                browser.library.last_dir = Some(dir.to_path_buf());
            }
            if let Err(e) = browser.library.save() {
                eprintln!("Biblioteca: {e}");
            }
            return Ok(Some(path));
        }
        sdl.sync_logical();
        draw_browser(&mut canvas, &browser, &mut cover_cache);
        sdl.present_browser(&canvas.px);
        frames += 1;
        if let Some(max) = opts.max_frames {
            if frames >= max {
                quit = true;
            }
        }
        if quit {
            if let Some(path) = &opts.screenshot {
                let mut ppm = format!("P6\n{SCREEN_W} {SCREEN_H}\n255\n").into_bytes();
                for px in &canvas.px {
                    ppm.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
                }
                std::fs::write(path, ppm).map_err(|e| format!("screenshot: {e}"))?;
            }
            if let Err(e) = browser.library.save() {
                eprintln!("Biblioteca: {e}");
            }
            return Ok(None);
        }
        let now = Instant::now();
        next_frame = frame_deadline(next_frame, frame_time, now);
        if next_frame > now {
            std::thread::sleep(next_frame - now);
        }
    }
}

fn truncate_to_width(text: &str, height: usize, max_w: i32) -> String {
    if font::text_width(text, height) as i32 <= max_w {
        return text.to_owned();
    }
    let mut out = String::new();
    for ch in text.chars() {
        if font::text_width(&format!("{out}{ch}…"), height) as i32 > max_w {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

/// Tela do navegador no mesmo visual do menu (task 68).
fn draw_browser(
    canvas: &mut Canvas,
    browser: &Browser,
    cover_cache: &mut Option<(PathBuf, Option<browser::Cover>)>,
) {
    canvas.alpha_mode = false;
    canvas.fill(0x101418);
    let (x, y, w, h) = (24, 14, 592, 452);
    canvas.rounded(x, y, w, h, 14, Some((0x14202A, 255)), Some(0x2EC4B6));
    canvas.text_centered_h(
        y + 12,
        28,
        0xFFFFFF,
        concat!("CAPIXABA EMU ", env!("CARGO_PKG_VERSION")),
    );
    // Botão Voltar tocável/clicável (Android não tem B físico aqui).
    canvas.rounded(36, 22, 84, 30, 8, Some((0x1D4A44, 255)), Some(0x2EC4B6));
    canvas.text_h(48, 29, 16, 0xFFFFFF, "< Voltar");
    // Abas Pastas/Recentes/Favoritos
    let modes = [BrowserMode::Pastas, BrowserMode::Recentes, BrowserMode::Favoritos];
    let widths: Vec<i32> = modes
        .iter()
        .map(|m| font::text_width(m.label(), 16) as i32 + 24)
        .collect();
    let total: i32 = widths.iter().sum::<i32>() + 16;
    let mut tx = x + (w - total) / 2;
    for (i, mode) in modes.iter().enumerate() {
        if *mode == browser.mode {
            canvas.rounded(tx, y + 48, widths[i], 28, 8, Some((0x1D4A44, 255)), Some(0x2EC4B6));
        }
        let color = if *mode == browser.mode { 0xFFFFFF } else { 0x8FA8AE };
        let tw = font::text_width(mode.label(), 16) as i32;
        canvas.text_h(tx + (widths[i] - tw) / 2, y + 53, 16, color, mode.label());
        tx += widths[i] + 8;
    }
    let context = truncate_to_width(&browser.context_label(), 15, w - 48);
    canvas.text_h(x + 24, y + 84, 15, 0x9AD1C8, &context);
    if !browser.query.is_empty() {
        let query = format!("Busca: {}", browser.query);
        canvas.text_right_h(x + w - 24, y + 84, 15, 0x2EC4B6, &query);
    }
    // Lista (esquerda) + capa/detalhe (direita)
    let list_x = x + 16;
    let list_w = 372;
    let list_y = y + 108;
    let row_h = 26;
    let visible = 12usize;
    let start = browser
        .selected
        .saturating_sub(visible - 1)
        .min(browser.entries.len().saturating_sub(visible));
    if browser.entries.is_empty() {
        let empty = match browser.mode {
            BrowserMode::Pastas => "Nenhuma ROM nesta pasta",
            BrowserMode::Recentes => "Nenhum jogo aberto ainda",
            BrowserMode::Favoritos => "Nenhum favorito (X ou F2 favorita)",
        };
        canvas.text_h(list_x + 12, list_y + 8, 17, 0x8FA8AE, empty);
    }
    for (i, entry) in browser.entries.iter().enumerate().skip(start).take(visible) {
        let iy = list_y + (i - start) as i32 * row_h;
        let selected = i == browser.selected;
        if selected {
            canvas.rounded(list_x, iy - 3, list_w, 25, 7, Some((0x1D4A44, 255)), None);
            canvas.text_h(list_x + 8, iy, 17, 0x2EC4B6, ">");
        }
        let favorite = browser.library.is_favorite(&entry.path);
        let label = if entry.is_dir {
            format!("[{}]", entry.name)
        } else {
            entry.name.clone()
        };
        let label = truncate_to_width(&label, 17, list_w - 92);
        let color = if selected {
            0xFFFFFF
        } else if entry.is_dir {
            0x9AD1C8
        } else {
            0xC8D6DA
        };
        canvas.text_h(list_x + 28, iy, 17, color, &label);
        if favorite {
            canvas.text_h(list_x + list_w - 66, iy, 17, 0xFFD166, "*");
        }
        canvas.text_right_h(
            list_x + list_w - 10,
            iy,
            14,
            0x7FA8A0,
            entry.system_label(),
        );
    }
    // Painel da capa
    let (cx, cy, cw, ch) = (x + 404, list_y, 164, 250);
    canvas.rounded(cx, cy, cw, ch, 10, Some((0x0E181F, 255)), Some(0x27555C));
    if let Some(entry) = browser.selected_entry() {
        let cover = if entry.is_dir {
            None
        } else {
            match browser::cover_path(&entry.path) {
                Some(path) => {
                    if cover_cache.as_ref().map(|(p, _)| p) != Some(&path) {
                        let decoded = browser::decode_cover(&path);
                        *cover_cache = Some((path, decoded));
                    }
                    cover_cache.as_ref().and_then(|(_, d)| d.as_ref())
                }
                None => None,
            }
        };
        match cover {
            Some((iw, ih, pixels)) => {
                let scale = ((cw - 16) as f32 / *iw as f32)
                    .min((ch - 56) as f32 / *ih as f32);
                let (dw, dh) = (
                    (*iw as f32 * scale).max(1.0) as i32,
                    (*ih as f32 * scale).max(1.0) as i32,
                );
                let (ox, oy) = (cx + (cw - dw) / 2, cy + 12);
                for py in 0..dh {
                    let sy = (py as usize * ih / dh.max(1) as usize).min(ih - 1);
                    for px in 0..dw {
                        let sx = (px as usize * iw / dw.max(1) as usize).min(iw - 1);
                        let (dx, dy) = (ox + px, oy + py);
                        if dx >= 0 && dy >= 0 && dx < SCREEN_W as i32 && dy < SCREEN_H as i32 {
                            canvas.px[dy as usize * SCREEN_W + dx as usize] =
                                pixels[sy * iw + sx];
                        }
                    }
                }
            }
            None => {
                let label = if entry.is_dir { "Pasta" } else { entry.system_label() };
                let tw = font::text_width(label, 30) as i32;
                canvas.text_h(cx + (cw - tw) / 2, cy + 90, 30, 0x2EC4B6, label);
            }
        }
        let name = truncate_to_width(&entry.name, 15, cw - 16);
        let tw = font::text_width(&name, 15) as i32;
        canvas.text_h(cx + (cw - tw) / 2, cy + ch - 40, 15, 0xDCE8EA, &name);
        let detail = if browser.library.is_favorite(&entry.path) {
            "Favorito"
        } else {
            entry.system_label()
        };
        let tw = font::text_width(detail, 14) as i32;
        canvas.text_h(cx + (cw - tw) / 2, cy + ch - 20, 14, 0x7FA8A0, detail);
    }
    let count = format!(
        "{}/{}",
        if browser.entries.is_empty() { 0 } else { browser.selected + 1 },
        browser.entries.len()
    );
    canvas.text_h(x + 24, y + h - 52, 14, 0x7FA8A0, &count);
    if !browser.message.is_empty() {
        canvas.text_right_h(x + w - 24, y + h - 52, 14, 0xFFD166, &browser.message);
    }
    canvas.text_centered_h(
        y + h - 28,
        14,
        0x7FA8A0,
        "A abre   B volta   X favorita   L/R listas   digite pra buscar",
    );
}

fn run_game(mut app: App, sdl: &mut Sdl, opts: &PlayOptions) -> Result<Outcome, String> {
    let mut canvas = Canvas::new();
    let mut touch_canvas = Canvas::new();
    let frame_time = Duration::from_secs_f64(1.0 / 59.73);
    let mut next_frame = Instant::now();
    // Janela de 60 apresentações. A duração real varia com a carga.
    let mut perf_file = match &opts.perf_log {
        Some(path) => {
            let mut f = std::fs::File::create(path)
                .map_err(|e| format!("perf-log: {e}"))?;
            use std::io::Write;
            writeln!(f, "bloco,sistema,fps_capacidade,frame_ms_medio,frame_ms_p95,frame_ms_max,velocidade,menu_aberto,frame_real_ms_medio,frame_real_ms_max,hitches,rss_kb,audio_fila_ms,audio_underruns,tempo_s,fps_real,quadros_jogo,core_ms,cpu_ms,bus_ms,irq_ms,ppu_ms,timers_ms,dma_ms,som_rtc_ms,audio_sdl_ms,overlay_ms,apresentacao_ms,frameskip_pulados,bus_bios,bus_ewram,bus_iwram,bus_io,bus_palette,bus_vram,bus_oam,bus_gamepak,bus_save,bus_outros,fetch_arm,fetch_thumb,icache_hits,icache_misses,irq_entradas").map_err(|e|format!("perf-log: {e}"))?;
            Some(f)
        }
        None => None,
    };
    let mut perf_samples: Vec<f64> = Vec::with_capacity(60);
    let mut perf_real: Vec<f64> = Vec::with_capacity(60);
    let mut perf_hitches = 0u32;
    let mut perf_underruns = 0u32;
    let mut perf_skipped = 0u32;
    let mut skip_streak = 0u32;
    let mut fixed_counter = 0u32;
    let mut prev_work = Duration::ZERO;
    let mut perf_audio_ms = 0.0f64;
    let mut last_frame_at: Option<Instant> = None;
    let mut perf_block = 0u64;
    let mut counts = [0u64; 15];
    let mut parts = [0.0f64; 11];
    let mut playing = 0u32;
    let mut filter_cache: Option<(i32, i32, u8, u8)> = None;
    let session_start = Instant::now();

    while !app.quit && !app.open_browser {
        let (lw, lh) = sdl.sync_logical();
        app.set_touch_layout(lw, lh);
        let before = (app.menu_open, app.fast_forward, app.settings.speed, app.settings.sound_on, app.settings.frameskip, app.settings.audio_latency_ms);
        // Eventos
        loop {
            let mut event = [0u8; 56];
            let has = unsafe { SDL_PollEvent(event.as_mut_ptr()) };
            if has == 0 {
                break;
            }
            let ev_type = u32::from_le_bytes(event[0..4].try_into().unwrap());
            match ev_type {
                EV_QUIT => app.quit = true,
                EV_KEYDOWN | EV_KEYUP => {
                    let sym = i32::from_le_bytes(event[20..24].try_into().unwrap());
                    let repeat = event[13] != 0;
                    app.key(sym, ev_type == EV_KEYDOWN, repeat, &canvas);
                }
                EV_CONTROLLER_BUTTONDOWN | EV_CONTROLLER_BUTTONUP => {
                    app.pad_button(event[12], ev_type == EV_CONTROLLER_BUTTONDOWN, &canvas);
                }
                EV_CONTROLLER_AXIS => {
                    let value = i16::from_le_bytes(event[16..18].try_into().unwrap());
                    match event[12] {
                        0 => app.axis_x = value,
                        1 => app.axis_y = value,
                        _ => {}
                    }
                }
                EV_CONTROLLER_DEVICEADDED => sdl.open_controller(),
                EV_CONTROLLER_DEVICEREMOVED => {
                    sdl.close_controller();
                    app.controller_removed();
                }
                EV_FINGERDOWN | EV_FINGERMOTION | EV_FINGERUP => {
                    let (finger, nx, ny) = finger_event(&event);
                    let (x, y) = sdl.to_logical(nx, ny);
                    app.touch_event(
                        finger, x, y,
                        ev_type != EV_FINGERUP,
                        ev_type == EV_FINGERDOWN,
                        &canvas,
                    );
                }
                EV_MOUSEBUTTONDOWN | EV_MOUSEBUTTONUP | EV_MOUSEMOTION => {
                    if let Some((px, py)) = mouse_event(&event, ev_type != EV_MOUSEMOTION) {
                        let (x, y) = sdl.mouse_to_logical(px, py);
                        app.touch_event(
                            MOUSE_FINGER, x, y,
                            ev_type != EV_MOUSEBUTTONUP,
                            ev_type == EV_MOUSEBUTTONDOWN,
                            &canvas,
                        );
                    }
                }
                EV_APP_WILLENTERBACKGROUND | EV_APP_DIDENTERBACKGROUND => {
                    app.enter_background();
                    sdl.clear_audio();
                }
                EV_APP_WILLENTERFOREGROUND | EV_APP_DIDENTERFOREGROUND => {
                    app.enter_foreground();
                }
                EV_APP_TERMINATING => {
                    app.save_battery();
                    app.quit = true;
                }
                _ => {}
            }
        }
        if app.suspended {
            // Android em segundo plano: sem emular/apresentar;
            // só espera voltar (save já gravado na entrada).
            std::thread::sleep(Duration::from_millis(50));
            next_frame = Instant::now();
            continue;
        }

        if std::mem::take(&mut app.resync)
            || before != (app.menu_open, app.fast_forward, app.settings.speed, app.settings.sound_on, app.settings.frameskip, app.settings.audio_latency_ms)
        {
            sdl.clear_audio();
            next_frame = Instant::now();
            prev_work = Duration::ZERO;
            skip_streak = 0;
            fixed_counter = 0;
        }
        let rewinding = !app.menu_open && app.rewind_held()
            && app.settings.rewind && !app.hardcore;
        let logging = perf_file.is_some();
        // Sem perf-log, nenhum relógio por quadro além do pacing (52).
        let work_start = (logging || app.settings.frameskip == Frameskip::Auto).then(Instant::now);
        if rewinding {
            // Rewind (task 85): um passo do anel a cada 6
            // apresentações (~5× pra trás com intervalo de 30).
            if app.rewind_pop_wait == 0 {
                app.rewind_pop();
                app.rewind_pop_wait = 5;
            } else {
                app.rewind_pop_wait -= 1;
            }
            app.sys.discard_audio();
            perf_audio_ms = 0.0;
        } else if !app.menu_open {
            app.rewind_pop_wait = 0;
            app.sys.set_input(app.current_input());
            if logging {
                playing += 1;
                if let Some(profile) = app.sys.profile() {
                    profile.enabled = true;
                    profile.reset();
                }
            }
            // Câmera lenta 0,5×: um quadro emulado a cada duas
            // apresentações (bloqueada no hardcore, task 84).
            let steps = if app.settings.speed == 0 {
                app.slow_toggle = !app.slow_toggle;
                u32::from(app.slow_toggle)
            } else {
                app.settings.speed * if app.fast_forward { 4 } else { 1 }
            };
            for step_i in 0..steps {
                // Frameskip: só o último passo do quadro pode desenhar;
                // auto pula quando atrasado/estourado (máx. 2 seguidos).
                let last = step_i + 1 == steps;
                let skip = if !last {
                    true
                } else {
                    match app.settings.frameskip {
                        Frameskip::Off => false,
                        Frameskip::Fixed(n) => {
                            fixed_counter += 1;
                            fixed_counter % (n as u32 + 1) != 0
                        }
                        Frameskip::Auto => auto_skip(
                            work_start.unwrap().saturating_duration_since(next_frame),
                            prev_work, frame_time, skip_streak,
                        ),
                    }
                };
                if last {
                    if skip {
                        perf_skipped += 1;
                        skip_streak += 1;
                    } else {
                        skip_streak = 0;
                    }
                }
                app.sys.run_frame_skip_render(skip);
            }
            app.rewind_tick(steps);
            let audio_start = logging.then(Instant::now);
            if let (Some(t), Some(ws)) = (audio_start, work_start) {
                let core_ms = t.duration_since(ws).as_secs_f64() * 1000.0;
                parts[0] += core_ms;
                let mut residual = core_ms;
                // Task 51: resíduo (CPU+barramento+IRQ) repartido pelos
                // contadores de ciclos do core; subsistemas cronometrados
                // (PPU/timers/DMA/som) saem antes da repartição.
                let (mut bus_share, mut irq_share) = (0.0f64, 0.0f64);
                if let Some(profile) = app.sys.profile() {
                    let r = &profile.regions;
                    let frame_counts = [
                        r[0], r[2], r[3], r[4], r[5], r[6], r[7], r[8..14].iter().sum(),
                        r[14] + r[15], r[1] + r[16], profile.fetch_arm, profile.fetch_thumb,
                        profile.cache_hits, profile.cache_misses, profile.irq_entries,
                    ];
                    for (sum, n) in counts.iter_mut().zip(frame_counts) { *sum += n; }
                    for (i,ns) in profile.ns.iter().enumerate() {
                        let ms = *ns as f64 / 1_000_000.0;
                        parts[4+i] += ms;
                        residual -= ms;
                    }
                    if profile.total_cycles > 0 {
                        // Proporção de acessos (não de ciclos emulados:
                        // waitstate é tempo do jogo, não do host).
                        let denom = (profile.bus_accesses + profile.instructions) as f64;
                        bus_share = if denom > 0.0 {
                            profile.bus_accesses as f64 / denom
                        } else {
                            0.0
                        };
                        // Entrada de IRQ custa ~3 ciclos + trampolim;
                        // o handler em si conta como CPU.
                        irq_share = (profile.irq_entries * 3) as f64
                            / profile.total_cycles as f64;
                    }
                }
                let residual = residual.max(0.0);
                let bus_ms = residual * bus_share.min(0.95);
                let irq_ms = residual * irq_share.min(0.5);
                parts[1] += (residual - bus_ms - irq_ms).max(0.0);
                parts[2] += bus_ms;
                parts[3] += irq_ms;
            }
            sdl.volume = app.settings.volume;
            sdl.mono = app.settings.mono;
            sdl.audio_latency_ms = app.settings.audio_latency_ms;
            let audio = app.sys.take_audio();
            // Em fast-forward/velocidade alta, descarta (sem pitch maluco);
            // na câmera lenta estica duplicando cada par estéreo.
            if app.settings.sound_on && app.settings.speed <= 1 && !app.fast_forward {
                let stretched: Vec<i16> = if app.settings.speed == 0 {
                    audio.chunks_exact(2)
                        .flat_map(|pair| [pair[0], pair[1], pair[0], pair[1]])
                        .collect()
                } else {
                    Vec::new()
                };
                let samples: &[i16] = if app.settings.speed == 0 { &stretched } else { &audio };
                let (fila_ms, underrun) = sdl.queue_audio(samples);
                perf_audio_ms = fila_ms;
                if underrun && app.frames > 60 {
                    perf_underruns += 1;
                }
            }
            app.sys.recycle_audio(audio);
            if let Some(t) = audio_start { parts[8] += t.elapsed().as_secs_f64() * 1000.0; }
        } else {
            perf_audio_ms = 0.0;
            app.sys.discard_audio();
        }
        let overlay_start = logging.then(Instant::now);
        let overlay_dirty = app.draw_overlay(&mut canvas);
        let touch_dirty = app.touch_visible && app.touch_dynamic()
            && app.draw_touch_layer(&mut touch_canvas);
        if let Some(t) = overlay_start { parts[9] += t.elapsed().as_secs_f64() * 1000.0; }
        let display_start = logging.then(Instant::now);
        let work_ms = work_start.map(|t| t.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0);
        let dst = app.dst_rect();
        let show_overlay = app.overlay_visible();
        // Suavização e filtro LCD/scanlines: só tocam a GPU quando
        // mudam; por quadro é no máximo um RenderCopy extra.
        sdl.set_smoothing(app.settings.smoothing);
        let filter_key = (
            dst.w, dst.h, app.settings.lcd_grid, app.settings.scanlines,
        );
        let show_filter = app.settings.lcd_grid > 0 || app.settings.scanlines > 0;
        if show_filter && filter_cache != Some(filter_key) {
            let px = filter_pixels(
                dst.w as usize, dst.h as usize,
                app.sys.width(), app.sys.height(),
                app.settings.lcd_grid, app.settings.scanlines,
            );
            sdl.set_filter(&px, dst.w as usize, dst.h as usize);
            filter_cache = Some(filter_key);
        }
        // fb emprestado do core/scratch: apresentar antes de voltar a
        // mutar o app (fps/message abaixo).
        let fb_ptr = app.native_fb().as_ptr();
        let fb_len = app.sys.width() * app.sys.height();
        let fb = unsafe { std::slice::from_raw_parts(fb_ptr, fb_len) };
        sdl.present_frame(
            fb,
            dst,
            if overlay_dirty { Some(&canvas.px) } else { None },
            show_overlay,
            show_filter,
            if touch_dirty { Some(&touch_canvas.px) } else { None },
            app.touch_visible && app.touch_dynamic(),
        );
        if let Some(t) = display_start { parts[10] += t.elapsed().as_secs_f64() * 1000.0; }
        // Manter work_ms do CSV separado da apresentação por compatibilidade.
        if !app.menu_open && app.settings.frameskip == Frameskip::Auto {
            prev_work = work_start.unwrap().elapsed();
        }
        app.frames += 1;
        app.fps_count += 1;
        let fps_elapsed = app.fps_since.elapsed().as_secs_f64();
        if fps_elapsed >= 0.5 {
            app.fps_value = app.fps_count as f64 / fps_elapsed;
            app.fps_count = 0;
            app.fps_since = Instant::now();
        }
        if perf_file.is_some() {
            perf_samples.push(work_ms);
            let now_frame = Instant::now();
            if let Some(prev) = last_frame_at {
                let real_ms = prev.elapsed().as_secs_f64() * 1000.0;
                perf_real.push(real_ms);
                // Hitch: trabalho estourou o orçamento ou o intervalo
                // real passou de 1,5 quadro (25 ms).
                if work_ms > 16.74 || real_ms > 25.0 {
                    perf_hitches += 1;
                }
            }
            last_frame_at = Some(now_frame);
            if perf_samples.len() >= 60 {
                use std::io::Write;
                let mut sorted = perf_samples.clone();
                sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let avg = perf_samples.iter().sum::<f64>() / perf_samples.len() as f64;
                let p95 = sorted[(sorted.len() as f64 * 0.95) as usize];
                let max = sorted[sorted.len() - 1];
                let real_avg = if perf_real.is_empty() {
                    0.0
                } else {
                    perf_real.iter().sum::<f64>() / perf_real.len() as f64
                };
                let real_max = perf_real.iter().copied().fold(0.0f64, f64::max);
                perf_block += 1;
                let mut means = parts;
                for v in &mut means { *v /= perf_samples.len() as f64; }
                if let Some(f) = &mut perf_file {
                    let counters = counts.map(|n| n.to_string()).join(",");
                    if let Err(e) = writeln!(
                        f,
                        "{},{:?},{:.1},{:.3},{:.3},{:.3},{},{},{:.3},{:.3},{},{},{:.1},{},{:.3},{:.2},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{},{counters}",
                        perf_block,
                        app.kind,
                        1000.0 / avg.max(0.001),
                        avg,
                        p95,
                        max,
                        app.settings.speed * if app.fast_forward { 4 } else { 1 },
                        app.menu_open as u8,
                        real_avg,
                        real_max,
                        perf_hitches,
                        rss_kb(),
                        perf_audio_ms,
                        perf_underruns,
                        session_start.elapsed().as_secs_f64(),
                        1000.0 / real_avg.max(0.001),
                        playing,
                        means[0],means[1],means[2],means[3],means[4],means[5],means[6],means[7],means[8],means[9],means[10],perf_skipped
                    ).and_then(|_| f.flush()) {
                        eprintln!("perf-log interrompido: {e}");
                        perf_file = None;
                        if let Some(profile) = app.sys.profile() { profile.enabled = false; }
                    }
                }
                playing = 0;
                parts.fill(0.0);
                counts.fill(0);
                perf_samples.clear();
                perf_real.clear();
                perf_hitches = 0;
                perf_underruns = 0;
                perf_skipped = 0;
            }
        }
        if app.message_frames > 0 {
            app.message_frames -= 1;
        }
        // Save de bateria periódico (a cada ~10 s), em thread.
        if app.frames % 600 == 0 {
            app.save_battery_periodic();
        }
        if let Some(max) = opts.max_frames {
            if app.frames >= max {
                app.quit = true;
                break;
            }
        }

        let now = Instant::now();
        next_frame = frame_deadline(next_frame, frame_time, now);
        if next_frame > now {
            std::thread::sleep(next_frame - now);
        }
    }

    if let Some(path) = &opts.screenshot {
        canvas.alpha_mode = false;
        app.draw(&mut canvas);
        let mut ppm = format!("P6\n{SCREEN_W} {SCREEN_H}\n255\n").into_bytes();
        for px in &canvas.px {
            ppm.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        std::fs::write(path, ppm).map_err(|e| format!("screenshot: {e}"))?;
    }
    if !app.save_battery() { return Err("Falha ao gravar save".into()); }
    let outcome = if app.open_browser && !app.quit {
        Outcome::Browser
    } else {
        Outcome::Quit
    };
    if perf_file.is_some() {
        eprintln!(
            "sessão: {} frames em {:.1}s (log de desempenho gravado)",
            app.frames,
            session_start.elapsed().as_secs_f64()
        );
    }
    Ok(outcome)
}

#[cfg(test)]
mod tests;
