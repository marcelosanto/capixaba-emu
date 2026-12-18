use super::*;
use std::fs;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static ID: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "capixaba-{}-{}",
            std::process::id(),
            ID.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir.join("teste.gba"))
    }
    fn opts(&self) -> PlayOptions {
        PlayOptions {
            config_dir: Some(self.0.parent().unwrap().to_path_buf()),
            ..PlayOptions::default()
        }
    }
    fn app(&self, kind: Kind) -> App {
        let mut rom = vec![0; 0x8000];
        rom[0x149] = 2;
        if kind == Kind::Gbc {
            rom[0x143] = 0x80;
        }
        App::new(rom.into(), kind, self.0.clone(), &self.opts()).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.parent().unwrap()).unwrap();
    }
}

#[test]
fn older_slot_cannot_rewind_battery() {
    for kind in [Kind::Gb, Kind::Gbc, Kind::Gba] {
        let f = Fixture::new();
        let mut app = f.app(kind);
        let n = app.sys.save_ram().len();
        assert!(n > 0);
        app.sys.load_save_ram(&vec![1; n]);
        app.save_state();
        app.sys.load_save_ram(&vec![2; n]);
        app.load_state();
        assert!(app.message.contains("carregado"));
        assert_eq!(app.sys.save_ram(), vec![2; n]);
        assert!(app.save_battery());
        assert_eq!(fs::read(f.0.with_extension("sav")).unwrap(), vec![2; n]);
        assert_eq!(fs::read(f.0.with_extension("sav.bak")).unwrap(), vec![1; n]);
        app.restore_backup();
        assert_eq!(app.sys.save_ram(), vec![2; n]);
        app.restore_backup();
        assert_eq!(f.app(kind).sys.save_ram(), vec![1; n]);
        assert_eq!(fs::read(f.0.with_extension("sav.bak")).unwrap(), vec![2; n]);
    }
}

#[test]
fn invalid_save_recovery_and_external_changes() {
    let f = Fixture::new();
    let path = f.0.with_extension("sav");
    fs::write(&path, [7]).unwrap();
    let mut blocked = f.app(Kind::Gba);
    blocked.sys.load_save_ram(&[3]);
    assert!(!blocked.save_battery());
    assert_eq!(fs::read(&path).unwrap(), [7]);
    fs::write(f.0.with_extension("sav.bak"), vec![4; 32768]).unwrap();
    let mut app = f.app(Kind::Gba);
    assert_eq!(app.sys.save_ram()[0], 4);
    assert_eq!(fs::read(f.0.with_extension("sav.invalid")).unwrap(), [7]);
    assert_eq!(fs::read(&path).unwrap(), vec![4; 32768]);
    fs::write(&path, vec![6; 32768]).unwrap();
    app.sys.load_save_ram(&[5]);
    assert!(!app.save_battery());
    assert_eq!(fs::read(&path).unwrap(), vec![6; 32768]);
}

#[test]
fn corrupt_state_never_mutates_live_session() {
    for kind in [Kind::Gb, Kind::Gbc, Kind::Gba] {
        let f = Fixture::new();
        let mut app = f.app(kind);
        let old = app.sys.save_state();
        app.sys.load_save_ram(&[9]);
        let live = app.sys.save_state();
        for n in [0, 8, old.len() / 2, old.len() - 1] {
            assert!(!app.sys.load_state(&old[..n]));
        }
        let mut damaged = old;
        damaged[13] ^= 1;
        assert!(!app.sys.load_state(&damaged));
        assert!(live == app.sys.save_state());
        if kind != Kind::Gba {
            damaged[..8].copy_from_slice(b"CAPGB003");
            damaged.truncate(damaged.len() - 17);
            assert!(!app.sys.load_state(&damaged));
            assert!(live == app.sys.save_state());
        }
    }
}

#[test]
fn cheats_are_opt_in_and_per_game() {
    let f = Fixture::new();
    fs::write(
        f.0.with_extension("cheats"),
        "02000018 0000270F # teste\n82000020 1234\n0E000000 00000000\n",
    )
    .unwrap();
    let mut app = f.app(Kind::Gba);
    assert_eq!(app.cheats.len(), 2);
    assert!(!app.cheats[0].on);
    assert_eq!(app.cheats[0].name, "teste");
    app.menu_open = true;
    app.tab = TAB_JOGO;
    app.selected[TAB_JOGO] = 7; // Cheats
    // A abre a lista (0.19.3), não alterna direto.
    app.menu_confirm(&Canvas::new());
    assert!(app.cheat_list_open);
    assert!(!app.cheats[0].on && !app.cheats[1].on);
    // Baixo escolhe o segundo, A liga, B volta pra aba Jogo.
    app.handle_action(Action::Down, &Canvas::new());
    assert_eq!(app.cheat_index, 1);
    app.handle_action(Action::Confirm, &Canvas::new());
    assert!(app.cheats[1].on);
    assert!(app.cheat_list_open);
    app.handle_action(Action::Back, &Canvas::new());
    assert!(!app.cheat_list_open && app.menu_open);
    assert_eq!(app.menu_row(TAB_JOGO, 7).1, "1/2 ligados");
    // Task 70: ligado persiste por jogo e houve backup pré-cheat.
    assert!(f.app(Kind::Gba).cheats[1].on);
    assert!(f.0.with_extension("sav.antes-cheat").exists());
}

#[test]
fn lista_de_cheats_rola_e_volta_nas_pontas() {
    let f = Fixture::new();
    let linhas: String = (0..20)
        .map(|i| format!("02{:06X} 00000001 # cheat {i}\n", 0x18 + i * 4))
        .collect();
    fs::write(f.0.with_extension("cheats"), linhas).unwrap();
    let mut app = f.app(Kind::Gba);
    assert_eq!(app.cheats.len(), 20);
    app.menu_open = true;
    app.open_cheat_list();
    assert!(app.cheat_list_open);
    for _ in 0..15 {
        app.handle_action(Action::Down, &Canvas::new());
    }
    assert_eq!(app.cheat_index, 15);
    // Seleção visível: rolagem acompanhou (12 linhas na tela).
    assert!(app.cheat_scroll <= 15 && 15 < app.cheat_scroll + App::CHEAT_LIST_ROWS);
    assert_eq!(app.cheat_scroll, 4);
    // Direita pula uma página; passar do fim volta pro começo.
    app.handle_action(Action::Right, &Canvas::new());
    assert_eq!(app.cheat_index, 7);
    // Rolagem estável: 7 já estava visível, a página não pula.
    assert_eq!(app.cheat_scroll, 4);
    // Cima no primeiro volta pro último, com rolagem no fim.
    for _ in 0..7 {
        app.handle_action(Action::Up, &Canvas::new());
    }
    app.handle_action(Action::Up, &Canvas::new());
    assert_eq!(app.cheat_index, 19);
    assert_eq!(app.cheat_scroll, 8);
    // Desenho da lista não quebra e marca o overlay como novo.
    let mut canvas = Canvas::new();
    assert!(app.draw_overlay(&mut canvas));
    assert!(!app.draw_overlay(&mut canvas));
}

