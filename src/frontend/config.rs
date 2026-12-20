//! Configuração persistente (task 56): arquivo texto `chave=valor`,
//! sem crate. Dois escopos: global (`capixaba-emu.cfg` ao lado do
//! executável, ou em CAPIXABA_CONFIG_DIR/XDG/HOME) e por jogo
//! (`<rom>.cfg` ao lado da ROM, que sobrescreve o global).
//! Linha inválida é ignorada; valor fora da faixa é limitado.

use super::touch::{
    Orientation, PortraitArt, PortraitHand, TouchAdjust, TouchButton, TouchProfile, TouchTheme,
};
use super::Frameskip;
use crate::Kind;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum ScaleMode {
    #[default]
    Inteira,
    Preencher,
    Original,
    Esticar,
}

impl ScaleMode {
    pub fn cycle(self, dir: i32) -> Self {
        let all = [Self::Inteira, Self::Preencher, Self::Original, Self::Esticar];
        let i = all.iter().position(|&s| s == self).unwrap_or(0) as i32;
        all[(i + dir).rem_euclid(4) as usize]
    }
    fn key(self) -> &'static str {
        match self {
            Self::Inteira => "inteira",
            Self::Preencher => "preencher",
            Self::Original => "original",
            Self::Esticar => "esticar",
        }
    }
    fn parse(s: &str) -> Option<Self> {
        match s {
            "inteira" => Some(Self::Inteira),
            "preencher" => Some(Self::Preencher),
            "original" => Some(Self::Original),
            "esticar" => Some(Self::Esticar),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Smoothing {
    #[default]
    Nearest,
    Bilinear,
}

impl Smoothing {
    pub fn label(self) -> &'static str {
        match self {
            Self::Nearest => "Nearest",
            Self::Bilinear => "Bilinear",
        }
    }
    /// SDL_ScaleMode: 0 nearest, 1 linear.
    pub fn sdl_mode(self) -> i32 {
        match self {
            Self::Nearest => 0,
            Self::Bilinear => 1,
        }
    }
}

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
    fn key(self) -> &'static str {
        match self {
            Self::Desligada => "desligada",
            Self::Gba => "gba",
            Self::Gbc => "gbc",
        }
    }
    fn parse(s: &str) -> Option<Self> {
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
    fn key(self) -> &'static str {
        match self { Self::Desligado => "desligado", Self::Xbr2 => "xbr", Self::Hqx2 => "hqx" }
    }
    fn parse(s: &str) -> Option<Self> {
        match s { "desligado" => Some(Self::Desligado), "xbr" => Some(Self::Xbr2), "hqx" => Some(Self::Hqx2), _ => None }
    }
}

/// Ações remapeáveis do controle (task 67), na ordem do menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PadAction {
    A, B, L, R, Select, Start, Up, Down, Left, Right, Menu, Rewind,
}
impl PadAction {
    pub const ALL: [Self; 12] = [
        Self::A, Self::B, Self::L, Self::R, Self::Select, Self::Start,
        Self::Up, Self::Down, Self::Left, Self::Right, Self::Menu, Self::Rewind,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::A => "A", Self::B => "B", Self::L => "L", Self::R => "R",
            Self::Select => "Select", Self::Start => "Start",
            Self::Up => "Cima", Self::Down => "Baixo",
            Self::Left => "Esquerda", Self::Right => "Direita",
            Self::Menu => "Menu", Self::Rewind => "Rewind",
        }
    }
    pub fn index(self) -> usize { Self::ALL.iter().position(|&a| a == self).unwrap() }
}

/// Nome legível de um botão SDL GameController (0..=20).
pub fn pad_button_label(button: i16) -> String {
    match button {
        0 => "A".into(), 1 => "B".into(), 2 => "X".into(), 3 => "Y".into(),
        4 => "Back".into(), 5 => "Guide".into(), 6 => "Start".into(),
        7 => "L3".into(), 8 => "R3".into(), 9 => "L1".into(), 10 => "R1".into(),
        11 => "Cima".into(), 12 => "Baixo".into(), 13 => "Esquerda".into(),
        14 => "Direita".into(), 15 => "Misc".into(), 16 => "Paddle1".into(),
        17 => "Paddle2".into(), 18 => "Paddle3".into(), 19 => "Paddle4".into(),
        20 => "Touchpad".into(), n if n >= 0 => format!("Botão {n}"),
        _ => "—".into(),
    }
}

