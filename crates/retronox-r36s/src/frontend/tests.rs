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

fn menu_labels(app: &App, tab: usize) -> Vec<String> {
    (0..app.menu_rows(tab)).map(|r| app.menu_row(tab, r).0).collect()
}

fn menu_value(app: &App, tab: usize, label: &str) -> String {
    let row = menu_labels(app, tab)
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("linha {label} ausente em {:?}", menu_labels(app, tab)));
    app.menu_row(tab, row).1
}

/// Seleciona pelo rótulo, expandindo "Avançado" se a linha
/// estiver recolhida. Devolve o índice visível.
fn select_menu_label(app: &mut App, tab: usize, label: &str) -> usize {
    app.tab = tab;
    if !menu_labels(app, tab).iter().any(|l| l == label) {
        app.menu_advanced[tab] = true;
    }
    let row = menu_labels(app, tab)
        .iter()
        .position(|l| l == label)
        .unwrap_or_else(|| panic!("linha {label} ausente em {:?}", menu_labels(app, tab)));
    app.selected[tab] = row;
    row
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
    app.selected[TAB_JOGO] = 6; // Cheats (recolhido)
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
    assert_eq!(app.menu_row(TAB_JOGO, 6).1, "1/2 ligados");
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
    // Fila curta: deriva +0,5% e esticamento anti-underrun
    // progressivo abaixo de 25% do alvo (10/50 ms: +2% extra).
    ajustar_audio(&samples, 10.0, &mut out);
    assert_eq!(out.len(), 206);
    // Fila vazia (FPS baixo sustentado): estica ~+10,5% pra não
    // picotar; fila normal (33/50, regime de regime) quase intacta.
    ajustar_audio(&samples, 0.0, &mut out);
    assert_eq!(out.len(), 222);
    ajustar_audio(&samples, 33.0, &mut out);
    assert_eq!(out.len(), 202);
    // Bug: fila >250 ms é limpa e o ajuste vê a meta neutra.
    assert_eq!(fila_para_ajuste(900.0), 50.0);
    assert_eq!(fila_para_ajuste(120.0), 120.0);
    ajustar_audio(&samples, fila_para_ajuste(900.0), &mut out);
    assert_eq!(out, samples);
    // RSS legível no Linux e no Windows.
    #[cfg(any(target_os = "linux", windows))]
    assert!(rss_kb() > 0);
}

