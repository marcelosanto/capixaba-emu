//! PPU: BG texto/afim/bitmap, sprites, janelas, blending e mosaic.

use super::*;

pub(super) fn palette_color(bus: &Bus, index: usize) -> u32 {
    pal(bus, index & 0x1FF)
}

/// Paleta: a máscara prova idx < 512 pro compilador, que dispensa
/// o bounds check sem precisar de get_unchecked.
#[inline(always)]
fn pal(bus: &Bus, idx: usize) -> u32 {
    bus.palette_cache[idx & 0x1FF]
}

pub(super) fn blend_colors(a: u32, b: u32, eva: u32, evb: u32) -> u32 {
    if eva + evb <= 16 {
        // SWAR: R+B num u32, G noutro. A soma por canal é
        // <= 255*16, o resultado é <= 255 (sem clamp) e o spill de
        // B/G cai em bits que a máscara descarta após o >>4 —
        // idêntico ao escalar abaixo (verificado exaustivo por canal).
        let rb = ((a & 0x00FF_00FF) * eva + (b & 0x00FF_00FF) * evb) >> 4;
        let g = ((a & 0x0000_FF00) * eva + (b & 0x0000_FF00) * evb) >> 4;
        return (rb & 0x00FF_00FF) | (g & 0x0000_FF00);
    }
    let mix = |ca: u32, cb: u32| ((ca * eva + cb * evb) / 16).min(255);
    let r = mix((a >> 16) & 0xFF, (b >> 16) & 0xFF);
    let g = mix((a >> 8) & 0xFF, (b >> 8) & 0xFF);
    let bl = mix(a & 0xFF, b & 0xFF);
    (r << 16) | (g << 8) | bl
}

pub(super) fn brightness(color: u32, evy: u32, brighten: bool) -> u32 {
    // evy é clampado em 16 na leitura do BLDY (hardware idem): com
    // evy <= 16 o SWAR abaixo é exato e nenhum canal estoura o campo.
    let evy = evy.min(16);
    let rb = color & 0x00FF_00FF;
    let g = color & 0x0000_FF00;
    if brighten {
        let drb = ((0x00FF_00FF - rb) * evy) >> 4;
        let dg = ((0x0000_FF00 - g) * evy) >> 4;
        (rb + (drb & 0x00FF_00FF)) | (g + (dg & 0x0000_FF00))
    } else {
        let drb = (rb * evy) >> 4;
        let dg = (g * evy) >> 4;
        (rb - (drb & 0x00FF_00FF)) | (g - (dg & 0x0000_FF00))
    }
}

/// Pixel do compositor: cor + chave de ordenação pré-calculada
/// (prioridade manda; no empate OBJ(0) < BG0..3(1..4) <
/// backdrop(5)) + camada + semitransparência, tudo em 8 bytes
/// sem bool/padding implícito — a inicialização das 6 vagas por
/// pixel do caminho janela/blending vira memset, em vez da
/// escrita elemento a elemento que custava ~4x a PPU densa
/// comum justamente nas intros/diálogos.
#[derive(Clone, Copy)]
pub(super) struct Pixel {
    color: u32,
    key: u8,
    layer: u8, // 0-3 BG, 4 OBJ, 5 backdrop
    semi: u8,
    _pad: u8,
}

impl Pixel {
    #[inline]
    pub(super) fn new(color: u32, priority: u8, layer: u8, semi_transparent: bool) -> Self {
        Self::from_base(Self::base(priority, layer, semi_transparent), color)
    }
    /// Template com a parte fixa (chave/camada/semitransparência),
    /// pré-calculado 1x por BG/sprite; por pixel só troca a cor.
    #[inline]
    pub(super) fn base(priority: u8, layer: u8, semi_transparent: bool) -> Self {
        const RANK: [u8; 6] = [1, 2, 3, 4, 0, 5];
        Self {
            color: 0,
            key: (priority << 3) | RANK[layer as usize],
            layer,
            semi: semi_transparent as u8,
            _pad: 0,
        }
    }
    #[inline]
    pub(super) fn from_base(base: Self, color: u32) -> Self {
        Self { color, ..base }
    }
    #[inline]
    pub(super) fn color(self) -> u32 {
        self.color
    }
    #[inline]
    pub(super) fn layer(self) -> u8 {
        self.layer
    }
    #[inline]
    pub(super) fn semi_transparent(self) -> bool {
        self.semi != 0
    }
    #[inline]
    pub(super) fn in_front_of(self, other: Self) -> bool {
        // Só a chave: empate (ex.: dois OBJ mesma prioridade) não
        // desempata por cor/semitransparência — fica o primeiro.
        self.key < other.key
    }
}