/// Perfil de um controle (por GUID; "" = padrão/sem GUID).
/// `map[i]` = botão físico da ação i, -1 = sem botão.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PadProfile {
    pub map: [i16; 12],
    /// Zona morta do analógico (0..=24000, padrão 12000).
    pub deadzone: i16,
    /// Analógico esquerdo/direito como D-pad.
    pub analog_dpad: bool,
    /// Turbo: 0 desligado, 1 = X pulsa A, 2 = Y pulsa B, 3 = ambos.
    pub turbo: u8,
}
impl Default for PadProfile {
    fn default() -> Self {
        // SDL: A0 B1 Back4 Start6 L3=7 R3=8 L1=9 R1=10 D-pad 11..14.
        Self { map: [0, 1, 9, 10, 4, 6, 11, 12, 13, 14, 7, 8],
               deadzone: 12000, analog_dpad: true, turbo: 0 }
    }
}
impl PadProfile {
    pub fn action_of(&self, button: u8) -> Option<PadAction> {
        PadAction::ALL.into_iter().find(|a| self.map[a.index()] == button as i16)
    }
    /// Atribui botão à ação; conflito (botão já é outra ação)
    /// devolve a ação dona e NÃO altera nada.
    pub fn assign(&mut self, action: PadAction, button: u8) -> Result<(), PadAction> {
        if let Some(owner) = self.action_of(button) {
            if owner != action { return Err(owner); }
        }
        self.map[action.index()] = button as i16;
        Ok(())
    }
    fn encode(&self) -> String {
        let map: Vec<String> = self.map.iter().map(|n| n.to_string()).collect();
        format!("{};{};{};{}", map.join(","), self.deadzone,
                if self.analog_dpad { "sim" } else { "nao" }, self.turbo)
    }
    fn decode(text: &str) -> Option<Self> {
        let mut parts = text.split(';');
        let nums: Vec<i64> = parts.next()?.split(',')
            .map(|v| v.trim().parse().ok()).collect::<Option<Vec<_>>>()?;
        if nums.len() != 12 { return None; }
        let mut profile = Self::default();
        for (dst, n) in profile.map.iter_mut().zip(nums) {
            *dst = n.clamp(-1, 31) as i16;
        }
        if let Some(n) = parts.next().and_then(|v| v.trim().parse::<i64>().ok()) {
            profile.deadzone = n.clamp(0, 24000) as i16;
        }
        if let Some(v) = parts.next() { profile.analog_dpad = v.trim() != "nao"; }
        if let Some(n) = parts.next().and_then(|v| v.trim().parse::<i64>().ok()) {
            profile.turbo = n.clamp(0, 3) as u8;
        }
        Some(profile)
    }
}