#[test]
fn state_can_recover_missing_battery() {
    let f = Fixture::new();
    let mut g = f.app(Kind::Gba);
    g.sys.load_save_ram(&[0x44]);
    fs::write(g.state_path(), g.sys.save_state()).unwrap();
    let mut fresh = f.app(Kind::Gba);
    fresh.load_state();
    assert_eq!(fresh.sys.save_ram()[0], 0x44);
    assert!(fresh.save_battery());
    fs::remove_file(f.0.with_extension("sav")).unwrap();
    assert_eq!(f.app(Kind::Gba).sys.save_ram()[0], 0x44);
}

#[test]
#[ignore = "defina CAPIXABA_ARIA_ROM para a ROM de teste local"]
fn aria_real_sram_and_slot_restart() {
    // A ROM é apenas lida. Bateria, backup e slot ficam no diretório exclusivo.
    let f = Fixture::new();
    let bytes = fs::read(std::env::var_os("CAPIXABA_ARIA_ROM").unwrap()).unwrap();
    let open = || {
        App::new(
            bytes.clone().into(),
            Kind::Gba,
            f.0.clone(),
            &f.opts(),
        )
        .unwrap()
    };
    let mut app = open();
    let initial = app.sys.save_ram().to_vec();
    for n in 1..=600 {
        app.sys.set_input(Input {
            start: n % 130 < 4,
            a: n % 43 < 4,
            ..Default::default()
        });
        app.sys.run_frame();
    }
    assert!(initial != app.sys.save_ram());
    app.save_state();
    let battery = app.sys.save_ram().to_vec();
    assert!(fs::read(f.0.with_extension("sav")).unwrap() == battery);
    app.sys.set_input(Input::default());
    app.sys.run_frame();
    let next = app.sys.framebuffer().to_vec();
    let sound = app.sys.take_audio();
    drop(app);
    let mut reopened = open();
    assert!(reopened.sys.save_ram() == battery);
    reopened.load_state();
    assert!(reopened.message.contains("carregado"));
    reopened.sys.run_frame();
    assert!(reopened.sys.framebuffer() == next);
    assert!(reopened.sys.take_audio() == sound);
    assert!(reopened.sys.save_ram() == battery);
}

#[test]
fn ajuste_de_deriva_de_audio() {
    let samples: Vec<i16> = (0..200).collect();
    let mut out = Vec::new();
    // Fila ideal: intacto, buffer reutilizado
    ajustar_audio(&samples, 50.0, &mut out);
    assert_eq!(out, samples);
    let cap = out.capacity();
    // Fila longa: reamostra -0,5% (100 pares -> 99), sem descartar 1/4
    ajustar_audio(&samples, 150.0, &mut out);
    assert_eq!(out.len(), 198);
    assert!(out.capacity() >= cap);
    // Fila curta: reamostra +0,5% (100 pares -> 101 arredondando)
    ajustar_audio(&samples, 10.0, &mut out);
    assert_eq!(out.len(), 202);
    // Bug: fila >250 ms é limpa e o ajuste vê a meta neutra.
    assert_eq!(fila_para_ajuste(900.0), 50.0);
    assert_eq!(fila_para_ajuste(120.0), 120.0);
    ajustar_audio(&samples, fila_para_ajuste(900.0), &mut out);
    assert_eq!(out, samples);
    // RSS legível no Linux (0 fora dele, mas aqui é Linux)
    assert!(rss_kb() > 0);
}

#[test]
fn controle_removido_zera_input() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.pad.a = true;
    app.pad.right = true;
    app.axis_x = 20000;
    app.axis_y = -20000;
    app.controller_removed();
    assert_eq!(app.pad, Input::default());
    assert_eq!((app.axis_x, app.axis_y), (0, 0));
    assert!(!app.current_input().a && !app.current_input().right);
}

#[test]
fn save_periodico_em_thread_grava_e_recolhe() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    let n = app.sys.save_ram().len();
    app.sys.load_save_ram(&vec![7; n]);
    app.save_battery_periodic();
    // Save síncrono recolhe a thread antes de gravar de novo.
    assert!(app.save_battery());
    assert_eq!(fs::read(f.0.with_extension("sav")).unwrap(), vec![7; n]);
    // Segunda rodada periódica também funciona (battery devolvida).
    app.sys.load_save_ram(&vec![8; n]);
    app.save_battery_periodic();
    assert!(app.collect_save_thread());
    assert_eq!(fs::read(f.0.with_extension("sav")).unwrap(), vec![8; n]);
    assert_eq!(fs::read(f.0.with_extension("sav.bak")).unwrap(), vec![7; n]);
}

#[test]
fn frameskip_parse_e_ciclo() {
    assert_eq!(Frameskip::parse("auto"), Some(Frameskip::Auto));
    assert_eq!(Frameskip::parse("0"), Some(Frameskip::Off));
    assert_eq!(Frameskip::parse("1"), Some(Frameskip::Fixed(1)));
    assert_eq!(Frameskip::parse("2"), Some(Frameskip::Fixed(2)));
    assert_eq!(Frameskip::parse("9"), None);
    assert_eq!(Frameskip::Off.cycle(1), Frameskip::Auto);
    assert_eq!(Frameskip::Fixed(2).cycle(1), Frameskip::Off);
    assert_eq!(Frameskip::Off.cycle(-1), Frameskip::Fixed(2));
}

#[test]
fn frameskip_preserva_estado_e_audio() {
    // Pular render não muda estado nem áudio, só o framebuffer.
    for kind in [Kind::Gb, Kind::Gba] {
        let f = Fixture::new();
        let mut a = f.app(kind);
        let mut b = f.app(kind);
        for _ in 0..30 {
            a.sys.run_frame();
            b.sys.run_frame_skip_render(true);
        }
        assert_eq!(a.sys.save_state(), b.sys.save_state(), "{kind:?}");
        assert_eq!(a.sys.take_audio(), b.sys.take_audio(), "{kind:?}");
    }
}

#[test]
fn pacing_keeps_small_debt_and_rebases_after_stall() {
    let t = Instant::now();
    let period = Duration::from_secs_f64(1.0 / 59.73);
    let late = t + period + Duration::from_millis(4);
    let next = frame_deadline(t, period, late);
    assert_eq!(next, t + period);
    assert_eq!(frame_deadline(next, period, late), t + period * 2);
    let stalled = t + period + Duration::from_millis(51);
    assert_eq!(frame_deadline(t, period, stalled), stalled);
}

#[test]
fn auto_skip_needs_debt_and_limits_consecutive_skips() {
    let period = Duration::from_secs_f64(1.0 / 59.73);
    let ms = Duration::from_millis;
    assert!(!auto_skip(ms(1), ms(23), period, 0));
    assert!(!auto_skip(ms(4), ms(16), period, 0));
    assert!(auto_skip(ms(4), ms(16) + ms(1), period, 0));
    assert!(!auto_skip(ms(10), ms(20), period, 1));
    assert!(auto_skip(ms(20), ms(15), period, 1));
    assert!(!auto_skip(ms(40), ms(30), period, 2));
}