pub(super) fn render_scanline(bus: &mut Bus, y: usize, fb: &mut [u32]) {
    let dispcnt = bus.io16(0x000);
    let mode = dispcnt & 7;
    let forced_blank = dispcnt & 0x0080 != 0;
    let row = &mut fb[y * WIDTH..(y + 1) * WIDTH];
    if forced_blank {
        row.fill(0xFF_FFFF);
        return;
    }
    let backdrop = palette_color(bus, 0);
    let bldcnt = bus.io16(0x050);
    // Sem janela efetiva (nenhuma ligada, ou todas com ctrl 0x3F =
    // tudo visível + blending permitido, como vários jogos deixam
    // configurado), o compositor de 6 vagas é desperdício: os logs
    // do R36S (19/12) mostram PPU de 6-8 ms nos jogos lentos. Sem
    // blending nem OBJ semitransparente basta o topo (N=1); brilho
    // (modos 2/3) também; alpha/semitransparente precisa só do
    // topo + segundo alvo (N=2). Janela que esconde camada segue
    // no caminho completo N=6 abaixo.
    let win_bits = dispcnt & 0xe000;
    let window_restricts = win_bits != 0 && {
        let win_in = bus.io16(0x048);
        let win_out = bus.io16(0x04A);
        (win_bits & 0x2000 != 0 && (win_in as u8) != 0x3F)
            || (win_bits & 0x4000 != 0 && (win_in >> 8) as u8 != 0x3F)
            || (win_bits & 0x8000 != 0 && (win_out >> 8) as u8 != 0x3F)
            || (win_out as u8) != 0x3F
    };
    if !window_restricts {
        if bus.obj_list_dirty && dispcnt & 0x1000 != 0 {
            rebuild_obj_list(bus);
        }
        // Sem nenhum 2o alvo no BLDCNT, semitransparente/alpha não
        // têm com quem misturar: N=1 basta (o bench semitransparente
        // com BLDCNT=0 custava +53% à toa forçando N=2).
        let has_second_target = bldcnt & 0x3F00 != 0;
        let semi = dispcnt & 0x1000 != 0 && bus.obj_has_semi && has_second_target;
        let blend_mode = (bldcnt >> 6) & 3;
        let bldalpha = bus.io16(0x052);
        let eva = (bldalpha & 0x1F).min(16) as u32;
        let evb = ((bldalpha >> 8) & 0x1F).min(16) as u32;
        if !semi && !(blend_mode == 1 && has_second_target && bldcnt & 0x3F != 0) {
            let mut layers = [[Pixel::new(backdrop, 4, 5, false)]; WIDTH];
            compose_layers(bus, y, dispcnt, mode, &mut layers, &mut [false; WIDTH], None);
            let evy = (bus.io16(0x054) & 0x1F).min(16) as u32;
            // Sem brilho efetivo, a cor do topo já é a saída final.
            if blend_mode < 2 || evy == 0 || bldcnt & 0x3f == 0 {
                for (out, pixel) in row.iter_mut().zip(&layers) {
                    *out = pixel[0].color();
                }
                return;
            }
            for (out, pixel) in row.iter_mut().zip(layers.iter()) {
                let top = pixel[0];
                *out = if bldcnt & (1 << top.layer()) != 0 {
                    match blend_mode {
                        2 => brightness(top.color(), evy, true),
                        3 => brightness(top.color(), evy, false),
                        _ => top.color(),
                    }
                } else {
                    top.color()
                };
            }
            return;
        }
        // Alpha (modo 1) ou OBJ semitransparente: topo + segundo.
        let mut layers = [[Pixel::new(backdrop, 4, 5, false),
                            Pixel::new(backdrop, 5, 5, false)]; WIDTH];
        compose_layers(bus, y, dispcnt, mode, &mut layers, &mut [false; WIDTH], None);
        let evy = (bus.io16(0x054) & 0x1F).min(16) as u32;
        for (out, pixel) in row.iter_mut().zip(layers.iter()) {
            let (top, second) = (pixel[0], pixel[1]);
            let second_is_target2 = bldcnt & (0x100 << second.layer()) != 0;
            *out = if (top.semi_transparent()
                || (blend_mode == 1 && bldcnt & (1 << top.layer()) != 0))
                && second_is_target2
            {
                blend_colors(top.color(), second.color(), eva, evb)
            } else if bldcnt & (1 << top.layer()) != 0 {
                // Semitransparente sem segundo alvo cai no modo
                // configurado (brilho), igual ao caminho N=6.
                match blend_mode {
                    2 => brightness(top.color(), evy, true),
                    3 => brightness(top.color(), evy, false),
                    _ => top.color(),
                }
            } else {
                top.color()
            };
        }
        return;
    }
    if bus.obj_list_dirty && dispcnt & 0x1000 != 0 {
        rebuild_obj_list(bus);
    }
    let win0 = dispcnt & 0x2000 != 0;
    let win1 = dispcnt & 0x4000 != 0;
    let winobj = dispcnt & 0x8000 != 0;
    let any_window = win0 || win1 || winobj;
    let win_in = [bus.io16(0x048) as u8, (bus.io16(0x048) >> 8) as u8];
    let win_out = bus.io16(0x04A) as u8;
    let win_obj_ctrl = (bus.io16(0x04A) >> 8) as u8;
    // Retângulos lidos 1x por scanline (antes: 4 leituras de IO por
    // pixel dentro do laço). A parte Y é constante na linha; sobra
    // só o teste X por pixel, com wrap igual ao hardware.
    let win_rect = |which: usize| -> (usize, usize, bool) {
        let (h, v) = if which == 0 {
            (bus.io16(0x040), bus.io16(0x044))
        } else {
            (bus.io16(0x042), bus.io16(0x046))
        };
        let (y1, y2) = ((v >> 8) as usize, (v & 0xFF) as usize);
        let in_y = if y1 <= y2 { y >= y1 && y < y2 } else { y >= y1 || y < y2 };
        ((h >> 8) as usize, (h & 0xFF) as usize, in_y)
    };
    let (win0_x1, win0_x2, win0_y) = win_rect(0);
    let (win1_x1, win1_x2, win1_y) = win_rect(1);
    let in_x = |x: usize, x1: usize, x2: usize| -> bool {
        if x1 <= x2 { x >= x1 && x < x2 } else { x >= x1 || x < x2 }
    };
    let bldalpha = bus.io16(0x052);
    let bldy = bus.io16(0x054) & 0x1F;
    let blend_mode = (bldcnt >> 6) & 3;
    let eva = (bldalpha & 0x1F).min(16) as u32;
    let evb = ((bldalpha >> 8) & 0x1F).min(16) as u32;
    let evy = bldy.min(16) as u32;
    let ctrl_of = |x: usize, obj_mask: bool| -> u8 {
        if !any_window {
            0x3F
        } else if win0 && win0_y && in_x(x, win0_x1, win0_x2) {
            win_in[0]
        } else if win1 && win1_y && in_x(x, win1_x1, win1_x2) {
            win_in[1]
        } else if winobj && obj_mask {
            win_obj_ctrl
        } else {
            win_out
        }
    };
    // Sem WINOBJ ativo o controle de cada pixel é conhecido antes de
    // compor: filtra na composição e guarda só topo+segundo visíveis
    // (N=2). Com OBJ de janela, a máscara só existe depois de
    // renderizar os OBJ — aí vale o caminho completo N=6 abaixo,
    // uma vaga por camada (guardar só o topo descartava camadas que
    // a janela revelaria, ex. caixa de diálogo do Harry Potter).
    if !winobj || !bus.obj_has_window {
        // ctrl é constante por intervalos (WIN0 > WIN1 > fora; sem
        // WINOBJ ativo a máscara é falsa): preenche faixas em vez de
        // avaliar ctrl_of por pixel. Mesma semântica de in_x, com
        // wrap quando x1 > x2 e clamp nas bordas da tela.
        let mut ctrl = [win_out; WIDTH];
        let mut fill_range = |x1: usize, x2: usize, value: u8| {
            if x1 <= x2 {
                let (s, e) = (x1.min(WIDTH), x2.min(WIDTH));
                if s < e {
                    ctrl[s..e].fill(value);
                }
            } else {
                let s = x1.min(WIDTH);
                ctrl[s..].fill(value);
                let e = x2.min(WIDTH);
                ctrl[..e].fill(value);
            }
        };
        if win1 && win1_y {
            fill_range(win1_x1, win1_x2, win_in[1]);
        }
        if win0 && win0_y {
            fill_range(win0_x1, win0_x2, win_in[0]);
        }
        let mut layers = [[Pixel::new(backdrop, 4, 5, false),
                            Pixel::new(backdrop, 5, 5, false)]; WIDTH];
        compose_layers(bus, y, dispcnt, mode, &mut layers, &mut [false; WIDTH], Some(&ctrl));
        for (x, pixel) in layers.iter().enumerate() {
            let (top, second) = (pixel[0], pixel[1]);
            let blend_enabled = ctrl[x] & 0x20 != 0;
            let top_is_target1 = bldcnt & (1 << top.layer()) != 0;
            let second_is_target2 = bldcnt & (0x100 << second.layer()) != 0;
            row[x] = if blend_enabled && top.semi_transparent() && second_is_target2 {
                blend_colors(top.color(), second.color(), eva, evb)
            } else if !blend_enabled || !top_is_target1 {
                top.color()
            } else {
                match blend_mode {
                    1 => if second_is_target2 {
                        blend_colors(top.color(), second.color(), eva, evb)
                    } else {
                        top.color()
                    },
                    2 => brightness(top.color(), evy, true),
                    3 => brightness(top.color(), evy, false),
                    _ => top.color(),
                }
            };
        }
        return;
    }
    let mut layers = [[Pixel::new(backdrop, 4, 5, false); 6]; WIDTH];
    let mut obj_window_mask = [false; WIDTH];
    compose_layers(bus, y, dispcnt, mode, &mut layers, &mut obj_window_mask, None);

    for x in 0..WIDTH {
        let ctrl_bits: u8 = ctrl_of(x, obj_window_mask[x]);
        // Topo e segundo visíveis conforme a janela: as
        // vagas são fixas por camada (0-3 BG, 4 OBJ, 5 backdrop),
        // então a seleção varre as 6 pela chave de prioridade —
        // chaves são únicas entre camadas, sem empate. Esconder as
        // da frente revela a próxima (diálogo) e preserva o segundo
        // alvo do blending.
        let mut top = Pixel::new(backdrop, 5, 5, false);
        let mut second = top;
        for p in layers[x] {
            if p.layer() != 5 && ctrl_bits & (1 << p.layer()) == 0 {
                continue;
            }
            if p.in_front_of(top) {
                second = top;
                top = p;
            } else if p.in_front_of(second) {
                second = p;
            }
        }
        let blend_enabled = ctrl_bits & 0x20 != 0;
        let top_is_target1 = bldcnt & (1 << top.layer()) != 0;
        let second_is_target2 = bldcnt & (0x100 << second.layer()) != 0;
        let color = if blend_enabled && top.semi_transparent() && second_is_target2 {
            blend_colors(top.color(), second.color(), eva, evb)
        } else if !blend_enabled || !top_is_target1 {
            top.color()
        } else {
            match blend_mode {
                1 => {
                    if second_is_target2 {
                        blend_colors(top.color(), second.color(), eva, evb)
                    } else {
                        top.color()
                    }
                }
                2 => brightness(top.color(), evy, true),
                3 => brightness(top.color(), evy, false),
                _ => top.color(),
            }
        };
        row[x] = color;
    }
}

