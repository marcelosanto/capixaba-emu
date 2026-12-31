//! Benchmark GB/GBC/GBA sem frontend. Não abre bateria, configurações ou arquivos de saída.
use capixaba_emu::{gb::Gb, gba::Gba, Input, Kind, System};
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
        let mut gb = Gb::benchmark_boot(loaded.bytes);
        if args[1] != "-" && !gb.load_state(&std::fs::read(&args[1]).map_err(|e| e.to_string())?) {
            return Err("estado GB/GBC inválido".into());
        }
        return measure(&mut gb, frames, mode, auto, mask, |g| {
            if g.double_speed_active() {
                "gbc-2x"
            } else if g.is_cgb() {
                "gbc"
            } else {
                "gb"
            }
        });
    }
    let mut g = if args[1] == "-" {
        Gba::benchmark_boot(loaded.bytes)
    } else {
        let mut g = Gba::new_arc(loaded.bytes);
        let state = std::fs::read(&args[1]).map_err(|e| e.to_string())?;
        let legacy = state.starts_with(b"CAPGBA02");
        let restored = if legacy {
            eprintln!(
                "CAPGBA02 sem identificação da ROM. Confirme que o estado pertence a este jogo."
            );
            g.load_legacy_benchmark_state(&state)
        } else {
            state.starts_with(b"CAPGBA03") && g.load_state(&state)
        };
        if !restored {
            return Err(
                "estado incompatível ou inválido. Use CAPGBA02 ou CAPGBA03 da mesma ROM".into(),
            );
        }
        g
    };
    measure(&mut g, frames, mode, auto, mask, |_| "gba")
}

