//! Controles touch (task 89, Android): zonas em coordenadas
//! lógicas dinâmicas. Em paisagem larga o canvas lógico cresce
//! pros lados e os botões moram nas barras laterais, fora da
//! área do jogo (640x480 centrado); em retrato cresce pra baixo
//! e os controles ficam sob o jogo. Lógica pura e testável;
//! o desenho fica no frontend (textura própria cacheada).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TouchButton {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    L,
    R,
    Select,
    Start,
    Menu,
}

impl TouchButton {
    pub const ALL: [Self; 11] = [
        Self::Up, Self::Down, Self::Left, Self::Right, Self::A, Self::B,
        Self::L, Self::R, Self::Select, Self::Start, Self::Menu,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Nome estável pra config e pros arquivos PNG da skin
    /// (`a.png`, `cima.png`...; ver `skin.rs`).
    pub fn key(self) -> &'static str {
        match self {
            Self::Up => "cima",
            Self::Down => "baixo",
            Self::Left => "esquerda",
            Self::Right => "direita",
            Self::A => "a",
            Self::B => "b",
            Self::L => "l",
            Self::R => "r",
            Self::Select => "select",
            Self::Start => "start",
            Self::Menu => "menu",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|b| b.key() == key)
    }
}

/// Tema visual dos botões touch (task 92). `Personalizado` usa
/// PNGs do usuário por botão, com fallback pro desenho padrão
/// no botão que faltar/quebrar.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TouchTheme {
    #[default]
    Capixaba,
    Classico,
    Escuro,
    Colorido,
    Personalizado,
}

impl TouchTheme {
    pub fn cycle(self, dir: i32) -> Self {
        let all = [
            Self::Capixaba, Self::Classico, Self::Escuro,
            Self::Colorido, Self::Personalizado,
        ];
        let i = all.iter().position(|&t| t == self).unwrap_or(0) as i32;
        all[(i + dir).rem_euclid(all.len() as i32) as usize]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Capixaba => "Capixaba",
            Self::Classico => "Clássico",
            Self::Escuro => "Escuro",
            Self::Colorido => "Colorido",
            Self::Personalizado => "Meus PNGs",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Capixaba => "capixaba",
            Self::Classico => "classico",
            Self::Escuro => "escuro",
            Self::Colorido => "colorido",
            Self::Personalizado => "personalizado",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "capixaba" => Some(Self::Capixaba),
            "classico" | "clássico" => Some(Self::Classico),
            "escuro" => Some(Self::Escuro),
            "colorido" => Some(Self::Colorido),
            "personalizado" | "png" => Some(Self::Personalizado),
            _ => None,
        }
    }
}

/// Orientação do canvas lógico: ajustes de posição são guardados
/// separados pra paisagem e retrato não brigarem.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Orientation {
    Paisagem,
    Retrato,
}

impl Orientation {
    pub fn of(logical_w: i32, logical_h: i32) -> Self {
        if logical_h > logical_w { Self::Retrato } else { Self::Paisagem }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Paisagem => "paisagem",
            Self::Retrato => "retrato",
        }
    }
}

/// Ajuste fino de um botão: deslocamento do centro (px lógicos)
/// e escala própria em % sobre o tamanho do perfil.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TouchAdjust {
    pub dx: i32,
    pub dy: i32,
    pub size_pct: u8,
}

impl Default for TouchAdjust {
    fn default() -> Self {
        Self { dx: 0, dy: 0, size_pct: 100 }
    }
}

impl TouchAdjust {
    pub fn is_default(self) -> bool {
        self == Self::default()
    }
    pub fn clamped(self) -> Self {
        Self {
            dx: self.dx.clamp(-320, 320),
            dy: self.dy.clamp(-320, 320),
            size_pct: self.size_pct.clamp(60, 160),
        }
    }
}

/// Arranjo dos controles no retrato (task 93): duas mãos é o
/// padrão; uma mão compacta D-pad/A/B/L/R num lado só,
/// espelhável pra esquerda ou direita.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PortraitHand {
    #[default]
    Duas,
    Direita,
    Esquerda,
}

impl PortraitHand {
    pub fn cycle(self, dir: i32) -> Self {
        let all = [Self::Duas, Self::Direita, Self::Esquerda];
        let i = all.iter().position(|&h| h == self).unwrap_or(0) as i32;
        all[(i + dir).rem_euclid(all.len() as i32) as usize]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Duas => "Duas mãos",
            Self::Direita => "Uma mão (direita)",
            Self::Esquerda => "Uma mão (esquerda)",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Duas => "duas",
            Self::Direita => "direita",
            Self::Esquerda => "esquerda",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "duas" => Some(Self::Duas),
            "direita" => Some(Self::Direita),
            "esquerda" => Some(Self::Esquerda),
            _ => None,
        }
    }
}