// N=1 evita inicializar/copiar as camadas ocultas. N=6 guarda uma
// vaga por camada pro compositor de janelas e transparência. Os dois
// usam a mesma regra de prioridade.
pub(super) fn compose_layers<const N: usize>(bus: &mut Bus, y: usize, dispcnt: u16, mode: u16,
    layers: &mut [[Pixel; N]; WIDTH], obj_window_mask: &mut [bool; WIDTH],
    ctrl_filter: Option<&[u8; WIDTH]>) {
    let mosaic = bus.io16(0x04C);
    let bg_mosaic_h = (mosaic & 0xF) as usize + 1;
    let bg_mosaic_v = ((mosaic >> 4) & 0xF) as usize + 1;
    let obj_mosaic_h = ((mosaic >> 8) & 0xF) as usize + 1;
    let obj_mosaic_v = ((mosaic >> 12) & 0xF) as usize + 1;

    // OBJ x OBJ: manda o índice de OAM (renderizamos nessa ordem),
    // não o bit de prioridade (esse é OBJ x BG). O primeiro pixel
    // opaco de OBJ é o "top-most OBJ" do hardware; um OBJ posterior
    // com prioridade menor NÃO pode substituí-lo — era a sombra
    // semitransparente (OAM depois, prioridade 0) pintando por cima
    // do personagem (OAM antes, prioridade maior) no Harry Potter.
    let mut obj_seen = [false; WIDTH];
    let mut put_pixel = |layers: &mut [[Pixel; N]; WIDTH], x: usize, p: Pixel| {
        if p.layer() == 4 {
            if obj_seen[x] { return; }
            obj_seen[x] = true;
        }
        // Janela conhecida antes de compor (sem WINOBJ ativo): camada
        // escondida nem entra — topo/segundo já nascem visíveis e o
        // caminho N=6 vira N=2 (Hobbit). Backdrop sempre passa.
        if let Some(ctrl) = ctrl_filter {
            if p.layer() != 5 && ctrl[x] & (1 << p.layer()) == 0 { return; }
        }
        if N == 1 {
            if p.in_front_of(layers[x][0]) { layers[x][0] = p; }
            return;
        }
        if N == 2 {
            // Topo + segundo de camadas distintas (alpha/semi sem
            // janela). Mesma camada disputa a própria vaga; empate
            // fica com o primeiro (menor índice de OAM no OBJ).
            let slots = &mut layers[x];
            if p.layer() == slots[0].layer() {
                if p.in_front_of(slots[0]) { slots[0] = p; }
            } else if p.in_front_of(slots[0]) {
                slots[1] = slots[0];
                slots[0] = p;
            } else if p.layer() == slots[1].layer() {
                if p.in_front_of(slots[1]) { slots[1] = p; }
            } else if p.in_front_of(slots[1]) {
                slots[1] = p;
            }
            return;
        }
        // Vaga fixa por camada (índice = layer): escrita O(1), sem
        // busca nem deslocamento por pixel — o caminho ordenado
        // custava ~4x a PPU densa comum e pesava nas intros com
        // janela/blending. OBJ é uma camada só: vários sprites
        // sobrepostos disputam a vaga 4 (vale o da frente; empate
        // fica com o primeiro, menor índice de OAM), sem empurrar
        // BGs pra fora. A ordenação acontece na seleção final.
        let slot = &mut layers[x][p.layer() as usize];
        if slot.layer() == p.layer() && !p.in_front_of(*slot) { return; }
        *slot = p;
    };

    // Subtempos inclusivos da PPU, sem descontar do cronômetro da linha.
    let bg_start = bus.profile.enabled.then(std::time::Instant::now);
    for bg in 0..4usize {
        if dispcnt & (0x0100 << bg) == 0 {
            continue;
        }
        let active = match mode {
            0 => true,
            1 => bg < 3,
            2 => bg >= 2,
            3..=5 => bg == 2,
            _ => false,
        };
        if !active {
            continue;
        }
        render_bg_scanline(
            bus, bg, mode, dispcnt, y, bg_mosaic_h, bg_mosaic_v,
            layers, &mut put_pixel,
        );
    }

    if let Some(t) = bg_start {
        bus.profile.bg_ns += t.elapsed().as_nanos() as u64;
    }
    // OBJ
    if dispcnt & 0x1000 != 0 {
        let start = bus.profile.enabled.then(std::time::Instant::now);
        render_obj_scanline(
            bus,
            y,
            dispcnt,
            obj_mosaic_h,
            obj_mosaic_v,
            layers,
            obj_window_mask,
            &mut put_pixel,
        );
        if let Some(t) = start {
            bus.profile.obj_ns += t.elapsed().as_nanos() as u64;
        }
    }

}

