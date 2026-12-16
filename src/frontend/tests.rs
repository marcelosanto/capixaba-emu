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
    fn app(&self, kind: Kind) -> App {
        let mut rom = vec![0; 0x8000];
        rom[0x149] = 2;
        if kind == Kind::Gbc {
            rom[0x143] = 0x80;
        }
        App::new(rom.into(), kind, self.0.clone(), &PlayOptions::default()).unwrap()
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
        assert!(app.message.contains("CARREGADO"));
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
    assert!(!app.cheats[0].1);
    app.selected = 10;
    app.menu_adjust(1);
    app.menu_confirm(&Canvas::new());
    assert!(app.cheats[1].1);
    assert!(!f.app(Kind::Gba).cheats[1].1);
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
            &PlayOptions::default(),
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
    assert!(reopened.message.contains("CARREGADO"));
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
