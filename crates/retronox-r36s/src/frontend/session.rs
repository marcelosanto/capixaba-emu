//! Sessão navegador <-> jogo e loop principal (extraído na 0.19.5).
use super::*;

#[cfg(test)]
pub(super) fn audio_ready(bytes: u32) -> bool {
    bytes >= 2 * 1024 * 4 // dois buffers estéreo i16, cerca de 46 ms
}

/// Reserva inicial conforme a latência alvo (task 66): enche até
/// o alvo (mínimo um buffer SDL, máximo ~150 ms) antes de tocar.
pub(super) fn audio_ready_alvo(bytes: u32, alvo_ms: u16) -> bool {
    let alvo_bytes = (alvo_ms as u32 * 176_400 / 1000).clamp(4096, 26_460);
    bytes >= alvo_bytes
}

pub(super) fn frame_deadline(previous: Instant, period: Duration, now: Instant) -> Instant {
    let deadline = previous + period;
    if now.saturating_duration_since(deadline) > Duration::from_millis(50) {
        now
    } else {
        deadline
    }
}

// Não sacrificar uma imagem por um pico isolado. Só permitir o segundo
// salto quando o atraso já exceder um quadro inteiro.
pub(super) fn auto_skip(lag: Duration, work: Duration, period: Duration, streak: u32) -> bool {
    match streak {
        0 => lag >= period / 2 || (lag >= period / 6 && work > period),
        1 => lag >= period,
        _ => false,
    }
}

/// Decide se um passo emulado pula a renderização da PPU.
///
/// Com o frameskip de velocidade ligado e mais de um passo por
/// apresentação (2×/4×), só o último passo desenha: renderiza
/// 1 a cada 2/4 quadros emulados e o quadro apresentado é sempre
/// o mais recente, sem o frameskip manual pular também esse.
/// Desligado, todos os passos intermediários desenham e o manual
/// volta a decidir o último. Em 1×/0,5× (`steps <= 1`) nada muda.
/// Áudio, timers, DMA, IRQ e estado rodam em todos os passos —
/// `run_frame_skip_render` só suprime o desenho da PPU.
pub(super) fn skip_render_for_step(
    step_i: u32,
    steps: u32,
    speed_frameskip: bool,
    manual_skip_last: bool,
) -> bool {
    let last = step_i + 1 >= steps;
    if steps > 1 && speed_frameskip {
        !last
    } else {
        last && manual_skip_last
    }
}


// ---------- Sessão: navegador <-> jogo (task 68) ----------

pub(super) enum Outcome {
    Quit,
    Browser,
}