#[test]
fn audio_waits_for_two_stereo_buffers() {
    assert!(!audio_ready(8191));
    assert!(audio_ready(8192));
}

#[test]
fn config_roundtrip_e_limites() {
    let mut s = Settings::default();
    s.apply_text(
        "escala=esticar\nposicao_y=999\nsuavizacao=bilinear\nfiltro_lcd=30\n\
         scanlines=-5\ncorrecao_cor=gba\nsaturacao=120\nbrilho=90\n\
         contraste=110\ngamma=13\npaleta_cinza=sim\nsom=nao\n\
         velocidade=4\nframeskip=auto\nslot=9\nmostrar_fps=nao\n\
         chave_desconhecida=1\nlinha sem igual\n",
    );
    assert_eq!(s.scale, ScaleMode::Esticar);
    assert_eq!(s.pos_y, 60); // limitado
    assert_eq!(s.smoothing, Smoothing::Bilinear);
    assert_eq!(s.lcd_grid, 30);
    assert_eq!(s.scanlines, 0);
    assert_eq!(s.color_profile, config::ColorProfile::Gba);
    assert_eq!((s.saturation, s.brightness, s.contrast, s.gamma_x10), (120, 90, 110, 13));
    assert!(s.palette_gray && !s.sound_on && !s.show_fps);
    assert_eq!((s.speed, s.frameskip, s.slot), (4, Frameskip::Auto, 4));
    // Ida e volta pelo texto preserva tudo.
    let mut back = Settings::default();
    back.apply_text(&s.to_text());
    assert_eq!(back, s);
}

#[test]
fn config_por_jogo_sobrescreve_global_e_persiste() {
    let f = Fixture::new();
    let global = f.0.parent().unwrap().join("capixaba-emu.cfg");
    fs::write(&global, "filtro_lcd=10\nbrilho=80\n").unwrap();
    fs::write(config::per_game_path(&f.0), "filtro_lcd=30\n").unwrap();
    let mut app = f.app(Kind::Gba);
    assert_eq!(app.settings.lcd_grid, 30); // por jogo vence
    assert_eq!(app.settings.brightness, 80); // global completa
    // Ajustar no menu grava no arquivo por jogo.
    app.tab = TAB_VIDEO;
    app.selected[TAB_VIDEO] = 3; // Filtro LCD
    app.menu_adjust(1);
    assert_eq!(app.settings.lcd_grid, 40);
    let saved = fs::read_to_string(config::per_game_path(&f.0)).unwrap();
    assert!(saved.contains("filtro_lcd=40"), "{saved}");
    assert_eq!(f.app(Kind::Gba).settings.lcd_grid, 40);
    // Escopo global: grava no global e apaga o por jogo.
    app.scope = Scope::Global;
    app.menu_adjust(1);
    assert_eq!(app.settings.lcd_grid, 50);
    assert!(!config::per_game_path(&f.0).exists());
    assert!(fs::read_to_string(&global).unwrap().contains("filtro_lcd=50"));
    assert_eq!(f.app(Kind::Gba).settings.lcd_grid, 50);
}

#[test]
fn escala_destino_e_posicao() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba); // 240x160
    let dst = app.dst_rect();
    assert_eq!((dst.x, dst.y, dst.w, dst.h), (80, 80, 480, 320)); // inteira 2x
    app.settings.scale = ScaleMode::Preencher;
    let dst = app.dst_rect();
    assert_eq!((dst.w, dst.h), (640, 426));
    app.settings.scale = ScaleMode::Original;
    let dst = app.dst_rect();
    assert_eq!((dst.x, dst.y, dst.w, dst.h), (200, 160, 240, 160));
    app.settings.pos_y = 20;
    assert_eq!(app.dst_rect().y, 180);
    app.settings.pos_y = 60;
    assert_eq!(app.dst_rect().y, 220);
    app.settings.scale = ScaleMode::Esticar;
    let dst = app.dst_rect();
    assert_eq!((dst.x, dst.y, dst.w, dst.h), (0, 0, 640, 480)); // posição limitada
}

#[test]
fn lut_de_cor_neutra_e_ajustes() {
    // Neutro: identidade a menos da quantização RGB555.
    let lut = ColorLut::build(&Settings::default());
    assert_eq!(lut.map(0xFF0000), 0xFF0000);
    assert_eq!(lut.map(0x00FF00), 0x00FF00);
    assert_eq!(lut.map(0x808080), 0x848484);
    // Brilho 50% escurece; gamma 1.6 clareia o meio-tom.
    let mut s = Settings { brightness: 50, ..Settings::default() };
    assert!(ColorLut::build(&s).map(0xFFFFFF) < 0x808080 + 0x010101);
    s = Settings { gamma_x10: 16, ..Settings::default() };
    assert!(ColorLut::build(&s).map(0x808080) > 0x808080);
    // Saturação 50% aproxima os canais; perfil GBA escurece meios-tons.
    s = Settings { saturation: 50, ..Settings::default() };
    let px = ColorLut::build(&s).map(0xFF0000);
    assert!((px >> 8) & 0xFF > 0x20 && px >> 16 < 0xFF, "{px:06x}");
    s = Settings { color_profile: config::ColorProfile::Gba, ..Settings::default() };
    let lut = ColorLut::build(&s);
    assert_eq!(lut.map(0xFFFFFF), 0xFFFFFF); // branco preservado
    let px = lut.map(0x808080);
    assert!(px < 0x808080 && px > 0x606060, "{px:06x}"); // meio-tom escurece
    assert!(!Settings::default().color_active());
    assert!(s.color_active());
}

#[test]
fn filtro_lcd_grade_e_scanlines() {
    // Desligado: tudo transparente.
    assert!(filter_pixels(480, 320, 240, 160, 0, 0).iter().all(|&p| p == 0));
    // Grade 30% em 2x: borda do pixel escura, centro limpo.
    let px = filter_pixels(480, 320, 240, 160, 30, 0);
    assert_eq!(px[0] >> 24, 130); // canto: grade nos dois eixos combinados
    assert_eq!(px[1] >> 24, 76); // linha horizontal da grade
    assert_eq!(px[480] >> 24, 76); // linha vertical da grade continua
    assert_eq!(px[481] >> 24, 0); // centro do pixel de origem, limpo
    assert_eq!(px[2 * 480 + 1] >> 24, 76); // borda horizontal do próximo pixel
    // Scanlines só no eixo horizontal.
    let px = filter_pixels(480, 320, 240, 160, 0, 40);
    assert_eq!(px[0] >> 24, 102);
    assert_eq!(px[1] >> 24, 102);
    assert_eq!(px[480] >> 24, 0);
    // Escala 1x: sem espaço pra grade.
    assert!(filter_pixels(240, 160, 240, 160, 60, 60).iter().all(|&p| p == 0));
}

