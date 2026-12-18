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

#[derive(Clone, Copy, Debug)]
pub struct Zone {
    pub button: TouchButton,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub label: &'static str,
}

const fn zone(button: TouchButton, x: i32, y: i32, w: i32, h: i32, label: &'static str) -> Zone {
    Zone { button, x, y, w, h, label }
}

/// Layout paisagem: D-pad à esquerda, A/B à direita, L/R nos
/// cantos superiores, Select/Start embaixo no centro, Menu no topo.
pub const ZONES: &[Zone] = &[
    zone(TouchButton::L, 12, 10, 104, 46, "L"),
    zone(TouchButton::R, 524, 10, 104, 46, "R"),
    zone(TouchButton::Menu, 268, 10, 104, 42, "MENU"),
    // D-pad (cruz): centro em (92, 372), braços de 56px.
    zone(TouchButton::Up, 64, 288, 56, 56, "^"),
    zone(TouchButton::Down, 64, 400, 56, 56, "v"),
    zone(TouchButton::Left, 8, 344, 56, 56, "<"),
    zone(TouchButton::Right, 120, 344, 56, 56, ">"),
    // A/B diagonais, A mais alto e à direita (padrão GBA).
    zone(TouchButton::A, 556, 330, 72, 72, "A"),
    zone(TouchButton::B, 472, 386, 72, 72, "B"),
    zone(TouchButton::Select, 222, 430, 92, 38, "SELECT"),
    zone(TouchButton::Start, 326, 430, 92, 38, "START"),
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
pub fn logical_size(window_w: i32, window_h: i32) -> (i32, i32) {
    let ww = window_w.max(1) as f32;
    let wh = window_h.max(1) as f32;
    let aspect = ww / wh;
    if aspect >= 640.0 / 480.0 {
        (((480.0 * aspect).round() as i32).clamp(640, 1080), 480)
    } else {
        (640, ((640.0 / aspect).round() as i32).clamp(480, 1080))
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
        let arm = sz(64).min(((side - 14) / 3).max(36));
        let dcx = side / 2;
        let dcy = 306;
        let rcx = logical_w - side / 2;
        let ab = sz(76).min(side - 24).max(48);
        return vec![
            zone(TouchButton::L, 8, 10, side - 16, 54, "L"),
            zone(TouchButton::R, logical_w - side + 8, 10, side - 16, 54, "R"),
            zone(TouchButton::Menu, ox + 268, 10, 104, 42, "MENU"),
            centered(TouchButton::Up, dcx, dcy - arm, arm, arm, "^"),
            centered(TouchButton::Down, dcx, dcy + arm, arm, arm, "v"),
            centered(TouchButton::Left, dcx - arm, dcy, arm, arm, "<"),
            centered(TouchButton::Right, dcx + arm, dcy, arm, arm, ">"),
            centered(TouchButton::A, rcx + side / 5, 292, ab, ab, "A"),
            centered(TouchButton::B, rcx - side / 5, 372, ab, ab, "B"),
            zone(TouchButton::Select, 8, 414, side - 16, 50, "SELECT"),
            zone(TouchButton::Start, logical_w - side + 8, 414, side - 16, 50, "START"),
        ];
    }
    if logical_h >= 620 {
        // Retrato: jogo/menu no topo (480), controles embaixo.
        let top = 480;
        let ch = logical_h - top;
        let arm = sz(62);
        let dcx = 122;
        let dcy = top + ch * 52 / 100;
        let ab = sz(80);
        return vec![
            zone(TouchButton::L, 12, top + 14, 136, 54, "L"),
            zone(TouchButton::R, logical_w - 148, top + 14, 136, 54, "R"),
            zone(TouchButton::Menu, 268, 10, 104, 42, "MENU"),
            centered(TouchButton::Up, dcx, dcy - arm, arm, arm, "^"),
            centered(TouchButton::Down, dcx, dcy + arm, arm, arm, "v"),
            centered(TouchButton::Left, dcx - arm, dcy, arm, arm, "<"),
            centered(TouchButton::Right, dcx + arm, dcy, arm, arm, ">"),
            centered(TouchButton::A, logical_w - 84, dcy - 44, ab, ab, "A"),
            centered(TouchButton::B, logical_w - 176, dcy + 40, ab, ab, "B"),
            centered(TouchButton::Select, 248, logical_h - 44, 124, 50, "SELECT"),
            centered(TouchButton::Start, 392, logical_h - 44, 124, 50, "START"),
        ];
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

/// Botão sob o ponto, com tolerância: acerto exato primeiro;
/// senão o centro mais próximo dentro de 16px de folga ao
/// redor da zona (dedo não é mouse — zona pequena errava).
pub fn hit_zones(zones: &[Zone], x: i32, y: i32) -> Option<TouchButton> {
    if let Some(z) = zones
        .iter()
        .find(|z| x >= z.x && x < z.x + z.w && y >= z.y && y < z.y + z.h)
    {
        return Some(z.button);
    }
    zones
        .iter()
        .filter(|z| {
            x >= z.x - 16 && x < z.x + z.w + 16 && y >= z.y - 16 && y < z.y + z.h + 16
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
pub fn mask(buttons: &[TouchButton]) -> u16 {
    let mut m = 0u16;
    for b in buttons {
        m |= 1 << (*b as u16);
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
        let px = 480.0 + 592.0 * 2.25;
        let py = 366.0 * 2.25;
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
        assert_eq!(window_to_logical(592.0, 366.0, 640, 480), (592, 366));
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
}