/// Renderiza um BG na scanline com parâmetros lidos uma vez e cache
/// de tile (antes: bg_pixel relia DISPCNT/ctrl/scroll e fazia
/// divisões/módulos por pixel — caro no Cortex-A35).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_bg_scanline<const N: usize>(
    bus: &mut Bus,
    bg: usize,
    mode: u16,
    dispcnt: u16,
    y: usize,
    mosaic_h: usize,
    mosaic_v: usize,
    layers: &mut [[Pixel; N]; WIDTH],
    put_pixel: &mut impl FnMut(&mut [[Pixel; N]; WIDTH], usize, Pixel),
) {
    let ctrl = bus.io16(0x008 + bg * 2);
    let priority = (ctrl & 3) as u8;
    let use_mosaic = ctrl & 0x40 != 0;
    let sample_y = if use_mosaic { y - (y % mosaic_v) } else { y };
    let pixel_base = Pixel::base(priority, bg as u8, false);
    let mut put = |layers: &mut [[Pixel; N]; WIDTH], x: usize, color: u32| {
        put_pixel(layers, x, Pixel::from_base(pixel_base, color));
    };
    match mode {
        3 => {
            // Bitmap 240x160 RGB555 direto
            let base = sample_y * WIDTH * 2;
            for x in 0..WIDTH {
                let sx = if use_mosaic { x - (x % mosaic_h) } else { x };
                let off = base + sx * 2;
                let v = u16::from_le_bytes([bus.vram[off], bus.vram[off + 1]]) as u32;
                put(layers, x, rgb555(v));
            }
        }
        4 => {
            let frame = if dispcnt & 0x0010 != 0 { 0xA000 } else { 0 };
            let base = frame + sample_y * WIDTH;
            for x in 0..WIDTH {
                let sx = if use_mosaic { x - (x % mosaic_h) } else { x };
                let idx = bus.vram[base + sx] as usize;
                if idx != 0 {
                    put(layers, x, pal(bus, idx));
                }
            }
        }
        5 => {
            if sample_y >= 128 {
                return;
            }
            let frame = if dispcnt & 0x0010 != 0 { 0xA000 } else { 0 };
            let base = frame + sample_y * 160 * 2;
            for x in 0..160usize {
                let sx = if use_mosaic { x - (x % mosaic_h) } else { x };
                if sx >= 160 {
                    continue;
                }
                let off = base + sx * 2;
                let v = u16::from_le_bytes([bus.vram[off], bus.vram[off + 1]]) as u32;
                put(layers, x, rgb555(v));
            }
        }
        _ => {
            let affine = (mode == 1 && bg == 2) || mode == 2;
            if affine {
                render_affine_scanline(bus, bg, ctrl, y, use_mosaic, mosaic_h, &mut put, layers);
            } else {
                render_text_scanline(
                    bus, bg, ctrl, sample_y, use_mosaic, mosaic_h, &mut put, layers,
                );
            }
        }
    }
}