#[test]
fn menu_abas_e_ajuste_video() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    let canvas = Canvas::new();
    app.menu_open = true;
    app.tab = TAB_JOGO;
    app.handle_action(Action::TabNext, &canvas);
    assert_eq!(app.tab, TAB_SISTEMA);
    app.handle_action(Action::TabPrev, &canvas);
    app.handle_action(Action::TabPrev, &canvas);
    assert_eq!(app.tab, TAB_CONTROLES);
    // Linha de informação não ajusta nem quebra.
    app.handle_action(Action::Right, &canvas);
    app.handle_action(Action::Confirm, &canvas);
    // Vídeo: escala cicla e persiste; valor mostra o fator inteiro.
    app.tab = TAB_VIDEO;
    app.selected[TAB_VIDEO] = 0;
    assert_eq!(app.menu_row(TAB_VIDEO, 0).1, "Inteira 2×");
    app.menu_adjust(1);
    assert_eq!(app.settings.scale, ScaleMode::Preencher);
    assert_eq!(f.app(Kind::Gba).settings.scale, ScaleMode::Preencher);
    // Restaurar padrões volta ao neutro e grava.
    app.tab = TAB_SISTEMA;
    app.selected[TAB_SISTEMA] = 2;
    app.menu_confirm(&canvas);
    assert_eq!(app.settings, Settings::default());
    assert_eq!(f.app(Kind::Gba).settings, Settings::default());
}

#[test]
#[ignore = "bench manual: cargo test --release -- --ignored bench_video --nocapture"]
fn bench_video() {
    // Custo por quadro dos ajustes de vídeo no caminho nativo:
    // conversão LUT 240x160 e geração do filtro (só ao mudar).
    let s = Settings {
        color_profile: config::ColorProfile::Gba,
        lcd_grid: 30,
        scanlines: 20,
        ..Settings::default()
    };
    let t = Instant::now();
    let lut = ColorLut::build(&s);
    println!("LUT build: {:?}", t.elapsed());
    let fb: Vec<u32> = (0..240 * 160).map(|i| (i * 2654435761) & 0xFFFFFF).collect();
    let mut out = Vec::with_capacity(fb.len());
    let t = Instant::now();
    for _ in 0..600 {
        out.clear();
        out.extend(fb.iter().map(|&px| lut.map(px)));
        std::hint::black_box(&out);
    }
    println!("LUT 600 quadros: {:?} ({:.3} ms/quadro)", t.elapsed(), t.elapsed().as_secs_f64() * 1000.0 / 600.0);
    assert_eq!(out.len(), fb.len());
    let t = Instant::now();
    let px = filter_pixels(480, 320, 240, 160, 30, 20);
    println!("filtro 480x320 gerar: {:?} ({} px)", t.elapsed(), px.len());
}

#[test]
fn importa_srm_do_retroarch_sem_tocar_no_original() {
    // Caso Sword of Mana: ROM .gba.7z, save do RetroArch .gba.srm.
    let f = Fixture::new();
    let dir = f.0.parent().unwrap();
    let rom_path = dir.join("Sword of Mana.gba.7z");
    let srm = dir.join("Sword of Mana.gba.srm");
    let sav = dir.join("Sword of Mana.gba.sav");
    let data: Vec<u8> = (0..32768).map(|i| (i % 251) as u8).collect();
    fs::write(&srm, &data).unwrap();
    let rom = vec![0u8; 0x8000];
    let app = App::new(rom.into(), Kind::Gba, rom_path, &f.opts()).unwrap();
    assert!(app.message.contains("importado"), "{}", app.message);
    assert_eq!(app.sys.save_ram(), &data[..]); // progresso carregado
    assert_eq!(fs::read(&sav).unwrap(), data); // .sav criado idêntico
    assert_eq!(fs::read(dir.join("Sword of Mana.gba.sav.bak")).unwrap(), data);
    assert_eq!(fs::read(&srm).unwrap(), data); // original intacto
    drop(app);
    // Reabrir: agora há .sav, nada é reimportado nem alterado.
    let rom = vec![0u8; 0x8000];
    let app = App::new(rom.into(), Kind::Gba, dir.join("Sword of Mana.gba.7z"), &f.opts()).unwrap();
    assert!(app.message.is_empty(), "{}", app.message);
    assert_eq!(fs::read(&sav).unwrap(), data);
    assert_eq!(fs::read(&srm).unwrap(), data);
}

#[test]
fn srm_nunca_sobrescreve_sav_existente() {
    let f = Fixture::new();
    let sav = f.0.with_extension("sav");
    let srm = f.0.with_extension("srm");
    fs::write(&sav, vec![7u8; 32768]).unwrap();
    fs::write(&srm, vec![9u8; 32768]).unwrap();
    let app = f.app(Kind::Gba);
    assert_eq!(app.sys.save_ram(), &vec![7u8; 32768][..]); // vale o .sav
    assert_eq!(fs::read(&sav).unwrap(), vec![7u8; 32768]); // intacto
    assert_eq!(fs::read(&srm).unwrap(), vec![9u8; 32768]); // intacto
    assert!(!app.message.contains("importado"));
}

#[test]
fn srm_tamanho_errado_e_recusado() {
    let f = Fixture::new();
    let sav = f.0.with_extension("sav");
    let srm = f.0.with_extension("srm");
    fs::write(&srm, vec![3u8; 1000]).unwrap(); // não é SRAM/Flash/EEPROM
    let app = f.app(Kind::Gba);
    assert!(app.message.contains("incompatível"), "{}", app.message);
    assert!(!sav.exists(), "não pode criar .sav de save inválido");
    assert_eq!(fs::read(&srm).unwrap(), vec![3u8; 1000]); // intacto
    assert!(app.sys.save_ram().iter().all(|&b| b != 3)); // nada foi carregado
}

#[test]
fn srm_com_rodape_rtc_importa_sem_o_rodape() {
    let f = Fixture::new();
    let sav = f.0.with_extension("sav");
    let srm = f.0.with_extension("srm");
    let mut data = vec![5u8; 32768];
    data.extend_from_slice(&[0xEE; 48]); // rodapé RTC do mGBA/VBA
    fs::write(&srm, &data).unwrap();
    let app = f.app(Kind::Gba);
    assert!(app.message.contains("importado"), "{}", app.message);
    assert_eq!(fs::read(&sav).unwrap(), vec![5u8; 32768]);
    assert_eq!(fs::read(&srm).unwrap(), data); // original intacto
}

