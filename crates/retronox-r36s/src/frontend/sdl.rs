//! FFI SDL2, áudio da fila e apresentação (extraído de frontend.rs na 0.19.5, sem mudar comportamento).
use super::*;

// ---------- FFI SDL2 (só o que usamos) ----------
extern "C" {

    pub(super) fn SDL_Init(flags: u32) -> c_int;
    pub(super) fn SDL_Quit();
    pub(super) fn SDL_SetHint(name: *const c_char, value: *const c_char) -> c_int;
    pub(super) fn SDL_GetError() -> *const c_char;
    pub(super) fn SDL_CreateWindow(
        title: *const c_char, x: c_int, y: c_int, w: c_int, h: c_int, flags: u32,
    ) -> *mut c_void;
    pub(super) fn SDL_DestroyWindow(w: *mut c_void);
    pub(super) fn SDL_CreateRenderer(w: *mut c_void, index: c_int, flags: u32) -> *mut c_void;
    pub(super) fn SDL_DestroyRenderer(r: *mut c_void);
    pub(super) fn SDL_CreateTexture(
        r: *mut c_void, format: u32, access: c_int, w: c_int, h: c_int,
    ) -> *mut c_void;
    pub(super) fn SDL_DestroyTexture(t: *mut c_void);
    pub(super) fn SDL_UpdateTexture(
        t: *mut c_void, rect: *const c_void, pixels: *const c_void, pitch: c_int,
    ) -> c_int;
    pub(super) fn SDL_RenderClear(r: *mut c_void) -> c_int;
    pub(super) fn SDL_RenderCopy(
        r: *mut c_void, t: *mut c_void, src: *const c_void, dst: *const c_void,
    ) -> c_int;
    pub(super) fn SDL_RenderPresent(r: *mut c_void);
    pub(super) fn SDL_SetTextureBlendMode(t: *mut c_void, mode: c_int) -> c_int;
    pub(super) fn SDL_SetTextureScaleMode(t: *mut c_void, mode: c_int) -> c_int;
    pub(super) fn SDL_PollEvent(event: *mut u8) -> c_int;
    pub(super) fn SDL_RenderSetLogicalSize(r: *mut c_void, w: c_int, h: c_int) -> c_int;
    pub(super) fn SDL_GetWindowSize(w: *mut c_void, width: *mut c_int, height: *mut c_int);
    pub(super) fn SDL_NumJoysticks() -> c_int;
    pub(super) fn SDL_IsGameController(index: c_int) -> c_int;
    pub(super) fn SDL_GameControllerOpen(index: c_int) -> *mut c_void;
    pub(super) fn SDL_GameControllerClose(c: *mut c_void);
    pub(super) fn SDL_GameControllerName(c: *mut c_void) -> *const c_char;
    pub(super) fn SDL_GameControllerGetJoystick(c: *mut c_void) -> *mut c_void;
    pub(super) fn SDL_JoystickOpen(index: c_int) -> *mut c_void;
    pub(super) fn SDL_JoystickClose(j: *mut c_void);
    pub(super) fn SDL_JoystickName(j: *mut c_void) -> *const c_char;
    pub(super) fn SDL_JoystickNameForIndex(index: c_int) -> *const c_char;
    pub(super) fn SDL_JoystickNumButtons(j: *mut c_void) -> c_int;
    pub(super) fn SDL_JoystickGetGUID(j: *mut c_void) -> JoystickGuid;
    pub(super) fn SDL_JoystickGetGUIDString(guid: JoystickGuid, buf: *mut c_char, len: c_int);
    pub(super) fn SDL_JoystickInstanceID(j: *mut c_void) -> c_int;
    pub(super) fn SDL_ShowCursor(toggle: c_int) -> c_int;
    pub(super) fn SDL_OpenAudioDevice(
        device: *const c_char, iscapture: c_int,
        desired: *const AudioSpec, obtained: *mut AudioSpec, allowed: c_int,
    ) -> u32;
    pub(super) fn SDL_PauseAudioDevice(dev: u32, pause_on: c_int);
    pub(super) fn SDL_QueueAudio(dev: u32, data: *const c_void, len: u32) -> c_int;
    pub(super) fn SDL_GetQueuedAudioSize(dev: u32) -> u32;
    pub(super) fn SDL_ClearQueuedAudio(dev: u32);
    pub(super) fn SDL_CloseAudioDevice(dev: u32);
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct JoystickGuid(pub(super) [u8; 16]);

#[repr(C)]
pub(super) struct AudioSpec {
    pub(super) freq: c_int,
    pub(super) format: u16,
    pub(super) channels: u8,
    pub(super) silence: u8,
    pub(super) samples: u16,
    pub(super) padding: u16,
    pub(super) size: u32,
    pub(super) callback: *mut c_void,
    pub(super) userdata: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
#[derive(Debug)]
pub(super) struct SdlRect {
    pub(super) x: c_int,
    pub(super) y: c_int,
    pub(super) w: c_int,
    pub(super) h: c_int,
}

pub(super) const SDL_INIT_AUDIO: u32 = 0x10;
pub(super) const SDL_INIT_VIDEO: u32 = 0x20;
pub(super) const SDL_INIT_JOYSTICK: u32 = 0x200;
pub(super) const SDL_INIT_GAMECONTROLLER: u32 = 0x2000;
pub(super) const SDL_WINDOW_SHOWN: u32 = 0x4;
pub(super) const SDL_WINDOW_RESIZABLE: u32 = 0x20;
pub(super) const SDL_WINDOW_FULLSCREEN_DESKTOP: u32 = 0x1001;
pub(super) const SDL_RENDERER_SOFTWARE: u32 = 0x1;
pub(super) const SDL_RENDERER_ACCELERATED: u32 = 0x2;
pub(super) const SDL_TEXTUREACCESS_STREAMING: c_int = 1;
pub(super) const SDL_PIXELFORMAT_ARGB8888: u32 = 372_645_892;

pub(super) const EV_QUIT: u32 = 0x100;
pub(super) const EV_KEYDOWN: u32 = 0x300;
pub(super) const EV_KEYUP: u32 = 0x301;
pub(super) const EV_CONTROLLER_AXIS: u32 = 0x650;
pub(super) const EV_CONTROLLER_BUTTONDOWN: u32 = 0x651;
pub(super) const EV_CONTROLLER_BUTTONUP: u32 = 0x652;
pub(super) const EV_CONTROLLER_DEVICEADDED: u32 = 0x653;
pub(super) const EV_CONTROLLER_DEVICEREMOVED: u32 = 0x654;
// Joystick genérico (sem mapeamento GameController): fallback
// pra controle USB/Bluetooth que a SDL não conhece.
pub(super) const EV_JOY_AXIS: u32 = 0x600;
pub(super) const EV_JOY_HAT: u32 = 0x602;
pub(super) const EV_JOY_BUTTONDOWN: u32 = 0x603;
pub(super) const EV_JOY_BUTTONUP: u32 = 0x604;
pub(super) const EV_JOY_DEVICEADDED: u32 = 0x605;
pub(super) const EV_JOY_DEVICEREMOVED: u32 = 0x606;

/// `which` de evento de controle: DEVICEADDED = índice do
/// aparelho, DEVICEREMOVED/botão/eixo = instance id.
pub(super) fn event_which(event: &[u8; 56]) -> i32 {
    i32::from_le_bytes(event[8..12].try_into().unwrap())
}
// Ciclo de vida (Android, task 89) e touch.
pub(super) const EV_APP_TERMINATING: u32 = 0x101;
pub(super) const EV_APP_WILLENTERBACKGROUND: u32 = 0x103;
pub(super) const EV_APP_DIDENTERBACKGROUND: u32 = 0x104;
pub(super) const EV_APP_WILLENTERFOREGROUND: u32 = 0x105;
pub(super) const EV_APP_DIDENTERFOREGROUND: u32 = 0x106;
pub(super) const EV_FINGERDOWN: u32 = 0x700;
pub(super) const EV_FINGERUP: u32 = 0x701;
pub(super) const EV_FINGERMOTION: u32 = 0x702;
pub(super) const EV_MOUSEMOTION: u32 = 0x400;
pub(super) const EV_MOUSEBUTTONDOWN: u32 = 0x401;
pub(super) const EV_MOUSEBUTTONUP: u32 = 0x402;
/// `which` dos eventos de mouse sintetizados a partir de toque;
/// ignorados pra não duplicar a ação do dedo (hints também
/// desligam a síntese, isto é cinto e suspensório).
pub(super) const SDL_TOUCH_MOUSEID: u32 = 0xFFFF_FFFF;
/// FingerId reservado pro mouse real (PC --touch, mouse BT).
pub(super) const MOUSE_FINGER: i64 = i64::MIN;

/// Extrai (fingerId, x, y normalizados 0..1) de um evento touch SDL.
/// SDL_TouchFingerEvent: type, timestamp, touchId, fingerId, x, y...
pub(super) fn finger_event(event: &[u8; 56]) -> (i64, f32, f32) {
    let id = i64::from_le_bytes(event[16..24].try_into().unwrap());
    let x = f32::from_le_bytes(event[24..28].try_into().unwrap());
    let y = f32::from_le_bytes(event[28..32].try_into().unwrap());
    (id, x, y)
}

/// Extrai (x, y em pixels da janela) de evento de mouse real;
/// None se for mouse sintetizado de toque ou botão != esquerdo.
/// SDL_MouseButtonEvent/MotionEvent: type, timestamp, windowID,
/// which, [button/state...], x em 20, y em 24.
pub(super) fn mouse_event(event: &[u8; 56], button_event: bool) -> Option<(i32, i32)> {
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

pub(super) fn sdl_error() -> String {
    unsafe {
        let p = SDL_GetError();
        if p.is_null() {
            return "erro SDL desconhecido".into();
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }
}

/// RSS do processo em KiB: /proc no Linux/R36S, PSAPI no Windows;
/// 0 se indisponível.
pub(super) fn rss_kb() -> u64 {
    #[cfg(windows)]
    {
        #[repr(C)]
        struct ProcessMemoryCounters {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
        }
        #[link(name = "psapi")]
        extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn GetProcessMemoryInfo(
                process: *mut core::ffi::c_void,
                counters: *mut ProcessMemoryCounters,
                cb: u32,
            ) -> i32;
        }
        let mut counters = ProcessMemoryCounters {
            cb: core::mem::size_of::<ProcessMemoryCounters>() as u32,
            page_fault_count: 0,
            peak_working_set_size: 0,
            working_set_size: 0,
            quota_peak_paged_pool_usage: 0,
            quota_paged_pool_usage: 0,
            quota_peak_non_paged_pool_usage: 0,
            quota_non_paged_pool_usage: 0,
            pagefile_usage: 0,
            peak_pagefile_usage: 0,
        };
        let ok = unsafe {
            GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, counters.cb)
        };
        if ok != 0 {
            return (counters.working_set_size / 1024) as u64;
        }
        0
    }
    #[cfg(not(windows))]
    {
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
}

/// Correção de deriva áudio/vídeo: mira ~50 ms de fila com
/// reamostragem linear de no máximo ±0,5% (fila longa acelera,
/// fila curta segura) — sem descartar/duplicar amostras, que
/// mudava o tom de forma audível. Escreve em `out` reutilizado;
/// na faixa ideal copia intacto.
#[cfg(test)]
pub(super) fn ajustar_audio(samples: &[i16], fila_ms: f64, out: &mut Vec<i16>) {
    ajustar_audio_alvo(samples, fila_ms, 50.0, out)
}

/// Igual, com a latência alvo configurável (task 66): a fila mira
/// `alvo_ms`; desvio de até um alvo inteiro vira o teto de 0,5%.
#[cfg(test)]
pub(super) fn ajustar_audio_alvo(samples: &[i16], fila_ms: f64, alvo_ms: f64, out: &mut Vec<i16>) {
    ajustar_ritmo(samples, fila_ms, alvo_ms, 1.0, out);
}

// Média do período real em unidades de um quadro. Ignora pausas,
// limita o efeito de picos e volta rapidamente ao ritmo nominal.
pub(super) fn ritmo_audio(anterior: f64, segundos: f64) -> f64 {
    let periodo = segundos * 59.73;
    if !(0.0..=4.0).contains(&periodo) { return 1.0; }
    // Janela longa (~30 quadros): um quadro atrasado seguido do
    // catch-up adiantado se cancela, em vez de cruzar o limiar de
    // compensação e prolongar o som perto de 60 fps (warble).
    (anterior + (periodo.min(2.0) - anterior) / 30.0).clamp(0.85, 1.6)
}

#[cfg(test)]
pub(super) fn ajustar_ritmo(samples: &[i16], fila_ms: f64, alvo_ms: f64, ritmo: f64, out: &mut Vec<i16>) {
    compensar_audio(samples, fila_ms, alvo_ms, ritmo, out, &mut 0.0);
}

// Repete um trecho curto alinhado pela semelhança dos dois canais.
// O saldo em pares carrega a diferença para o próximo bloco, sem
// acumular atraso nem mudar a frequência de todas as amostras.
fn prolongar(samples: &[i16], saldo: &mut f64, out: &mut Vec<i16>) {
    const JANELA: usize = 96;
    let centro = samples.len() / 4;
    if *saldo < 24.0 {
        out.extend_from_slice(samples);
        return;
    }
    let pedido = saldo.round() as usize;
    let inicio = pedido.saturating_sub(96).max(24);
    let fim = (pedido + 96).min(centro);
    let mut melhor = pedido.min(centro);
    let mut erro = u32::MAX;
    for atraso in inicio..=fim {
        let mut custo = pedido.abs_diff(atraso) as u32 * 8;
        for i in (0..JANELA).step_by(4) {
            let a = (centro + i) * 2;
            let b = a - atraso * 2;
            custo += samples[a].abs_diff(samples[b]) as u32
                + samples[a + 1].abs_diff(samples[b + 1]) as u32;
            if custo >= erro { break; }
        }
        if custo < erro {
            melhor = atraso;
            erro = custo;
        }
    }
    *saldo -= melhor as f64;
    out.reserve(samples.len() + 2 * melhor);
    out.extend_from_slice(&samples[..centro * 2]);
    for i in 0..JANELA {
        for canal in 0..2 {
            let a = (centro + i) * 2 + canal;
            let x = samples[a] as i32;
            let y = samples[a - 2 * melhor] as i32;
            out.push((x + (y - x) * i as i32 / JANELA as i32) as i16);
        }
    }
    out.extend_from_slice(&samples[(centro + JANELA - melhor) * 2..]);
}

pub(super) fn compensar_audio(samples: &[i16], fila_ms: f64, alvo_ms: f64, ritmo: f64, out: &mut Vec<i16>, saldo: &mut f64) {
    out.clear();
    let pares = samples.len() / 2;
    if pares == 0 {
        return;
    }
    let alvo = alvo_ms.max(1.0);
    let desvio = ((fila_ms - alvo) / alvo).clamp(-1.0, 1.0);
    // Controlador pela fila, não pelo ritmo: dentro da faixa morta
    // de ±25% do alvo as amostras vão intactas, mesmo com jitter de
    // pacing perto de 60 fps. O prolongamento (que em música vira
    // warble/eco) só entra com a fila abaixo da faixa, ou seja,
    // déficit sustentado de verdade; o alvo não muda mais o ganho.
    let deficit = if ritmo > 1.015 { ritmo - 1.0 } else { 0.0 };
    let emergencia = fila_ms < alvo * 0.25;
    let extra = if fila_ms < alvo * 0.75 { deficit } else { 0.0 };
    // Quedas leves em 1× com fila baixa: prolongar preservando o tom.
    // Em emergência a reamostragem linear repõe a fila na hora.
    if pares >= 512 && extra > 0.0 && extra <= 0.15 && !emergencia {
        *saldo += extra * pares as f64;
        prolongar(samples, saldo, out);
        return;
    }
    *saldo = 0.0;
    if desvio.abs() <= 0.25 && extra == 0.0 {
        out.extend_from_slice(samples);
        return;
    }
    let deriva = 1.0 - desvio * 0.005;
    // Fora da faixa morta só a deriva de ±0,5% corrige; o déficit
    // inteiro só volta na emergência ou em queda acima de 15%.
    // Com pouca reserva, recuperar até 10% adicionais. Limite 60%.
    let reserva = (0.25 - fila_ms.max(0.0) / alvo).max(0.0) * 0.4;
    let reposicao = if emergencia || extra > 0.15 { extra + reserva } else { 0.0 };
    let ratio = (deriva + reposicao).min(1.6);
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

/// Áudio na velocidade efetiva: a apresentação continua a
/// ~59,73 Hz, então o bloco gerado precisa durar um quadro de
/// apresentação — 0,5× estica duplicando cada par, 1× intacto,
/// 2×/4× comprime tirando a média de cada bloco de 2/4 pares
/// (média = passa-baixa simples, sem o aliasing/chiado de só
/// descartar amostras). Antes, 2×/4× descartava tudo: mudo.
/// Com isso a fila recebe ~738 pares por apresentação em
/// qualquer velocidade — não cresce nem precisa limpar.
pub(super) fn audio_por_velocidade(samples: &[i16], velocidade: u32, out: &mut Vec<i16>) {
    out.clear();
    match velocidade {
        0 => {
            out.reserve(samples.len() * 2);
            for par in samples.chunks_exact(2) {
                out.extend_from_slice(&[par[0], par[1], par[0], par[1]]);
            }
        }
        1 => out.extend_from_slice(samples),
        n => {
            let n = n as usize;
            let pares = samples.len() / 2;
            out.reserve(pares.div_ceil(n) * 2);
            for bloco in samples.chunks(n * 2) {
                let quantos = (bloco.len() / 2) as i32;
                if quantos == 0 {
                    break;
                }
                for ch in 0..2 {
                    let soma: i32 = bloco.iter().skip(ch).step_by(2).map(|&s| s as i32).sum();
                    out.push((soma / quantos) as i16);
                }
            }
        }
    }
}

/// Fila usada no ajuste de deriva: acima do teto a fila real é
/// limpa, então o ajuste enxerga a meta neutra (o alvo).
#[cfg(test)]
pub(super) fn fila_para_ajuste(fila_ms: f64) -> f64 {
    fila_para_ajuste_alvo(fila_ms, 50.0)
}

pub(super) fn fila_para_ajuste_alvo(fila_ms: f64, alvo_ms: f64) -> f64 {
    if fila_ms > teto_fila_ms(alvo_ms) { alvo_ms } else { fila_ms }
}

/// Acima disto a fila é absurda (suspensão etc.) e é limpa.
pub(super) fn teto_fila_ms(alvo_ms: f64) -> f64 {
    (alvo_ms * 5.0).max(250.0)
}

/// Volume (0..=100) e mono aplicados no buffer já reamostrado
/// (task 66). Volume 100 + estéreo = nenhum toque (custo zero).
pub(super) fn aplicar_volume_mono(samples: &mut [i16], volume: u8, mono: bool) {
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

pub(super) struct Sdl {
    pub(super) window: *mut c_void,
    pub(super) renderer: *mut c_void,
    pub(super) game_texture: *mut c_void,
    pub(super) overlay_texture: *mut c_void,
    /// Camada dos botões touch no canvas lógico dinâmico
    /// (painéis laterais/inferior fora do jogo, task 89).
    pub(super) touch_texture: *mut c_void,
    /// Textura da biblioteca (640xH; retrato usa altura cheia).
    pub(super) browser_texture: *mut c_void,
    pub(super) browser_size: (usize, usize),
    pub(super) logical: (i32, i32),
    /// Último tamanho da janela visto: rotação/resize reaplica
    /// o logical size (viewport do SDL recalcula) mesmo quando
    /// o tamanho lógico não muda.
    pub(super) last_window: (i32, i32),
    /// Grade LCD/scanlines (task 60): textura ARGB do tamanho do
    /// destino, recriada só quando destino/intensidade mudam.
    pub(super) filter_texture: *mut c_void,
    pub(super) filter_size: (usize, usize),
    pub(super) smoothing: Smoothing,
    pub(super) game_w: usize,
    pub(super) game_h: usize,
    pub(super) controller: *mut c_void,
    /// Joystick genérico aberto quando não há GameController
    /// (fechar é nosso; o do GameController é emprestado).
    pub(super) joystick: *mut c_void,
    pub(super) pad_instance: i32,
    pub(super) pad_name: String,
    pub(super) pad_guid: String,
    pub(super) audio_device: u32,
    pub(super) audio_priming: bool,
    saldo_audio: f64,
    pub(super) audio_scratch: Vec<i16>,
    /// Ajustes da task 66, espelhados do Settings a cada quadro.
    pub(super) volume: u8,
    pub(super) mono: bool,
    pub(super) audio_latency_ms: u16,
}

/// Nome de aparelho fantasma que a SDL lista como joystick mas
/// não é controle: o acelerômetro do Android.
pub(super) fn is_ghost_pad_name(name: &str) -> bool {
    name.to_ascii_lowercase().contains("accelerometer")
}

impl Sdl {
    pub(super) fn new(fullscreen: bool, game_w: usize, game_h: usize) -> Result<Self, String> {
        unsafe {
            // Toque vira só evento de dedo e mouse só evento de
            // mouse: sem síntese cruzada duplicando ações.
            // Android expõe o acelerômetro como joystick fantasma
            // (0 botões, 3 eixos): sem isto ele vira "controle
            // conectado" e esconde o touch (regressão 0.19.7).
            for hint in [
                "SDL_TOUCH_MOUSE_EVENTS",
                "SDL_MOUSE_TOUCH_EVENTS",
                "SDL_ACCELEROMETER_AS_JOYSTICK",
            ] {
                let name = CString::new(hint).unwrap();
                let value = CString::new("0").unwrap();
                SDL_SetHint(name.as_ptr(), value.as_ptr());
            }
            if SDL_Init(SDL_INIT_VIDEO | SDL_INIT_AUDIO | SDL_INIT_JOYSTICK | SDL_INIT_GAMECONTROLLER) != 0 {
                return Err(format!("SDL_Init: {}", sdl_error()));
            }
            let title = CString::new("Capixaba Emu").unwrap();
            // RESIZABLE: sem ele a rotação no Android pode não
            // redimensionar a janela SDL (canvas fica na
            // orientação antiga e o touch desencontra).
            let flags = SDL_WINDOW_SHOWN | SDL_WINDOW_RESIZABLE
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
                browser_texture: std::ptr::null_mut(), browser_size: (0, 0),
                logical: (SCREEN_W as i32, SCREEN_H as i32),
                last_window: (0, 0),
                filter_texture: std::ptr::null_mut(),
                filter_size: (0, 0),
                smoothing: Smoothing::Nearest,
                game_w,
                game_h,
                controller: std::ptr::null_mut(),
                joystick: std::ptr::null_mut(),
                pad_instance: -1,
                pad_name: String::new(),
                pad_guid: String::new(),
                audio_device,
                saldo_audio: 0.0,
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

    pub(super) fn pad_connected(&self) -> bool {
        !self.controller.is_null() || !self.joystick.is_null()
    }

    fn adopt_pad(&mut self, joystick: *mut c_void) {
        unsafe {
            self.pad_instance = if joystick.is_null() {
                -1
            } else {
                SDL_JoystickInstanceID(joystick)
            };
            let name_ptr = if !self.controller.is_null() {
                SDL_GameControllerName(self.controller)
            } else if !joystick.is_null() {
                SDL_JoystickName(joystick)
            } else {
                std::ptr::null()
            };
            self.pad_name = if name_ptr.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr(name_ptr).to_string_lossy().into_owned()
            };
            self.pad_guid = if joystick.is_null() {
                String::new()
            } else {
                let mut buf = [0 as c_char; 64];
                SDL_JoystickGetGUIDString(
                    SDL_JoystickGetGUID(joystick), buf.as_mut_ptr(), 64,
                );
                std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
            };
        }
    }

    /// Abre o aparelho de índice `index` (DEVICEADDED) se ainda
    /// não houver controle ativo: GameController quando a SDL
    /// conhece o mapeamento, joystick genérico senão.
    pub(super) fn open_controller_index(&mut self, index: i32) {
        if self.pad_connected() || index < 0 {
            return;
        }
        // Controle fantasma (acelerômetro Android): nunca adota,
        // senão o touch some sem controle de verdade.
        let name = unsafe {
            let ptr = SDL_JoystickNameForIndex(index);
            if ptr.is_null() {
                String::new()
            } else {
                std::ffi::CStr::from_ptr(ptr).to_string_lossy().into_owned()
            }
        };
        if is_ghost_pad_name(&name) {
            return;
        }
        unsafe {
            if SDL_IsGameController(index) == 1 {
                self.controller = SDL_GameControllerOpen(index);
                if !self.controller.is_null() {
                    let joy = SDL_GameControllerGetJoystick(self.controller);
                    self.adopt_pad(joy);
                    return;
                }
            }
            self.joystick = SDL_JoystickOpen(index);
            if !self.joystick.is_null() {
                // Genérico sem nenhum botão não é controle
                // (sensor/acelerômetro): fecha e ignora.
                if SDL_JoystickNumButtons(self.joystick) <= 0 {
                    SDL_JoystickClose(self.joystick);
                    self.joystick = std::ptr::null_mut();
                    return;
                }
                let joy = self.joystick;
                self.adopt_pad(joy);
            }
        }
    }

    pub(super) fn open_controller(&mut self) {
        if self.pad_connected() {
            return;
        }
        // Prefere GameController; genérico só se nenhum conhecido.
        let mut generic = None;
        for i in 0..unsafe { SDL_NumJoysticks() } {
            if unsafe { SDL_IsGameController(i) } == 1 {
                self.open_controller_index(i);
                if self.pad_connected() {
                    return;
                }
            } else if generic.is_none() {
                generic = Some(i);
            }
        }
        if let Some(i) = generic {
            self.open_controller_index(i);
        }
    }

    /// Fecha o controle ativo se for o removido (instance id) e
    /// tenta abrir outro que continue conectado. Devolve true
    /// se o ativo caiu (quem chama zera os botões).
    pub(super) fn close_controller_instance(&mut self, instance: i32) -> bool {
        if !self.pad_connected() || instance != self.pad_instance {
            return false;
        }
        unsafe {
            if !self.controller.is_null() {
                SDL_GameControllerClose(self.controller);
                self.controller = std::ptr::null_mut();
            }
            if !self.joystick.is_null() {
                SDL_JoystickClose(self.joystick);
                self.joystick = std::ptr::null_mut();
            }
        }
        self.pad_instance = -1;
        self.pad_name.clear();
        self.pad_guid.clear();
        self.open_controller();
        true
    }


    /// Enfileira com correção de deriva; devolve (fila_ms antes, underrun).
    pub(super) fn queue_audio(&mut self, samples: &[i16], ritmo: f64) -> (f64, bool) {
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
            compensar_audio(samples, fila_ajuste, alvo, ritmo, &mut self.audio_scratch, &mut self.saldo_audio);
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

    pub(super) fn clear_audio(&mut self) {
        self.saldo_audio = 0.0;
        if self.audio_device != 0 {
            unsafe {
                if !self.audio_priming { SDL_PauseAudioDevice(self.audio_device, 1); }
                SDL_ClearQueuedAudio(self.audio_device);
            }
            self.audio_priming = true;
        }
    }

    /// Suavização da escala (task 59): nearest ou bilinear na GPU.
    pub(super) fn set_smoothing(&mut self, smoothing: Smoothing) {
        if self.smoothing != smoothing {
            self.smoothing = smoothing;
            unsafe { SDL_SetTextureScaleMode(self.game_texture, smoothing.sdl_mode()) };
        }
    }

    /// Sobe o padrão do filtro LCD/scanlines (task 60). Chamado só
    /// quando destino ou intensidade mudam; por quadro é um
    /// RenderCopy extra na GPU.
    pub(super) fn set_filter(&mut self, px: &[u32], w: usize, h: usize) {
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
    pub(super) fn resize_game(&mut self, game_w: usize, game_h: usize) {
        if self.game_w == game_w && self.game_h == game_h {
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
        self.game_h = game_h;
    }

    pub(super) fn window_size(&self) -> (i32, i32) {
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
    pub(super) fn to_logical(&self, nx: f32, ny: f32) -> (i32, i32) {
        let (ww, wh) = self.window_size();
        touch::normalized_to_logical_in(nx, ny, ww, wh, self.logical.0, self.logical.1)
    }

    /// Mouse real: pixels da janela -> canvas lógico dinâmico.
    pub(super) fn mouse_to_logical(&self, px: i32, py: i32) -> (i32, i32) {
        let (ww, wh) = self.window_size();
        touch::window_to_logical_in(px as f32, py as f32, ww, wh, self.logical.0, self.logical.1)
    }

    /// Ajusta o tamanho lógico ao aspecto da janela (painéis de
    /// controle fora do jogo em telas largas/altas). Devolve o
    /// tamanho lógico vigente; recria a textura touch se mudou.
    pub(super) fn sync_logical(&mut self) -> (i32, i32) {
        let (ww, wh) = self.window_size();
        let want = touch::logical_size(ww, wh);
        let window_changed = (ww, wh) != self.last_window;
        self.last_window = (ww, wh);
        if want != self.logical || window_changed {
            let logical_changed = want != self.logical;
            self.logical = want;
            unsafe {
                // Reaplicar mesmo sem mudar o lógico: na rotação
                // o viewport letterbox do SDL precisa recalcular
                // pro novo tamanho da janela, senão desenho e
                // toque usam escalas diferentes.
                SDL_RenderSetLogicalSize(self.renderer, want.0, want.1);
                if logical_changed {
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
        }
        self.logical
    }

    pub(super) fn origin(&self) -> (i32, i32) {
        touch::origin(self.logical.0, self.logical.1)
    }

    /// Apresenta a biblioteca (640xH): retrato ocupa a altura
    /// lógica inteira; paisagem centra os 640. Só reenvia a
    /// textura quando o desenho mudou (dirty).
    pub(super) fn present_browser(&mut self, canvas: &[u32], w: usize, h: usize, dirty: bool) {
        unsafe {
            if self.browser_texture.is_null() || self.browser_size != (w, h) {
                if !self.browser_texture.is_null() {
                    SDL_DestroyTexture(self.browser_texture);
                }
                self.browser_texture = SDL_CreateTexture(
                    self.renderer, SDL_PIXELFORMAT_ARGB8888,
                    SDL_TEXTUREACCESS_STREAMING, w as c_int, h as c_int,
                );
                if !self.browser_texture.is_null() {
                    SDL_SetTextureBlendMode(self.browser_texture, 0);
                    SDL_SetTextureScaleMode(self.browser_texture, 1);
                }
                self.browser_size = (w, h);
            }
            if dirty && !self.browser_texture.is_null() {
                SDL_UpdateTexture(
                    self.browser_texture, std::ptr::null(),
                    canvas.as_ptr() as *const c_void, (w * 4) as c_int,
                );
            }
            SDL_RenderClear(self.renderer);
            let (ox, oy) = self.origin();
            let dst = SdlRect { x: ox, y: oy, w: w as c_int, h: h as c_int };
            if !self.browser_texture.is_null() {
                SDL_RenderCopy(
                    self.renderer, self.browser_texture,
                    std::ptr::null(), &dst as *const SdlRect as *const c_void,
                );
            }
            SDL_RenderPresent(self.renderer);
        }
    }

    /// Sobe o framebuffer nativo e apresenta escalado pela GPU.
    /// `overlay` Some(canvas) reenvia o overlay; None reutiliza a
    /// textura anterior (menu/FPS/mensagem não mudaram).
    pub(super) fn present_frame(
        &self,
        fb: &[u32],
        dst_in: SdlRect,
        overlay: Option<&[u32]>,
        show_overlay: bool,
        show_filter: bool,
        touch: Option<(&[u32], Option<touch::Rect>)>,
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
                if let Some((px, region)) = touch {
                    // Reenvio parcial: só a região suja (botão que
                    // acendeu), com pitch da camada inteira.
                    match region {
                        Some(r) if r.w > 0 && r.h > 0 => {
                            let rect = SdlRect { x: r.x, y: r.y, w: r.w, h: r.h };
                            let offset = (r.y * self.logical.0 + r.x) as usize;
                            SDL_UpdateTexture(
                                self.touch_texture,
                                &rect as *const SdlRect as *const c_void,
                                px[offset..].as_ptr() as *const c_void,
                                self.logical.0 * 4,
                            );
                        }
                        _ => {
                            SDL_UpdateTexture(
                                self.touch_texture, std::ptr::null(),
                                px.as_ptr() as *const c_void, self.logical.0 * 4,
                            );
                        }
                    }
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
            if !self.joystick.is_null() { SDL_JoystickClose(self.joystick); }
            if !self.game_texture.is_null() { SDL_DestroyTexture(self.game_texture); }
            if !self.overlay_texture.is_null() { SDL_DestroyTexture(self.overlay_texture); }
            if !self.touch_texture.is_null() { SDL_DestroyTexture(self.touch_texture); }
            if !self.browser_texture.is_null() { SDL_DestroyTexture(self.browser_texture); }
            if !self.filter_texture.is_null() { SDL_DestroyTexture(self.filter_texture); }
            if !self.renderer.is_null() { SDL_DestroyRenderer(self.renderer); }
            if !self.window.is_null() { SDL_DestroyWindow(self.window); }
            SDL_Quit();
        }
    }
}

// ---------- Canvas / desenho ----------
