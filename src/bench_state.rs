//! Benchmark GBA sem frontend. Não abre bateria, configurações ou arquivos de saída.
use capixaba_emu::{gba::Gba, Input, Kind, System};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

fn median(values: &mut [f64]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    let n = values.len();
    (values[(n - 1) / 2] + values[n / 2]) / 2.0
}

pub fn run(args: &[String]) -> Result<(), String> {
    if !(2..=5).contains(&args.len()) {
        return Err("ROM ESTADO [quadros=3600] [leve|perfil] [mascara=0|auto]".into());
    }
    let frames = args
        .get(2)
        .map_or(Ok(3600), |n| n.parse::<usize>())
        .map_err(|_| "quadros inválidos")?;
    if !(1..=360_000).contains(&frames) {
        return Err("use 1 a 360000 quadros".into());
    }
    let mode = args.get(3).map(String::as_str).unwrap_or("perfil");
    if !matches!(mode, "leve" | "perfil") {
        return Err("use leve ou perfil".into());
    }
    let auto = args.get(4).is_some_and(|s| s == "auto");
    let mask = args
        .get(4)
        .filter(|_| !auto)
        .map_or(Ok(0), |s| s.parse::<u16>())
        .map_err(|_| "entrada inválida")?;
    if mask > 1023 {
        return Err("máscara fora de 0..1023".into());
    }
    let (loaded, kind) = super::load(&args[0]);
    if loaded.bytes.is_empty() {
        return Err("ROM vazia. Confira a extração do arquivo.".into());
    }
    if !matches!(kind, Kind::Gba) {
        return Err("somente GBA".into());
    }
    let mut g = if args[1] == "-" {
        Gba::benchmark_boot(loaded.bytes)
    } else {
        let mut g = Gba::new_arc(loaded.bytes);
        let state = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
        let legacy = state.starts_with(b"CAPGBA02");
        let restored = if legacy {
            eprintln!("CAPGBA02 sem identificação da ROM. Confirme que o estado pertence a este jogo.");
            g.load_legacy_benchmark_state(&state)
        } else {
            state.starts_with(b"CAPGBA03") && g.load_state(&state)
        };
        if !restored {
            return Err("estado incompatível ou inválido. Use CAPGBA02 ou CAPGBA03 da mesma ROM".into());
        }
        g
    };
    let input = Input {
        a: mask & 1 != 0,
        b: mask & 2 != 0,
        select: mask & 4 != 0,
        start: mask & 8 != 0,
        right: mask & 16 != 0,
        left: mask & 32 != 0,
        up: mask & 64 != 0,
        down: mask & 128 != 0,
        r: mask & 256 != 0,
        l: mask & 512 != 0,
    };
    let mut samples: [Vec<f64>; 4] = std::array::from_fn(|_| Vec::with_capacity(frames));
    let mut hash = DefaultHasher::new();
    let mut poll = [0u64; 4];
    let mut cycles = 0u64;
    let profile = mode == "perfil";
    g.profile().unwrap().enabled = profile;
    for frame in 0..frames {
        g.set_input(if auto { automatic_input(frame) } else { input });
        if profile {
            g.profile().unwrap().reset();
        }
        let start = Instant::now();
        g.run_frame();
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        samples[0].push(ms);
        if profile {
            let p = g.profile().unwrap();
            let [cpu, bus, _] = p.cpu_bus_irq_ms(ms);
            samples[1].push(cpu);
            samples[2].push(bus);
            samples[3].push(p.ppu_ms());
            cycles += p.total_cycles;
            for (total, part) in poll.iter_mut().zip(p.poll_cycles) {
                *total += part;
            }
        }
        // Validação fora do intervalo cronometrado, incluindo som estéreo.
        g.framebuffer().hash(&mut hash);
        let audio = g.take_audio();
        audio.hash(&mut hash);
        g.recycle_audio(audio);
    }
    g.save_state().hash(&mut hash);
    let total: f64 = samples[0].iter().sum();
    let core = median(&mut samples[0]);
    let p95 = samples[0][(frames * 95).div_ceil(100) - 1];
    let max = samples[0][frames - 1];
    let detail = if profile {
        format!(
            "{:.6},{:.6},{:.6},{cycles},{},{},{},{}",
            median(&mut samples[1]),
            median(&mut samples[2]),
            median(&mut samples[3]),
            poll[0],
            poll[1],
            poll[2], poll[3]
        )
    } else {
        ",,,,,,,".to_owned()
    };
    let layout = if cfg!(feature = "bus-agrupado") {
        "agrupado"
    } else {
        "normal"
    };
    let mask = if auto { "auto".to_owned() } else { mask.to_string() };
    println!("versao,layout,modo,quadros,entrada,hash,tempo_ms,core_ms,p95_ms,max_ms,cpu_ms,bus_ms,ppu_ms,ciclos,dispstat_ciclos,vcount_ciclos,if_ciclos,ram_ciclos");
    println!("{},{layout},{mode},{frames},{mask},{:016x},{total:.6},{core:.6},{p95:.6},{max:.6},{detail}",capixaba_emu::VERSION,hash.finish());
    Ok(())
}

#[cfg(test)]
#[test]
fn mediana_par_e_impar() {
    assert_eq!(median(&mut [9., 2., 4., 1.]), 3.);
    assert_eq!(median(&mut [9., 2., 4.]), 4.);
}

// Mesmo roteiro da sonda de RAM, com soltura entre pulsos.
fn automatic_input(frame: usize) -> Input {
    Input {
        start: frame % 127 < 4,
        a: frame % 53 < 3,
        ..Input::default()
    }
}

#[test]
fn pulsos_repetiveis() {
    assert!(automatic_input(0).start && automatic_input(0).a);
    assert!(!automatic_input(4).start && !automatic_input(4).a);
    assert!(automatic_input(53).a && !automatic_input(53).start);
    assert!(automatic_input(127).start && !automatic_input(127).a);
}