#[test]
fn srm_preenchido_128kib_importa_so_o_prefixo() {
    // Caso real Sword of Mana: .srm de 131072 bytes num chip SRAM de
    // 32768, excedente todo 0xFF (RetroArch preenche até 128 KiB).
    let f = Fixture::new();
    let dir = f.0.parent().unwrap();
    let rom_path = dir.join("Sword of Mana.gba.7z");
    let srm = dir.join("Sword of Mana.gba.srm");
    let sav = dir.join("Sword of Mana.gba.sav");
    let data: Vec<u8> = (0..32768).map(|i| (i % 251) as u8).collect();
    let mut padded = data.clone();
    padded.resize(131072, 0xFF);
    fs::write(&srm, &padded).unwrap();
    let rom = vec![0u8; 0x8000];
    let app = App::new(rom.into(), Kind::Gba, rom_path, &f.opts()).unwrap();
    assert!(app.message.contains("importado"), "{}", app.message);
    assert_eq!(app.sys.save_ram(), &data[..]); // progresso carregado
    assert_eq!(fs::read(&sav).unwrap(), data); // só o prefixo
    assert_eq!(fs::read(dir.join("Sword of Mana.gba.sav.bak")).unwrap(), data);
    assert_eq!(fs::read(&srm).unwrap(), padded); // original intacto
}

#[test]
fn srm_preenchido_com_zeros_e_conteiner_vbam_importa() {
    // 139264 = contêiner fixo do VBA-M; excedente uniforme 0x00.
    let f = Fixture::new();
    let sav = f.0.with_extension("sav");
    let srm = f.0.with_extension("srm");
    let mut data = vec![6u8; 32768];
    data.resize(139264, 0x00);
    fs::write(&srm, &data).unwrap();
    let app = f.app(Kind::Gba);
    assert!(app.message.contains("importado"), "{}", app.message);
    assert_eq!(fs::read(&sav).unwrap(), vec![6u8; 32768]);
    assert_eq!(fs::read(&srm).unwrap(), data); // original intacto
}

#[test]
fn srm_com_dado_real_alem_do_chip_e_recusado() {
    // Excedente com dado de verdade não é preenchimento: recusa sem
    // criar .sav e sem tocar no .srm.
    let f = Fixture::new();
    let sav = f.0.with_extension("sav");
    let srm = f.0.with_extension("srm");
    let mut data = vec![5u8; 32768];
    data.resize(131072, 0xFF);
    data[40000] = 0x42; // dado real além do tamanho do chip
    fs::write(&srm, &data).unwrap();
    let app = f.app(Kind::Gba);
    assert!(app.message.contains("incompatível"), "{}", app.message);
    assert!(!sav.exists(), "não pode criar .sav de save inválido");
    assert_eq!(fs::read(&srm).unwrap(), data); // intacto
    assert!(app.sys.save_ram().iter().all(|&b| b != 5)); // nada carregado
}

#[test]
fn srm_importa_sem_hard_link_exfat() {
    // Caso real R36S: /roms é exFAT, sem hard link (EPERM). A
    // importação precisa cair para reserva create_new + rename,
    // sem sobrescrever nada e com .srm intacto.
    let f = Fixture::new();
    let sav = f.0.with_extension("sav");
    let srm = f.0.with_extension("srm");
    let data: Vec<u8> = (0..32768).map(|i| (i % 251) as u8).collect();
    let mut padded = data.clone();
    padded.resize(131072, 0xFF); // como o Sword of Mana do Marcelo
    fs::write(&srm, &padded).unwrap();
    let sys = crate::make_system(vec![0u8; 0x8000], Kind::Gba);
    let sem_link = |_: &Path, _: &Path| {
        Err(std::io::Error::from_raw_os_error(1)) // EPERM, como exFAT
    };
    match storage::import_srm_with(&f.0, &sav, sys.as_ref(), &sem_link) {
        storage::SrmImport::Imported(bytes) => assert_eq!(bytes, data),
        _ => panic!("importação sem hard link deveria funcionar"),
    }
    assert_eq!(fs::read(&sav).unwrap(), data);
    assert_eq!(fs::read(f.0.with_extension("sav.bak")).unwrap(), data);
    assert_eq!(fs::read(&srm).unwrap(), padded); // original intacto
    // Sem temporário esquecido na pasta.
    let leftovers: Vec<_> = fs::read_dir(f.0.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn srm_sem_hard_link_nao_sobrescreve_sav_que_surgiu() {
    // Mesmo no fallback exFAT: se um .sav surgir, nada é sobrescrito.
    let f = Fixture::new();
    let sav = f.0.with_extension("sav");
    let srm = f.0.with_extension("srm");
    fs::write(&sav, vec![7u8; 32768]).unwrap();
    fs::write(&srm, vec![9u8; 32768]).unwrap();
    let sys = crate::make_system(vec![0u8; 0x8000], Kind::Gba);
    let sem_link = |_: &Path, _: &Path| Err(std::io::Error::from_raw_os_error(1));
    assert!(matches!(
        storage::import_srm_with(&f.0, &sav, sys.as_ref(), &sem_link),
        storage::SrmImport::None
    ));
    assert_eq!(fs::read(&sav).unwrap(), vec![7u8; 32768]); // intacto
    assert_eq!(fs::read(&srm).unwrap(), vec![9u8; 32768]); // intacto
}

#[test]
fn audio_volume_mono_latencia() {
    // Volume/mono (task 66)
    let mut s = vec![1000, -1000, 2000, 0];
    aplicar_volume_mono(&mut s, 100, false);
    assert_eq!(s, vec![1000, -1000, 2000, 0]);
    aplicar_volume_mono(&mut s, 50, false);
    assert_eq!(s, vec![500, -500, 1000, 0]);
    let mut m = vec![1000, -1000, 2000, 0];
    aplicar_volume_mono(&mut m, 100, true);
    assert_eq!(m, vec![0, 0, 1000, 1000]);
    let mut z = vec![1000, 1000];
    aplicar_volume_mono(&mut z, 0, false);
    assert_eq!(z, vec![0, 0]);
    // Latência alvo muda a meta da deriva e o teto de limpeza.
    let samples: Vec<i16> = (0..200).collect();
    let mut out = Vec::new();
    ajustar_audio_alvo(&samples, 100.0, 100.0, &mut out);
    assert_eq!(out, samples);
    ajustar_audio_alvo(&samples, 200.0, 100.0, &mut out);
    assert_eq!(out.len(), 198);
    assert_eq!(fila_para_ajuste_alvo(900.0, 100.0), 100.0);
    assert_eq!(teto_fila_ms(50.0), 250.0);
    assert_eq!(teto_fila_ms(100.0), 500.0);
    assert!(!audio_ready_alvo(4095, 20));
    assert!(audio_ready_alvo(4096, 20));
    assert!(!audio_ready_alvo(8192, 100));
    assert!(audio_ready_alvo(17640, 100));
    // Config roundtrip dos campos novos + limites
    let mut cfg = Settings::default();
    cfg.apply_text("volume=250\nmono=sim\nlatencia_audio=999\n");
    assert_eq!((cfg.volume, cfg.mono, cfg.audio_latency_ms), (100, true, 150));
    cfg.apply_text("volume=30\nlatencia_audio=5\n");
    assert_eq!((cfg.volume, cfg.audio_latency_ms), (30, 20));
    let mut back = Settings::default();
    back.apply_text(&cfg.to_text());
    assert_eq!(back, cfg);
}

#[test]
fn banco_de_cheats_casa_por_codigo_crc_e_nome() {
    let f = Fixture::new();
    let dir = f.0.parent().unwrap().join("cheats");
    fs::create_dir_all(dir.join("gba")).unwrap();
    fs::write(
        dir.join("gba/TEST.txt"),
        "Vida infinita\t02000018 0000270F\nQuebrado\tZZZZ\n",
    )
    .unwrap();
    fs::write(dir.join("indice.txt"), "gba:TEST\tgba/TEST.txt\n").unwrap();
    let mut rom = vec![0u8; 0x8000];
    rom[0xAC..0xB0].copy_from_slice(b"TEST");
    let entries = cheats::load_bank_from(
        std::slice::from_ref(&dir), &rom, Kind::Gba, &f.0,
    );
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "Vida infinita");
    // CRC32 casa mesmo sem código de cartucho no índice.
    let crc = crate::archive::crc32(&rom);
    fs::write(
        dir.join("indice.txt"),
        format!("crc:{crc:08x}\tgba/TEST.txt\n"),
    )
    .unwrap();
    assert_eq!(
        cheats::load_bank_from(std::slice::from_ref(&dir), &rom, Kind::Gba, &f.0).len(),
        1
    );
    // Nome do arquivo como último recurso (ROM compactada idem).
    fs::write(dir.join("indice.txt"), "nome:teste\tgba/TEST.txt\n").unwrap();
    assert_eq!(
        cheats::load_bank_from(std::slice::from_ref(&dir), &rom, Kind::Gba, &f.0).len(),
        1
    );
    // Sem casamento: banco vazio, sem erro.
    fs::write(dir.join("indice.txt"), "gba:XXXX\tgba/TEST.txt\n").unwrap();
    assert!(cheats::load_bank_from(
        std::slice::from_ref(&dir), &rom, Kind::Gba, &f.0
    ).is_empty());
}

#[test]
fn conversor_cht_descarta_nao_suportado() {
    let cht = r#"
cheats = 3
cheat0_desc = "Dinheiro infinito"
cheat0_code = "02000018 0000270F+82000020 1234"
cheat0_enable = false
cheat1_desc = "Criptografado"
cheat1_code = "DEAD BEEF"
cheat2_desc = "Sem espaco"
cheat2_code = "020000180000270F"
"#;
    let entries = cheats::parse_cht(cht, Kind::Gba);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].name, "Dinheiro infinito");
    assert_eq!(entries[0].codes.len(), 2);
    assert_eq!(entries[1].codes, vec!["02000018 0000270F"]);
    // GB: GameShark entra, Game Genie (patch de ROM) não.
    let gb = "cheat0_desc = \"Vidas\"\ncheat0_code = \"0105C0FF\"\n              cheat1_desc = \"Genie\"\ncheat1_code = \"ABC-DEF-GHI\"\n";
    let entries = cheats::parse_cht(gb, Kind::Gb);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].codes, vec!["0105C0FF"]);
}