#[test]
fn audio_toca_em_toda_velocidade_sem_crescer_fila() {
    // Um quadro emulado ~738 pares (44,1 kHz / 59,73 Hz).
    let quadro: Vec<i16> = (0..738 * 2).map(|i| (i % 2000) as i16 - 1000).collect();
    let mut out = Vec::new();
    // 0,5×: duplica cada par (um quadro a cada 2 apresentações).
    audio_por_velocidade(&quadro, 0, &mut out);
    assert_eq!(out.len(), quadro.len() * 2);
    assert_eq!(&out[..4], &[quadro[0], quadro[1], quadro[0], quadro[1]]);
    // 1× intacto; 2×/4× comprime proporcional (não mudo).
    audio_por_velocidade(&quadro, 1, &mut out);
    assert_eq!(out, quadro);
    for (vel, esperado) in [(2u32, 738usize), (4, 738)] {
        let gerado: Vec<i16> = quadro.iter().cycle().take(quadro.len() * vel as usize).copied().collect();
        audio_por_velocidade(&gerado, vel, &mut out);
        assert_eq!(out.len(), esperado * 2, "{vel}×: um quadro de apresentação");
        assert!(out.iter().any(|&s| s != 0), "{vel}× não pode sair mudo");
    }
    // Média do bloco (passa-baixa), resto parcial incluído.
    audio_por_velocidade(&[100, -100, 300, -300, 50, 50], 2, &mut out);
    assert_eq!(out, vec![200, -200, 50, 50]);
    // Fila simulada: consumo de 738 pares/apresentação, 600
    // apresentações por velocidade — estável, sem limpar.
    for vel in [0u32, 1, 2, 4] {
        let mut fila = 0i64;
        let mut maior = 0i64;
        for apresentacao in 0..600 {
            let passos = match vel {
                0 => u32::from(apresentacao % 2 == 0),
                n => n,
            };
            if passos > 0 {
                let gerado: Vec<i16> = quadro.iter().cycle()
                    .take(quadro.len() * passos as usize).copied().collect();
                audio_por_velocidade(&gerado, vel, &mut out);
                fila += (out.len() / 2) as i64;
            }
            fila -= 738;
            maior = maior.max(fila);
            assert!(fila >= -738, "{vel}×: fila não pode esvaziar além de um quadro");
        }
        assert!(maior <= 738, "{vel}×: fila cresceu até {maior} pares");
    }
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
fn frameskip_velocidade_renderiza_so_o_ultimo_passo() {
    // Ligado (padrão): 2× renderiza 1 a cada 2 e 4× 1 a cada 4,
    // sempre o último passo — mesmo se o frameskip manual
    // pularia esse último.
    assert!(Settings::default().speed_frameskip);
    for steps in [2, 4] {
        for manual_skip_last in [false, true] {
            let skips: Vec<bool> = (0..steps)
                .map(|i| skip_render_for_step(i, steps, true, manual_skip_last))
                .collect();
            assert_eq!(skips.iter().filter(|&&s| !s).count(), 1, "{steps}×");
            assert_eq!(skips.iter().filter(|&&s| s).count(), (steps - 1) as usize);
            assert!(!skips[(steps - 1) as usize], "último apresentado {steps}×");
        }
        // Desligado: intermediários desenham; manual decide o último.
        let skips: Vec<bool> = (0..steps)
            .map(|i| skip_render_for_step(i, steps, false, false))
            .collect();
        assert!(skips.iter().all(|&s| !s), "desligado renderiza tudo {steps}×");
        let skips: Vec<bool> = (0..steps)
            .map(|i| skip_render_for_step(i, steps, false, true))
            .collect();
        assert!(skips[..(steps - 1) as usize].iter().all(|&s| !s));
        assert!(skips[(steps - 1) as usize]);
    }
    // 1×/0,5× não mudam: manual continua mandando no passo único.
    assert!(!skip_render_for_step(0, 1, true, false));
    assert!(skip_render_for_step(0, 1, true, true));

    // Menu Jogo › Frameskip 2x/4x alterna e persiste; config
    // antigo sem a chave nasce ligado.
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.hide_switch_game = false;
    app.menu_open = true;
    app.tab = TAB_JOGO;
    select_menu_label(&mut app, TAB_JOGO, "Frameskip 2x/4x");
    assert_eq!(menu_value(&app, TAB_JOGO, "Frameskip 2x/4x"), "Ligado");
    app.menu_adjust(1);
    assert!(!app.settings.speed_frameskip);
    assert_eq!(menu_value(&app, TAB_JOGO, "Frameskip 2x/4x"), "Desligado");
    assert!(!f.app(Kind::Gba).settings.speed_frameskip);
    let mut s = Settings::default();
    s.apply_text("frameskip_velocidade=nao\n");
    assert!(!s.speed_frameskip);
    let mut back = Settings::default();
    back.apply_text(&s.to_text());
    assert_eq!(back, s);
}

#[test]
fn frameskip_velocidade_preserva_estado_audio_e_quadro_final() {
    // Pular os intermediários não muda estado/áudio e o
    // framebuffer final é o do último passo, igual a renderizar
    // todos.
    for kind in [Kind::Gb, Kind::Gba] {
        for steps in [2, 4] {
            let f = Fixture::new();
            let mut a = f.app(kind);
            let mut b = f.app(kind);
            let (mut audio_a, mut audio_b) = (Vec::new(), Vec::new());
            for _ in 0..30 {
                for step_i in 0..steps {
                    a.sys.run_frame();
                    audio_a.extend(a.sys.take_audio());
                    b.sys.run_frame_skip_render(skip_render_for_step(
                        step_i, steps, true, true,
                    ));
                    audio_b.extend(b.sys.take_audio());
                }
            }
            assert_eq!(a.sys.save_state(), b.sys.save_state(), "{kind:?} {steps}×");
            assert_eq!(audio_a, audio_b, "{kind:?} {steps}×");
            assert_eq!(a.sys.framebuffer(), b.sys.framebuffer(), "{kind:?} {steps}×");
        }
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
    let lut = ColorLut::build(&Settings::default().color_params());
    assert_eq!(lut.map(0xFF0000), 0xFF0000);
    assert_eq!(lut.map(0x00FF00), 0x00FF00);
    assert_eq!(lut.map(0x808080), 0x848484);
    // Brilho 50% escurece; gamma 1.6 clareia o meio-tom.
    let mut s = Settings { brightness: 50, ..Settings::default() };
    assert!(ColorLut::build(&s.color_params()).map(0xFFFFFF) < 0x808080 + 0x010101);
    s = Settings { gamma_x10: 16, ..Settings::default() };
    assert!(ColorLut::build(&s.color_params()).map(0x808080) > 0x808080);
    // Saturação 50% aproxima os canais; perfil GBA escurece meios-tons.
    s = Settings { saturation: 50, ..Settings::default() };
    let px = ColorLut::build(&s.color_params()).map(0xFF0000);
    assert!((px >> 8) & 0xFF > 0x20 && px >> 16 < 0xFF, "{px:06x}");
    s = Settings { color_profile: config::ColorProfile::Gba, ..Settings::default() };
    let lut = ColorLut::build(&s.color_params());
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
    assert_eq!(app.tab, TAB_VIDEO);
    app.handle_action(Action::TabPrev, &canvas);
    app.handle_action(Action::TabPrev, &canvas);
    assert_eq!(app.tab, TAB_SISTEMA);
    // Linha sem ajuste não quebra.
    app.tab = TAB_CONTROLES;
    app.selected[TAB_CONTROLES] = 0; // Controle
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
fn menu_enxuto_recolhido_expandido_e_condicionais() {
    assert_eq!(TABS, ["JOGO", "VÍDEO", "ÁUDIO", "CONTROLES", "SISTEMA"]);
    assert_eq!(PlayOptions::default().start_tab, TAB_JOGO);
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.hide_switch_game = true; // R36S
    app.menu_open = true;
    // Recolhido: contagens e ordem exatas no R36S.
    assert_eq!(menu_labels(&app, TAB_JOGO), [
        "Continuar", "Salvar estado", "Carregar estado", "Slot",
        "Velocidade (R2)", "Frameskip", "Cheats", "Avançado",
    ]);
    assert_eq!(menu_labels(&app, TAB_VIDEO), [
        "Escala", "Posição vertical", "Suavização", "Filtro LCD",
        "Correção de cor", "Avançado",
    ]);
    assert_eq!(app.menu_rows(TAB_AUDIO), 4);
    assert_eq!(menu_labels(&app, TAB_CONTROLES), [
        "Controle", "Remapear botão", "Turbo X/Y", "Rewind", "Avançado",
    ]);
    assert_eq!(app.menu_rows(TAB_SISTEMA), 4);
    // Toggle por Confirm e por ‹ ›, seleção fica no expansor.
    app.tab = TAB_JOGO;
    app.selected[TAB_JOGO] = 7;
    app.menu_confirm(&Canvas::new());
    assert!(app.menu_advanced[TAB_JOGO]);
    assert_eq!(app.selected[TAB_JOGO], 7);
    assert_eq!(app.menu_rows(TAB_JOGO), 14); // sem Trocar, sem solar
    app.menu_adjust(-1);
    assert!(!app.menu_advanced[TAB_JOGO]);
    assert_eq!(app.menu_rows(TAB_JOGO), 8);
    assert_eq!(app.selected[TAB_JOGO], 7);
    // Navegação recolhida nunca cai em linha oculta.
    for _ in 0..16 {
        app.handle_action(Action::Down, &Canvas::new());
        assert!(app.selected[TAB_JOGO] < app.menu_rows(TAB_JOGO));
        assert_ne!(app.menu_logical_row(TAB_JOGO, app.selected[TAB_JOGO]), 1);
    }
    // Ajuste em linha deslocada (expandida) acerta o lógico.
    select_menu_label(&mut app, TAB_VIDEO, "Scanlines");
    app.menu_adjust(1);
    assert_eq!(app.settings.scanlines, 10);
    select_menu_label(&mut app, TAB_CONTROLES, "Intervalo do rewind");
    app.menu_confirm(&Canvas::new());
    assert_eq!(app.settings.rewind_interval, 60);
    // Paleta GB só em GB/GBC, dentro do Avançado de Vídeo.
    assert!(!menu_labels(&app, TAB_VIDEO).iter().any(|l| l == "Paleta GB"));
    let gb = f.app(Kind::Gbc);
    let mut gb = gb;
    gb.menu_advanced[TAB_VIDEO] = true;
    assert!(menu_labels(&gb, TAB_VIDEO).iter().any(|l| l == "Paleta GB"));
    assert_eq!(gb.menu_rows(TAB_VIDEO), 14);
    // Sensor solar só com sensor no cartucho.
    let mut rom = vec![0u8; 0x8000];
    rom[0xAC..0xB0].copy_from_slice(b"U32E");
    let mut boktai = App::new(rom.into(), Kind::Gba, f.0.clone(), &f.opts()).unwrap();
    boktai.hide_switch_game = true;
    assert!(!menu_labels(&boktai, TAB_JOGO).iter().any(|l| l.contains("Sensor solar")));
    boktai.menu_advanced[TAB_JOGO] = true;
    assert_eq!(boktai.menu_rows(TAB_JOGO), 15);
    assert_eq!(menu_labels(&boktai, TAB_JOGO).last().unwrap(), "Sensor solar (Boktai)");
    select_menu_label(&mut boktai, TAB_JOGO, "Sensor solar (Boktai)");
    boktai.menu_adjust(1);
    assert_eq!(boktai.settings.solar_level, 6);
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
    let lut = ColorLut::build(&s.color_params());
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
    let sys = capixaba_emu::make_system(vec![0u8; 0x8000], Kind::Gba);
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
    let sys = capixaba_emu::make_system(vec![0u8; 0x8000], Kind::Gba);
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
    let crc = capixaba_frontend::archive::crc32(&rom);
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
    app.selected[TAB_JOGO] = 4; // Velocidade (recolhido)
    for _ in 0..6 {
        app.menu_adjust(-1);
        assert!(app.settings.speed >= 1);
    }
    // Menu mostra as travas.
    app.menu_advanced[TAB_JOGO] = true;
    assert_eq!(menu_value(&app, TAB_JOGO, "Modo hardcore"), "Ligado");
    assert!(menu_value(&app, TAB_JOGO, "Cheats").contains("Bloqueado"));
    assert!(menu_value(&app, TAB_CONTROLES, "Rewind").contains("Bloqueado"));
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
    select_menu_label(&mut app, TAB_JOGO, "Modo hardcore");
    app.menu_confirm(&Canvas::new());
    assert!(!app.hardcore && app.confirm_hardcore);
    // Navegar cancela a confirmação pendente.
    app.handle_action(Action::Down, &Canvas::new());
    assert!(!app.confirm_hardcore && !app.hardcore);
    select_menu_label(&mut app, TAB_JOGO, "Modo hardcore");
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
    select_menu_label(&mut app, TAB_JOGO, "Modo hardcore");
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
fn auto_load_carrega_mais_recente_e_preserva_bateria() {
    let f = Fixture::new();
    // Prepara com a opção desligada pra abertura não carregar nada.
    fs::write(
        config::per_game_path(&f.0),
        "carregar_estado_ao_iniciar=nao\nslot=1\n",
    )
    .unwrap();
    let mut app = f.app(Kind::Gba);
    assert!(!app.settings.auto_load_state);
    // Bateria atual [2] gravada; estado guarda bateria [1] antiga.
    app.sys.load_save_ram(&vec![1; app.sys.save_ram().len()]);
    for _ in 0..10 {
        app.sys.run_frame();
    }
    let estado_recente = app.sys.save_state();
    fs::write(app.state_path_slot(2), &estado_recente).unwrap();
    // Slot 1 mais antigo (mtime menor) com outro ponto do jogo.
    for _ in 0..10 {
        app.sys.run_frame();
    }
    fs::write(app.state_path_slot(1), app.sys.save_state()).unwrap();
    let antigo = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::File::options()
        .write(true)
        .open(app.state_path_slot(1))
        .unwrap()
        .set_modified(antigo)
        .unwrap();
    app.sys.load_save_ram(&vec![2; app.sys.save_ram().len()]);
    assert!(app.save_battery());
    let sav_antes = fs::read(f.0.with_extension("sav")).unwrap();
    drop(app);

    // Reabre com a opção ligada (padrão): carrega o slot 2, que é
    // o mais recente, mesmo com slot=1 no config.
    fs::write(config::per_game_path(&f.0), "slot=1\n").unwrap();
    let app = f.app(Kind::Gba);
    assert!(app.settings.auto_load_state);
    assert_eq!(app.settings.slot, 2);
    assert!(app.message.contains("Estado 2 carregado ao iniciar"), "{}", app.message);
    // Bateria da sessão por cima do estado e .sav intocado.
    assert!(app.sys.save_ram().iter().all(|&b| b == 2));
    assert_eq!(fs::read(f.0.with_extension("sav")).unwrap(), sav_antes);
    // Rewind nasce no ponto restaurado.
    assert_eq!(app.rewind_ring.len(), 1);

    // Desligada no menu/config: abre do início, sem aviso.
    fs::write(
        config::per_game_path(&f.0),
        "carregar_estado_ao_iniciar=nao\n",
    )
    .unwrap();
    let app = f.app(Kind::Gba);
    assert!(!app.message.contains("ao iniciar"), "{}", app.message);
    assert_eq!(app.settings.slot, 1);
}

#[test]
fn auto_load_nunca_no_hardcore_e_estado_invalido_avisa() {
    let f = Fixture::new();
    fs::write(
        config::per_game_path(&f.0),
        "carregar_estado_ao_iniciar=nao\n",
    )
    .unwrap();
    let mut app = f.app(Kind::Gba);
    for _ in 0..10 {
        app.sys.run_frame();
    }
    fs::write(app.state_path_slot(1), app.sys.save_state()).unwrap();
    let estado = app.sys.save_state();
    drop(app);

    // Hardcore: mesmo com a opção ligada, não carrega.
    fs::write(config::per_game_path(&f.0), "hardcore=sim\n").unwrap();
    let mut app = f.app(Kind::Gba);
    assert!(app.hardcore && app.settings.auto_load_state);
    assert!(app.message.contains("hardcore"), "{}", app.message);
    assert_ne!(app.sys.save_state(), estado);
    app.menu_advanced[TAB_JOGO] = true;
    assert_eq!(menu_value(&app, TAB_JOGO, "Carregar estado ao iniciar"), "Ligado (bloqueado)");

    // Estado inválido: início normal com aviso, sem travar.
    fs::write(app.state_path_slot(1), b"lixo").unwrap();
    fs::write(config::per_game_path(&f.0), "").unwrap();
    let app = f.app(Kind::Gba);
    assert!(app.message.contains("inválido"), "{}", app.message);

    // Sem estado nenhum: silêncio.
    fs::remove_file(app.state_path_slot(1)).unwrap();
    let app = f.app(Kind::Gba);
    assert!(app.message.is_empty(), "{}", app.message);
}

#[test]
fn atalhos_select_r1_salva_e_select_l1_carrega() {
    let f = Fixture::new();
    fs::write(
        config::per_game_path(&f.0),
        "carregar_estado_ao_iniciar=nao\n",
    )
    .unwrap();
    let mut app = f.app(Kind::Gba);
    let canvas = Canvas::new();
    for _ in 0..10 {
        app.sys.run_frame();
    }
    // Select+R1 salva no slot atual, com aviso e combo consumido.
    app.pad_button(4, true, &canvas); // Select
    app.pad_button(10, true, &canvas); // R1
    assert!(app.state_path().exists());
    assert!(app.message.contains("Estado salvo no slot 1"), "{}", app.message);
    assert!(!app.menu_open);
    assert!(!app.current_input().select && !app.current_input().r);
    app.pad_button(10, false, &canvas);
    app.pad_button(4, false, &canvas);
    let salvo = app.sys.save_state();

    // Avança o jogo e volta com Select+L1.
    for _ in 0..30 {
        app.sys.run_frame();
    }
    assert_ne!(app.sys.save_state(), salvo);
    app.pad_button(4, true, &canvas);
    app.pad_button(9, true, &canvas); // L1
    assert!(app.message.contains("Estado 1 carregado"), "{}", app.message);
    assert_eq!(app.sys.save_state(), salvo);
    assert!(!app.current_input().select && !app.current_input().l);
    app.pad_button(9, false, &canvas);
    app.pad_button(4, false, &canvas);

    // L1/R1 sem Select são só botões do jogo.
    app.pad_button(10, true, &canvas);
    assert!(app.current_input().r);
    app.pad_button(10, false, &canvas);

    // Select+X continua abrindo o menu (sem conflito).
    app.pad_button(4, true, &canvas);
    app.pad_button(2, true, &canvas); // X
    assert!(app.menu_open);
    app.pad_button(2, false, &canvas);
    app.pad_button(4, false, &canvas);

    // No menu, Select+R1 troca de aba em vez de salvar.
    fs::remove_file(app.state_path()).unwrap();
    app.pad_button(4, true, &canvas);
    app.pad_button(10, true, &canvas);
    assert!(!app.state_path().exists());
    assert_eq!(app.tab, (TAB_JOGO + 1) % 5);
    app.pad_button(10, false, &canvas);
    app.pad_button(4, false, &canvas);
}

#[test]
fn r2_segurado_acelera_e_select_r2_fixa() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    let canvas = Canvas::new();
    // Menu em 4x é só o alvo: sem R2, roda normal.
    app.settings.speed = 4;
    assert_eq!(app.effective_speed(), 1);
    // Segurar R2 (eixo 5) acelera; soltar volta ao normal.
    app.pad_axis(5, 20000);
    assert_eq!(app.effective_speed(), 4);
    assert!(app.message.contains("4×"), "{}", app.message);
    app.pad_axis(5, 10000); // histerese: ainda segurado
    assert_eq!(app.effective_speed(), 4);
    app.pad_axis(5, 0);
    assert_eq!(app.effective_speed(), 1);
    assert!(app.message.contains("normal"), "{}", app.message);
    // Select+R2 fixa; soltar o R2 mantém; Select+R2 de novo desfixa
    // e o aperto do combo não vira "segurar".
    app.pad_button(4, true, &canvas); // Select
    app.pad_axis(5, 20000); // R2
    assert!(app.speed_fixed);
    assert_eq!(app.effective_speed(), 4);
    assert!(!app.current_input().select, "combo consumido");
    app.pad_axis(5, 0);
    app.pad_button(4, false, &canvas);
    assert_eq!(app.effective_speed(), 4, "fixa sem segurar");
    app.pad_button(4, true, &canvas);
    app.pad_axis(5, 20000);
    assert!(!app.speed_fixed);
    assert_eq!(app.effective_speed(), 1, "combo não segura");
    app.pad_axis(5, 0);
    app.pad_button(4, false, &canvas);
    // Menu em 1x/0,5x: R2 usa 2x; sem R2, 0,5x continua lenta.
    app.settings.speed = 1;
    app.pad_axis(5, 20000);
    assert_eq!(app.effective_speed(), 2);
    app.pad_axis(5, 0);
    app.settings.speed = 0;
    assert_eq!(app.effective_speed(), 0);
    app.pad_axis(5, 20000);
    assert_eq!(app.effective_speed(), 2);
    app.pad_axis(5, 0);
    // Sem conflito: Select+R1 continua salvando (não fixa velocidade).
    app.settings.speed = 2;
    app.pad_button(4, true, &canvas);
    app.pad_button(10, true, &canvas); // R1
    assert!(app.state_path().exists());
    assert!(!app.speed_fixed);
    app.pad_button(10, false, &canvas);
    app.pad_button(4, false, &canvas);
    // No menu, R2 não fixa nem acelera via combo.
    app.menu_open = true;
    app.pad_button(4, true, &canvas);
    app.pad_axis(5, 20000);
    assert!(!app.speed_fixed);
    app.pad_axis(5, 0);
    app.pad_button(4, false, &canvas);
    app.menu_open = false;
    // Teclado: Tab segura, Shift+Tab fixa (espelho do R2).
    app.key(9, true, false, &canvas);
    assert_eq!(app.effective_speed(), 2);
    app.key(9, false, false, &canvas);
    assert_eq!(app.effective_speed(), 1);
    app.key(1073742049, true, false, &canvas); // Shift
    app.key(9, true, false, &canvas);
    assert!(app.speed_fixed);
    app.key(9, false, false, &canvas);
    app.key(1073742049, false, false, &canvas);
    assert_eq!(app.effective_speed(), 2);
}

#[test]
fn atalho_load_bloqueado_no_hardcore_mas_salvar_pode() {
    let f = Fixture::new();
    fs::write(config::per_game_path(&f.0), "hardcore=sim\n").unwrap();
    let mut app = f.app(Kind::Gba);
    let canvas = Canvas::new();
    app.pad_button(4, true, &canvas);
    app.pad_button(10, true, &canvas); // Select+R1: salvar é permitido
    assert!(app.state_path().exists());
    assert!(app.message.contains("salvo"), "{}", app.message);
    app.pad_button(10, false, &canvas);
    app.pad_button(4, false, &canvas);
    app.pad_button(4, true, &canvas);
    app.pad_button(9, true, &canvas); // Select+L1: bloqueado
    assert!(app.message.contains("bloqueado"), "{}", app.message);
    assert!(!app.menu_open);
}

#[test]
fn config_auto_load_roundtrip_e_menu_alterna() {
    let mut s = Settings::default();
    assert!(s.auto_load_state); // ligado por padrão
    s.apply_text("carregar_estado_ao_iniciar=nao\n");
    assert!(!s.auto_load_state);
    let mut back = Settings::default();
    back.apply_text(&s.to_text());
    assert_eq!(back, s);

    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.tab = TAB_JOGO;
    select_menu_label(&mut app, TAB_JOGO, "Carregar estado ao iniciar");
    assert_eq!(menu_value(&app, TAB_JOGO, "Carregar estado ao iniciar"), "Ligado");
    app.menu_adjust(1);
    assert!(!app.settings.auto_load_state);
    assert_eq!(menu_value(&app, TAB_JOGO, "Carregar estado ao iniciar"), "Desligado");
    let saved = fs::read_to_string(config::per_game_path(&f.0)).unwrap();
    assert!(saved.contains("carregar_estado_ao_iniciar=nao"), "{saved}");
    assert!(!f.app(Kind::Gba).settings.auto_load_state);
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
    let legacy = capixaba_emu::fingerprint(&state[..n]);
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

#[test]
fn skin_perfis_por_sistema_persistem_e_legado() {
    // Legado task 89 vale pros três; chave por sistema sobrescreve.
    let mut settings = Settings::default();
    settings.apply_text("touch_opacidade=70\ntouch_tamanho=120\n");
    for kind in [Kind::Gb, Kind::Gbc, Kind::Gba] {
        assert_eq!(settings.touch_profile(kind).opacity, 70);
        assert_eq!(settings.touch_profile(kind).size, 120);
    }
    settings.apply_text(
        "touch_tema_gba=colorido\ntouch_opacidade_gb=40\n\
         touch_pos_gba_paisagem_a=-40,20,150\n\
         touch_pos_gba_retrato_a=10,-8,80\n",
    );
    assert_eq!(settings.touch_profile(Kind::Gba).theme, TouchTheme::Colorido);
    assert_eq!(settings.touch_profile(Kind::Gb).theme, TouchTheme::Capixaba);
    assert_eq!(settings.touch_profile(Kind::Gb).opacity, 40);
    // Roundtrip completo pelo texto da config.
    let mut again = Settings::default();
    again.apply_text(&settings.to_text());
    assert_eq!(again.touch_profiles, settings.touch_profiles);
}

#[test]
fn skin_editar_arrastar_grava_e_menu_tema() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.touch_allowed = true; // como no Android/--touch
    app.set_touch_layout(1067, 480);
    // Menu Controles: tema cicla e persiste por jogo.
    app.menu_open = true;
    app.tab = TAB_CONTROLES;
    select_menu_label(&mut app, TAB_CONTROLES, "Skin touch");
    app.menu_adjust(1);
    assert_eq!(app.settings.touch_profile(Kind::Gba).theme, TouchTheme::Classico);
    assert_eq!(menu_value(&app, TAB_CONTROLES, "Skin touch"), "Clássico");
    // Editar posições: arrasta o A 40px pra esquerda, solta grava.
    select_menu_label(&mut app, TAB_CONTROLES, "Editar posições touch");
    app.menu_confirm(&Canvas::new());
    assert!(app.touch_edit && !app.menu_open);
    let a = *app.touch_zones.iter().find(|z| z.button == TouchButton::A).unwrap();
    let (cx, cy) = (a.x + a.w / 2, a.y + a.h / 2);
    app.touch_event(1, cx, cy, true, true, &Canvas::new());
    app.touch_event(1, cx - 41, cy + 21, true, false, &Canvas::new());
    app.touch_event(1, cx - 41, cy + 21, false, false, &Canvas::new());
    let adjust = app.settings.touch_profile(Kind::Gba).landscape[TouchButton::A.index()];
    assert_eq!((adjust.dx, adjust.dy), (-40, 20)); // snap de 4px
    // Segundo dedo no selecionado muda o tamanho dele.
    let a = *app.touch_zones.iter().find(|z| z.button == TouchButton::A).unwrap();
    app.touch_event(1, a.x + a.w / 2, a.y + a.h / 2, true, true, &Canvas::new());
    app.touch_event(2, a.x + a.w / 2, a.y + a.h / 2, true, true, &Canvas::new());
    assert_eq!(
        app.settings.touch_profile(Kind::Gba).landscape[TouchButton::A.index()].size_pct,
        110
    );
    app.touch_event(1, 0, 0, false, false, &Canvas::new());
    // B sai e grava; reabrir o jogo mantém tema + layout.
    app.handle_action(Action::Back, &Canvas::new());
    assert!(!app.touch_edit);
    let fresh = f.app(Kind::Gba);
    assert_eq!(fresh.settings.touch_profile(Kind::Gba).theme, TouchTheme::Classico);
    assert_eq!(
        fresh.settings.touch_profile(Kind::Gba).landscape[TouchButton::A.index()].dx,
        -40
    );
    // GB tem perfil próprio, intocado.
    assert_eq!(fresh.settings.touch_profile(Kind::Gb).theme, TouchTheme::Capixaba);
}

#[test]
fn skin_camada_cacheada_sem_redesenho_por_quadro() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.touch_visible = true;
    app.set_touch_layout(1067, 480);
    let mut canvas = Canvas::sized(1067, 480);
    assert!(app.draw_touch_layer(&mut canvas).is_some());
    assert!(app.draw_touch_layer(&mut canvas).is_none()); // cache: custo zero
    app.settings.touch_profile_mut(Kind::Gba).theme = TouchTheme::Escuro;
    app.set_touch_layout(1067, 480);
    assert!(app.draw_touch_layer(&mut canvas).is_some());
}

/// Screenshot manual do layout touch (paisagem/retrato) pra
/// conferência visual: CAPIXABA_TOUCH_SHOT=/tmp/touch cargo test
/// --lib screenshot_touch -- --ignored
#[test]
#[ignore]
fn screenshot_touch_layouts() {
    let prefix = std::env::var("CAPIXABA_TOUCH_SHOT").unwrap_or_else(|_| "/tmp/touch".into());
    for (name, lw, lh, theme) in [
        ("paisagem", 1067, 480, TouchTheme::Capixaba),
        ("retrato", 640, 1351, TouchTheme::Capixaba),
        ("classico", 1067, 480, TouchTheme::Classico),
        ("escuro", 1067, 480, TouchTheme::Escuro),
        ("colorido", 1067, 480, TouchTheme::Colorido),
        ("editando", 1067, 480, TouchTheme::Colorido),
    ] {
        let f = Fixture::new();
        let mut app = f.app(Kind::Gba);
        app.settings.touch_profile_mut(Kind::Gba).theme = theme;
        app.settings.touch_profile_mut(Kind::Gba).opacity = 85;
        if name == "editando" {
            app.touch_edit = true;
            app.touch_edit_selected = TouchButton::A;
        }
        app.touch_visible = true;
        app.set_touch_layout(lw, lh);
        let mut canvas = Canvas::sized(lw as usize, lh as usize);
        canvas.fill(0x101418);
        // Jogo no dst real com degradê, camada touch composta
        // por cima com alfa — igual à apresentação SDL.
        let dst = app.dst_rect();
        for y in 0..dst.h {
            for x in 0..dst.w {
                let r = (x * 255 / dst.w.max(1)) as u32;
                let g = (y * 255 / dst.h.max(1)) as u32;
                canvas.px[(dst.y + y) as usize * lw as usize + (dst.x + x) as usize] =
                    (r << 16) | (g << 8) | 0x60;
            }
        }
        let mut layer = Canvas::sized(lw as usize, lh as usize);
        app.draw_touch_layer(&mut layer);
        for (d, src) in canvas.px.iter_mut().zip(&layer.px) {
            let a = src >> 24;
            if a == 255 {
                *d = src & 0x00FF_FFFF;
            } else if a > 0 {
                let mix = |s: u32, b: u32| (s * a + b * (255 - a)) / 255;
                *d = (mix((src >> 16) & 0xFF, (*d >> 16) & 0xFF) << 16)
                    | (mix((src >> 8) & 0xFF, (*d >> 8) & 0xFF) << 8)
                    | mix(src & 0xFF, *d & 0xFF);
            }
        }
        let mut ppm = format!("P6\n{lw} {lh}\n255\n").into_bytes();
        for px in &canvas.px {
            ppm.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
        }
        std::fs::write(format!("{prefix}-{name}.ppm"), ppm).unwrap();
    }
}

#[test]
fn trocar_de_jogo_some_no_r36s_e_fica_nas_outras_plataformas() {
    // Detecção: env explícita manda; sem ela, só o caminho do
    // R36S (Linux aarch64 + kmsdrm) esconde.
    assert!(hide_switch_game(Some("r36s"), None, "linux", "x86_64"));
    assert!(hide_switch_game(Some(" Arch-R "), None, "windows", "x86_64"));
    assert!(!hide_switch_game(Some("pc"), Some("kmsdrm"), "linux", "aarch64"));
    assert!(!hide_switch_game(Some("android"), None, "android", "aarch64"));
    assert!(hide_switch_game(None, Some("kmsdrm"), "linux", "aarch64"));
    assert!(!hide_switch_game(None, Some("kmsdrm"), "linux", "x86_64"));
    assert!(!hide_switch_game(None, Some("kmsdrm"), "android", "aarch64"));
    assert!(!hide_switch_game(None, Some("windows"), "windows", "x86_64"));
    assert!(!hide_switch_game(None, None, "linux", "aarch64"));
    assert!(!hide_switch_game(Some(""), Some("wayland"), "linux", "aarch64"));

    // Menu enxuto: no R36S a aba Jogo abre com 8 linhas, sem
    // "Trocar de jogo"; expandida, sem sensor solar nesta ROM.
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.hide_switch_game = true;
    assert_eq!(app.menu_rows(TAB_JOGO), 8);
    let labels = menu_labels(&app, TAB_JOGO);
    assert!(!labels.iter().any(|l| l == "Trocar de jogo"), "{labels:?}");
    assert_eq!(labels[1], "Salvar estado");
    assert_eq!(labels[6], "Cheats");
    assert_eq!(labels[7], "Avançado");
    // Confirmar na linha visível 1 salva estado (não abre navegador).
    app.menu_open = true;
    app.tab = TAB_JOGO;
    app.selected[TAB_JOGO] = 1;
    app.menu_confirm(&Canvas::new());
    assert!(!app.open_browser);
    assert!(app.message.contains("salvo") || app.message.contains("Estado"));
    // Ajuste continua no alvo certo: visível 3 = Slot (lógica 4).
    let slot = app.settings.slot;
    app.selected[TAB_JOGO] = 3;
    app.menu_adjust(1);
    assert_eq!(app.settings.slot, slot % 4 + 1);
    // Expandir revela o restante, ainda sem Trocar/solar.
    app.selected[TAB_JOGO] = 7;
    app.menu_confirm(&Canvas::new());
    assert!(app.menu_advanced[TAB_JOGO]);
    assert_eq!(app.menu_rows(TAB_JOGO), 14);
    let labels = menu_labels(&app, TAB_JOGO);
    assert!(!labels.iter().any(|l| l == "Trocar de jogo"), "{labels:?}");
    assert!(!labels.iter().any(|l| l.contains("Sensor solar")), "{labels:?}");
    assert_eq!(labels[13], "Restaurar backup");
    // Navegação dá a volta sem cair em linha oculta.
    app.selected[TAB_JOGO] = 13;
    app.handle_action(Action::Down, &Canvas::new());
    assert_eq!(app.selected[TAB_JOGO], 0);
    app.handle_action(Action::Up, &Canvas::new());
    assert_eq!(app.selected[TAB_JOGO], 13);

    // Fora do R36S, expandido ganha "Trocar de jogo".
    app.hide_switch_game = false;
    assert_eq!(app.menu_rows(TAB_JOGO), 15);
    assert_eq!(app.menu_row(TAB_JOGO, 8).0, "Trocar de jogo");
    assert_eq!(app.menu_row(TAB_JOGO, 6).0, "Cheats");
}

#[test]
fn sav_preenchido_128kib_eeprom_carrega_prefixo_sem_bloquear() {
    // gpSP/VBA Next/RetroArch preenchem EEPROM até 128 KiB: um .sav
    // assim (8192 úteis + 0xFF) tem que carregar o prefixo e gravar
    // de volta no tamanho do chip, preservando o original em
    // .sav.invalid — nunca bloquear a gravação.
    let f = Fixture::new();
    let sav = f.0.with_extension("sav");
    let data: Vec<u8> = (0..8192).map(|i| (i % 251) as u8).collect();
    let mut padded = data.clone();
    padded.resize(131072, 0xFF);
    fs::write(&sav, &padded).unwrap();
    let mut rom = vec![0u8; 0x8000];
    rom[0x1000..0x1000 + 11].copy_from_slice(b"EEPROM_V124");
    let mut app = App::new(rom.into(), Kind::Gba, f.0.clone(), &f.opts()).unwrap();
    assert_eq!(app.sys.save_ram(), &data[..]); // progresso carregado
    assert!(!app.message.contains("bloqueada"), "{}", app.message);
    assert_eq!(fs::read(&sav).unwrap(), padded); // original intacto ao abrir
    // Jogo grava: .sav volta ao tamanho do chip, original preservado.
    app.sys.load_save_ram(&vec![9u8; 8192]);
    assert!(app.save_battery());
    assert_eq!(fs::read(&sav).unwrap(), vec![9u8; 8192]);
    assert_eq!(fs::read(f.0.with_extension("sav.invalid")).unwrap(), padded);
}

#[test]
fn save_periodico_recolhe_sem_bloquear_e_rewind_preserva_bateria() {
    // Feedback 0.19.5 (Metroid trava após um tempo): o save
    // periódico nunca era recolhido — Battery presa na thread,
    // saves seguintes pulados e rewind revertendo a bateria.
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    let n = app.sys.save_ram().len();
    app.sys.load_save_ram(&vec![7; n]);
    app.save_battery_periodic();
    assert!(app.battery.is_none(), "thread dona da Battery");
    // Rewind com save em andamento preserva a bateria atual.
    app.rewind_clear();
    app.rewind_push();
    app.sys.load_save_ram(&vec![9; n]);
    assert!(app.rewind_pop());
    assert_eq!(app.sys.save_ram(), vec![9; n].as_slice());
    // Poll não-bloqueante recolhe quando a thread termina.
    for _ in 0..1000 {
        app.poll_save_thread();
        if app.battery.is_some() { break; }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert!(app.battery.is_some(), "poll recolheu a Battery");
    assert_eq!(fs::read(f.0.with_extension("sav")).unwrap(), vec![7; n]);
    // Próxima rodada periódica volta a gravar (não fica pulando).
    app.sys.load_save_ram(&vec![8; n]);
    app.save_battery_periodic();
    assert!(app.collect_save_thread());
    assert_eq!(fs::read(f.0.with_extension("sav")).unwrap(), vec![8; n]);
}

#[test]
fn save_cria_arquivo_mesmo_sem_escrita_do_jogo() {
    // Zelda/Minish "não criam save": sem .sav ao lado da ROM, o
    // flush (periódico/saída) cria o arquivo mesmo se o jogo
    // ainda não escreveu; com arquivo existente e sem mudança,
    // não regrava nem apaga nada.
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    let sav = f.0.with_extension("sav");
    assert!(!sav.exists());
    assert!(app.save_battery());
    let criado = fs::read(&sav).unwrap();
    assert_eq!(criado, app.sys.save_ram());
    assert!(app.save_battery());
    assert_eq!(fs::read(&sav).unwrap(), criado);
}

#[test]
fn save_cai_pra_pasta_reserva_se_pasta_da_rom_sem_escrita() {
    // R36S: /roms exFAT somente-leitura/permissão — save não
    // pode falhar calado. Simulação: pai da ROM é um arquivo
    // comum (probe de escrita falha mesmo como root).
    let f = Fixture::new();
    let dir = f.0.parent().unwrap().to_path_buf();
    let blocker = dir.join("bloqueio");
    fs::write(&blocker, b"x").unwrap();
    let rom = blocker.join("zelda.gba.7z");
    let fallback = dir.join("reserva");
    let (path, used) = storage::choose_save_path(&rom, &fallback);
    assert!(used);
    assert_eq!(path, fallback.join("zelda.gba.sav"));
    // Battery grava na reserva e avisa; existente lá é reusado.
    let mut sys = capixaba_emu::make_system(vec![0; 0x8000], Kind::Gba);
    let (mut battery, notice) =
        storage::Battery::open_with_fallback(&rom, sys.as_mut(), &fallback).unwrap();
    assert!(notice.contains("reserva"), "{notice}");
    battery.flush(sys.as_ref()).unwrap();
    assert!(fallback.join("zelda.gba.sav").exists());
    let (path2, used2) = storage::choose_save_path(&rom, &fallback);
    assert!(used2 && path2 == path);
}

#[test]
fn acelerometro_android_nao_e_controle_fantasma() {
    // Regressão 0.19.7: SDL lista "Android Accelerometer" como
    // joystick; adotá-lo escondia o touch sem controle real.
    assert!(is_ghost_pad_name("Android Accelerometer"));
    assert!(!is_ghost_pad_name("Xbox Wireless Controller"));
    assert!(!is_ghost_pad_name(""));
}

#[test]
fn touch_so_no_android_ou_com_flag_e_menu_sem_linhas_touch() {
    // Feedback 19/12: controles Android aparecendo no Linux.
    // Sem --touch, clique/dedo não liga overlay nem alimenta o
    // jogo, e a aba Controles não mostra as linhas touch.
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    assert!(!app.touch_allowed && !app.touch_visible);
    assert_eq!(app.menu_rows(TAB_CONTROLES), 5);
    app.menu_advanced[TAB_CONTROLES] = true;
    assert_eq!(app.menu_rows(TAB_CONTROLES), 9);
    for label in menu_labels(&app, TAB_CONTROLES) {
        assert!(!label.contains("touch"), "{label}");
        assert!(!label.contains("Select+R2"), "{label}");
    }
    app.menu_advanced[TAB_CONTROLES] = false;
    let a = *app.touch_zones.iter().find(|z| z.button == TouchButton::A).unwrap();
    app.touch_event(1, a.x + a.w / 2, a.y + a.h / 2, true, true, &Canvas::new());
    assert!(!app.touch_visible && !app.touch.a && app.touch_fingers.is_empty());
    app.enter_touch_edit();
    assert!(!app.touch_edit && !app.touch_visible);
    // Com --touch (ou Android), tudo volta.
    let opts = PlayOptions { touch: true, ..f.opts() };
    let rom = vec![0u8; 0x8000];
    let mut app = App::new(rom.into(), Kind::Gba, f.0.clone(), &opts).unwrap();
    assert!(app.touch_allowed && app.touch_visible);
    assert_eq!(app.menu_rows(TAB_CONTROLES), 5);
    app.menu_advanced[TAB_CONTROLES] = true;
    assert_eq!(app.menu_rows(TAB_CONTROLES), 17);
    assert_eq!(app.menu_row(TAB_CONTROLES, 9).0, "Skin touch");
}

#[test]
fn opcoes_do_menu_persistem_com_confirm_e_fallback_de_destino() {
    // Feedback 19/12: opções do menu não salvavam. Confirm (A)
    // nas linhas ajustáveis de Controles caía num ramo vazio;
    // e destino sem escrita perdia o ajuste sem fallback.
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.menu_open = true;
    app.tab = TAB_CONTROLES;
    select_menu_label(&mut app, TAB_CONTROLES, "Intervalo do rewind");
    app.menu_confirm(&Canvas::new());
    assert_eq!(app.settings.rewind_interval, 60);
    assert!(fs::read_to_string(config::per_game_path(&f.0))
        .unwrap()
        .contains("rewind_intervalo=60"));
    assert_eq!(f.app(Kind::Gba).settings.rewind_interval, 60);

    // Por jogo sem escrita (caminho ocupado por diretório):
    // grava no global em vez de perder.
    fs::remove_file(config::per_game_path(&f.0)).unwrap();
    fs::create_dir(config::per_game_path(&f.0)).unwrap();
    app.tab = TAB_VIDEO;
    app.selected[TAB_VIDEO] = 3; // Filtro LCD
    app.menu_adjust(1);
    let global = f.0.parent().unwrap().join("capixaba-emu.cfg");
    assert!(fs::read_to_string(&global).unwrap().contains("filtro_lcd=10"));
    fs::remove_dir(config::per_game_path(&f.0)).unwrap();
    assert_eq!(f.app(Kind::Gba).settings.lcd_grid, 10);

    // Global também sem escrita: cai pro reserva (XDG/HOME),
    // que passa a ser lido na abertura.
    let reserva = f.0.parent().unwrap().join("reserva").join("config.cfg");
    app.scope = Scope::Global;
    fs::write(f.0.parent().unwrap().join("bloqueio"), b"x").unwrap();
    app.global_cfg = f.0.parent().unwrap().join("bloqueio").join("cfg");
    app.fallback_cfg = reserva.clone();
    app.menu_adjust(1);
    assert_eq!(app.settings.lcd_grid, 20);
    assert!(fs::read_to_string(&reserva).unwrap().contains("filtro_lcd=20"));
    let loaded = config::load(&f.0, &app.global_cfg, &reserva);
    assert_eq!(loaded.lcd_grid, 20);
}

#[test]
fn controle_remapeia_por_guid_com_conflito_e_persiste() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.set_pad_connected(true, "Pad Teste", "guid123");
    assert_eq!(app.menu_row(TAB_CONTROLES, 0).1, "Pad Teste");
    // Captura: A passa pro botão físico X (2)? X é alias livre,
    // sem dono no mapa, então atribui.
    app.menu_open = true;
    app.tab = TAB_CONTROLES;
    app.selected[TAB_CONTROLES] = 1;
    app.pad_remap_target = PadAction::A.index();
    app.menu_confirm(&Canvas::new());
    assert!(app.pad_capture.is_some());
    app.pad_button(2, true, &Canvas::new());
    assert!(app.pad_capture.is_none());
    assert_eq!(app.settings.pad_profile("guid123").map[PadAction::A.index()], 2);
    assert!(app.current_input().a);
    app.pad_button(2, false, &Canvas::new());
    // Conflito: B tentando pegar o botão do A mantém o anterior.
    app.pad_remap_target = PadAction::B.index();
    app.menu_confirm(&Canvas::new());
    app.pad_button(2, true, &Canvas::new());
    assert_eq!(app.settings.pad_profile("guid123").map[PadAction::B.index()], 1);
    assert!(app.message.contains("já é A"), "{}", app.message);
    app.pad_button(2, false, &Canvas::new());
    // Esc cancela captura.
    app.menu_confirm(&Canvas::new());
    app.key(27, true, false, &Canvas::new());
    assert!(app.pad_capture.is_none());
    // Persiste por jogo e reaplica ao reconectar o mesmo GUID;
    // outro GUID volta ao padrão.
    let fresh = f.app(Kind::Gba);
    assert_eq!(fresh.settings.pad_profile("guid123").map[PadAction::A.index()], 2);
    assert_eq!(fresh.settings.pad_profile("outro").map[PadAction::A.index()], 0);
    // Restaurar mapeamento volta ao padrão.
    select_menu_label(&mut app, TAB_CONTROLES, "Restaurar mapeamento");
    app.menu_confirm(&Canvas::new());
    assert_eq!(app.settings.pad_profile("guid123").map[PadAction::A.index()], 0);
}

#[test]
fn controle_zona_morta_analogico_e_turbo() {
    let f = Fixture::new();
    let mut app = f.app(Kind::Gba);
    app.axis_x = 10000; // abaixo da zona morta padrão 12000
    assert!(!app.current_input().right);
    app.axis_x = 20000;
    assert!(app.current_input().right);
    // Zona morta maior pelo menu segura o mesmo eixo.
    app.menu_open = true;
    app.tab = TAB_CONTROLES;
    select_menu_label(&mut app, TAB_CONTROLES, "Zona morta do analógico");
    for _ in 0..5 { app.menu_adjust(1); }
    assert!(!app.current_input().right);
    // Analógico desligado: eixo não vira D-pad.
    select_menu_label(&mut app, TAB_CONTROLES, "Analógico como D-pad");
    app.menu_adjust(1);
    app.axis_x = 32000;
    assert!(!app.current_input().right);
    app.menu_adjust(1);
    // Turbo X pulsa A: ligado na fase 0, desligado na fase 1.
    select_menu_label(&mut app, TAB_CONTROLES, "Turbo X/Y");
    app.menu_adjust(1); // X pulsa A
    app.menu_open = false;
    app.pad_button(2, true, &Canvas::new());
    app.frames = 0;
    assert!(app.current_input().a);
    app.frames = 4;
    assert!(!app.current_input().a);
    app.frames = 8;
    assert!(app.current_input().a);
    app.pad_button(2, false, &Canvas::new());
    // Config roundtrip do perfil.
    let mut back = Settings::default();
    back.apply_text(&app.settings.to_text());
    assert_eq!(back.pad_profiles, app.settings.pad_profiles);
}

#[test]
fn controle_conectado_esconde_touch_e_desconectar_mostra() {
    // Android (--touch simula): controle conectado oculta o
    // overlay; desconectar traz de volta. Desktop sem touch
    // nunca mostra.
    let f = Fixture::new();
    let opts = PlayOptions { touch: true, ..f.opts() };
    let rom = vec![0u8; 0x8000];
    let mut app = App::new(rom.into(), Kind::Gba, f.0.clone(), &opts).unwrap();
    assert!(app.touch_visible);
    app.set_pad_connected(true, "Pad BT", "guidbt");
    assert!(!app.touch_visible);
    // Toque não ressuscita com controle conectado.
    let a = *app.touch_zones.iter().find(|z| z.button == TouchButton::A).unwrap();
    app.touch_event(1, a.x + a.w / 2, a.y + a.h / 2, true, true, &Canvas::new());
    assert!(!app.touch_visible && !app.touch.a);
    app.pad_button(0, true, &Canvas::new());
    assert!(app.current_input().a);
    app.set_pad_connected(false, "", "");
    assert!(app.touch_visible);
    assert!(!app.current_input().a, "botão não fica preso ao desconectar");
    // Desktop: sem touch_allowed, conectar não liga overlay.
    let mut desk = f.app(Kind::Gba);
    desk.set_pad_connected(true, "Pad USB", "guidusb");
    desk.set_pad_connected(false, "", "");
    assert!(!desk.touch_visible);
}

#[test]
fn escopo_global_vira_padrao_e_filtros_salvam_no_reinicio() {
    // Feedback 19/12: entrava sempre "por jogo"; mudar pra
    // global não virava padrão e tela/filtros "não salvavam"
    // (o .cfg por jogo antigo sobrescrevia o global na abertura).
    let f = Fixture::new();
    let global = f.0.parent().unwrap().join("capixaba-emu.cfg");
    // Arquivo por jogo antigo com filtro desligado.
    fs::write(config::per_game_path(&f.0), "filtro_lcd=0\nescala=inteira\n").unwrap();
    let mut app = f.app(Kind::Gba);
    assert_eq!(app.scope, Scope::PorJogo);
    // Muda pra Global no menu Sistema: grava na hora.
    app.menu_open = true;
    app.tab = TAB_SISTEMA;
    app.selected[TAB_SISTEMA] = 0;
    app.menu_adjust(1);
    assert_eq!(app.scope, Scope::Global);
    assert!(fs::read_to_string(&global).unwrap().contains("salvar_ajustes_em=global"));
    // Ajusta tela/filtro já no global.
    app.tab = TAB_VIDEO;
    app.selected[TAB_VIDEO] = 3; // Filtro LCD
    app.menu_adjust(1);
    app.selected[TAB_VIDEO] = 0; // Escala
    app.menu_adjust(1);
    // Reinício simulado: escopo global é o padrão e os ajustes
    // valem, mesmo com .cfg por jogo antigo no caminho.
    fs::write(config::per_game_path(&f.0), "filtro_lcd=0\nescala=inteira\nhardcore=sim\n").unwrap();
    let app2 = f.app(Kind::Gba);
    assert_eq!(app2.scope, Scope::Global);
    assert_eq!(app2.settings.lcd_grid, 10);
    assert_ne!(app2.settings.scale, ScaleMode::Inteira);
    assert!(app2.settings.hardcore); // hardcore segue por jogo
    // Voltar pra por jogo também persiste e volta a sobrescrever.
    let mut app3 = f.app(Kind::Gba);
    app3.menu_open = true;
    app3.tab = TAB_SISTEMA;
    app3.selected[TAB_SISTEMA] = 0;
    app3.menu_adjust(1);
    assert_eq!(app3.scope, Scope::PorJogo);
    let app4 = f.app(Kind::Gba);
    assert_eq!(app4.scope, Scope::PorJogo);
    assert_eq!(app4.settings.lcd_grid, 10); // gravado no por-jogo
}


#[test]
fn retrato_uma_mao_espelha_e_area_livre_so_com_folga() {
    use touch::{PortraitArt, PortraitHand};
    let mut profile = touch::TouchProfile {
        portrait_hand: PortraitHand::Direita,
        ..Default::default()
    };
    let right = touch::portrait_layout(640, 1080, &profile, 435);
    profile.portrait_hand = PortraitHand::Esquerda;
    let left = touch::portrait_layout(640, 1080, &profile, 435);
    for (r, l) in right.zones.iter().zip(&left.zones) {
        assert_eq!(r.button, l.button);
        if r.button != TouchButton::Menu {
            assert_eq!(l.x, 640 - r.x - r.w, "{:?} não espelhou", r.button);
            // Cluster inteiro num lado só.
            assert!(r.x >= 320 && l.x + l.w <= 320, "{:?}", r.button);
        }
        assert!(r.y >= 435 || r.button == TouchButton::Menu);
        assert_eq!(touch::hit_zones(&right.zones, r.x + r.w / 2, r.y + r.h / 2), Some(r.button));
    }
    // Arte desligada: sem área livre, controles logo abaixo.
    assert!(right.art.is_none());
    // Tela alta + capa: área livre entre jogo e controles.
    profile.portrait_hand = PortraitHand::Duas;
    profile.portrait_art = PortraitArt::Capa;
    let tall = touch::portrait_layout(640, 1080, &profile, 435);
    let art = tall.art.expect("área livre em tela alta");
    assert!(art.y >= 435 && art.bottom() <= tall.controls_top);
    assert!(tall.zones.iter().filter(|z| z.button != TouchButton::Menu)
        .all(|z| z.y >= tall.controls_top));
    // Tela curta: arte não aperta os controles.
    let short = touch::portrait_layout(640, 700, &profile, 435);
    assert!(short.art.is_none());
}

#[test]
fn retrato_e_filtros_persistem_na_config() {
    let mut s = Settings::default();
    s.apply_text(
        "ghosting_lcd=40\nfiltro_escala=xbr\n\
         touch_retrato_mao_gba=esquerda\ntouch_retrato_jogo_gba=120\n\
         touch_retrato_arte_gba=capa\n",
    );
    assert_eq!(s.ghosting, 40);
    assert_eq!(s.upscale, UpscaleMode::Xbr2);
    let p = s.touch_profile(Kind::Gba);
    assert_eq!(p.portrait_hand, touch::PortraitHand::Esquerda);
    assert_eq!(p.portrait_game_pct, 120);
    assert_eq!(p.portrait_art, touch::PortraitArt::Capa);
    let mut again = Settings::default();
    again.apply_text(&s.to_text());
    assert_eq!(again.ghosting, 40);
    assert_eq!(again.upscale, UpscaleMode::Xbr2);
    assert_eq!(again.touch_profiles, s.touch_profiles);
    // Fora da faixa limita, não quebra.
    let mut clamped = Settings::default();
    clamped.apply_text("ghosting_lcd=999\ntouch_retrato_jogo_gb=999\n");
    assert_eq!(clamped.ghosting, 80);
    assert_eq!(clamped.touch_profile(Kind::Gb).portrait_game_pct, 140);
}

#[test]
fn ghosting_mistura_anterior_sem_alocar_de_novo() {
    let mut prev = Vec::new();
    let mut cur = vec![0x000000, 0xFFFFFF];
    apply_ghosting(&mut cur, &mut prev, 50);
    assert_eq!(cur, vec![0x000000, 0xFFFFFF]); // semeia
    let cap = prev.capacity();
    let mut cur = vec![0xFFFFFF, 0x000000];
    apply_ghosting(&mut cur, &mut prev, 50);
    assert_eq!(cur, vec![0x7F7F7F, 0x7F7F7F]);
    assert_eq!(prev.capacity(), cap);
    // Desligado limpa o anterior.
    apply_ghosting(&mut cur, &mut prev, 0);
    assert!(prev.is_empty());
}

#[test]
fn xbr_e_hqx_2x_solido_intacto_e_borda_interpola() {
    for mode in [UpscaleMode::Xbr2, UpscaleMode::Hqx2] {
        let solid = vec![0x336699; 16];
        let mut out = Vec::new();
        upscale2x(&solid, 4, 4, mode, &mut out);
        assert_eq!(out.len(), 64);
        assert!(out.iter().all(|&p| p == 0x336699), "{mode:?}");
        let cap = out.capacity();
        // Diagonal preto/branco: surgem tons intermediários.
        let mut diag = vec![0x000000; 16];
        for y in 0..4 {
            for x in 0..4 {
                if x > y { diag[y * 4 + x] = 0xFFFFFF; }
            }
        }
        upscale2x(&diag, 4, 4, mode, &mut out);
        assert_eq!(out.capacity(), cap, "sem alocação nova");
        assert!(out.iter().any(|&p| p != 0 && p != 0xFFFFFF), "{mode:?} sem interpolação");
    }
}

#[test]
fn retrato_jogo_no_topo_proporcao_e_rotacao_sem_reiniciar() {
    let f = Fixture::new();
    let opts = PlayOptions { touch: true, ..f.opts() };
    let rom = vec![0u8; 0x8000];
    let mut app = App::new(rom.into(), Kind::Gba, f.0.clone(), &opts).unwrap();
    app.set_touch_layout(640, 1080);
    let dst = app.dst_rect();
    assert!(dst.y >= 40 && dst.w >= 480, "tela embutida perto dos controles: {dst:?}");
    assert!(app.touch_zones.iter()
        .filter(|z| z.button != TouchButton::Menu)
        .all(|z| z.y >= dst.y + dst.h));
    // Proporção menor = jogo menor, controles sobem.
    app.settings.touch_profile_mut(Kind::Gba).portrait_game_pct = 70;
    app.set_touch_layout(640, 1080);
    assert!(app.dst_rect().w < dst.w);
    // Rotação: dedo solta, sessão/estado continuam.
    app.touch_fingers.push((1, TouchButton::A));
    app.refresh_touch();
    assert!(app.touch.a);
    let frames = app.frames;
    app.set_touch_layout(1067, 480);
    assert!(app.touch_fingers.is_empty() && !app.touch.a);
    assert_eq!(app.frames, frames);
    app.set_touch_layout(640, 1080);
    assert!(!app.touch_zones.is_empty());
}

#[test]
fn camada_touch_redesenha_so_regiao_do_botao() {
    let f = Fixture::new();
    let opts = PlayOptions { touch: true, ..f.opts() };
    let rom = vec![0u8; 0x8000];
    let mut app = App::new(rom.into(), Kind::Gba, f.0.clone(), &opts).unwrap();
    app.set_touch_layout(640, 1080);
    let mut canvas = Canvas::sized(640, 1080);
    let full = app.draw_touch_layer(&mut canvas).expect("primeiro desenho");
    assert_eq!((full.w, full.h), (640, 1080));
    assert!(app.draw_touch_layer(&mut canvas).is_none());
    app.touch_fingers.push((1, TouchButton::A));
    let dirty = app.draw_touch_layer(&mut canvas).expect("botão acendeu");
    assert!(dirty.w < 200 && dirty.h < 200, "região suja grande demais: {dirty:?}");
}

#[test]
fn retrato_corpo_nao_cobre_tela_do_jogo() {
    // Regressão 0.20.0a (One Macro 720x1520 -> lógico
    // 640x1351): corpo/moldura opacos na camada touch, que é
    // composta sobre o jogo, apagavam a tela inteira.
    let f = Fixture::new();
    let opts = PlayOptions { touch: true, ..f.opts() };
    let rom = vec![0u8; 0x8000];
    let mut app = App::new(rom.into(), Kind::Gba, f.0.clone(), &opts).unwrap();
    app.touch_visible = true;
    app.set_touch_layout(640, 1351);
    let dst = app.dst_rect();
    assert!(dst.x >= 14 && dst.x + dst.w <= 640 - 14, "moldura cabe: {dst:?}");
    let mut layer = Canvas::sized(640, 1351);
    assert!(app.draw_touch_layer(&mut layer).is_some());
    // Interior da tela transparente (jogo aparece); moldura e
    // corpo opacos ao redor.
    let px = |x: i32, y: i32| layer.px[y as usize * 640 + x as usize];
    for (x, y) in [
        (dst.x + 2, dst.y + 2),
        (dst.x + dst.w / 2, dst.y + dst.h / 2),
        (dst.x + dst.w - 3, dst.y + dst.h - 3),
    ] {
        assert_eq!(px(x, y) >> 24, 0, "tela coberta em {x},{y}");
    }
    assert_eq!(px(dst.x - 7, dst.y + dst.h / 2) >> 24, 255, "moldura lateral");
    assert_eq!(px(320, dst.y + dst.h + 60) >> 24, 255, "corpo abaixo da tela");
    // Composição sobre frame visível: centro continua a cor do jogo.
    let mut frame = Canvas::sized(640, 1351);
    frame.fill(0x336699);
    for (dst_px, src) in frame.px.iter_mut().zip(&layer.px) {
        let a = src >> 24;
        if a == 255 {
            *dst_px = src & 0x00FF_FFFF;
        } else if a > 0 {
            let mix = |s: u32, d: u32| (s * a + d * (255 - a)) / 255;
            *dst_px = (mix((src >> 16) & 0xFF, (*dst_px >> 16) & 0xFF) << 16)
                | (mix((src >> 8) & 0xFF, (*dst_px >> 8) & 0xFF) << 8)
                | mix(src & 0xFF, *dst_px & 0xFF);
        }
    }
    let center = frame.px[(dst.y + dst.h / 2) as usize * 640 + 320];
    assert_eq!(center, 0x336699, "frame visível no centro da tela");
    // Região parcial (botão acende) também não cobre a tela.
    app.touch_fingers.push((1, TouchButton::Menu));
    let dirty = app.draw_touch_layer(&mut layer).expect("MENU acendeu");
    assert!(dirty.y + dirty.h <= dst.y + dst.h);
    let top = layer.px[(dst.y + 4) as usize * 640 + (dst.x + dst.w / 2) as usize];
    assert_eq!(top >> 24, 0, "parcial cobriu a tela");
    // Menu aberto: painel do overlay visível através da camada.
    app.menu_open = true;
    assert!(app.draw_touch_layer(&mut layer).is_some());
    let panel = layer.px[200 * 640 + 320];
    assert_eq!(panel >> 24, 0, "menu coberto pelo corpo");
    app.menu_open = false;
    assert!(app.draw_touch_layer(&mut layer).is_some());
}

#[test]
fn save_roundtrip_recovery_after_restart_for_all_chips() {
    for tag in ["SRAM_V113", "EEPROM_V122", "FLASH512_V131", "FLASH1M_V103"] {
        let f = Fixture::new();
        let open = || {
            let mut rom = vec![0; 0x8000];
            rom[0x100..0x100 + tag.len()].copy_from_slice(tag.as_bytes());
            App::new(rom.into(), Kind::Gba, f.0.clone(), &f.opts()).unwrap()
        };
        let path = f.0.with_extension("sav");
        let mut first = open();
        let n = first.sys.save_ram().len();
        assert!(n > 0, "{tag}");
        let original: Vec<u8> = (0..n).map(|i| i as u8).collect();
        let newer: Vec<u8> = original.iter().map(|b| !b).collect();
        first.sys.load_save_ram(&original);
        assert!(first.save_battery());
        drop(first);
        let mut second = open();
        assert!(second.sys.save_ram() == original, "{tag}");
        second.sys.load_save_ram(&newer);
        second.save_battery_periodic();
        assert!(second.save_battery());
        drop(second);
        assert!(open().sys.save_ram() == newer, "{tag}");
        let bak = path.with_extension("sav.bak");
        assert!(fs::read(&bak).unwrap() == original, "{tag}");
        fs::write(&path, &newer[..13]).unwrap();
        assert!(open().sys.save_ram() == original, "{tag}");
        assert_eq!(fs::read(path.with_extension("sav.invalid")).unwrap(), newer[..13]);
        assert!(fs::read(&path).unwrap() == original);
        assert!(fs::read(&bak).unwrap() == original);
        fs::remove_file(&path).unwrap();
        assert!(open().sys.save_ram() == original);
        assert!(fs::read(path).unwrap() == original);
    }
}

#[test]
fn ritmo_sustentado_reduz_falhas_sem_acumular_atraso() {
    let entrada = [1200i16, -800].repeat(738);
    let mut out = Vec::new();
    for fps in [41.0, 45.0, 50.0, 55.0, 56.0, 58.0, 59.73] {
        let mut saldo = 0.0;
        let mut ritmo = 1.0;
        let mut fila = 50.0f64;
        for frame in 0..600 {
            let dt = 1.0 / fps;
            ritmo = ritmo_audio(ritmo, dt);
            fila = (fila - dt * 1000.0).max(0.0);
            compensar_audio(&entrada, fila, 50.0, ritmo, &mut out, &mut saldo);
            if frame > 120 {
                assert!(fila > 0.0 && fila < 80.0, "{fps} fps: {fila}");
            }
            fila += out.len() as f64 / 88.2;
        }
        assert!(out.chunks_exact(2).all(|p| p == [1200, -800]));
        for _ in 0..120 { ritmo = ritmo_audio(ritmo, 1.0 / 59.73); }
        ajustar_ritmo(&entrada, 50.0, 50.0, ritmo, &mut out);
        assert_eq!(out, entrada);
    }
    assert_eq!(ritmo_audio(1.5, 0.3), 1.0);
    ajustar_ritmo(&entrada, 0.0, 50.0, 1.6, &mut out);
    assert_eq!(out.len(), 2 * 1181);
}

#[test]
fn jitter_perto_de_60_nao_prolonga_com_fila_saudavel() {
    // Quadro atrasado + catch-up: ritmo oscila, mas com a fila na
    // faixa morta as amostras vão intactas (sem warble), em 20 ou
    // 50 ms de alvo.
    let entrada: Vec<_> = (0..738).flat_map(|i| [((i * 37) % 2000 - 1000) as i16, -((i * 37) % 2000 - 1000) as i16]).collect();
    let mut out = Vec::new();
    let mut saldo = 0.0;
    let mut ritmo = 1.0;
    for _ in 0..300 {
        for dt in [0.025, 0.0085] {
            ritmo = ritmo_audio(ritmo, dt);
            for alvo in [20.0, 50.0] {
                compensar_audio(&entrada, alvo, alvo, ritmo, &mut out, &mut saldo);
                assert_eq!(out, entrada, "alvo {alvo} ritmo {ritmo}");
            }
        }
    }
    assert_eq!(saldo, 0.0);
}

#[test]
fn queda_leve_preserva_periodo_estereo_e_duracao() {
    // Sinal periódico de 441 Hz. A 55 fps, a interpolação simples
    // alongaria cada período de 100 para cerca de 109 pares.
    let mut out = Vec::new();
    let mut saldo = 0.0;
    let mut total = 0;
    for quadro in 0..1000 {
        let entrada: Vec<_> = (0..738).flat_map(|i| {
            let x = (((i + quadro * 738) % 100) * 200 - 10000) as i16;
            [x, -x]
        }).collect();
        compensar_audio(&entrada, 30.0, 50.0, 59.73 / 55.0, &mut out, &mut saldo);
        total += out.len() / 2;
        assert_eq!(&out[200..], &out[..out.len() - 200]);
        assert_eq!(&out[out.len()-2..], &entrada[1474..]);
    }
    assert!((total as f64 - 738000.0 * 59.73 / 55.0).abs() <= 100.0, "{total}");
    compensar_audio(&[0; 1476], 50.0, 50.0, 1.0, &mut out, &mut saldo);
    assert_eq!(saldo, 0.0);
}