/// Área livre do retrato entre jogo e controles (task 93).
/// Desligada por padrão: performance primeiro, nenhum desenho
/// extra; moldura/capa moram na camada touch cacheada e só
/// redesenham quando o layout muda, nunca por quadro.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum PortraitArt {
    #[default]
    Desligada,
    Moldura,
    Capa,
}

impl PortraitArt {
    pub fn cycle(self, dir: i32) -> Self {
        let all = [Self::Desligada, Self::Moldura, Self::Capa];
        let i = all.iter().position(|&a| a == self).unwrap_or(0) as i32;
        all[(i + dir).rem_euclid(all.len() as i32) as usize]
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Desligada => "Desligada",
            Self::Moldura => "Moldura",
            Self::Capa => "Capa do jogo",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Desligada => "desligada",
            Self::Moldura => "moldura",
            Self::Capa => "capa",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "desligada" => Some(Self::Desligada),
            "moldura" => Some(Self::Moldura),
            "capa" => Some(Self::Capa),
            _ => None,
        }
    }
}

/// Perfil touch de um sistema (GB/GBC/GBA): tema, opacidade,
/// tamanho geral, posição/tamanho por botão e orientação e as
/// opções do modo retrato (task 93).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct TouchProfile {
    pub theme: TouchTheme,
    pub opacity: u8,
    pub size: u8,
    pub landscape: [TouchAdjust; 11],
    pub portrait: [TouchAdjust; 11],
    pub portrait_hand: PortraitHand,
    /// Tamanho do jogo no retrato em % sobre a escala escolhida
    /// (70..=140, teto na largura do canvas).
    pub portrait_game_pct: u8,
    pub portrait_art: PortraitArt,
}

impl Default for TouchProfile {
    fn default() -> Self {
        Self {
            theme: TouchTheme::Capixaba,
            opacity: 55,
            size: 100,
            landscape: [TouchAdjust::default(); 11],
            portrait: [TouchAdjust::default(); 11],
            portrait_hand: PortraitHand::Duas,
            portrait_game_pct: 100,
            portrait_art: PortraitArt::Desligada,
        }
    }
}