#[test]
fn menu_audio_ajusta_e_persiste() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.tab = TAB_AUDIO;
    app.selected[TAB_AUDIO] = 1; // Volume
    app.menu_adjust(-1);
    assert_eq!(app.settings.volume, 95);
    app.selected[TAB_AUDIO] = 2; // Canais
    app.menu_adjust(1);
    assert!(app.settings.mono);
    app.selected[TAB_AUDIO] = 3; // Latência
    app.menu_adjust(1);
    assert_eq!(app.settings.audio_latency_ms, 60);
    let reopened = f.app(Kind::Gba);
    assert_eq!(reopened.settings.volume, 95);
    assert!(reopened.settings.mono);
    assert_eq!(reopened.settings.audio_latency_ms, 60);
}

#[test]
fn rewind_anel_captura_volta_e_preserva_bateria() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    // Captura inicial da abertura já está no anel.
    assert_eq!(app.rewind_ring.len(), 1);
    let n = app.sys.save_ram().len();
    app.sys.load_save_ram(&vec![1; n]);
    app.rewind_push();
    app.sys.load_save_ram(&vec![2; n]);
    assert!(app.save_battery());
    // Voltar não reverte a bateria atual nem toca no .sav.
    assert!(app.rewind_pop());
    assert_eq!(app.sys.save_ram(), vec![2; n]);
    assert_eq!(fs::read(f.0.with_extension("sav")).unwrap(), vec![2; n]);
    // Intervalo: só captura quando acumula o bastante.
    let before = app.rewind_ring.len();
    app.rewind_tick(29);
    assert_eq!(app.rewind_ring.len(), before);
    app.rewind_tick(1);
    assert_eq!(app.rewind_ring.len(), before + 1);
    // Teto de RAM: empurrar muito não passa de 24 MiB.
    for _ in 0..80 {
        app.rewind_push();
    }
    assert!(app.rewind_bytes <= REWIND_MAX_BYTES);
    assert!(app.rewind_ring.len() <= REWIND_MAX_STATES);
    // Reset limpa o anel antigo (sobra só a captura do boot).
    app.reset();
    assert_eq!(app.rewind_ring.len(), 1);
    // Desligado: não captura nem volta.
    app.settings.rewind = false;
    app.rewind_clear();
    app.rewind_tick(120);
    assert!(app.rewind_ring.is_empty());
    assert!(!app.rewind_pop());
}

#[test]
fn hardcore_bloqueia_load_cheat_rewind_e_camera_lenta() {
    let f = Fixture::new();
    fs::write(f.0.with_extension("cheats"), "02000018 0000270F # teste\n").unwrap();
    fs::write(
        config::per_game_path(&f.0),
        "hardcore=sim\nvelocidade=0\nrewind=sim\n",
    )
    .unwrap();
    let mut app = f.app(Kind::Gba);
    assert!(app.hardcore);
    assert_eq!(app.settings.speed, 1); // câmera lenta forçada pra 1x
    assert!(app.rewind_ring.is_empty()); // anel nem nasce
    app.rewind_tick(120);
    assert!(app.rewind_ring.is_empty());
    assert!(!app.rewind_pop());
    // Load de slot bloqueado mesmo com estado válido no disco.
    fs::write(app.state_path(), app.sys.save_state()).unwrap();
    app.load_state();
    assert!(app.message.contains("bloqueado"), "{}", app.message);
    assert!(!app.menu_open);
    // Cheat bloqueado: nem a lista abre.
    app.menu_open = true;
    app.open_cheat_list();
    assert!(!app.cheat_list_open);
    app.toggle_cheat();
    assert!(app.message.contains("bloqueados"), "{}", app.message);
    assert!(!app.cheats[0].on);
    // Restaurar backup bloqueado.
    app.restore_backup();
    assert!(app.message.contains("bloqueado"), "{}", app.message);
    // Velocidade nunca cai pra câmera lenta no hardcore.
    app.tab = TAB_JOGO;
    app.selected[TAB_JOGO] = 5; // Velocidade
    for _ in 0..6 {
        app.menu_adjust(-1);
        assert!(app.settings.speed >= 1);
    }
    // Menu mostra as travas.
    assert_eq!(app.menu_row(TAB_JOGO, 10).1, "Ligado");
    assert!(app.menu_row(TAB_JOGO, 7).1.contains("Bloqueado"));
    assert!(app.menu_row(TAB_CONTROLES, 4).1.contains("Bloqueado"));
}

