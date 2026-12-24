// Run after python homebrew/build.py with cargo run --release --example pocket_arcade
use capixaba_emu::{detect, make_system, Input, System};
use std::{fs, path::Path};
fn frames(sys: &mut dyn System, key: u8, n: usize) {
    sys.set_input(Input {
        a: key == b'a',
        start: key == b's',
        right: key == b'r',
        left: key == b'l',
        down: key == b'd',
        up: key == b'u',
        ..Default::default()
    });
    for _ in 0..n {
        sys.run_frame();
        sys.discard_audio();
    }
}
fn main() {
    let base = Path::new("dist/PocketArcade");
    fs::create_dir_all(base.join("Teste")).unwrap();
    for name in [
        "Pixel Kingdom",
        "Crystal Blocks",
        "Retro Racing",
        "Star Dash",
    ] {
        let rom = fs::read(base.join(format!("ROMs/{name}.gba"))).unwrap();
        assert_eq!(rom.len(), 131072);
        assert_eq!(
            rom[160..190].iter().fold(25u8, |s, &b| s.wrapping_add(b)),
            0
        );
        let kind = detect(&rom).unwrap();
        let sys = &mut *make_system(rom, kind);
        frames(sys, 0, 20);
        let title = sys.framebuffer().to_vec();
        assert!(title.iter().filter(|&&p| p != 0).count() > 32000);
        frames(sys, 0, 8);
        assert_eq!(sys.framebuffer(), title);
        if name == "Crystal Blocks" {
            for &key in b"ularraddla" {
                frames(sys, key, 4);
                frames(sys, 0, 4);
            }
        } else {
            frames(sys, b'a', 10);
            frames(sys, b'r', 10);
        }
        assert_ne!(sys.framebuffer(), title);
        let mut ppm = b"P6\n240 160\n255\n".to_vec();
        for c in sys.framebuffer() {
            ppm.extend_from_slice(&c.to_be_bytes()[1..]);
        }
        fs::write(base.join(format!("Teste/{name}.ppm")), ppm).unwrap();
        frames(sys, b's', 6);
        frames(sys, 0, 20);
        assert_eq!(sys.framebuffer(), title, "restart failed for {name}");
        println!("{name}: OK");
    }
}