/// Onde os ajustes feitos no menu são gravados.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Scope {
    #[default]
    PorJogo,
    Global,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    /// Escopo de gravação escolhido no menu (Sistema). Persistido
    /// no global: mudar pra Global vira o padrão das próximas
    /// aberturas, em qualquer jogo.
    pub scope: Scope,
    /// Baixar capas no navegador (só título vai pra rede).
    pub baixar_capas: bool,
    pub scale: ScaleMode,
    /// Deslocamento vertical da imagem em px (-60..=60).
    pub pos_y: i32,
    pub smoothing: Smoothing,
    /// Intensidade da grade LCD em % (0..=60).
    pub lcd_grid: u8,
    /// Intensidade das scanlines em % (0..=60).
    pub scanlines: u8,
    /// Persistência/ghosting do LCD em % (0..=80, task 63):
    /// mistura o quadro anterior no nativo, sem alocação.
    pub ghosting: u8,
    /// xBR/hqx 2x (task 78), desligado por padrão.
    pub upscale: UpscaleMode,
    pub color_profile: ColorProfile,
    /// Saturação em % (50..=150).
    pub saturation: u8,
    /// Brilho em % (50..=150).
    pub brightness: u8,
    /// Contraste em % (50..=150).
    pub contrast: u8,
    /// Gamma x10 (6..=16, 10 = 1.0).
    pub gamma_x10: u8,
    pub palette_gray: bool,
    pub sound_on: bool,
    /// Volume em % (0..=100, task 66).
    pub volume: u8,
    /// Mono (mistura L/R) em vez de estéreo (task 66).
    pub mono: bool,
    /// Latência alvo da fila SDL em ms (20..=150, task 66).
    pub audio_latency_ms: u16,
    /// 0 = câmera lenta 0,5×; 1/2/4 = velocidade normal/rápida.
    pub speed: u32,
    /// Rewind (task 85): anel de estados em memória.
    pub rewind: bool,
    /// Intervalo de captura do rewind em quadros (15..=120).
    pub rewind_interval: u16,
    /// Modo hardcore (task 84): só vale por jogo, nunca global.
    pub hardcore: bool,
    pub frameskip: Frameskip,
    /// Em 2×/4×, renderiza só o último quadro de cada
    /// apresentação (1 a cada 2/4 emulados). Ligado por padrão;
    /// desligado renderiza todos os passos e o frameskip manual
    /// volta a decidir o último.
    pub speed_frameskip: bool,
    pub slot: u8,
    /// Carrega o savestate mais recente ao abrir o jogo, se
    /// existir (nunca no hardcore; a bateria atual é preservada).
    pub auto_load_state: bool,
    pub show_fps: bool,
    /// Perfis touch por sistema [GB, GBC, GBA] (task 92):
    /// tema, opacidade, tamanho e posição por botão/orientação.
    pub touch_profiles: [TouchProfile; 3],
    /// Perfis de controle por GUID (task 67); chave "" = padrão.
    /// Vale no escopo escolhido (global/per jogo) como o resto.
    pub pad_profiles: Vec<(String, PadProfile)>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scope: Scope::PorJogo,
            baixar_capas: true,
            scale: ScaleMode::Inteira,
            pos_y: 0,
            smoothing: Smoothing::Nearest,
            lcd_grid: 0,
            scanlines: 0,
            ghosting: 0,
            upscale: UpscaleMode::Desligado,
            color_profile: ColorProfile::Desligada,
            saturation: 100,
            brightness: 100,
            contrast: 100,
            gamma_x10: 10,
            palette_gray: false,
            sound_on: true,
            volume: 100,
            mono: false,
            audio_latency_ms: 50,
            speed: 1,
            rewind: true,
            rewind_interval: 30,
            hardcore: false,
            frameskip: Frameskip::Off,
            speed_frameskip: true,
            slot: 1,
            auto_load_state: true,
            show_fps: true,
            touch_profiles: [TouchProfile::default(); 3],
            pad_profiles: Vec::new(),
        }
    }
}

impl Settings {
    pub fn touch_profile(&self, kind: Kind) -> &TouchProfile {
        &self.touch_profiles[kind_index(kind)]
    }
    pub fn touch_profile_mut(&mut self, kind: Kind) -> &mut TouchProfile {
        &mut self.touch_profiles[kind_index(kind)]
    }

    /// Perfil vigente pro GUID conectado ("" ou desconhecido =
    /// perfil padrão gravado, senão o de fábrica).
    pub fn pad_profile(&self, guid: &str) -> PadProfile {
        self.pad_profiles.iter().find(|(g, _)| g == guid)
            .or_else(|| self.pad_profiles.iter().find(|(g, _)| g.is_empty()))
            .map(|(_, p)| *p)
            .unwrap_or_default()
    }
    /// Perfil editável do GUID (cria a partir do vigente).
    pub fn pad_profile_mut(&mut self, guid: &str) -> &mut PadProfile {
        if !self.pad_profiles.iter().any(|(g, _)| g == guid) {
            let base = self.pad_profile(guid);
            self.pad_profiles.push((guid.to_owned(), base));
        }
        &mut self.pad_profiles.iter_mut().find(|(g, _)| g == guid).unwrap().1
    }
    pub fn pad_profile_reset(&mut self, guid: &str) {
        self.pad_profiles.retain(|(g, _)| g != guid);
    }