#[test]
fn hardcore_so_muda_com_reset_confirmado_e_persiste_por_jogo() {
    let f = Fixture::new();
    // Global com hardcore=sim NÃO liga pra biblioteca inteira.
    let global = f.0.parent().unwrap().join("capixaba-emu.cfg");
    fs::write(&global, "hardcore=sim\n").unwrap();
    let mut app = f.app(Kind::Gba);
    assert!(!app.hardcore);
    app.menu_open = true;
    // Primeira confirmação só pede; segunda entra e reinicia.
    app.tab = TAB_JOGO;
    app.selected[TAB_JOGO] = 10; // Modo hardcore
    app.menu_confirm(&Canvas::new());
    assert!(!app.hardcore && app.confirm_hardcore);
    // Navegar cancela a confirmação pendente.
    app.handle_action(Action::Down, &Canvas::new());
    assert!(!app.confirm_hardcore && !app.hardcore);
    app.selected[TAB_JOGO] = 10;
    app.menu_confirm(&Canvas::new());
    app.menu_confirm(&Canvas::new());
    assert!(app.hardcore && app.settings.hardcore);
    assert!(app.rewind_ring.is_empty());
    assert!(!app.menu_open); // reset fecha o menu
    // Persistiu por jogo (só a linha) e reabre em hardcore.
    let per_game = fs::read_to_string(config::per_game_path(&f.0)).unwrap();
    assert!(per_game.contains("hardcore=sim"), "{per_game}");
    assert!(f.app(Kind::Gba).hardcore);
    // Salvar ajustes no global não apaga o hardcore do jogo.
    app.scope = Scope::Global;
    app.tab = TAB_VIDEO;
    app.selected[TAB_VIDEO] = 3;
    app.menu_adjust(1);
    assert!(fs::read_to_string(&global).unwrap().contains("hardcore=nao"));
    assert!(f.app(Kind::Gba).hardcore);
    // Sair também exige confirmação + reset.
    app.menu_open = true;
    app.tab = TAB_JOGO;
    app.selected[TAB_JOGO] = 10;
    app.menu_confirm(&Canvas::new());
    assert!(app.hardcore);
    app.menu_confirm(&Canvas::new());
    assert!(!app.hardcore);
    assert!(!f.app(Kind::Gba).hardcore);
    assert_eq!(app.rewind_ring.len(), 1); // captura do boot de volta
}

#[test]
fn config_rewind_hardcore_e_camera_lenta() {
    let mut s = Settings::default();
    assert!(s.rewind && s.rewind_interval == 30 && !s.hardcore);
    s.apply_text("rewind=nao\nrewind_intervalo=999\nhardcore=sim\nvelocidade=0\n");
    assert!(!s.rewind && s.rewind_interval == 120 && s.hardcore && s.speed == 0);
    let mut back = Settings::default();
    back.apply_text(&s.to_text());
    assert_eq!(back, s);
}

#[test]
#[ignore = "bench manual: cargo test --release -- --ignored bench_rewind --nocapture"]
fn bench_rewind() {
    // Custo de capturar (serializar+selar) e de voltar, por sistema.
    for kind in [Kind::Gb, Kind::Gbc, Kind::Gba] {
        let f = Fixture::new();
        let mut app = f.app(kind);
        for _ in 0..60 {
            app.sys.run_frame();
        }
        let state_len = app.sys.save_state().len();
        let t = std::time::Instant::now();
        for _ in 0..200 {
            app.rewind_push();
        }
        let push_ms = t.elapsed().as_secs_f64() * 1000.0 / 200.0;
        let t = std::time::Instant::now();
        let mut pops = 0;
        while app.rewind_pop() {
            pops += 1;
        }
        let pop_ms = t.elapsed().as_secs_f64() * 1000.0 / pops.max(1) as f64;
        println!(
            "{kind:?}: estado {state_len} B, captura {push_ms:.3} ms \
             (amortizado {:.4} ms/quadro no intervalo 30), voltar {pop_ms:.3} ms, \
             anel {} estados / {} KiB",
            push_ms / 30.0,
            pops,
            app.rewind_bytes / 1024
        );
    }
}

#[test]
fn selo_antigo_de_savestate_continua_aceito() {
    // Estados até a 0.19.0 selavam com FNV byte a byte; a leitura
    // aceita os dois selos (o novo é por palavra, pro rewind).
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    let mut state = app.sys.save_state();
    let n = state.len() - 8;
    let legacy = crate::fingerprint(&state[..n]);
    state[n..].copy_from_slice(&legacy.to_le_bytes());
    assert!(app.sys.load_state(&state));
    // Selo adulterado continua recusado.
    state[n] ^= 1;
    assert!(!app.sys.load_state(&state));
}

#[test]
fn navegador_lista_busca_favoritos_e_recentes() {
    let f = Fixture::new();
    let dir = f.0.parent().unwrap().to_path_buf();
    let roms = dir.join("roms");
    fs::create_dir_all(roms.join("sub")).unwrap();
    fs::write(roms.join("Zelda Ária.gba"), [0u8; 8]).unwrap();
    fs::write(roms.join("mario.gb"), [0u8; 8]).unwrap();
    fs::write(roms.join("sub").join("metroid.gbc.7z"), [0u8; 8]).unwrap();
    fs::write(roms.join("leia-me.txt"), [0u8; 8]).unwrap();
    let lib_path = dir.join("capixaba-biblioteca.txt");
    let mut browser = Browser::new(Library::load(lib_path.clone()), Some(roms.clone()));
    // Pastas primeiro, depois ROMs; .txt fora.
    let names: Vec<&str> = browser.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["sub", "mario.gb", "Zelda Ária.gba"]);
    assert_eq!(browser.entries[2].system_label(), "GBA");
    // Busca sem acento acha recursivo na subpasta.
    for ch in "metroid".chars() {
        browser.type_query(ch);
    }
    assert_eq!(browser.entries.len(), 1);
    assert!(browser.entries[0].name.ends_with(".7z"));
    assert!(browser.back()); // limpa busca
    for ch in "aria".chars() {
        browser.type_query(ch);
    }
    assert_eq!(browser.entries.len(), 1);
    assert!(browser.back());
    // Favoritar persiste e aparece no modo Favoritos.
    browser.selected = 2;
    browser.toggle_favorite_selected();
    assert!(browser.library.is_favorite(&roms.join("Zelda Ária.gba")));
    browser.set_mode(BrowserMode::Favoritos);
    assert_eq!(browser.entries.len(), 1);
    let chosen = browser.activate().unwrap();
    assert!(chosen.ends_with("Zelda Ária.gba"));
    // Recentes: topo sem duplicar, sobrevive a recarregar do disco.
    let mut library = Library::load(lib_path.clone());
    library.touch_recent(&roms.join("mario.gb"));
    library.touch_recent(&chosen);
    library.touch_recent(&roms.join("mario.gb"));
    library.save().unwrap();
    let reloaded = Library::load(lib_path);
    assert_eq!(reloaded.recents.len(), 2);
    assert!(reloaded.recents[0].ends_with("mario.gb"));
    assert_eq!(reloaded.favorites.len(), 1);
    assert_eq!(reloaded.last_dir.as_deref(), Some(roms.as_path()));
}