fn measure<T: System>(
    g: &mut T,
    frames: usize,
    mode: &str,
    auto: bool,
    mask: u16,
    system: fn(&T) -> &'static str,
) -> Result<(), String> {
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
    let mut idle = [0u64; 3]; // acertos, ciclos agrupados, rejeições
    // Amostragem CPU × bus (item A): ms somados por quadro.
    let mut amostra = [0.0f64; 5];
    let mut amostra_janelas = 0u64;
    let mut amostra_instr = 0u64;
    let mut amostra_overhead = 0.0f64;
    let mut amostra_freq_mhz = 0.0f64;
    let mut cycles = 0u64;
    let profile = mode == "perfil" && g.profile().is_some();
    if let Some(p) = g.profile() {
        p.enabled = profile;
    }
    let mut audio_frames = 0usize;
    let mut reads = [0u64; 2];
    let mut empty = [0u64; 2];
    let (mut bg, mut obj, mut sound) = (0u64, 0u64, 0.0);
    #[cfg(feature = "alloc-stats")]
    let mut alloc = (0usize, 0usize, 0usize, 0usize);

    for frame in 0..frames {
        g.set_input(if auto { automatic_input(frame) } else { input });
        if profile {
            g.profile().unwrap().reset();
        }
        #[cfg(feature = "alloc-stats")]
        let before = crate::bench_alloc::snapshot();
        let start = Instant::now();
        g.run_frame();
        let ms = start.elapsed().as_secs_f64() * 1000.0;
        #[cfg(feature = "alloc-stats")]
        {
            let after = crate::bench_alloc::snapshot();
            let n = after.0.wrapping_sub(before.0);
            alloc.0 += n;
            alloc.1 += after.1.wrapping_sub(before.1);
            if n > alloc.2 {
                alloc.2 = n;
                alloc.3 = frame;
            }
        }
        samples[0].push(ms);
        if profile {
            let p = g.profile().unwrap();
            let [cpu, bus, _] = p.cpu_bus_irq_ms(ms);
            samples[1].push(cpu);
            samples[2].push(bus);
            samples[3].push(p.ppu_ms());
            bg += p.bg_ns;
            obj += p.obj_ns;
            sound += p.sound_ms();
            for i in 0..2 {
                reads[i] += p.fifo_reads[i];
                empty[i] += p.fifo_empty[i];
            }
            cycles += p.total_cycles;
            for (total, part) in poll.iter_mut().zip(p.poll_cycles) {
                *total += part;
            }
            let ms = p.sample_ms();
            for (sum, value) in amostra.iter_mut().zip(ms) {
                *sum += value;
            }
            amostra_janelas += p.sample_windows;
            amostra_instr += p.sample_instr;
            amostra_overhead += p.sample_overhead_pct() * ms[4];
            if p.sample_freq_hz > 0 {
                amostra_freq_mhz = p.sample_freq_hz as f64 / 1e6;
            }
            idle[0] += p.idle_hits;
            idle[1] += p.idle_grouped_cycles;
            idle[2] += p.idle_rejects.iter().sum::<u64>();
        }
        // Validação fora do intervalo cronometrado, incluindo som estéreo.
        g.framebuffer().hash(&mut hash);
        let audio = g.take_audio();
        audio_frames += audio.len() / 2;
        audio.hash(&mut hash);
        g.recycle_audio(audio);
    }
    let rss = std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|line| {
                line.strip_prefix("VmHWM:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            })
        })
        .map(|n| n.to_string())
        .unwrap_or_default();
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
            poll[2],
            poll[3]
        )
    } else {
        ",,,,,,,".to_owned()
    };
    let layout = if cfg!(feature = "bus-agrupado") {
        "agrupado"
    } else {
        "normal"
    };
    let mask = if auto {
        "auto".to_owned()
    } else {
        mask.to_string()
    };
    let n = frames as f64;
    let extra = if profile {
        format!(
            "{:.6},{:.6},{:.6},{},{},{},{}",
            bg as f64 / n / 1e6,
            obj as f64 / n / 1e6,
            sound / n,
            reads[0],
            reads[1],
            empty[0],
            empty[1]
        )
    } else {
        ",,,,,,".to_string()
    };
    #[cfg(feature = "alloc-stats")]
    let memory = format!(
        "{:.6},{:.3},{}",
        alloc.0 as f64 / n,
        alloc.1 as f64 / n,
        alloc.2
    );
    #[cfg(not(feature = "alloc-stats"))]
    let memory = ",,";
    // Quadro do pico de alocações (coluna no fim, CSV antigo intacto):
    // separa burst de boot/cena de alocação contínua por quadro.
    #[cfg(feature = "alloc-stats")]
    let alloc_frame = alloc.3.to_string();
    #[cfg(not(feature = "alloc-stats"))]
    let alloc_frame = "";
    let system = system(g);
    println!("versao,layout,modo,quadros,entrada,hash,tempo_ms,core_ms,p95_ms,max_ms,cpu_ms,bus_ms,ppu_ms,ciclos,dispstat_ciclos,vcount_ciclos,if_ciclos,ram_ciclos,sistema,rss_pico_kib,alocacoes_quadro,bytes_quadro,alocacoes_max,amostras_estereo,bg_ms,obj_ms,som_ms,fifo_a,fifo_b,vazia_a,vazia_b,alocacoes_max_quadro,idle_acertos,idle_agrupados,idle_rejeicoes,amostra_janelas,amostra_instrucoes,amostra_fetch_ms,amostra_leitura_ms,amostra_escrita_ms,amostra_exec_ms,amostra_passo_ms,amostra_overhead_pct,amostra_freq_mhz");
    println!("{},{layout},{mode},{frames},{mask},{:016x},{total:.6},{core:.6},{p95:.6},{max:.6},{detail},{system},{rss},{memory},{audio_frames},{extra},{alloc_frame},{},{},{},{amostra_janelas},{amostra_instr},{:.6},{:.6},{:.6},{:.6},{:.6},{:.2},{amostra_freq_mhz:.1}",capixaba_emu::VERSION,hash.finish(),idle[0],idle[1],idle[2],amostra[0]/n,amostra[1]/n,amostra[2]/n,amostra[3]/n,amostra[4]/n,if amostra[4] > 0.0 { amostra_overhead / amostra[4] } else { 0.0 });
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