    /// Aplica as linhas `chave=valor` de um arquivo sobre os valores
    /// atuais (o por jogo é aplicado depois do global).
    pub fn apply_text(&mut self, text: &str) {
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.trim());
            let num = |v: &str| v.parse::<i64>().ok();
            // Chaves touch por sistema (task 92):
            // touch_tema_gba=..., touch_opacidade_gb=...,
            // touch_tamanho_gbc=...,
            // touch_pos_gba_paisagem_a=dx,dy,escala
            if let Some(rest) = key.strip_prefix("touch_") {
                self.apply_touch_key(rest, value);
                continue;
            }
            match key {
                "escala" => {
                    if let Some(s) = ScaleMode::parse(value) {
                        self.scale = s;
                    }
                }
                "posicao_y" => {
                    if let Some(n) = num(value) {
                        self.pos_y = n.clamp(-60, 60) as i32;
                    }
                }
                "suavizacao" => match value {
                    "nearest" => self.smoothing = Smoothing::Nearest,
                    "bilinear" => self.smoothing = Smoothing::Bilinear,
                    _ => {}
                },
                "filtro_lcd" => {
                    if let Some(n) = num(value) {
                        self.lcd_grid = n.clamp(0, 60) as u8;
                    }
                }
                "scanlines" => {
                    if let Some(n) = num(value) {
                        self.scanlines = n.clamp(0, 60) as u8;
                    }
                }
                "ghosting_lcd" => {
                    if let Some(n) = num(value) {
                        self.ghosting = n.clamp(0, 80) as u8;
                    }
                }
                "filtro_escala" => {
                    if let Some(m) = UpscaleMode::parse(value) {
                        self.upscale = m;
                    }
                }
                "correcao_cor" => {
                    if let Some(p) = ColorProfile::parse(value) {
                        self.color_profile = p;
                    }
                }
                "saturacao" => {
                    if let Some(n) = num(value) {
                        self.saturation = n.clamp(50, 150) as u8;
                    }
                }
                "brilho" => {
                    if let Some(n) = num(value) {
                        self.brightness = n.clamp(50, 150) as u8;
                    }
                }
                "contraste" => {
                    if let Some(n) = num(value) {
                        self.contrast = n.clamp(50, 150) as u8;
                    }
                }
                "gamma" => {
                    if let Some(n) = num(value) {
                        self.gamma_x10 = n.clamp(6, 16) as u8;
                    }
                }
                "paleta_cinza" => self.palette_gray = value == "sim",
                "som" => self.sound_on = value != "nao",
                "volume" => {
                    if let Some(n) = num(value) {
                        self.volume = n.clamp(0, 100) as u8;
                    }
                }
                "mono" => self.mono = value == "sim",
                "latencia_audio" => {
                    if let Some(n) = num(value) {
                        self.audio_latency_ms = n.clamp(20, 150) as u16;
                    }
                }
                "velocidade" => {
                    if let Some(n) = num(value) {
                        self.speed = match n {
                            0 => 0,
                            2 => 2,
                            4 => 4,
                            _ => 1,
                        };
                    }
                }
                "rewind" => self.rewind = value != "nao",
                "rewind_intervalo" => {
                    if let Some(n) = num(value) {
                        self.rewind_interval = n.clamp(15, 120) as u16;
                    }
                }
                "hardcore" => self.hardcore = value == "sim",
                "frameskip" => {
                    if let Some(f) = Frameskip::parse(value) {
                        self.frameskip = f;
                    }
                }
                "frameskip_velocidade" => {
                    self.speed_frameskip = value != "nao"
                }
                "slot" => {
                    if let Some(n) = num(value) {
                        self.slot = n.clamp(1, 4) as u8;
                    }
                }
                "carregar_estado_ao_iniciar" => {
                    self.auto_load_state = value != "nao"
                }
                "mostrar_fps" => self.show_fps = value != "nao",
                "salvar_ajustes_em" => {
                    self.scope = if value == "global" {
                        Scope::Global
                    } else {
                        Scope::PorJogo
                    }
                }
                "baixar_capas" => self.baixar_capas = value != "nao",
                // controle_perfil=<guid|padrao>:mapa;zona;analogico;turbo
                "controle_perfil" => {
                    if let Some((guid, rest)) = value.split_once(':') {
                        if let Some(profile) = PadProfile::decode(rest) {
                            let guid = if guid == "padrao" { "" } else { guid.trim() };
                            self.pad_profiles.retain(|(g, _)| g != guid);
                            self.pad_profiles.push((guid.to_owned(), profile));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn apply_touch_key(&mut self, rest: &str, value: &str) {
        let num = |v: &str| v.parse::<i64>().ok();
        // Legado (task 89): vale pros três sistemas.
        match rest {
            "opacidade" => {
                if let Some(n) = num(value) {
                    for p in &mut self.touch_profiles {
                        p.opacity = n.clamp(20, 90) as u8;
                    }
                }
                return;
            }
            "tamanho" => {
                if let Some(n) = num(value) {
                    for p in &mut self.touch_profiles {
                        p.size = n.clamp(80, 130) as u8;
                    }
                }
                return;
            }
            _ => {}
        }
        let parts: Vec<&str> = rest.split('_').collect();
        let system = |name: &str| match name {
            "gb" => Some(0),
            "gbc" => Some(1),
            "gba" => Some(2),
            _ => None,
        };
        match parts.as_slice() {
            ["tema", sys] => {
                if let (Some(i), Some(theme)) = (system(sys), TouchTheme::parse(value)) {
                    self.touch_profiles[i].theme = theme;
                }
            }
            ["opacidade", sys] => {
                if let (Some(i), Some(n)) = (system(sys), num(value)) {
                    self.touch_profiles[i].opacity = n.clamp(20, 90) as u8;
                }
            }
            ["tamanho", sys] => {
                if let (Some(i), Some(n)) = (system(sys), num(value)) {
                    self.touch_profiles[i].size = n.clamp(80, 130) as u8;
                }
            }
            ["retrato", "mao", sys] => {
                if let (Some(i), Some(hand)) = (system(sys), PortraitHand::parse(value)) {
                    self.touch_profiles[i].portrait_hand = hand;
                }
            }
            ["retrato", "jogo", sys] => {
                if let (Some(i), Some(n)) = (system(sys), num(value)) {
                    self.touch_profiles[i].portrait_game_pct = n.clamp(70, 140) as u8;
                }
            }
            ["retrato", "arte", sys] => {
                if let (Some(i), Some(art)) = (system(sys), PortraitArt::parse(value)) {
                    self.touch_profiles[i].portrait_art = art;
                }
            }
            ["pos", sys, orient, button] => {
                let orientation = match *orient {
                    "paisagem" => Some(Orientation::Paisagem),
                    "retrato" => Some(Orientation::Retrato),
                    _ => None,
                };
                let nums: Vec<i64> = value.split(',').filter_map(|v| num(v.trim())).collect();
                if let (Some(i), Some(o), Some(b)) =
                    (system(sys), orientation, TouchButton::from_key(button))
                {
                    if nums.len() == 3 {
                        self.touch_profiles[i].adjusts_mut(o)[b.index()] = TouchAdjust {
                            dx: nums[0] as i32,
                            dy: nums[1] as i32,
                            size_pct: nums[2].clamp(60, 160) as u8,
                        }
                        .clamped();
                    }
                }
            }
            _ => {}
        }
    }

    pub fn to_text(&self) -> String {
        let sim_nao = |b: bool| if b { "sim" } else { "nao" };
        format!(
            "# Capixaba Emu — ajustes (editável à mão; o menu grava aqui)\n\
             escala={}\n\
             posicao_y={}\n\
             suavizacao={}\n\
             filtro_lcd={}\n\
             scanlines={}\n\
             ghosting_lcd={}\n\
             filtro_escala={}\n\
             correcao_cor={}\n\
             saturacao={}\n\
             brilho={}\n\
             contraste={}\n\
             gamma={}\n\
             paleta_cinza={}\n\
             som={}\n\
             volume={}\n\
             mono={}\n\
             latencia_audio={}\n\
             velocidade={}\n\
             rewind={}\n\
             rewind_intervalo={}\n\
             hardcore={}\n\
             frameskip={}\n\
             frameskip_velocidade={}\n\
             slot={}\n\
             carregar_estado_ao_iniciar={}\n\
             mostrar_fps={}\n\
             salvar_ajustes_em={}\n\
             baixar_capas={}\n\
             {}{}",
            self.scale.key(),
            self.pos_y,
            match self.smoothing {
                Smoothing::Nearest => "nearest",
                Smoothing::Bilinear => "bilinear",
            },
            self.lcd_grid,
            self.scanlines,
            self.ghosting,
            self.upscale.key(),
            self.color_profile.key(),
            self.saturation,
            self.brightness,
            self.contrast,
            self.gamma_x10,
            sim_nao(self.palette_gray),
            sim_nao(self.sound_on),
            self.volume,
            sim_nao(self.mono),
            self.audio_latency_ms,
            self.speed,
            sim_nao(self.rewind),
            self.rewind_interval,
            sim_nao(self.hardcore),
            match self.frameskip {
                Frameskip::Off => "0",
                Frameskip::Auto => "auto",
                Frameskip::Fixed(1) => "1",
                _ => "2",
            },
            sim_nao(self.speed_frameskip),
            self.slot,
            sim_nao(self.auto_load_state),
            sim_nao(self.show_fps),
            match self.scope {
                Scope::Global => "global",
                Scope::PorJogo => "por_jogo",
            },
            sim_nao(self.baixar_capas),
            self.pad_text(),
            self.touch_text(),
        )
    }

    fn pad_text(&self) -> String {
        let mut out = String::new();
        for (guid, profile) in &self.pad_profiles {
            let guid = if guid.is_empty() { "padrao" } else { guid };
            out.push_str(&format!("controle_perfil={guid}:{}\n", profile.encode()));
        }
        out
    }

    fn touch_text(&self) -> String {
        let mut out = String::new();
        for (i, sys) in ["gb", "gbc", "gba"].iter().enumerate() {
            let p = &self.touch_profiles[i];
            out.push_str(&format!(
                "touch_tema_{sys}={}\ntouch_opacidade_{sys}={}\ntouch_tamanho_{sys}={}\n\
                 touch_retrato_mao_{sys}={}\ntouch_retrato_jogo_{sys}={}\n\
                 touch_retrato_arte_{sys}={}\n",
                p.theme.key(),
                p.opacity,
                p.size,
                p.portrait_hand.key(),
                p.portrait_game_pct,
                p.portrait_art.key()
            ));
            for orientation in [Orientation::Paisagem, Orientation::Retrato] {
                for button in TouchButton::ALL {
                    let a = p.adjusts(orientation)[button.index()];
                    if !a.is_default() {
                        out.push_str(&format!(
                            "touch_pos_{sys}_{}_{}={},{},{}\n",
                            orientation.key(),
                            button.key(),
                            a.dx,
                            a.dy,
                            a.size_pct
                        ));
                    }
                }
            }
        }
        out
    }

    /// Assinatura barata sem alocação pro cache do overlay:
    /// substitui clonar Settings (Vec/String) a cada quadro.
    pub fn signature(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |v: u64| { h ^= v; h = h.wrapping_mul(0x0000_0100_0000_01b3); };
        mix(self.scope as u64); mix(self.baixar_capas as u64);
        mix(self.scale as u64); mix(self.pos_y as i64 as u64);
        mix(self.smoothing as u64); mix(u64::from(self.lcd_grid));
        mix(u64::from(self.scanlines)); mix(u64::from(self.ghosting));
        mix(self.upscale as u64); mix(self.color_profile as u64);
        mix(u64::from(self.saturation)); mix(u64::from(self.brightness));
        mix(u64::from(self.contrast)); mix(u64::from(self.gamma_x10));
        mix(self.palette_gray as u64); mix(self.sound_on as u64);
        mix(u64::from(self.volume)); mix(self.mono as u64);
        mix(u64::from(self.audio_latency_ms)); mix(u64::from(self.speed));
        mix(self.rewind as u64); mix(u64::from(self.rewind_interval));
        mix(self.hardcore as u64);
        mix(match self.frameskip { Frameskip::Off => 0, Frameskip::Auto => 1, Frameskip::Fixed(n) => 2 + u64::from(n) });
        mix(self.speed_frameskip as u64); mix(u64::from(self.slot));
        mix(self.auto_load_state as u64); mix(self.show_fps as u64);
        for p in &self.touch_profiles { mix(p.signature()); }
        for (guid, profile) in &self.pad_profiles {
            for b in guid.bytes() { mix(u64::from(b)); }
            for n in profile.map { mix(n as i64 as u64); }
            mix(profile.deadzone as i64 as u64);
            mix(profile.analog_dpad as u64); mix(u64::from(profile.turbo));
        }
        h
    }

    /// True quando a LUT de cor muda algum pixel (perfil, saturação,
    /// brilho, contraste ou gamma fora do neutro).
    pub fn color_active(&self) -> bool {
        self.color_profile != ColorProfile::Desligada
            || self.saturation != 100
            || self.brightness != 100
            || self.contrast != 100
            || self.gamma_x10 != 10
    }
}

fn kind_index(kind: Kind) -> usize {
    match kind {
        Kind::Gb => 0,
        Kind::Gbc => 1,
        Kind::Gba => 2,
    }
}

/// Arquivo por jogo: nome completo da ROM + `.cfg`
/// (`Jogo.gba.cfg`, `Jogo.gba.zip.cfg`) — sem colidir GB x GBA.
pub fn per_game_path(rom_path: &Path) -> PathBuf {
    let mut name = rom_path.file_name().unwrap_or_default().to_os_string();
    name.push(".cfg");
    rom_path.with_file_name(name)
}

/// Arquivo global. Ordem: CAPIXABA_CONFIG_DIR, ao lado do
/// executável (no R36S é /storage, persistente), XDG/HOME.
pub fn global_path() -> PathBuf {
    if let Some(dir) = std::env::var_os("CAPIXABA_CONFIG_DIR") {
        return PathBuf::from(dir).join("capixaba-emu.cfg");
    }
    // AppImage: o executável roda de um mount somente leitura;
    // config/biblioteca vão pro XDG/HOME como num app instalado.
    let appimage = std::env::var_os("APPIMAGE").is_some();
    if !appimage {
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                // target/release e afins são pasta de build, não de uso:
                // lá o global iria parar no XDG/HOME do desenvolvedor.
                let build_dir = dir.file_name().is_some_and(|n| {
                    n == "release" || n == "debug" || n == "r36s"
                });
                // Windows em Program Files não é gravável: cai pro
                // APPDATA (zip portátil continua ao lado do exe).
                let program_files = dir
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .contains("program files");
                if !build_dir && !program_files {
                    return dir.join("capixaba-emu.cfg");
                }
            }
        }
    }
    fallback_global_path()
}

/// Global reserva na pasta do usuário (XDG/HOME/APPDATA): destino
/// quando o principal (ao lado do exe/ROM) não aceita escrita.
pub fn fallback_global_path() -> PathBuf {
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA") {
        return PathBuf::from(appdata).join("capixaba-emu").join("config.cfg");
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg).join("capixaba-emu").join("config.cfg");
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        return PathBuf::from(home)
            .join(".config")
            .join("capixaba-emu")
            .join("config.cfg");
    }
    PathBuf::from("capixaba-emu.cfg")
}