#[test]
fn navegador_entra_em_pasta_e_volta() {
    let f = Fixture::new();
    let dir = f.0.parent().unwrap().to_path_buf();
    let roms = dir.join("roms");
    fs::create_dir_all(roms.join("gba")).unwrap();
    fs::write(roms.join("gba").join("jogo.gba.zip"), [0u8; 8]).unwrap();
    let mut browser = Browser::new(
        Library::load(dir.join("capixaba-biblioteca.txt")),
        Some(roms.clone()),
    );
    assert_eq!(browser.entries.len(), 1);
    assert!(browser.activate().is_none()); // entrou na pasta
    assert_eq!(browser.entries.len(), 1);
    assert_eq!(browser.entries[0].system_label(), "ZIP");
    assert!(browser.back());
    assert_eq!(browser.dir.as_deref(), Some(roms.as_path()));
    // Sobe até a raiz do filesystem e cai na tela inicial.
    for _ in 0..16 {
        if browser.dir.is_none() {
            break;
        }
        assert!(browser.back());
    }
    assert!(browser.dir.is_none());
    assert!(!browser.back()); // topo: sair
}

#[test]
fn capas_locais_bmp_e_ppm() {
    let f = Fixture::new();
    let dir = f.0.parent().unwrap().to_path_buf();
    let rom = dir.join("jogo.gba");
    fs::write(&rom, [0u8; 8]).unwrap();
    // PPM 2x1 vermelho/verde.
    let mut ppm = b"P6\n2 1\n255\n".to_vec();
    ppm.extend_from_slice(&[255, 0, 0, 0, 255, 0]);
    fs::write(dir.join("jogo.ppm"), ppm).unwrap();
    let cover = browser::cover_path(&rom).unwrap();
    let (w, h, px) = browser::decode_cover(&cover).unwrap();
    assert_eq!((w, h), (2, 1));
    assert_eq!(px, [0xFF0000, 0x00FF00]);
    // BMP 24bpp 1x1 azul (linha de baixo pra cima, stride 4).
    let mut bmp = vec![0u8; 54 + 4];
    bmp[0..2].copy_from_slice(b"BM");
    bmp[10..14].copy_from_slice(&54u32.to_le_bytes());
    bmp[18..22].copy_from_slice(&1i32.to_le_bytes());
    bmp[22..26].copy_from_slice(&1i32.to_le_bytes());
    bmp[28..30].copy_from_slice(&24u16.to_le_bytes());
    bmp[54..57].copy_from_slice(&[255, 0, 0]); // BGR azul
    fs::write(dir.join("jogo.bmp"), bmp).unwrap();
    let cover = browser::cover_path(&rom).unwrap();
    assert!(cover.ends_with("jogo.bmp")); // bmp tem prioridade
    let (w, h, px) = browser::decode_cover(&cover).unwrap();
    assert_eq!((w, h, px), (1, 1, vec![0x0000FF]));
    // PNG é detectada, mas ainda não decodifica (sem crate).
    fs::remove_file(dir.join("jogo.bmp")).unwrap();
    fs::remove_file(dir.join("jogo.ppm")).unwrap();
    fs::write(dir.join("jogo.png"), [0u8; 8]).unwrap();
    let cover = browser::cover_path(&rom).unwrap();
    assert!(browser::decode_cover(&cover).is_none());
}

#[test]
fn eventos_touch_e_mouse_offsets_e_filtro() {
    // SDL_TouchFingerEvent: fingerId em 16, x/y normalizados em 24/28.
    let mut ev = [0u8; 56];
    ev[16..24].copy_from_slice(&7i64.to_le_bytes());
    ev[24..28].copy_from_slice(&0.5f32.to_le_bytes());
    ev[28..32].copy_from_slice(&0.25f32.to_le_bytes());
    assert_eq!(finger_event(&ev), (7, 0.5, 0.25));
    // Mouse real esquerdo: which=0, button=1, x/y em 20/24.
    let mut ev = [0u8; 56];
    ev[16] = 1;
    ev[20..24].copy_from_slice(&592i32.to_le_bytes());
    ev[24..28].copy_from_slice(&366i32.to_le_bytes());
    assert_eq!(mouse_event(&ev, true), Some((592, 366)));
    // Mouse sintetizado de toque (which=SDL_TOUCH_MOUSEID): fora.
    ev[12..16].copy_from_slice(&SDL_TOUCH_MOUSEID.to_le_bytes());
    assert_eq!(mouse_event(&ev, true), None);
    // Botão direito e motion sem esquerdo segurado: fora.
    let mut ev = [0u8; 56];
    ev[16] = 3;
    assert_eq!(mouse_event(&ev, true), None);
    ev[16] = 0;
    assert_eq!(mouse_event(&ev, false), None);
    ev[16] = 1;
    assert!(mouse_event(&ev, false).is_some());
}

/// Screenshot manual do layout touch (paisagem/retrato) pra
/// conferência visual: CAPIXABA_TOUCH_SHOT=/tmp/touch cargo test
/// --lib screenshot_touch -- --ignored
#[test]
#[ignore]
fn screenshot_touch_layouts() {
    let prefix = std::env::var("CAPIXABA_TOUCH_SHOT").unwrap_or_else(|_| "/tmp/touch".into());
    for (name, lw, lh) in [("paisagem", 1067, 480), ("retrato", 640, 853)] {
        let f = Fixture::new();
        let mut app = f.app(Kind::Gba);
        app.touch_visible = true;
        app.set_touch_layout(lw, lh);
        let mut canvas = Canvas::sized(lw as usize, lh as usize);
        canvas.fill(0x101418);
        let (ox, oy) = touch::origin(lw, lh);
        // Área do jogo 640x480 com degradê simples.
        for y in 0..480 {
            for x in 0..640 {
                let r = (x * 255 / 640) as u32;
                let g = (y * 255 / 480) as u32;
                canvas.px[(oy as usize + y) * lw as usize + ox as usize + x] =
                    (r << 16) | (g << 8) | 0x60;
            }
        }
        app.draw_touch(&mut canvas);
        let mut ppm = format!("P6\n{lw} {lh}\n255\n").into_bytes();
        for px in &canvas.px {
            ppm.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        std::fs::write(format!("{prefix}-{name}.ppm"), ppm).unwrap();
    }
}