impl TouchProfile {
    pub fn adjusts(&self, orientation: Orientation) -> &[TouchAdjust; 11] {
        match orientation {
            Orientation::Paisagem => &self.landscape,
            Orientation::Retrato => &self.portrait,
        }
    }
    pub fn adjusts_mut(&mut self, orientation: Orientation) -> &mut [TouchAdjust; 11] {
        match orientation {
            Orientation::Paisagem => &mut self.landscape,
            Orientation::Retrato => &mut self.portrait,
        }
    }
    /// Assinatura barata pro cache da camada touch: muda só
    /// quando algo visível do perfil muda (sem custo por quadro).
    pub fn signature(&self) -> u64 {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let mut mix = |v: u64| {
            h ^= v;
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        mix(self.theme as u64);
        mix(u64::from(self.opacity));
        mix(u64::from(self.size));
        mix(self.portrait_hand as u64);
        mix(u64::from(self.portrait_game_pct));
        mix(self.portrait_art as u64);
        for a in self.landscape.iter().chain(self.portrait.iter()) {
            mix(a.dx as i64 as u64);
            mix(a.dy as i64 as u64);
            mix(u64::from(a.size_pct));
        }
        h
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Zone {
    pub button: TouchButton,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub label: &'static str,
}

/// Retângulo lógico (área livre do retrato, região suja da
/// camada touch pra reenvio parcial da textura).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    #[allow(dead_code)]
    pub fn bottom(self) -> i32 {
        self.y + self.h
    }
    pub fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Self {
            x,
            y,
            w: (self.x + self.w).max(other.x + other.w) - x,
            h: (self.y + self.h).max(other.y + other.h) - y,
        }
    }
    pub fn intersects(self, other: Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
    /// Expande e limita ao canvas (folga pra borda/brilho do
    /// desenho não ficar cortada no redesenho parcial).
    pub fn expanded_clamped(self, pad: i32, canvas_w: i32, canvas_h: i32) -> Self {
        let x = (self.x - pad).clamp(0, canvas_w.max(0));
        let y = (self.y - pad).clamp(0, canvas_h.max(0));
        Self {
            x,
            y,
            w: (self.x + self.w + pad).clamp(x, canvas_w.max(x)) - x,
            h: (self.y + self.h + pad).clamp(y, canvas_h.max(y)) - y,
        }
    }
}

/// Layout retrato completo: zonas + área livre opcional.
pub struct PortraitLayout {
    pub zones: Vec<Zone>,
    pub art: Option<Rect>,
    #[allow(dead_code)]
    pub controls_top: i32,
}

const fn zone(button: TouchButton, x: i32, y: i32, w: i32, h: i32, label: &'static str) -> Zone {
    Zone { button, x, y, w, h, label }
}

/// Layout paisagem: D-pad à esquerda, A/B à direita, L/R nos
/// cantos superiores, Select/Start embaixo no centro, Menu no topo.
pub const ZONES: &[Zone] = &[
    zone(TouchButton::L, 10, 8, 118, 54, "L"),
    zone(TouchButton::R, 512, 8, 118, 54, "R"),
    zone(TouchButton::Menu, 264, 8, 112, 46, "MENU"),
    // D-pad (cruz): centro em (96, 368), braços de 64px.
    zone(TouchButton::Up, 64, 272, 64, 64, "^"),
    zone(TouchButton::Down, 64, 400, 64, 64, "v"),
    zone(TouchButton::Left, 0, 336, 64, 64, "<"),
    zone(TouchButton::Right, 128, 336, 64, 64, ">"),
    // A/B diagonais, A mais alto e à direita (padrão GBA).
    zone(TouchButton::A, 546, 316, 86, 86, "A"),
    zone(TouchButton::B, 452, 380, 86, 86, "B"),
    zone(TouchButton::Select, 206, 428, 108, 44, "SELECT"),
    zone(TouchButton::Start, 326, 428, 108, 44, "START"),
];

/// Converte ponto da janela (pixels) pra coordenada lógica
/// 640x480, descontando o letterbox do SDL_RenderSetLogicalSize
/// (escala uniforme que cabe na janela, centrada).
///
/// NÃO usar SDL_RenderGetViewport pra isso: com logical size
/// ativo ele devolve o viewport já dividido pela escala (em
/// coordenadas lógicas, ~640x480), e tratar esse valor como
/// pixel do aparelho jogava todo toque pra fora das zonas —
/// foi o bug do primeiro teste no Android (SAF abria, toque
/// no navegador/menu/jogo não respondia).
#[cfg(test)]
pub fn window_to_logical(px: f32, py: f32, window_w: i32, window_h: i32) -> (i32, i32) {
    let ww = window_w.max(1) as f32;
    let wh = window_h.max(1) as f32;
    let scale = (ww / 640.0).min(wh / 480.0);
    let vp_w = 640.0 * scale;
    let vp_h = 480.0 * scale;
    let vp_x = (ww - vp_w) / 2.0;
    let vp_y = (wh - vp_h) / 2.0;
    (
        ((px - vp_x) / scale) as i32,
        ((py - vp_y) / scale) as i32,
    )
}

/// Toque SDL vem normalizado 0..1 sobre a janela inteira
/// (incluindo as barras do letterbox).
#[cfg(test)]
pub fn normalized_to_logical(nx: f32, ny: f32, window_w: i32, window_h: i32) -> (i32, i32) {
    window_to_logical(
        nx * window_w.max(1) as f32,
        ny * window_h.max(1) as f32,
        window_w,
        window_h,
    )
}

/// Tamanho lógico do renderer pra janela dada: mantém a área
/// do jogo/menu em 640x480 e usa o excedente de aspecto como
/// painel de controles (laterais em paisagem, embaixo em
/// retrato). 4:3 ou menor devolve 640x480 (R36S/PC intactos).
///
/// O teto precisa preservar o aspecto da janela: com o teto
/// antigo de 1080, um celular em retrato (720x1520 pede
/// 640x1351) caía em 640x1080, o SDL letterboxava com barras
/// em cima/embaixo e o toque desencontrava dos botões
/// desenhados — em paisagem o teto não era atingido, por isso
/// só o retrato quebrava. 1600 cobre telas 21:9 nos dois
/// sentidos sem letterbox residual.
pub fn logical_size(window_w: i32, window_h: i32) -> (i32, i32) {
    let ww = window_w.max(1) as f32;
    let wh = window_h.max(1) as f32;
    let aspect = ww / wh;
    if aspect >= 640.0 / 480.0 {
        (((480.0 * aspect).round() as i32).clamp(640, 1600), 480)
    } else {
        (640, ((640.0 / aspect).round() as i32).clamp(480, 1600))
    }
}

/// Origem da área 640x480 (jogo/menu/navegador) no canvas
/// lógico: centrada na horizontal, topo em retrato.
pub fn origin(logical_w: i32, _logical_h: i32) -> (i32, i32) {
    ((logical_w - 640).max(0) / 2, 0)
}

fn centered(button: TouchButton, cx: i32, cy: i32, w: i32, h: i32, label: &'static str) -> Zone {
    zone(button, cx - w / 2, cy - h / 2, w, h, label)
}

/// Zonas do layout pro canvas lógico dado. `size_pct` 80..=130
/// escala os botões (ajuste na aba Controles).
pub fn layout(logical_w: i32, logical_h: i32, size_pct: u8) -> Vec<Zone> {
    let scale = (size_pct.clamp(80, 130) as f32) / 100.0;
    let sz = |base: i32| ((base as f32 * scale).round() as i32).max(24);
    let (ox, _) = origin(logical_w, logical_h);
    let side = ox; // largura de cada painel lateral
    if side >= 110 {
        // Paisagem larga: D-pad/A/B/L/R/Select/Start nas barras
        // laterais, fora do jogo; só o MENU fica no topo central.
        let arm = sz(74).min(((side - 10) / 3).max(40));
        let dcx = side / 2;
        let dcy = 306;
        let rcx = logical_w - side / 2;
        let ab = sz(90).min(side - 16).max(56);
        return vec![
            zone(TouchButton::L, 6, 8, side - 12, 62, "L"),
            zone(TouchButton::R, logical_w - side + 6, 8, side - 12, 62, "R"),
            zone(TouchButton::Menu, ox + 264, 8, 112, 46, "MENU"),
            centered(TouchButton::Up, dcx, dcy - arm, arm, arm, "^"),
            centered(TouchButton::Down, dcx, dcy + arm, arm, arm, "v"),
            centered(TouchButton::Left, dcx - arm, dcy, arm, arm, "<"),
            centered(TouchButton::Right, dcx + arm, dcy, arm, arm, ">"),
            centered(TouchButton::A, rcx + side / 5, 288, ab, ab, "A"),
            centered(TouchButton::B, rcx - side / 5, 376, ab, ab, "B"),
            zone(TouchButton::Select, 6, 410, side - 12, 58, "SELECT"),
            zone(TouchButton::Start, logical_w - side + 6, 410, side - 12, 58, "START"),
        ];
    }
    if logical_h >= 620 {
        // Retrato sem perfil: jogo/menu no topo (480), duas mãos.
        return portrait_zones(logical_w, logical_h, size_pct, PortraitHand::Duas, 480);
    }
    // 4:3 (R36S/PC --touch): layout clássico sobre o jogo,
    // escalado em torno do centro de cada botão.
    ZONES
        .iter()
        .map(|z| {
            let w = sz(z.w).min(640);
            let h = sz(z.h).min(480);
            let x = (z.x + z.w / 2 - w / 2).clamp(0, 640 - w);
            let y = (z.y + z.h / 2 - h / 2).clamp(0, 480 - h);
            zone(z.button, x, y, w, h, z.label)
        })
        .collect()
}

/// Zonas do retrato a partir de `top` (fim do jogo/área livre).
/// Duas mãos: D-pad esquerda, A/B direita. Uma mão: cluster
/// compacto inteiro num lado, espelhado por simetria exata —
/// o outro lado fica livre pra segurar o aparelho.
pub fn portrait_zones(
    logical_w: i32,
    logical_h: i32,
    size_pct: u8,
    hand: PortraitHand,
    top: i32,
) -> Vec<Zone> {
    let scale = (size_pct.clamp(80, 130) as f32) / 100.0;
    let sz = |base: i32| ((base as f32 * scale).round() as i32).max(24);
    // Tela alta (canvas sem letterbox passa de 1080): controles
    // ancorados embaixo, onde o polegar alcança — o excedente
    // vira respiro/área livre entre jogo e L/R, não botões
    // espalhados pela altura inteira.
    let top = top
        .clamp(0, (logical_h - 240).max(0))
        .max((logical_h - 820).max(0));
    let ch = (logical_h - top).max(240);
    let menu = zone(TouchButton::Menu, (logical_w - 104) / 2, 10, 104, 42, "MENU");
    match hand {
        PortraitHand::Duas => {
            let arm = sz(72).min((ch / 4).max(42));
            let dcx = 126;
            let dcy = (top + ch * 52 / 100).min(top + 330);
            let ab = sz(94).min((ch / 3).max(56));
            vec![
                zone(TouchButton::L, 10, top + 12, 152, 62, "L"),
                zone(TouchButton::R, logical_w - 162, top + 12, 152, 62, "R"),
                menu,
                centered(TouchButton::Up, dcx, dcy - arm, arm, arm, "^"),
                centered(TouchButton::Down, dcx, dcy + arm, arm, arm, "v"),
                centered(TouchButton::Left, dcx - arm, dcy, arm, arm, "<"),
                centered(TouchButton::Right, dcx + arm, dcy, arm, arm, ">"),
                centered(TouchButton::A, logical_w - 88, dcy - 48, ab, ab, "A"),
                centered(TouchButton::B, logical_w - 190, dcy + 44, ab, ab, "B"),
                centered(TouchButton::Select, 240,
                    (dcy + 250).min(logical_h - 46), 140, 58, "SELECT"),
                centered(TouchButton::Start, 400,
                    (dcy + 250).min(logical_h - 46), 140, 58, "START"),
            ]
        }
        PortraitHand::Direita | PortraitHand::Esquerda => {
            // Cluster desenhado à direita; esquerda é o espelho.
            let arm = sz(62).min((ch / 5).max(42));
            let ab = sz(84).min((ch / 4).max(56));
            let dcy = (top + ch * 50 / 100).min(top + 320);
            let mut zones = vec![
                zone(TouchButton::L, 332, top + 10, 146, 58, "L"),
                zone(TouchButton::R, 486, top + 10, 146, 58, "R"),
                menu,
                centered(TouchButton::Up, 428, dcy - arm, arm, arm, "^"),
                centered(TouchButton::Down, 428, dcy + arm, arm, arm, "v"),
                centered(TouchButton::Left, 428 - arm, dcy, arm, arm, "<"),
                centered(TouchButton::Right, 428 + arm, dcy, arm, arm, ">"),
                centered(TouchButton::A, 572, dcy - 58, ab, ab, "A"),
                centered(TouchButton::B, 558, dcy + 58, ab, ab, "B"),
                centered(TouchButton::Select, 396,
                    (dcy + 240).min(logical_h - 42), 128, 54, "SELECT"),
                centered(TouchButton::Start, 532,
                    (dcy + 240).min(logical_h - 42), 128, 54, "START"),
            ];
            if hand == PortraitHand::Esquerda {
                for z in &mut zones {
                    if z.button != TouchButton::Menu {
                        z.x = logical_w - z.x - z.w;
                    }
                }
            }
            zones
        }
    }
}

fn apply_adjusts(
    zones: Vec<Zone>,
    logical_w: i32,
    logical_h: i32,
    adjusts: &[TouchAdjust; 11],
) -> Vec<Zone> {
    zones
        .into_iter()
        .map(|z| {
            let a = adjusts[z.button.index()].clamped();
            let w = ((z.w * i32::from(a.size_pct)) / 100).clamp(24, logical_w.max(24));
            let h = ((z.h * i32::from(a.size_pct)) / 100).clamp(24, logical_h.max(24));
            let cx = z.x + z.w / 2 + a.dx;
            let cy = z.y + z.h / 2 + a.dy;
            zone(
                z.button,
                (cx - w / 2).clamp(0, (logical_w - w).max(0)),
                (cy - h / 2).clamp(0, (logical_h - h).max(0)),
                w,
                h,
                z.label,
            )
        })
        .collect()
}

/// Layout retrato do perfil dado o fim do jogo: reserva a área
/// livre (moldura/capa) só se couber sem apertar os controles
/// — performance e alcance mandam, arte é opcional.
pub fn portrait_layout(
    logical_w: i32,
    logical_h: i32,
    profile: &TouchProfile,
    game_bottom: i32,
) -> PortraitLayout {
    let free_top = (game_bottom + 10).clamp(0, logical_h);
    let available = logical_h - free_top;
    // Controles precisam de ~330px lógicos pra polegar; arte
    // só entra com folga real (telas altas 20:9).
    let art_h = if profile.portrait_art != PortraitArt::Desligada && available > 330 + 96 {
        (available - 330 - 20).min(170)
    } else {
        0
    };
    let controls_top = free_top + art_h + if art_h > 0 { 10 } else { 0 };
    let zones = apply_adjusts(
        portrait_zones(logical_w, logical_h, profile.size, profile.portrait_hand, controls_top),
        logical_w,
        logical_h,
        &profile.portrait,
    );
    PortraitLayout {
        zones,
        art: (art_h >= 72).then_some(Rect {
            x: 24,
            y: free_top,
            w: (logical_w - 48).max(0),
            h: art_h,
        }),
        controls_top,
    }
}

/// Layout do perfil: base da orientação + deslocamento/escala
/// por botão, sempre dentro do canvas. A hitbox continua
/// desacoplada do desenho (ver `hit_zones`).
pub fn layout_profile(logical_w: i32, logical_h: i32, profile: &TouchProfile) -> Vec<Zone> {
    layout_profile_game_bottom(logical_w, logical_h, profile, 470)
}

/// Como `layout_profile`, mas o retrato sabe onde o jogo acaba
/// (proporção ajustável) pra encostar controles/área livre.
pub fn layout_profile_game_bottom(
    logical_w: i32,
    logical_h: i32,
    profile: &TouchProfile,
    game_bottom: i32,
) -> Vec<Zone> {
    if Orientation::of(logical_w, logical_h) == Orientation::Retrato && logical_h >= 620 {
        return portrait_layout(logical_w, logical_h, profile, game_bottom).zones;
    }
    let adjusts = profile.adjusts(Orientation::of(logical_w, logical_h));
    apply_adjusts(layout(logical_w, logical_h, profile.size), logical_w, logical_h, adjusts)
}

/// Botão sob o ponto, com tolerância: acerto exato primeiro;
/// senão o centro mais próximo dentro de 16px de folga ao
/// redor da zona (dedo não é mouse — zona pequena errava).
/// Padrão maior (0.20.0a): botões base crescidos em retrato
/// e paisagem; o ajuste de tamanho (80..=130%) continua valendo.
pub fn hit_zones(zones: &[Zone], x: i32, y: i32) -> Option<TouchButton> {
    // Hitbox desacoplada do desenho (task 92): botão visual
    // pequeno (skin/ajuste) continua acertável — área mínima de
    // 52px centrada, mais a tolerância de 16px ao redor.
    let rect = |z: &Zone| {
        let w = z.w.max(68);
        let h = z.h.max(68);
        (z.x + z.w / 2 - w / 2, z.y + z.h / 2 - h / 2, w, h)
    };
    if let Some(z) = zones.iter().find(|z| {
        let (rx, ry, rw, rh) = rect(z);
        x >= rx && x < rx + rw && y >= ry && y < ry + rh
    }) {
        return Some(z.button);
    }
    zones
        .iter()
        .filter(|z| {
            let (rx, ry, rw, rh) = rect(z);
            x >= rx - 22 && x < rx + rw + 22 && y >= ry - 22 && y < ry + rh + 22
        })
        .min_by_key(|z| {
            let dx = x - (z.x + z.w / 2);
            let dy = y - (z.y + z.h / 2);
            dx * dx + dy * dy
        })
        .map(|z| z.button)
}

/// Converte ponto da janela pra canvas lógico dinâmico,
/// descontando letterbox residual (quando o teto de 1080
/// corta o aspecto extremo).
pub fn window_to_logical_in(
    px: f32,
    py: f32,
    window_w: i32,
    window_h: i32,
    logical_w: i32,
    logical_h: i32,
) -> (i32, i32) {
    let ww = window_w.max(1) as f32;
    let wh = window_h.max(1) as f32;
    let lw = logical_w.max(1) as f32;
    let lh = logical_h.max(1) as f32;
    let scale = (ww / lw).min(wh / lh);
    let vp_x = (ww - lw * scale) / 2.0;
    let vp_y = (wh - lh * scale) / 2.0;
    (((px - vp_x) / scale) as i32, ((py - vp_y) / scale) as i32)
}

pub fn normalized_to_logical_in(
    nx: f32,
    ny: f32,
    window_w: i32,
    window_h: i32,
    logical_w: i32,
    logical_h: i32,
) -> (i32, i32) {
    window_to_logical_in(
        nx * window_w.max(1) as f32,
        ny * window_h.max(1) as f32,
        window_w,
        window_h,
        logical_w,
        logical_h,
    )
}

/// Botão sob o ponto lógico (x, y), se houver.
#[cfg(test)]
pub fn hit(x: i32, y: i32) -> Option<TouchButton> {
    ZONES
        .iter()
        .find(|z| x >= z.x && x < z.x + z.w && y >= z.y && y < z.y + z.h)
        .map(|z| z.button)
}

/// Máscara estável dos botões pressionados (chave do overlay).
#[allow(dead_code)]
pub fn mask(buttons: &[TouchButton]) -> u16 {
    mask_iter(buttons.iter().copied())
}

/// Máscara sem coletar Vec (loop de apresentação, task 93).
pub fn mask_iter(buttons: impl Iterator<Item = TouchButton>) -> u16 {
    let mut m = 0u16;
    for b in buttons {
        m |= 1 << (b as u16);
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zonas_nao_se_sobrepoem_e_cobrem_os_botoes() {
        for (i, a) in ZONES.iter().enumerate() {
            assert_eq!(hit(a.x + a.w / 2, a.y + a.h / 2), Some(a.button));
            for b in &ZONES[i + 1..] {
                let overlap = a.x < b.x + b.w
                    && b.x < a.x + a.w
                    && a.y < b.y + b.h
                    && b.y < a.y + a.h;
                assert!(!overlap, "{:?} sobrepõe {:?}", a.button, b.button);
            }
            assert!(a.x >= 0 && a.y >= 0 && a.x + a.w <= 640 && a.y + a.h <= 480);
        }
        assert_eq!(hit(320, 240), None); // centro livre pro jogo
    }

    #[test]
    fn mapeamento_letterbox_celular_paisagem() {
        // Celular 2400x1080: escala 2.25, viewport 1440x1080,
        // barras laterais de 480px. Centro da tela = centro lógico.
        assert_eq!(normalized_to_logical(0.5, 0.5, 2400, 1080), (320, 240));
        // Canto superior esquerdo do viewport = (0,0) lógico.
        assert_eq!(normalized_to_logical(480.0 / 2400.0, 0.0, 2400, 1080), (0, 0));
        // Toque na barra lateral cai fora do canvas (sem botão).
        let (x, y) = normalized_to_logical(0.05, 0.5, 2400, 1080);
        assert!(x < 0 && hit(x, y).is_none());
        // Botão A desenhado (centro lógico 592,366) é atingido
        // tocando no ponto correspondente da tela real.
        let px = 480.0 + 589.0 * 2.25;
        let py = 359.0 * 2.25;
        let (x, y) = normalized_to_logical(px / 2400.0, py / 1080.0, 2400, 1080);
        assert_eq!(hit(x, y), Some(TouchButton::A));
        // MENU (centro 320,31) idem.
        let (x, y) = normalized_to_logical(0.5, 31.0 * 2.25 / 1080.0, 2400, 1080);
        assert_eq!(hit(x, y), Some(TouchButton::Menu));
    }

    #[test]
    fn mapeamento_sem_letterbox_e_retrato() {
        // 640x480 exato (R36S/PC): identidade.
        assert_eq!(normalized_to_logical(0.5, 0.5, 640, 480), (320, 240));
        assert_eq!(window_to_logical(589.0, 359.0, 640, 480), (589, 359));
        // Retrato 1080x2400: escala 1.6875, barras em cima/embaixo.
        assert_eq!(normalized_to_logical(0.5, 0.5, 1080, 2400), (320, 240));
        let (x, y) = normalized_to_logical(0.5, 0.05, 1080, 2400);
        assert!(y < 0 && hit(x, y).is_none());
        // Janela degenerada não divide por zero.
        let _ = normalized_to_logical(0.5, 0.5, 0, 0);
    }

    #[test]
    fn layout_paisagem_botoes_fora_do_jogo() {
        // Celular 2400x1080: lógico 1067x480, painéis de 213.
        let (lw, lh) = logical_size(2400, 1080);
        assert_eq!((lw, lh), (1067, 480));
        let zones = layout(lw, lh, 100);
        let (ox, _) = origin(lw, lh);
        for z in &zones {
            if z.button == TouchButton::Menu {
                continue; // topo central, sobre a borda do jogo
            }
            let fora = z.x + z.w <= ox || z.x >= ox + 640;
            assert!(fora, "{:?} invade a área do jogo: {:?}", z.button, z);
            assert_eq!(
                hit_zones(&zones, z.x + z.w / 2, z.y + z.h / 2),
                Some(z.button)
            );
        }
        // Toque normalizado no centro do A desenhado acerta o A.
        let a = zones.iter().find(|z| z.button == TouchButton::A).unwrap();
        let (x, y) = normalized_to_logical_in(
            (a.x + a.w / 2) as f32 / lw as f32,
            (a.y + a.h / 2) as f32 / lh as f32,
            2400, 1080, lw, lh,
        );
        assert_eq!(hit_zones(&zones, x, y), Some(TouchButton::A));
        // D-pad idem, e tolerância de 16px ao redor.
        let up = zones.iter().find(|z| z.button == TouchButton::Up).unwrap();
        assert_eq!(hit_zones(&zones, up.x - 10, up.y + up.h / 2), Some(TouchButton::Up));
    }

    #[test]
    fn layout_retrato_controles_embaixo() {
        let (lw, lh) = logical_size(1080, 2400);
        assert_eq!(lw, 640);
        assert!(lh > 620);
        let zones = layout(lw, lh, 100);
        for z in &zones {
            if z.button != TouchButton::Menu {
                assert!(z.y >= 480, "{:?} sobre o jogo em retrato", z.button);
            }
            assert!(z.x >= 0 && z.y >= 0 && z.x + z.w <= lw && z.y + z.h <= lh);
        }
        assert_eq!(logical_size(640, 480), (640, 480));
        assert_eq!(logical_size(1920, 1080), (853, 480));
    }

    #[test]
    fn retrato_celular_alto_sem_letterbox_e_toque_acerta_botao() {
        // Regressão: teto de 1080 cortava o canvas em retrato
        // (720x1520 pede 640x1351), sobrava letterbox e o toque
        // desencontrava do desenho. Sem letterbox, o centro
        // normalizado de cada botão volta pro próprio botão.
        for (ww, wh) in [(720, 1520), (1080, 2400)] {
            let (lw, lh) = logical_size(ww, wh);
            assert_eq!(lw, 640);
            assert!(lh > 1080, "canvas cortado em {lw}x{lh}");
            let aspect_err =
                ((lw as f32 / lh as f32) - (ww as f32 / wh as f32)).abs();
            assert!(aspect_err < 0.01, "aspecto lógico {lw}x{lh} != janela {ww}x{wh}");
            let profile = TouchProfile::default();
            let zones = layout_profile_game_bottom(lw, lh, &profile, 434);
            for z in &zones {
                assert!(z.x >= 0 && z.y >= 0 && z.x + z.w <= lw && z.y + z.h <= lh,
                    "{:?} fora do canvas {lw}x{lh}", z.button);
                if z.button != TouchButton::Menu {
                    assert!(z.y >= 434, "{:?} sobre o jogo", z.button);
                }
                let (x, y) = normalized_to_logical_in(
                    (z.x + z.w / 2) as f32 / lw as f32,
                    (z.y + z.h / 2) as f32 / lh as f32,
                    ww, wh, lw, lh,
                );
                assert_eq!(hit_zones(&zones, x, y), Some(z.button),
                    "toque no centro de {:?} errou em {ww}x{wh}", z.button);
            }
            // Concepção 1: cluster agrupado sob L/R, sem vão
            // enorme entre tela e controles em tela alta.
            let select = zones.iter().find(|z| z.button == TouchButton::Select).unwrap();
            assert!(select.y < lh - 120, "SELECT colado na base");
        }
    }

    #[test]
    fn perfil_desloca_e_escala_botao_por_orientacao() {
        let mut profile = TouchProfile::default();
        profile.landscape[TouchButton::A.index()] =
            TouchAdjust { dx: -40, dy: 20, size_pct: 150 };
        let base = layout(1067, 480, 100);
        let zones = layout_profile(1067, 480, &profile);
        let a0 = base.iter().find(|z| z.button == TouchButton::A).unwrap();
        let a = zones.iter().find(|z| z.button == TouchButton::A).unwrap();
        assert_eq!(a.x + a.w / 2, a0.x + a0.w / 2 - 40);
        assert!(a.w > a0.w);
        // Retrato não herda o ajuste de paisagem.
        let portrait = layout_profile(640, 853, &profile);
        let pa = portrait.iter().find(|z| z.button == TouchButton::A).unwrap();
        let pb = layout(640, 853, 100);
        let pb = pb.iter().find(|z| z.button == TouchButton::A).unwrap();
        assert_eq!((pa.x, pa.y, pa.w), (pb.x, pb.y, pb.w));
        // Ajuste extremo fica dentro do canvas.
        profile.landscape[TouchButton::A.index()] =
            TouchAdjust { dx: 9999, dy: -9999, size_pct: 255 };
        let zones = layout_profile(1067, 480, &profile);
        let a = zones.iter().find(|z| z.button == TouchButton::A).unwrap();
        assert!(a.x >= 0 && a.y >= 0 && a.x + a.w <= 1067 && a.y + a.h <= 480);
    }

    #[test]
    fn hitbox_maior_que_o_desenho_pequeno() {
        // Botão visual de 24px: toque a 20px do centro ainda acerta.
        let zones = vec![zone(TouchButton::A, 100, 100, 24, 24, "A")];
        assert_eq!(hit_zones(&zones, 112 + 20, 112), Some(TouchButton::A));
        assert_eq!(hit_zones(&zones, 112 + 70, 112), None);
    }

    #[test]
    fn botoes_padrao_maiores_e_ajuste_mantido() {
        // Paisagem larga e retrato: A/B e D-pad nascem maiores;
        // reduzir o ajuste continua encolhendo (80% < 100% < 130%).
        for (lw, lh) in [(1067, 480), (640, 1351)] {
            let a = |pct| layout(lw, lh, pct).into_iter()
                .find(|z| z.button == TouchButton::A).unwrap().w;
            assert!(a(100) >= 86, "A pequeno em {lw}x{lh}: {}", a(100));
            assert!(a(80) < a(100) && a(130) >= a(100));
            let up = layout(lw, lh, 100).into_iter()
                .find(|z| z.button == TouchButton::Up).unwrap();
            assert!(up.w >= 64, "D-pad pequeno em {lw}x{lh}");
        }
    }

    #[test]
    fn tema_cicla_e_parseia() {
        assert_eq!(TouchTheme::Capixaba.cycle(1), TouchTheme::Classico);
        assert_eq!(TouchTheme::Personalizado.cycle(1), TouchTheme::Capixaba);
        assert_eq!(TouchTheme::parse("personalizado"), Some(TouchTheme::Personalizado));
        assert_eq!(TouchTheme::parse("nada"), None);
        for b in TouchButton::ALL {
            assert_eq!(TouchButton::from_key(b.key()), Some(b));
        }
    }
}