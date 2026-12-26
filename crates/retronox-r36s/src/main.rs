//! CLI headless: info / run (dump PPM) / bench.
//! Somente o R36S inclui o menu SDL2.
#[cfg(feature = "alloc-stats")]
mod bench_alloc;

#[cfg(feature = "dev-tools")]
mod bench_state;
#[cfg(feature = "dev-tools")]
use capixaba_emu::gb::Gb;
#[cfg(feature = "dev-tools")]
use capixaba_emu::gba::Gba;
#[cfg(any(r36s_sdl, test))]
mod font;
#[cfg(r36s_sdl)]
mod frontend;
#[cfg(any(r36s_sdl, test))]
mod sysinfo;
#[cfg(r36s_sdl)]
use frontend::{
    play, play_without_rom, Frameskip, PlayOptions, TAB_AUDIO, TAB_CONTROLES, TAB_JOGO,
    TAB_SISTEMA, TAB_VIDEO,
};
use capixaba_emu::{detect, title_of, Kind};
#[cfg(feature = "dev-tools")]
use capixaba_emu::System;
#[cfg(r36s_sdl)]
use std::path::PathBuf;
#[cfg(feature = "dev-tools")]
use std::time::Instant;

fn load(path: &str) -> (capixaba_frontend::archive::LoadedRom, Kind) {
    // .zip/.7z: ROM descompactada em memória; saves ficam ao lado
    // do arquivo compactado (o caminho passado ao frontend é o dele).
    let loaded = capixaba_frontend::archive::load(std::path::Path::new(path)).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1);
    });
    let rom = &*loaded.bytes;
    let kind = detect(rom).unwrap_or_else(|| {
        // Sem logo reconhecível: cai pra extensão
        if path.to_lowercase().ends_with(".gba") {
            Kind::Gba
        } else if path.to_lowercase().ends_with(".gbc") {
            Kind::Gbc
        } else {
            Kind::Gb
        }
    });
    (loaded, kind)
}