/// Só o global (navegador de ROMs: escopo e baixar capas).
pub fn load_global(global: &Path, fallback: &Path) -> Settings {
    let mut settings = Settings::default();
    if let Ok(text) = std::fs::read_to_string(global)
        .or_else(|_| std::fs::read_to_string(fallback))
    {
        settings.apply_text(&text);
        settings.hardcore = false;
    }
    settings
}

/// Carrega global (ou o reserva, se o principal não existir —
/// foi onde o fallback gravou) e depois o por jogo, que sobrescreve.
pub fn load(rom_path: &Path, global: &Path, fallback: &Path) -> Settings {
    let mut settings = Settings::default();
    let global_text = std::fs::read_to_string(global)
        .or_else(|_| std::fs::read_to_string(fallback));
    if let Ok(text) = global_text {
        settings.apply_text(&text);
        // Hardcore é por jogo (task 84): o global nunca liga sozinho
        // pra biblioteca inteira.
        settings.hardcore = false;
    }
    if let Ok(text) = std::fs::read_to_string(per_game_path(rom_path)) {
        if settings.scope == Scope::Global {
            // Escopo global é o padrão persistente: um .cfg por
            // jogo antigo NÃO sobrescreve tela/filtros gravados no
            // global (era o "não salva" — salvava, mas o arquivo
            // velho ganhava na abertura). Só o hardcore, que é
            // por jogo por natureza, é lido dele.
            let mut per_game = Settings::default();
            per_game.apply_text(&text);
            settings.hardcore = per_game.hardcore;
        } else {
            settings.apply_text(&text);
            // O escopo vem do global, não do arquivo do jogo.
            settings.scope = Scope::PorJogo;
        }
    }
    settings
}

pub fn save(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    super::storage::write_atomic(path, settings.to_text().as_bytes())
}

/// Grava só a linha `hardcore=` no config por jogo, preservando
/// os demais ajustes que já estiverem lá (task 84). Sem arquivo,
/// cria um só com essa linha — o resto continua vindo do global.
pub fn save_hardcore(rom_path: &Path, hardcore: bool) -> std::io::Result<()> {
    let path = per_game_path(rom_path);
    let line = if hardcore { "hardcore=sim" } else { "hardcore=nao" };
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let mut out = String::new();
    let mut replaced = false;
    for l in old.lines() {
        if l.trim_start().starts_with("hardcore=") {
            if !replaced {
                out.push_str(line);
                out.push('\n');
                replaced = true;
            }
        } else {
            out.push_str(l);
            out.push('\n');
        }
    }
    if !replaced {
        out.push_str(line);
        out.push('\n');
    }
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    super::storage::write_atomic(&path, out.as_bytes())
}