/// Carrega ROM (solto/zip/7z) e detecta o sistema, igual à CLI.
pub(super) fn load_game(path: &Path) -> Result<(Arc<[u8]>, Kind), String> {
    let loaded = capixaba_frontend::archive::load(path)?;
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

pub(super) fn library_path(opts: &PlayOptions) -> PathBuf {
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
pub(super) fn truncate_notice(msg: &str) -> String {
    let mut out: String = msg.chars().take(64).collect();
    if msg.chars().count() > 64 {
        out.push('…');
    }
    out
}

pub(super) fn session(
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
        let mut app = app;
        // Controle já conectado ao abrir: nome/GUID pro menu e,
        // no Android, touch nasce oculto (task 67).
        app.set_pad_connected(sdl.pad_connected(), &sdl.pad_name.clone(), &sdl.pad_guid.clone());
        sdl.resize_game(app.sys.width(), app.sys.height());
        sdl.clear_audio();
        match run_game(app, &mut sdl, &opts)? {
            Outcome::Quit => return Ok(()),
            Outcome::Browser => continue,
        }
    }
}

// ---------- Biblioteca em grade (design mobile 0.20.0a) ----------
// Estilo GBA Forge: cards com capa em grade ocupando a tela
// (retrato usa a altura lógica inteira, sem vazio embaixo),
// continuar último jogo, favoritos com estrela no card, busca
// em pílula e tema escuro turquesa. Capas decodificadas uma
// vez, reduzidas a miniatura e cacheadas (LRU); o canvas só
// redesenha quando a assinatura muda — nada aloca por quadro
// no caminho parado.

pub(super) const GRID_COLS: usize = 4;
pub(super) const CARD_W: i32 = 146;
pub(super) const CARD_H: i32 = 156;
pub(super) const CARD_GAP: i32 = 10;
pub(super) const GRID_X: i32 = 13;
pub(super) const GRID_Y: i32 = 152;

pub(super) fn card_h_for(canvas_h: i32) -> i32 {
    // Paisagem/R36S (480): card compacto pra 2 linhas de grade;
    // retrato alto: card grande estilo GBA Forge.
    if canvas_h <= 520 { 132 } else { CARD_H }
}
pub(super) fn grid_rows(canvas_h: i32) -> usize {
    (((canvas_h - GRID_Y - if canvas_h > 700 { 108 } else { 36 }) / (card_h_for(canvas_h) + CARD_GAP)).max(1)) as usize
}
pub(super) fn grid_visible(canvas_h: i32) -> usize {
    GRID_COLS * grid_rows(canvas_h)
}
pub(super) fn grid_start(selected: usize, visible: usize) -> usize {
    selected.checked_div(visible).map_or(0, |p| p * visible)
}
pub(super) fn card_rect(slot: usize, canvas_h: i32) -> (i32, i32) {
    let col = (slot % GRID_COLS) as i32;
    let row = (slot / GRID_COLS) as i32;
    (GRID_X + col * (CARD_W + CARD_GAP),
     GRID_Y + row * (card_h_for(canvas_h) + CARD_GAP))
}

/// Cache de miniaturas de capa: decodifica 1x, reduz pra
/// no máximo 144x104 e guarda até 48 (LRU simples).
pub(super) struct CoverCache {
    map: std::collections::HashMap<PathBuf, Option<browser::Cover>>,
    order: std::collections::VecDeque<PathBuf>,
    pub(super) version: u64,
}
impl CoverCache {
    pub(super) fn new() -> Self {
        Self { map: Default::default(), order: Default::default(), version: 0 }
    }
    pub(super) fn invalidate(&mut self, rom: &Path) {
        if self.map.remove(rom).is_some() {
            self.version += 1;
        }
    }
    pub(super) fn get(&mut self, rom: &Path, cache_dir: &Path) -> Option<&browser::Cover> {
        if !self.map.contains_key(rom) {
            let decoded = browser::cover_path(rom)
                .or_else(|| covers::cached_path(cache_dir, rom))
                .and_then(|p| browser::decode_cover(&p))
                .map(|(w, h, px)| thumb_cover(w, h, &px, 144, 104));
            self.map.insert(rom.to_path_buf(), decoded);
            self.order.push_back(rom.to_path_buf());
            while self.order.len() > 48 {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
            self.version += 1;
        }
        self.map.get(rom).and_then(|c| c.as_ref())
    }
}

/// Reduz capa pra miniatura (amostragem simples, 1x no cache).
pub(super) fn thumb_cover(w: usize, h: usize, px: &[u32], max_w: usize, max_h: usize) -> browser::Cover {
    if w <= max_w && h <= max_h {
        return (w, h, px.to_vec());
    }
    let scale = (max_w as f32 / w as f32).min(max_h as f32 / h as f32);
    let (tw, th) = (((w as f32 * scale) as usize).max(1), ((h as f32 * scale) as usize).max(1));
    let mut out = Vec::with_capacity(tw * th);
    for y in 0..th {
        let sy = (y * h / th).min(h - 1);
        for x in 0..tw {
            let sx = (x * w / tw).min(w - 1);
            out.push(px[sy * w + sx]);
        }
    }
    (tw, th, out)
}

/// Assinatura do estado visível da biblioteca: redesenha só
/// quando muda (seleção/modo/busca/capas/mensagem/altura).
pub(super) fn browser_signature(
    browser: &Browser,
    canvas_h: i32,
    cover_version: u64,
    downloading: bool,
) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |v: u64| { h ^= v; h = h.wrapping_mul(0x0000_0100_0000_01b3); };
    mix(browser.mode as u64);
    mix(browser.selected as u64);
    mix(browser.entries.len() as u64);
    mix(canvas_h as u64);
    mix(cover_version);
    mix(downloading as u64);
    mix(browser.library.favorites.len() as u64);
    mix(browser.library.recents.len() as u64);
    for text in [&browser.query, &browser.message] {
        for b in text.bytes() { mix(u64::from(b)); }
        mix(0xff);
    }
    if let Some(dir) = &browser.dir {
        for b in dir.to_string_lossy().bytes() { mix(u64::from(b)); }
    }
    if let Some(first) = browser.entries.first() {
        for b in first.name.bytes() { mix(u64::from(b)); }
    }
    if let Some(last) = browser.entries.last() {
        for b in last.name.bytes() { mix(u64::from(b)); }
    }
    h
}

/// Toque/clique na biblioteca em grade (coordenada do canvas
/// 640xH): Voltar, continuar, abas, busca limpa, estrela
/// favorita, card seleciona e toque de novo abre.
pub(super) fn browser_tap(
    browser: &mut Browser,
    x: i32,
    y: i32,
    canvas_h: i32,
) -> (Option<PathBuf>, bool) {
    if (13..125).contains(&x) && (8..58).contains(&y) {
        return (None, !browser.back());
    }
    // Continuar último jogo.
    if (13..627).contains(&x) && (60..114).contains(&y) {
        if let Some(last) = browser.library.recents.first().filter(|p| p.exists()) {
            return (Some(last.clone()), false);
        }
    }
    // Abas.
    if (114..152).contains(&y) {
        let tabs = [(13, 110), (131, 132), (271, 142)];
        let modes = [BrowserMode::Pastas, BrowserMode::Recentes, BrowserMode::Favoritos];
        for (i, (tx, tw)) in tabs.iter().enumerate() {
            if x >= *tx && x < tx + tw {
                browser.set_mode(modes[i]);
                return (None, false);
            }
        }
        // Pílula de busca: toque limpa a busca.
        if (421..627).contains(&x) && !browser.query.is_empty() {
            browser.query.clear();
            browser.selected = 0;
            browser.refresh();
            return (None, false);
        }
    }
    // Grade de cards.
    let visible = grid_visible(canvas_h);
    let start = grid_start(browser.selected, visible);
    for slot in 0..visible {
        let idx = start + slot;
        if idx >= browser.entries.len() { break; }
        let (cx, cy) = card_rect(slot, canvas_h);
        if x >= cx && x < cx + CARD_W && y >= cy && y < cy + card_h_for(canvas_h) {
            // Estrela no canto do card favorita sem abrir.
            if x >= cx + CARD_W - 40 && y < cy + 40 && !browser.entries[idx].is_dir {
                browser.selected = idx;
                browser.toggle_favorite_selected();
                return (None, false);
            }
            if idx == browser.selected {
                return (browser.activate(), false);
            }
            browser.selected = idx;
            return (None, false);
        }
    }
    (None, false)
}

/// Loop do navegador: desenha no canvas 640x480 e apresenta pela
/// textura de overlay. Devolve a ROM escolhida ou None (sair).
pub(super) fn run_browser(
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
    let mut cover_cache = CoverCache::new();
    let mut last_sig: Option<u64> = None;
    // Capas sempre automáticas: cache ao lado da biblioteca
    // (Android/SAF: ROMs na pasta do app, cache acompanha).
    let cache_dir = lib_path
        .parent()
        .map(|d| d.join("capas"))
        .unwrap_or_else(|| PathBuf::from("capas"));
    let mut cover_manager = covers::CoverManager::new(cache_dir);
    let mut selection = None;
    let mut selected_at = Instant::now();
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
                        1073741906 => browser.move_selection(-(GRID_COLS as i32)), // cima
                        1073741905 => browser.move_selection(GRID_COLS as i32),  // baixo
                        1073741904 => browser.move_selection(-1), // esquerda
                        1073741903 => browser.move_selection(1),  // direita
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
                    11 => browser.move_selection(-(GRID_COLS as i32)),
                    12 => browser.move_selection(GRID_COLS as i32),
                    13 => browser.move_selection(-1),
                    14 => browser.move_selection(1),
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
                EV_CONTROLLER_DEVICEADDED | EV_JOY_DEVICEADDED => {
                    sdl.open_controller_index(event_which(&event));
                }
                EV_CONTROLLER_DEVICEREMOVED | EV_JOY_DEVICEREMOVED => {
                    sdl.close_controller_instance(event_which(&event));
                }
                EV_JOY_BUTTONDOWN => match event[12] {
                    11 => browser.move_selection(-(GRID_COLS as i32)),
                    12 => browser.move_selection(GRID_COLS as i32),
                    13 => browser.move_selection(-1),
                    14 => browser.move_selection(1),
                    0 | 6 => chosen = browser.activate(),
                    1 => {
                        if !browser.back() {
                            quit = true;
                        }
                    }
                    9 => browser.set_mode(browser.mode.cycle(-1)),
                    10 => browser.set_mode(browser.mode.cycle(1)),
                    _ => {}
                },
                EV_JOY_HAT => {
                    if event[12] == 0 {
                        match event[13] {
                            1 => browser.move_selection(-(GRID_COLS as i32)),
                            4 => browser.move_selection(GRID_COLS as i32),
                            8 => browser.move_selection(-1),
                            2 => browser.move_selection(1),
                            _ => {}
                        }
                    }
                }
                EV_JOY_AXIS => {
                    let value = i16::from_le_bytes(event[16..18].try_into().unwrap());
                    match event[12] {
                        0 => axis_x = value,
                        1 => axis_y = value,
                        _ => {}
                    }
                }
                EV_FINGERDOWN => {
                    let (_, nx, ny) = finger_event(&event);
                    let (x, y) = sdl.to_logical(nx, ny);
                    let (ox, oy) = sdl.origin();
                    let (c, q) = browser_tap(&mut browser, x - ox, y - oy, canvas.h as i32);
                    chosen = c;
                    quit = quit || q;
                }
                EV_MOUSEBUTTONDOWN => {
                    if let Some((px, py)) = mouse_event(&event, true) {
                        let (x, y) = sdl.mouse_to_logical(px, py);
                        let (ox, oy) = sdl.origin();
                        let (c, q) = browser_tap(&mut browser, x - ox, y - oy, canvas.h as i32);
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
            browser.move_selection(GRID_COLS as i32);
            axis_cooldown = 9;
        } else if axis_y < -16000 {
            browser.move_selection(-(GRID_COLS as i32));
            axis_cooldown = 9;
        } else if axis_x > 16000 {
            browser.move_selection(1);
            axis_cooldown = 12;
        } else if axis_x < -16000 {
            browser.move_selection(-1);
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
        // Evita ler e descompactar cada ROM durante uma rolagem rápida.
        let selected = browser.selected_entry()
            .filter(|entry| !entry.is_dir)
            .map(|entry| entry.path.as_path());
        if selected != selection.as_deref() {
            selection = selected.map(Path::to_path_buf);
            selected_at = Instant::now();
        } else if selected_at.elapsed() >= Duration::from_millis(350) {
            if let Some(path) = selected.filter(|path| browser::cover_path(path).is_none()) {
                cover_manager.request(path);
            }
            // Grade: pede capas dos cards visíveis (manager limita
            // a 2 em voo e deduplica; cache local evita repetir).
            let visible = grid_visible(canvas.h as i32);
            let start = grid_start(browser.selected, visible);
            for entry in browser.entries.iter().skip(start).take(visible) {
                if !entry.is_dir && browser::cover_path(&entry.path).is_none() {
                    cover_manager.request(&entry.path);
                }
            }
        }
        for (rom, ok) in cover_manager.poll() {
            
            cover_cache.invalidate(&rom); // redesenha com/sem capa
            let nome = rom
                .file_name()
                .map(|n| covers::clean_title(&n.to_string_lossy()))
                .unwrap_or_default();
            browser.message = if ok {
                format!("Capa baixada: {nome}")
            } else {
                format!("Sem capa: {nome} (detalhe em capas/capas.log)")
            };
        }
        let (_lw, lh) = sdl.sync_logical();
        // Retrato: biblioteca ocupa a altura inteira (sem vazio);
        // paisagem/R36S: 640x480 clássico.
        let want_h = if lh > SCREEN_H as i32 { lh as usize } else { SCREEN_H };
        if canvas.h != want_h {
            canvas.resize(SCREEN_W, want_h);
            last_sig = None;
        }
        let downloading = browser
            .selected_entry()
            .map(|e| cover_manager.downloading(&e.path))
            .unwrap_or(false);
        let sig = browser_signature(
            &browser, canvas.h as i32, cover_cache.version,
            downloading,
        );
        let dirty = last_sig != Some(sig);
        if dirty {
            draw_browser(
                &mut canvas,
                &browser,
                &mut cover_cache,
                cover_manager.cache_dir(),
                downloading,
            );
            // Capas novas decodificadas mudam a versão: redesenha
            // uma vez a mais e estabiliza (sem loop por quadro).
            last_sig = Some(browser_signature(
                &browser, canvas.h as i32, cover_cache.version,
                downloading,
            ));
        }
        sdl.present_browser(&canvas.px, canvas.w, canvas.h, dirty);
        frames += 1;
        if let Some(max) = opts.max_frames {
            if frames >= max {
                quit = true;
            }
        }
        if quit {
            if let Some(path) = &opts.screenshot {
                let mut ppm = format!("P6\n{} {}\n255\n", canvas.w, canvas.h).into_bytes();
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

pub(super) fn truncate_to_width(text: &str, height: usize, max_w: i32) -> String {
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

/// Biblioteca em grade estilo GBA Forge (0.20.0a): header,
/// continuar, abas+busca, cards com capa/nome/sistema/estrela.
pub(super) fn draw_browser(
    canvas: &mut Canvas,
    browser: &Browser,
    cover_cache: &mut CoverCache,
    cover_cache_dir: &Path,
    downloading_cover: bool,
) {
    canvas.alpha_mode = false;
    let h = canvas.h as i32;
    canvas.fill(0x042329);
    // Faixa turquesa sutil no topo.
    canvas.rounded(13, 8, 614, 50, 16, Some((0x07333B, 255)), Some(0x146B6B));
    canvas.rounded(21, 14, 96, 38, 19, Some((0x0A4A52, 255)), None);
    canvas.text_h(38, 23, 17, 0xFFFFFF, "< Voltar");
    canvas.text_h(133, 16, 26, 0xD9FFF6, "Biblioteca");
    canvas.text_right_h(611, 24, 14, 0x7FA8A0, capixaba_emu::VERSION);
    // Continuar último jogo / contexto.
    canvas.rounded(13, 64, 614, 48, 16, Some((0x0A4A52, 255)), Some(0x146B6B));
    match browser.library.recents.first().filter(|p| p.exists()) {
        Some(last) => {
            canvas.text_h(29, 70, 13, 0x1FE8C9, "Continuar jogando");
            let name = last.file_name().map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let name = truncate_to_width(&name, 18, 520);
            canvas.text_h(29, 86, 18, 0xFFFFFF, &name);
            canvas.text_right_h(611, 76, 22, 0x2EC4B6, ">");
        }
        None => {
            let ctx = truncate_to_width(&browser.context_label(), 16, 580);
            canvas.text_h(29, 78, 16, 0x9AD1C8, &ctx);
        }
    }
    // Abas + busca.
    let modes = [BrowserMode::Pastas, BrowserMode::Recentes, BrowserMode::Favoritos];
    let tabs = [(13, 110), (131, 132), (271, 142)];
    for (i, mode) in modes.iter().enumerate() {
        let (tx, tw) = tabs[i];
        if *mode == browser.mode {
            canvas.rounded(tx, 118, tw, 32, 16, Some((0x1FE8C9, 255)), None);
        } else {
            canvas.rounded(tx, 118, tw, 32, 16, Some((0x07333B, 255)), Some(0x146B6B));
        }
        let color = if *mode == browser.mode { 0x042329 } else { 0x9AD1C8 };
        let label = if *mode == BrowserMode::Pastas { "Todos" } else { mode.label() };
        let lw = font::text_width(label, 16) as i32;
        canvas.text_h(tx + (tw - lw) / 2, 125, 16, color, label);
    }
    canvas.rounded(421, 118, 206, 32, 16, Some((0x111C24, 255)), Some(0x22343C));
    if browser.query.is_empty() {
        canvas.text_h(437, 125, 16, 0x5F7A80, "Buscar jogo...");
    } else {
        let q = truncate_to_width(&browser.query, 16, 150);
        canvas.text_h(437, 125, 16, 0x2EC4B6, &q);
        canvas.text_right_h(611, 125, 16, 0xFFD166, "x");
    }
    // Grade de cards.
    let visible = grid_visible(h);
    let start = grid_start(browser.selected, visible);
    if browser.entries.is_empty() {
        let empty = match browser.mode {
            BrowserMode::Pastas => "Nenhuma ROM nesta pasta",
            BrowserMode::Recentes => "Nenhum jogo aberto ainda",
            BrowserMode::Favoritos => "Nenhum favorito (estrela no card)",
        };
        canvas.text_centered_h(GRID_Y + 40, 18, 0x8FA8AE, empty);
    }
    for slot in 0..visible {
        let idx = start + slot;
        let Some(entry) = browser.entries.get(idx) else { break };
        let (cx, cy) = card_rect(slot, h);
        let card_h = card_h_for(h);
        let selected = idx == browser.selected;
        let favorite = browser.library.is_favorite(&entry.path);
        canvas.rounded(cx, cy + 4, CARD_W, card_h, 16, Some((0x000000, 80)), None);
        canvas.rounded(cx, cy, CARD_W, card_h, 16,
            Some((if selected { 0x0A4A52 } else { 0x07333B }, 255)),
            if selected { Some(0x1FE8C9) } else { Some(0x146B6B) });
        // Capa (crop-fill) ou placeholder com sistema.
        let (ix, iy, iw, ih) = (cx + 8, cy + 8, CARD_W - 16, card_h - 64);
        canvas.rounded(ix, iy, iw, ih, 10, Some((0x12222B, 255)), None);
        let cover = if entry.is_dir { None } else { cover_cache.get(&entry.path, cover_cache_dir) };
        match cover {
            Some((cw, ch, pixels)) => {
                // Crop central pra preencher a área do card.
                let scale = (iw as f32 / *cw as f32).max(ih as f32 / *ch as f32);
                let sw = ((iw as f32 / scale) as usize).min(*cw).max(1);
                let sh = ((ih as f32 / scale) as usize).min(*ch).max(1);
                let (sx0, sy0) = ((cw - sw) / 2, (ch - sh) / 2);
                for py in 0..ih {
                    let sy = sy0 + (py as usize * sh / ih as usize).min(sh - 1);
                    for px in 0..iw {
                        let sx = sx0 + (px as usize * sw / iw as usize).min(sw - 1);
                        let (dx, dy) = (ix + px, iy + py);
                        if dx >= 0 && dy >= 0 && dx < canvas.w as i32 && dy < h {
                            canvas.px[dy as usize * canvas.w + dx as usize] = pixels[sy * cw + sx];
                        }
                    }
                }
            }
            None => {
                let label = if entry.is_dir { "Pasta" } else { entry.system_label() };
                let tw = font::text_width(label, 28) as i32;
                canvas.text_h(ix + (iw - tw) / 2, iy + 34, 28, 0x2EC4B6, label);
                if downloading_cover && selected {
                    canvas.text_centered_h(iy + 68, 13, 0x9AD1C8, "Baixando capa...");
                }
            }
        }
        // Estrela de favorito.
        if !entry.is_dir {
            canvas.rounded(cx + CARD_W - 38, cy + 8, 30, 30, 15,
                Some((0x0B1116, 190)), None);
            canvas.text_h(cx + CARD_W - 30, cy + 13, 19,
                if favorite { 0xFFD166 } else { 0x5F7A80 }, "*");
        }
        // Nome (até 2 linhas) + chip do sistema.
        let name = entry.name.trim_end_matches(".gba").trim_end_matches(".gbc")
            .trim_end_matches(".gb").trim_end_matches(".zip").trim_end_matches(".7z");
        let line1 = truncate_to_width(name, 15, CARD_W - 20);
        canvas.text_h(cx + 10, cy + card_h - 50, 15, if selected { 0xFFFFFF } else { 0xDCE8EA }, &line1);
        let chip = if entry.is_dir { "Pasta" } else { entry.system_label() };
        canvas.rounded(cx + 10, cy + card_h - 26, 54, 18, 9, Some((0x0A4A52, 255)), None);
        let tw = font::text_width(chip, 12) as i32;
        canvas.text_h(cx + 10 + (54 - tw) / 2, cy + card_h - 23, 12, 0x9AD1C8, chip);
        if favorite {
            canvas.text_right_h(cx + CARD_W - 10, cy + card_h - 24, 13, 0xFFD166, "Favorito");
        }
    }
    // Rodapé.
    let count = format!("{}/{}",
        if browser.entries.is_empty() { 0 } else { browser.selected + 1 },
        browser.entries.len());
    canvas.text_h(13, if h > 700 { h - 92 } else { h - 26 }, 14, 0x7FA8A0, &count);
    if !browser.message.is_empty() {
        let msg = truncate_to_width(&browser.message, 14, 420);
        canvas.text_right_h(627, if h > 700 { h - 92 } else { h - 26 }, 14, 0xFFD166, &msg);
    } else {
        canvas.text_right_h(627, if h > 700 { h - 92 } else { h - 26 }, 13, 0x5F7A80,
            "Toque abre - estrela favorita");
    }
}

pub(super) fn run_game(mut app: App, sdl: &mut Sdl, opts: &PlayOptions) -> Result<Outcome, String> {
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
            writeln!(f, "bloco,sistema,fps_capacidade,frame_ms_medio,frame_ms_p95,frame_ms_max,velocidade,menu_aberto,frame_real_ms_medio,frame_real_ms_max,hitches,rss_kb,audio_fila_ms,audio_underruns,tempo_s,fps_real,quadros_jogo,core_ms,cpu_ms,bus_ms,irq_ms,ppu_ms,timers_ms,dma_ms,som_rtc_ms,audio_sdl_ms,overlay_ms,apresentacao_ms,frameskip_pulados,bus_bios,bus_ewram,bus_iwram,bus_io,bus_palette,bus_vram,bus_oam,bus_gamepak,bus_save,bus_outros,fetch_arm,fetch_thumb,icache_hits,icache_misses,irq_entradas,bateria_pct,temperatura_c,cpu_mhz,pico_quadro,pico_tempo_s,pico_menu,pico_eventos_ms,pico_core_ms,pico_rewind_ms,pico_trabalho_ms,pico_apresentacao_ms,pico_log_ms,pico_save_ms,pico_espera_ms,pico_save_pendente,versao,layout,cpu_governor,cpu_min_mhz,cpu_max_mhz,cpu_hw_max_mhz,frameskip_modo,auto_pulados,turbo_pulados,poll_dispstat,poll_vcount,poll_if,ciclos_total,audio_ritmo,pc_dispstat,pc_vcount,pc_if,auto_quadros_1x,poll_ram,pc_ram,endereco_ram,pgo,latencia_alvo_ms,audio_fila_min_ms,audio_fila_med_ms,amostra_janelas,amostra_instrucoes,amostra_fetch_ms,amostra_leitura_ms,amostra_escrita_ms,amostra_exec_ms,amostra_passo_ms,amostra_overhead_pct,amostra_freq_mhz").map_err(|e|format!("perf-log: {e}"))?;
            Some(f)
        }
        None => None,
    };
    // Intervalo entre apresentações: LOG, save e espera do passo anterior
    // antecedem os eventos e a emulação do passo atual.
    let mut tail_ms = [0.0; 3];
    let mut worst_ms = -1.0;
    let mut peak = String::new();
    let mut perf_samples: Vec<f64> = Vec::with_capacity(60);
    let mut perf_real: Vec<f64> = Vec::with_capacity(60);
    let mut perf_hitches = 0u32;
    let mut perf_underruns = 0u32;
    let mut perf_skipped = 0u32;
    let mut auto_pulados = 0u32;
    let mut turbo_pulados = 0u32;
    let mut espera = [0u64; 5];
    let mut pcs = [0u32; 5];
    let mut auto_quadros = 0u32;
    let mut ritmo = 1.0;
    let mut ultimo_audio: Option<Instant> = None;
    let mut skip_streak = 0u32;
    let mut fixed_counter = 0u32;
    let mut prev_work = Duration::ZERO;
    let mut perf_audio_ms = 0.0f64;
    let mut perf_audio_filas: Vec<f64> = Vec::with_capacity(60);
    let mut last_frame_at: Option<Instant> = None;
    let mut perf_block = 0u64;
    let mut counts = [0u64; 15];
    let mut parts = [0.0f64; 11];
    // Amostragem CPU × bus (item A): somas por bloco, ms/quadro.
    let mut amostra = [0.0f64; 5];
    let mut amostra_janelas = 0u64;
    let mut amostra_instr = 0u64;
    let mut amostra_overhead = 0.0f64;
    let mut amostra_freq_mhz = 0.0f64;
    let mut playing = 0u32;
    let mut filter_cache: Option<(i32, i32, u8, u8)> = None;
    let mut audio_speed_scratch: Vec<i16> = Vec::new();
    let session_start = Instant::now();

    while !app.quit && !app.open_browser {
        let loop_start = perf_file.is_some().then(Instant::now);
        let pending_save = app.save_rx.is_some();
        let mut rewind_ms = 0.0;
        let mut frame_core_ms = 0.0;
        app.poll_save_thread();
        app.pad_capture_tick();
        let (lw, lh) = sdl.sync_logical();
        app.set_touch_layout(lw, lh);
        let before = (app.menu_open, app.effective_speed(), app.settings.speed, app.settings.sound_on, app.settings.frameskip, app.settings.speed_frameskip, app.settings.audio_latency_ms);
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
                    app.pad_axis(event[12], value);
                }
                EV_CONTROLLER_DEVICEADDED | EV_JOY_DEVICEADDED => {
                    sdl.open_controller_index(event_which(&event));
                    app.set_pad_connected(
                        sdl.pad_connected(), &sdl.pad_name.clone(), &sdl.pad_guid.clone(),
                    );
                }
                EV_CONTROLLER_DEVICEREMOVED | EV_JOY_DEVICEREMOVED => {
                    if sdl.close_controller_instance(event_which(&event)) {
                        // Outro controle pode ter assumido no lugar.
                        app.set_pad_connected(
                            sdl.pad_connected(), &sdl.pad_name.clone(), &sdl.pad_guid.clone(),
                        );
                    }
                }
                EV_JOY_BUTTONDOWN | EV_JOY_BUTTONUP => {
                    // Joystick genérico: botões como estão (o mapa
                    // padrão cobre os layouts comuns); GameController
                    // já gera os eventos próprios, sem duplicar.
                    if sdl.controller.is_null() {
                        app.pad_button(event[12], ev_type == EV_JOY_BUTTONDOWN, &canvas);
                    }
                }
                EV_JOY_AXIS => {
                    if sdl.controller.is_null() {
                        let value = i16::from_le_bytes(event[16..18].try_into().unwrap());
                        app.pad_axis(event[12], value);
                    }
                }
                EV_JOY_HAT => {
                    if sdl.controller.is_null() && event[12] == 0 {
                        app.pad_hat_event(event[13]);
                    }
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
            || before != (app.menu_open, app.effective_speed(), app.settings.speed, app.settings.sound_on, app.settings.frameskip, app.settings.speed_frameskip, app.settings.audio_latency_ms)
        {
            sdl.clear_audio();
            next_frame = Instant::now();
            prev_work = Duration::ZERO;
            ultimo_audio = None;
            ritmo = 1.0;
            skip_streak = 0;
            fixed_counter = 0;
        }
        let rewinding = !app.menu_open && !app.touch_edit && app.rewind_held()
            && app.settings.rewind && !app.hardcore;
        let logging = perf_file.is_some();
        // Sem perf-log, nenhum relógio por quadro além do pacing (52).
        let work_start = (logging || app.settings.frameskip == Frameskip::Auto).then(Instant::now);
        if rewinding {
            // Rewind (task 85): um passo do anel a cada 6
            // apresentações (~5× pra trás com intervalo de 30).
            if app.rewind_pop_wait == 0 {
                let t = logging.then(Instant::now);
                app.rewind_pop();
                if let Some(t) = t { rewind_ms = t.elapsed().as_secs_f64() * 1000.0; }
                app.rewind_pop_wait = 5;
            } else {
                app.rewind_pop_wait -= 1;
            }
            app.sys.discard_audio();
            ultimo_audio = None;
            ritmo = 1.0;
            perf_audio_ms = 0.0;
        } else if !app.menu_open && !app.touch_edit {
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
            let eff_speed = app.effective_speed();
            let steps = if eff_speed == 0 {
                app.slow_toggle = !app.slow_toggle;
                u32::from(app.slow_toggle)
            } else {
                eff_speed
            };
            // Frameskip de velocidade (ligado por padrão): em
            // 2×/4× só o último passo desenha — 1 renderização a
            // cada 2/4 quadros emulados, sempre o mais recente na
            // apresentação. O manual (auto/fixo) não pula esse
            // último nem avança seus contadores durante o boost;
            // desligado, todos os passos desenham e o manual
            // volta a decidir o último. Menu aberto não emula
            // passo nenhum (ramo acima) e hardcore permite
            // fast-forward, então a regra vale igual nele.
            if logging && eff_speed == 1 && app.settings.frameskip == Frameskip::Auto {
                auto_quadros += 1;
            }
            let speed_skip = steps > 1 && app.settings.speed_frameskip;
            let manual_skip_last = if speed_skip || steps == 0 {
                false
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
            for step_i in 0..steps {
                let skip = skip_render_for_step(
                    step_i, steps, app.settings.speed_frameskip, manual_skip_last,
                );
                if skip {
                    perf_skipped += 1;
                    if speed_skip {
                        turbo_pulados += 1;
                    } else if app.settings.frameskip == Frameskip::Auto {
                        auto_pulados += 1;
                    }
                }
                if step_i + 1 == steps {
                    if skip && !speed_skip {
                        skip_streak += 1;
                    } else {
                        skip_streak = 0;
                    }
                }
                app.sys.run_frame_skip_render(skip);
            }
            let rewind_start = logging.then(Instant::now);
            app.rewind_tick(steps);
            let audio_start = logging.then(Instant::now);
            if let (Some(t), Some(ws)) = (audio_start, work_start) {
                let end = rewind_start.unwrap();
                rewind_ms = t.duration_since(end).as_secs_f64() * 1000.0;
                let core_ms = end.duration_since(ws).as_secs_f64() * 1000.0;
                frame_core_ms = core_ms;
                parts[0] += core_ms;
                if let Some(profile) = app.sys.profile() {
                    #[cfg(feature = "dev-tools")]
                    for (i, n) in profile.poll_cycles.into_iter().enumerate() {
                        if n > 0 {
                            espera[i] += n;
                            pcs[i] = profile.poll_pc[i];
                            if i == 3 { pcs[4] = profile.ram_addr; }
                        }
                    }
                    espera[4] += profile.total_cycles;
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
                    }
                    for (sum, value) in parts[1..4].iter_mut().zip(profile.cpu_bus_irq_ms(core_ms)) {
                        *sum += value;
                    }
                    #[cfg(feature = "dev-tools")]
                    {
                        let ms = profile.sample_ms();
                        for (sum, value) in amostra.iter_mut().zip(ms) {
                            *sum += value;
                        }
                        amostra_janelas += profile.sample_windows;
                        amostra_instr += profile.sample_instr;
                        amostra_overhead += profile.sample_overhead_pct() * ms[4];
                        if profile.sample_freq_hz > 0 {
                            amostra_freq_mhz = profile.sample_freq_hz as f64 / 1e6;
                        }
                    }
                } else {
                    parts[1] += core_ms;
                }
            }
            sdl.volume = app.settings.volume;
            sdl.mono = app.settings.mono;
            sdl.audio_latency_ms = app.settings.audio_latency_ms;
            let audio = app.sys.take_audio();
            // Toda velocidade toca: 0,5× estica, 2×/4× comprime
            // proporcional (pitch sobe junto, como fast-forward
            // clássico) — a fila recebe um quadro de apresentação
            // por vez, sem crescer nem limpar repetido.
            if app.settings.sound_on {
                audio_por_velocidade(&audio, eff_speed, &mut audio_speed_scratch);
                if eff_speed == 1 {
                    let now = Instant::now();
                    if let Some(last) = ultimo_audio.replace(now) {
                        ritmo = ritmo_audio(ritmo, now.duration_since(last).as_secs_f64());
                    }
                } else {
                    ritmo = 1.0;
                    ultimo_audio = None;
                }
                let (fila_ms, underrun) = sdl.queue_audio(&audio_speed_scratch, ritmo);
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
        let touch_dirty = if app.touch_visible && app.touch_dynamic() {
            app.draw_touch_layer(&mut touch_canvas)
        } else {
            None
        };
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
        // Ghosting/xBR/hqx: dimensões podem vir 2x; textura do
        // jogo acompanha (recria só quando o tamanho muda).
        let (fb_ptr, fb_w, fb_h) = {
            let (fb, w, h) = app.processed_fb();
            (fb.as_ptr(), w, h)
        };
        sdl.resize_game(fb_w, fb_h);
        let fb = unsafe { std::slice::from_raw_parts(fb_ptr, fb_w * fb_h) };
        sdl.present_frame(
            fb,
            dst,
            if overlay_dirty { Some(&canvas.px) } else { None },
            show_overlay,
            show_filter,
            touch_dirty.map(|r| (touch_canvas.px.as_slice(), Some(r))),
            app.touch_visible && app.touch_dynamic(),
        );
        let present_ms = display_start.map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0);
        parts[10] += present_ms;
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
            perf_audio_filas.push(perf_audio_ms);
            let now_frame = Instant::now();
            if let Some(prev) = last_frame_at {
                let real_ms = now_frame.duration_since(prev).as_secs_f64() * 1000.0;
                if real_ms > worst_ms {
                    worst_ms = real_ms;
                    let events = work_start.unwrap().duration_since(loop_start.unwrap()).as_secs_f64() * 1000.0;
                    let [log, save, sleep] = tail_ms;
                    let time = now_frame.duration_since(session_start).as_secs_f64();
                    peak = format!("{},{time:.4},{},{events:.4},{frame_core_ms:.4},{rewind_ms:.4},{work_ms:.4},{present_ms:.4},{log:.4},{save:.4},{sleep:.4},{}",
                        app.frames, app.menu_open as u8, pending_save as u8);
                }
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
                let mut filas = perf_audio_filas.clone();
                filas.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let fila_min = filas.first().copied().unwrap_or(0.0);
                let fila_med = filas.get(filas.len() / 2).copied().unwrap_or(0.0);
                perf_block += 1;
                let mut means = parts;
                for v in &mut means { *v /= perf_samples.len() as f64; }
                if let Some(f) = &mut perf_file {
                    let counters = counts.map(|n| n.to_string()).join(",");
                    // Recursos do aparelho 1x por bloco (sysfs no
                    // R36S; vazio onde não há leitura). Junto de
                    // fps_real/audio_underruns/audio_fila_ms, mostra
                    // se queda de FPS anda com calor/frequência e se
                    // o chiado é underrun por FPS baixo.
                    let sys = crate::sysinfo::read_sysinfo(std::path::Path::new("/"));
                    let bateria = sys.bateria_pct.map(|v| v.to_string()).unwrap_or_default();
                    let temperatura = sys.temperatura_c.map(|v| format!("{v:.1}")).unwrap_or_default();
                    let cpu_mhz = sys.cpu_mhz.map(|v| v.to_string()).unwrap_or_default();
                    if let Err(e) = writeln!(
                        f,
                        "{},{:?},{:.1},{:.3},{:.3},{:.3},{},{},{:.3},{:.3},{},{},{:.1},{},{:.3},{:.2},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{:.4},{},{counters},{bateria},{temperatura},{cpu_mhz},{peak},{},{},{},{},{auto_pulados},{turbo_pulados},{},{},{},{},{ritmo:.4},{:08X},{:08X},{:08X},{auto_quadros},{},{:08X},{:08X},{},{},{:.1},{:.1},{},{},{:.4},{:.4},{:.4},{:.4},{:.4},{:.2},{:.1}",
                        perf_block,
                        app.kind,
                        1000.0 / avg.max(0.001),
                        avg,
                        p95,
                        max,
                        app.effective_speed(),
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
                        means[0],means[1],means[2],means[3],means[4],means[5],means[6],means[7],means[8],means[9],means[10],perf_skipped,capixaba_emu::VERSION,
                        if cfg!(feature = "bus-agrupado") { "agrupado" } else { "normal" },
                        crate::sysinfo::cpu_policy_csv(std::path::Path::new("/")),
                        app.settings.frameskip.label(), espera[0], espera[1], espera[2], espera[4], pcs[0], pcs[1], pcs[2],
                        espera[3], pcs[3], pcs[4], option_env!("CAPI_PGO").unwrap_or("0"), app.settings.audio_latency_ms, fila_min, fila_med,
                        amostra_janelas, amostra_instr,
                        amostra[0] / perf_samples.len() as f64,
                        amostra[1] / perf_samples.len() as f64,
                        amostra[2] / perf_samples.len() as f64,
                        amostra[3] / perf_samples.len() as f64,
                        amostra[4] / perf_samples.len() as f64,
                        if amostra[4] > 0.0 { amostra_overhead / amostra[4] } else { 0.0 },
                        amostra_freq_mhz
                    ).and_then(|_| f.flush()) {
                        eprintln!("perf-log interrompido: {e}");
                        perf_file = None;
                        if let Some(profile) = app.sys.profile() { profile.enabled = false; }
                    }
                }
                playing = 0;
                parts.fill(0.0);
                amostra.fill(0.0);
                amostra_janelas = 0;
                amostra_instr = 0;
                amostra_overhead = 0.0;
                counts.fill(0);
                perf_samples.clear();
                perf_audio_filas.clear();
                perf_real.clear();
                perf_hitches = 0;
                perf_underruns = 0;
                perf_skipped = 0;
                auto_pulados = 0;
                turbo_pulados = 0;
                espera.fill(0);
                pcs.fill(0);
                auto_quadros = 0;
                worst_ms = -1.0;
            }
            tail_ms = [now_frame.elapsed().as_secs_f64() * 1000.0, 0.0, 0.0];
        }
        if app.message_frames > 0 {
            app.message_frames -= 1;
        }
        // Save de bateria periódico (a cada ~10 s), em thread.
        if app.frames % 600 == 0 {
            let t = logging.then(Instant::now);
            app.save_battery_periodic();
            if let Some(t) = t { tail_ms[1] = t.elapsed().as_secs_f64() * 1000.0; }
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
            if logging { tail_ms[2] = now.elapsed().as_secs_f64() * 1000.0; }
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
mod browser_grid_tests {
    use super::*;

    #[test]
    fn grade_retrato_ocupa_altura_e_paisagem_dois_cards() {
        assert_eq!(grid_rows(480), 2);
        assert_eq!(grid_visible(480), 8);
        // Retrato celular alto: muitas linhas, sem vazio embaixo.
        assert!(grid_rows(1351) >= 6); // nav inferior reserva a base
        assert_eq!(grid_start(9, 8), 8);
        assert_eq!(card_rect(0, 480), (GRID_X, GRID_Y));
        let (x, y) = card_rect(5, 480);
        assert!(x > GRID_X && y > GRID_Y);
    }

    #[test]
    fn miniatura_reduz_e_cache_limita() {
        let px = vec![0x112233; 512 * 512];
        let (w, h, out) = thumb_cover(512, 512, &px, 144, 104);
        assert!(w <= 144 && h <= 104 && out.len() == w * h);
        let mut cache = CoverCache::new();
        let dir = std::env::temp_dir();
        for i in 0..60 {
            let _ = cache.get(&dir.join(format!("sem-capa-{i}.gba")), &dir);
        }
        assert!(cache.map.len() <= 48);
    }
}