fn archive_command(args: &[String]) -> Result<(), String> {
    use capixaba_frontend::archive;
    use std::io::Write;
    let ([path] | [path, _, _]) = args else {
        return Err("uso: capixaba-emu roms-7z PACOTE [NÚMERO DESTINO.gba]".into());
    };
    let data = std::fs::read(path).map_err(|e| e.to_string())?;
    if let [_, number, dest] = args {
        let index = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
            .ok_or("numeração começa em 1")?;
        let (name, bytes) = archive::read_7z_entry(&data, index)?;
        let ext = std::path::Path::new(&name).extension().unwrap_or_default();
        if !std::path::Path::new(dest).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
            return Err("use a mesma extensão da ROM no destino".into());
        }
        let mut file = std::fs::File::create_new(dest).map_err(|e| e.to_string())?;
        file.write_all(&bytes).and_then(|_| file.sync_all()).map_err(|e| e.to_string())?;
        println!("{} bytes, CRC32 {:08X}", bytes.len(), archive::crc32(&bytes));
    } else {
        for (i, name) in archive::list_7z(&data)?.iter().enumerate() {
            println!("{}  {}", i + 1, name.escape_debug());
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).is_some_and(|arg| arg == "roms-7z") {
        if let Err(err) = archive_command(&args[2..]) {
            eprintln!("{err}");
            std::process::exit(2);
        }
        return;
    }
    if args.get(1).is_some_and(|arg| arg == "bench-state") {
        #[cfg(feature = "dev-tools")]
        if let Err(e) = bench_state::run(&args[2..]) {
            eprintln!("bench-state: {e}");
            std::process::exit(2);
        }
        #[cfg(not(feature = "dev-tools"))]
        {
            eprintln!("bench-state exige o binário LOG com dev-tools");
            std::process::exit(2);
        }
        #[cfg(feature = "dev-tools")]
        return;
    }
    if matches!(args.get(1).map(String::as_str), Some("-V" | "--version")) {
        println!("capixaba-emu {}", capixaba_emu::VERSION);
        return;
    }
    #[cfg(all(r36s_sdl, feature = "dev-tools"))]
    let usage = "uso: capixaba-emu [play] [rom[.zip|.7z]|pasta] [opções]  (sem ROM abre o navegador)\n       capixaba-emu <info|run|bench|diag|test> <rom[.zip|.7z]> [opções]\n  play: --fullscreen --menu[=video|audio|controles|jogo|sistema|cheats] --fit --frames N --screenshot arq.ppm --perf-log arq.csv --frameskip auto|0|1|2\n  test: roda test ROM GB (Blargg/Mooneye) [frames]";
    #[cfg(all(r36s_sdl, not(feature = "dev-tools")))]
    let usage = "uso: capixaba-emu [play] [rom[.zip|.7z]|pasta] [opções]  (sem ROM abre o navegador)\n  play: --fullscreen --menu[=video|audio|controles|jogo|sistema|cheats] --fit --frames N --screenshot arq.ppm --frameskip auto|0|1|2";
    #[cfg(not(r36s_sdl))]
    let usage = "CLI do core: capixaba-emu info <rom>. Interface gráfica Android/desktop: repo retronox (irmão deste).";
    #[cfg(r36s_sdl)]
    {
        // Sem comando, só "play", caminho de pasta ou ROM solta:
        // navegador de ROMs ou jogo direto (task 68).
        let command = args.get(1).map(String::as_str);
        let play_like = matches!(command, None | Some("play"))
            || command.is_some_and(|c| {
                #[cfg(feature = "dev-tools")]
                {
                    !matches!(c, "info" | "run" | "bench" | "diag" | "test")
                }
                #[cfg(not(feature = "dev-tools"))]
                {
                    c != "info"
                }
            });
        if play_like {
            let mut opts = PlayOptions::default();
            let mut rom_arg: Option<String> = None;
            let mut i = if command == Some("play") { 2 } else { 1 };
            while i < args.len() {
                match args[i].as_str() {
                    "--fullscreen" => opts.fullscreen = true,
                    "--touch" => opts.touch = true,
                    "--menu" => opts.start_in_menu = true,
                    other if other.starts_with("--menu=") => {
                        opts.start_in_menu = true;
                        opts.start_cheat_list = &other["--menu=".len()..] == "cheats";
                        opts.start_tab = match &other["--menu=".len()..] {
                            "video" | "vídeo" => TAB_VIDEO,
                            "audio" | "áudio" => TAB_AUDIO,
                            "controles" => TAB_CONTROLES,
                            "sistema" => TAB_SISTEMA,
                            _ => TAB_JOGO,
                        };
                    }
                    "--fit" => opts.fit_screen = true,
                    "--frames" => {
                        i += 1;
                        opts.max_frames = args.get(i).and_then(|s| s.parse().ok());
                    }
                    "--screenshot" => {
                        i += 1;
                        opts.screenshot = args.get(i).map(PathBuf::from);
                    }
                    #[cfg(feature = "dev-tools")]
                    "--perf-log" => {
                        i += 1;
                        opts.perf_log = args.get(i).map(PathBuf::from);
                    }
                    "--frameskip" => {
                        i += 1;
                        match args.get(i).and_then(|s| Frameskip::parse(s)) {
                            Some(f) => {
                                opts.frameskip = f;
                                opts.frameskip_set = true;
                            }
                            None => {
                                eprintln!("--frameskip espera auto, 0, 1 ou 2");
                                std::process::exit(2);
                            }
                        }
                    }
                    other if other.starts_with("--") => eprintln!("opção ignorada: {other}"),
                    other => {
                        if rom_arg.is_none() {
                            rom_arg = Some(other.to_owned());
                        }
                    }
                }
                i += 1;
            }
            let result = match rom_arg {
                Some(path) if std::path::Path::new(&path).is_dir() => {
                    opts.start_dir = Some(PathBuf::from(path));
                    play_without_rom(opts)
                }
                Some(path) => {
                    let (loaded, kind) = load(&path);
                    play(loaded.bytes.clone(), kind, PathBuf::from(path), opts)
                }
                None => play_without_rom(opts),
            };
            if let Err(e) = result {
                eprintln!("{e}");
                std::process::exit(1);
            }
            return;
        }
    }
    if args.len() < 3 {
        eprintln!("{usage}");
        std::process::exit(2);
    }
    let (loaded, kind) = load(&args[2]);
    let rom = loaded.bytes.clone(); // Arc: clone barato
    match args[1].as_str() {
        #[cfg(feature = "dev-tools")]
        "test" => {
            // Roda uma test ROM (Blargg/Mooneye): saída serial e/ou
            // protocolo de memória do Blargg ($A000 status, $A004 texto)
            let frames: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(3600);
            let mut gb = Gb::new_arc(rom);
            let mut done = false;
            for chunk in 0..(frames / 60).max(1) {
                for _ in 0..60 {
                    gb.run_frame();
                    gb.discard_audio();
                }
                let _ = chunk;
                if gb.serial_out.windows(6).any(|w| w == b"Passed")
                    || gb.serial_out.windows(6).any(|w| w == b"Failed")
                {
                    done = true;
                    break;
                }
                if gb.peek(0xA001) == 0xDE && gb.peek(0xA002) == 0xB0 && gb.peek(0xA003) == 0x61
                    && gb.peek(0xA000) != 0x80
                {
                    done = true;
                    break;
                }
            }
            print!("{}", String::from_utf8_lossy(&gb.serial_out));
            if gb.peek(0xA001) == 0xDE && gb.peek(0xA002) == 0xB0 && gb.peek(0xA003) == 0x61 {
                let status = gb.peek(0xA000);
                let mut text = Vec::new();
                for addr in 0xA004..0xC000 {
                    let b = gb.peek(addr);
                    if b == 0 {
                        break;
                    }
                    text.push(b);
                }
                print!("{}", String::from_utf8_lossy(&text));
                println!("[status Blargg: {}]", if status == 0 { "Passed" } else { "Failed" });
            } else if !done {
                println!("[sem resultado em {frames} frames]");
            }
            println!();
        }
        "info" => {
            println!("sistema: {kind:?}");
            println!("título:  {}", title_of(&rom, kind));
            println!("tamanho: {} KB", rom.len() / 1024);
            if kind != Kind::Gba {
                println!("cartucho: tipo 0x{:02X}, ROM {} KB, RAM código {}",
                    rom.get(0x147).copied().unwrap_or(0),
                    32 << rom.get(0x148).copied().unwrap_or(0),
                    rom.get(0x149).copied().unwrap_or(0));
            }
        }
        #[cfg(feature = "dev-tools")]
        "diag" => {
            // Roda N frames e imprime o estado interno (GBA)
            let frames: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(600);
            let mut gba = Gba::new_arc(rom);
            gba.set_trace(true);
            // Task 35: mede só a emulação (diag/println fora do relógio)
            // e aperta Start/A alternando pra passar de telas de título.
            let mut elapsed = std::time::Duration::ZERO;
            for frame in 1..=frames {
                let input = capixaba_emu::Input {
                    start: (frame / 60) % 2 == 0,
                    a: (frame / 60) % 2 == 1,
                    ..Default::default()
                };
                gba.set_input(input);
                let t = Instant::now();
                gba.run_frame();
                elapsed += t.elapsed();
                gba.discard_audio();
                if frame % 60 == 0 || frame == frames {
                    println!("frame {frame}: {}", gba.diag());
                }
            }
            eprintln!("{frames} quadros em {:.2?} ({:.1} fps de diagnóstico)",
                elapsed, frames as f64 / elapsed.as_secs_f64().max(1e-9));
        }
        #[cfg(feature = "dev-tools")]
        "run" | "bench" => {
            let frames: u32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(60);
            let mut sys = capixaba_emu::make_system_arc(rom, kind);
            let start = Instant::now();
            for _ in 0..frames {
                sys.run_frame();
                sys.discard_audio();
            }
            let elapsed = start.elapsed();
            println!(
                "{frames} frames em {:.2?} ({:.0} fps, {:.1}x tempo real)",
                elapsed,
                frames as f64 / elapsed.as_secs_f64(),
                frames as f64 / elapsed.as_secs_f64() / 59.73
            );
            if let Some(out) = args.get(4) {
                let mut ppm = format!("P6\n{} {}\n255\n", sys.width(), sys.height()).into_bytes();
                for px in sys.framebuffer() {
                    ppm.extend_from_slice(&[(px >> 16) as u8, (px >> 8) as u8, *px as u8]);
                }
                std::fs::write(out, ppm).expect("escrever PPM");
                println!("frame salvo em {out}");
            }
        }
        _ => {
            eprintln!("{usage}");
            std::process::exit(2);
        }
    }
}