#[inline]
pub(super) fn rgb555(v: u32) -> u32 {
    // *255/31 exato via (c*527+23)>>6, sem divisão
    let conv = |c: u32| (c * 527 + 23) >> 6;
    (conv(v & 0x1F) << 16) | (conv((v >> 5) & 0x1F) << 8) | conv((v >> 10) & 0x1F)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_text_scanline<const N: usize>(
    bus: &Bus,
    bg: usize,
    ctrl: u16,
    sample_y: usize,
    use_mosaic: bool,
    mosaic_h: usize,
    put: &mut impl FnMut(&mut [[Pixel; N]; WIDTH], usize, u32),
    layers: &mut [[Pixel; N]; WIDTH],
) {
    let char_base = ((ctrl >> 2) & 3) as usize * 0x4000;
    let color256 = ctrl & 0x80 != 0;
    let screen_base = ((ctrl >> 8) & 0x1F) as usize * 0x800;
    let size = (ctrl >> 14) & 3;
    let (w, h) = match size {
        0 => (256usize, 256usize),
        1 => (512, 256),
        2 => (256, 512),
        _ => (512, 512),
    };
    let scroll_x = (bus.io16(0x010 + bg * 4) & 0x1FF) as usize;
    let scroll_y = (bus.io16(0x012 + bg * 4) & 0x1FF) as usize;
    let py = (sample_y + scroll_y) & (h - 1);
    let screen_row = screen_base + ((py >> 8) * (w >> 8)) * 0x800 + ((py & 0xFF) >> 3) * 64;
    let ty = py & 7;
    // Uma entrada de mapa por trecho de tile. No mosaico, cada grupo
    // horizontal repete a amostra inicial, mesmo atravessando outro tile.
    let mut x = 0;
    while x < WIDTH {
        let px = (scroll_x + x) & (w - 1);
        let len = if use_mosaic { mosaic_h } else { 8 - (px & 7) }.min(WIDTH - x);
        let entry_off = screen_row + ((px & 0xff) >> 3) * 2 + (px >> 8) * 0x800;
        let entry = read_u16_at(&*bus.vram, entry_off);
        let tile = (entry & 0x3ff) as usize;
        let row = if entry & 0x0800 != 0 { 7 - ty } else { ty };
        let flip = if entry & 0x0400 != 0 { 7 } else { 0 };
        let palette = (entry >> 12) as usize * 16;
        let off = char_base + (tile * 8 + row) * if color256 { 8 } else { 4 };
        // 0.18.4: sem mosaico o trecho é contíguo no tile; cor e
        // flip decididos 1x por trecho, não por pixel.
        if !use_mosaic && color256 {
            let row_slice = &bus.vram[off..off + 8];
            let row_bits = u64::from_le_bytes(row_slice.try_into().unwrap());
            if row_bits != 0 {
                if len == 8 && flip == 0 {
                    for (i, &b) in row_slice.iter().enumerate() {
                        if b != 0 { put(layers, x + i, pal(bus, b as usize)); }
                    }
                } else {
                    let start = px & 7;
                    for i in 0..len {
                        let idx = row_slice[(start + i) ^ flip] as usize;
                        if idx != 0 { put(layers, x + i, pal(bus, idx)); }
                    }
                }
            }
        } else if !use_mosaic {
            let row_bits = u32::from_le_bytes(bus.vram[off..off + 4].try_into().unwrap());
            if row_bits != 0 {
                if len == 8 && flip == 0 {
                    let mut bits = row_bits;
                    for i in 0..8 {
                        let nib = (bits & 15) as usize;
                        if nib != 0 {
                            put(layers, x + i, pal(bus, palette + nib));
                        }
                        bits >>= 4;
                    }
                } else {
                    let start = px & 7;
                    for i in 0..len {
                        let tx = (start + i) ^ flip;
                        let nib = ((row_bits >> (tx * 4)) & 15) as usize;
                        if nib != 0 {
                            put(layers, x + i, pal(bus, palette + nib));
                        }
                    }
                }
            }
        } else {
            // Mosaico: a amostra é a mesma no bloco inteiro (tx não
            // depende de i) — índice e cor calculados 1x por bloco,
            // não por pixel.
            let tx = (px & 7) ^ flip;
            let idx = if color256 {
                bus.vram[off + tx] as usize
            } else {
                let byte = bus.vram[off + tx / 2];
                let nib = (byte >> ((tx & 1) * 4)) & 15;
                if nib == 0 { 0 } else { palette + nib as usize }
            };
            if idx != 0 {
                let color = pal(bus, idx);
                for i in 0..len {
                    put(layers, x + i, color);
                }
            }
        }
        x += len;
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_affine_scanline<const N: usize>(
    bus: &Bus,
    bg: usize,
    ctrl: u16,
    y: usize,
    use_mosaic: bool,
    mosaic_h: usize,
    put: &mut impl FnMut(&mut [[Pixel; N]; WIDTH], usize, u32),
    layers: &mut [[Pixel; N]; WIDTH],
) {
    let _ = y;
    let char_base = ((ctrl >> 2) & 3) as usize * 0x4000;
    let screen_base = ((ctrl >> 8) & 0x1F) as usize * 0x800;
    let wrap = ctrl & 0x2000 != 0;
    let size_tiles = [16usize, 32, 64, 128][((ctrl >> 14) & 3) as usize];
    let size_px = (size_tiles * 8) as i32;
    let base = if bg == 2 { 0x020 } else { 0x030 };
    let pa = bus.io16(base) as i16 as i32;
    let pb = bus.io16(base + 2) as i16 as i32;
    // referência interna avança por linha (atualizada no fim da scanline)
    let mut fx = bus.bg_ref[bg - 2][0];
    let mut fy = bus.bg_ref[bg - 2][1];
    let mut cached_tile = usize::MAX;
    // Tile cacheado como fatia de 64 bytes: índice por pixel
    // ((py&7)*8 + (px&7) <= 63) dispensa bounds check.
    let mut tile_bytes: &[u8; 64] = &[0; 64];
    for x in 0..WIDTH {
        // mosaic afim: amostra a coluna do bloco (aproximação igual à
        // anterior, que amostava sample_x na fórmula)
        let (px, py) = if use_mosaic {
            let sx = (x - (x % mosaic_h)) as i32;
            ((bus.bg_ref[bg - 2][0] + pa * sx) >> 8, (bus.bg_ref[bg - 2][1] + pb * sx) >> 8)
        } else {
            let p = (fx >> 8, fy >> 8);
            fx += pa;
            fy += pb;
            p
        };
        let (px, py) = if wrap {
            (px & (size_px - 1), py & (size_px - 1))
        } else {
            if px < 0 || py < 0 || px >= size_px || py >= size_px {
                continue;
            }
            (px, py)
        };
        let tile_idx = (py as usize / 8) * size_tiles + (px as usize / 8);
        if tile_idx != cached_tile {
            cached_tile = tile_idx;
            let tile = bus.vram[screen_base + tile_idx] as usize;
            // char_base <= 0xC000 e tile*64 <= 0x3FC0: sempre dentro
            // dos 96K de VRAM.
            let tile_off = char_base + tile * 64;
            tile_bytes = bus.vram[tile_off..tile_off + 64].try_into().unwrap();
        }
        let idx = tile_bytes[(py as usize & 7) * 8 + (px as usize & 7)] as usize;
        if idx != 0 {
            put(layers, x, pal(bus, idx));
        }
    }
}

pub(super) fn obj_size(shape: u16, size: u16) -> (usize, usize) {
    match (shape, size) {
        (0, 0) => (8, 8),
        (0, 1) => (16, 16),
        (0, 2) => (32, 32),
        (0, _) => (64, 64),
        (1, 0) => (16, 8),
        (1, 1) => (32, 8),
        (1, 2) => (32, 16),
        (1, _) => (64, 32),
        (2, 0) => (8, 16),
        (2, 1) => (8, 32),
        (2, 2) => (16, 32),
        _ => (32, 64),
    }
}

/// Reparseia os 128 OBJ uma vez por mudança de OAM.
/// Desabilitados e modo proibido ficam fora; a ordem de OAM (que
/// decide orçamento e empate) é preservada.
pub(super) fn rebuild_obj_list(bus: &mut Bus) {
    bus.obj_list.clear();
    for line in &mut bus.obj_lines { line.clear(); }
    bus.obj_mosaic_idx.clear();
    for i in 0..128usize {
        let off = i * 8;
        let attr0 = read_u16_at(&*bus.oam, off);
        let attr1 = read_u16_at(&*bus.oam, off + 2);
        let attr2 = read_u16_at(&*bus.oam, off + 4);
        let affine = attr0 & 0x0100 != 0;
        let double_size = attr0 & 0x0200 != 0;
        if !affine && double_size {
            continue;
        }
        let mode = (attr0 >> 10) & 3;
        if mode == 3 {
            continue;
        }
        let (w, h) = obj_size((attr0 >> 14) & 3, (attr1 >> 14) & 3);
        let (bw, bh) = if affine && double_size { (w * 2, h * 2) } else { (w, h) };
        let mut y = (attr0 & 0xFF) as i32;
        if y >= 160 { y -= 256; }
        let mut x = (attr1 & 0x1FF) as i32;
        if x >= 240 { x -= 512; }
        bus.obj_list.push(ObjEntry {
            x,
            y,
            w,
            h,
            bw,
            bh,
            affine,
            mosaic: attr0 & 0x1000 != 0,
            color256: attr0 & 0x2000 != 0,
            mode,
            priority: ((attr2 >> 10) & 3) as u8,
            palette: (attr2 >> 12) as usize,
            tile_base: (attr2 & 0x3FF) as usize,
            flip_x: attr1 & 0x1000 != 0,
            flip_y: attr1 & 0x2000 != 0,
            group: ((attr1 >> 9) & 0x1F) as usize,
        });
        let idx = (bus.obj_list.len() - 1) as u16;
        let e = bus.obj_list[idx as usize];
        if e.mosaic {
            bus.obj_mosaic_idx.push(idx);
        } else {
            let y0 = e.y.max(0) as usize;
            let y1 = (e.y + e.bh as i32).clamp(0, HEIGHT as i32) as usize;
            for line in &mut bus.obj_lines[y0..y1] {
                line.push(idx);
            }
        }
    }
    bus.obj_has_semi = bus.obj_list.iter().any(|e| e.mode == 1);
    bus.obj_has_window = bus.obj_list.iter().any(|e| e.mode == 2);
    bus.obj_list_dirty = false;
}

pub(super) fn render_obj_scanline<const N: usize>(
    bus: &mut Bus,
    y: usize,
    dispcnt: u16,
    mosaic_h: usize,
    mosaic_v: usize,
    layers: &mut [[Pixel; N]; WIDTH],
    obj_window_mask: &mut [bool; WIDTH],
    put_pixel: &mut impl FnMut(&mut [[Pixel; N]; WIDTH], usize, Pixel),
) {
    if bus.obj_list_dirty {
        rebuild_obj_list(bus);
    }
    let one_dim = dispcnt & 0x0040 != 0;
    let mode = dispcnt & 7;
    let obj_base = if mode >= 3 { 0x1_4000 } else { 0x1_0000 };
    // Limite de OBJ por scanline: ~1210 ciclos de avaliação
    // por linha (954 no HBlank forçado); coluna custa 1, afim custa 2.
    let mut obj_budget: i32 = if dispcnt & 0x0020 != 0 { 954 } else { 1210 };
    // OAM já foi decodificada e agrupada por linha: só os
    // OBJ desta scanline + os com mosaico, mesclados na ordem de OAM
    // (orçamento e empate idênticos à varredura completa anterior).
    let mut indices = [0u16; 128];
    let mut n_idx = 0usize;
    {
        let line = &bus.obj_lines[y];
        let mosaic = &bus.obj_mosaic_idx;
        let (mut li, mut mi) = (0usize, 0usize);
        while li < line.len() || mi < mosaic.len() {
            let idx = if mi >= mosaic.len() || (li < line.len() && line[li] < mosaic[mi]) {
                let v = line[li]; li += 1; v
            } else {
                let v = mosaic[mi]; mi += 1; v
            };
            indices[n_idx] = idx;
            n_idx += 1;
        }
    }
    for &idx in &indices[..n_idx] {
        let e = &bus.obj_list[idx as usize];
        let sample_y = if e.mosaic { y - (y % mosaic_v) } else { y } as i32;
        if sample_y < e.y || sample_y >= e.y + e.bh as i32 {
            continue;
        }
        obj_budget -= e.bw as i32 * if e.affine { 2 } else { 1 };
        if obj_budget < 0 {
            break;
        }
        // Recorte horizontal uma vez, não por pixel.
        let sx_start = (-e.x).max(0) as usize;
        let sx_end = e.bw.min((WIDTH as i32 - e.x).max(0) as usize);
        if sx_start >= sx_end {
            continue;
        }
        if !e.affine && !e.mosaic && !e.flip_x && e.mode != 2 {
            // 0.18.4: sprite comum (sem mosaico/flip/janela) por trecho
            // de tile, sem branch de mosaico/flip/cor por pixel e sem
            // bounds check repetido: a linha do tile é validada 1x.
            let mut ty = (sample_y - e.y) as usize;
            if e.flip_y { ty = e.h - 1 - ty; }
            let tile_y = ty >> 3;
            let row_in_tile = ty & 7;
            let pixel_base = Pixel::base(e.priority, 4, e.mode == 1);
            let pal_base = 256 + e.palette * 16;
            let mut sx = sx_start;
            while sx < sx_end {
                let tile_x = sx >> 3;
                let seg_end = sx_end.min((tile_x + 1) << 3);
                let tile = if one_dim {
                    if e.color256 { e.tile_base + (tile_y * (e.w >> 3) + tile_x) * 2 }
                    else { e.tile_base + tile_y * (e.w >> 3) + tile_x }
                } else if e.color256 {
                    (e.tile_base & !1) + tile_y * 32 + tile_x * 2
                } else { e.tile_base + tile_y * 32 + tile_x };
                let tile_off = obj_base + tile * 32;
                if e.color256 {
                    let row_off = tile_off + row_in_tile * 8;
                    if row_off + 8 <= bus.vram.len() {
                        let row: &[u8; 8] = bus.vram[row_off..row_off + 8].try_into().unwrap();
                        for sxx in sx..seg_end {
                            let v = row[sxx & 7] as usize;
                            if v != 0 {
                                put_pixel(layers, (e.x + sxx as i32) as usize,
                                    Pixel::from_base(pixel_base, pal(bus, 256 + v)));
                            }
                        }
                    }
                } else {
                    let row_off = tile_off + row_in_tile * 4;
                    if row_off + 4 <= bus.vram.len() {
                        let row: &[u8; 4] = bus.vram[row_off..row_off + 4].try_into().unwrap();
                        for sxx in sx..seg_end {
                            let byte = row[(sxx & 7) >> 1];
                            let nib = if sxx & 1 == 0 { byte & 0xF } else { byte >> 4 };
                            if nib != 0 {
                                put_pixel(layers, (e.x + sxx as i32) as usize,
                                    Pixel::from_base(pixel_base, pal(bus, pal_base + nib as usize)));
                            }
                        }
                    }
                }
                sx = seg_end;
            }
            continue;
        }
        if !e.affine {
            // Caminho comum: linha de tile fixa, sem divisão
            // por pixel; offset do tile só muda a cada 8 colunas.
            let mut ty = (sample_y - e.y) as usize;
            if e.flip_y {
                ty = e.h - 1 - ty;
            }
            let tile_y = ty >> 3;
            let row_in_tile = ty & 7;
            let pixel_base = Pixel::base(e.priority, 4, e.mode == 1);
            let mut cached_tile_x = usize::MAX;
            let mut tile_off = 0usize;
            for sx in sx_start..sx_end {
                let sample_sx = if e.mosaic { sx - (sx % mosaic_h) } else { sx };
                let tx = if e.flip_x { e.w - 1 - sample_sx } else { sample_sx };
                let tile_x = tx >> 3;
                if tile_x != cached_tile_x {
                    cached_tile_x = tile_x;
                    let tile = if one_dim {
                        if e.color256 {
                            e.tile_base + (tile_y * (e.w >> 3) + tile_x) * 2
                        } else {
                            e.tile_base + tile_y * (e.w >> 3) + tile_x
                        }
                    } else if e.color256 {
                        (e.tile_base & !1) + tile_y * 32 + tile_x * 2
                    } else {
                        e.tile_base + tile_y * 32 + tile_x
                    };
                    tile_off = obj_base + tile * 32;
                }
                let idx = if e.color256 {
                    let off = tile_off + row_in_tile * 8 + (tx & 7);
                    if off >= bus.vram.len() {
                        continue;
                    }
                    let v = bus.vram[off] as usize;
                    if v == 0 { continue; }
                    256 + v
                } else {
                    let off = tile_off + row_in_tile * 4 + ((tx & 7) >> 1);
                    if off >= bus.vram.len() {
                        continue;
                    }
                    let byte = bus.vram[off];
                    let nib = if tx & 1 == 0 { byte & 0xF } else { byte >> 4 };
                    if nib == 0 {
                        continue;
                    }
                    256 + e.palette * 16 + nib as usize
                };
                let screen_x = (e.x + sx as i32) as usize;
                if e.mode == 2 {
                    obj_window_mask[screen_x] = true;
                    continue;
                }
                put_pixel(layers, screen_x,
                    Pixel::from_base(pixel_base, pal(bus, idx) /* idx < 512: 256+byte ou 256+paleta*16+nibble */));
            }
            continue;
        }
        // Afim: matriz lida ao vivo da OAM (pode mudar sem mudar attr).
        let get = |bus: &Bus, idx: usize| -> i32 {
            let o = e.group * 32 + idx * 8 + 6;
            read_u16_at(&*bus.oam, o) as i16 as i32
        };
        let (pa, pb, pc, pd) = (get(bus, 0), get(bus, 1), get(bus, 2), get(bus, 3));
        let pixel_base = Pixel::base(e.priority, 4, e.mode == 1);
        let cy = sample_y - e.y - (e.bh / 2) as i32;
        for sx in sx_start..sx_end {
            let sample_sx = if e.mosaic { sx - (sx % mosaic_h) } else { sx };
            let cx = sample_sx as i32 - (e.bw / 2) as i32;
            let tx = ((pa * cx + pb * cy) >> 8) + (e.w / 2) as i32;
            let ty = ((pc * cx + pd * cy) >> 8) + (e.h / 2) as i32;
            if tx < 0 || ty < 0 || tx >= e.w as i32 || ty >= e.h as i32 {
                continue;
            }
            let (tx, ty) = (tx as usize, ty as usize);
            let tile_x = tx >> 3;
            let tile_y = ty >> 3;
            let tile = if one_dim {
                if e.color256 {
                    e.tile_base + (tile_y * (e.w >> 3) + tile_x) * 2
                } else {
                    e.tile_base + tile_y * (e.w >> 3) + tile_x
                }
            } else if e.color256 {
                (e.tile_base & !1) + tile_y * 32 + tile_x * 2
            } else {
                e.tile_base + tile_y * 32 + tile_x
            };
            let idx = if e.color256 {
                let off = obj_base + tile * 32 + (ty & 7) * 8 + (tx & 7);
                if off >= bus.vram.len() {
                    continue;
                }
                let v = bus.vram[off] as usize;
                if v == 0 { continue; }
                256 + v
            } else {
                let off = obj_base + tile * 32 + (ty & 7) * 4 + ((tx & 7) >> 1);
                if off >= bus.vram.len() {
                    continue;
                }
                let byte = bus.vram[off];
                let nib = if tx & 1 == 0 { byte & 0xF } else { byte >> 4 };
                if nib == 0 {
                    continue;
                }
                256 + e.palette * 16 + nib as usize
            };
            let screen_x = (e.x + sx as i32) as usize;
            if e.mode == 2 {
                obj_window_mask[screen_x] = true;
                continue;
            }
            put_pixel(layers, screen_x,
                Pixel::from_base(pixel_base, pal(bus, idx) /* idx < 512: 256+byte ou 256+paleta*16+nibble */));
        }
    }
}

// ============================== ÁUDIO (PSG + DirectSound) ==============================
//
// PSG fiel (v0.7.0): comportamento portado do core Kotlin corrigido
// (GbaAudioEngine.kt) e do APU GB deste projeto (src/apu.rs), mas
// orientado a ciclos de CPU do GBA (16,777216 MHz = 4x o clock do GB,
// então os períodos em ciclos são 4x os T-cycles do GB):
// - frame sequencer de 512 Hz: length 256 Hz, sweep 128 Hz, envelope 64 Hz
// - envelope (volume inicial, direção, período), length counters com
//   quirk de extra clock em passo ímpar, sweep com shadow register,
//   overflow e quirk do negate, duty 12,5/25/50/75%
// - canal wave com DAC, volume 0/25/50/75(force)/100%, dois bancos de
//   wave RAM (32 ou 64 amostras)
// - ruído com LFSR 15/7 bits e clock real pelo divisor/shift
// DirectSound FIFO/timer/DMA continua como estava.

#[cfg(test)]
mod blend_tests {
    use super::{blend_colors, brightness};

    #[test]
    fn swar_blend_and_brightness_match_scalar() {
        let mix = |ca: u32, cb: u32, eva: u32, evb: u32| ((ca * eva + cb * evb) / 16).min(255);
        for eva in 0..=16u32 {
            for evb in 0..=16u32 {
                for ca in (0..=255u32).step_by(17) {
                    for cb in (0..=255u32).step_by(15) {
                        // Canais cruzados: pega spill entre campos SWAR.
                        let a = ca | (cb << 8) | ((255 - ca) << 16);
                        let b = cb | ((255 - cb) << 8) | (ca << 16);
                        let expected = (mix((a >> 16) & 0xFF, (b >> 16) & 0xFF, eva, evb) << 16)
                            | (mix((a >> 8) & 0xFF, (b >> 8) & 0xFF, eva, evb) << 8)
                            | mix(a & 0xFF, b & 0xFF, eva, evb);
                        assert_eq!(blend_colors(a, b, eva, evb), expected);
                    }
                }
            }
        }
        for evy in 0..=16u32 {
            for brighten in [true, false] {
                for c in 0..=255u32 {
                    let color = (c << 16) | ((255 - c) << 8) | c;
                    let adj = |v: u32| {
                        if brighten { v + (255 - v) * evy / 16 } else { v - v * evy / 16 }
                    };
                    let expected = (adj(c) << 16) | (adj(255 - c) << 8) | adj(c);
                    assert_eq!(brightness(color, evy, brighten), expected);
                }
            }
        }
    }
}
