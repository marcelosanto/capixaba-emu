use super::*;

#[test]
fn timers_keep_phase_and_cascaded_irqs() {
    let mut b = Bus::new(Arc::from(&[][..]));
    b.write_io16(0x100, 0xfffc);
    b.write_io16(0x102, 0xc1);
    b.write_io16(0x104, 0xfffe);
    b.write_io16(0x106, 0xc4);
    b.advance_timers(127);
    assert_eq!(b.read16(0x04000100), 0xfffd);
    b.advance_timers(128);
    assert_eq!(b.io16(0x202) & 24, 0);
    b.advance_timers(1);
    assert_eq!(b.io16(0x202) & 24, 8);
    b.advance_timers(3 * 256 + 64);
    assert_eq!(b.io16(0x202) & 24, 24);
    assert_eq!(b.read16(0x04000100), 0xfffd);
    assert_eq!(b.read16(0x04000104), 0xfffe);
}

#[test]
fn mirrored_wram_keeps_halfword_order() {
    let mut b = Bus::new(Arc::from(&[][..]));
    for (base, size) in [(0x02000000, 0x40000), (0x03000000, 0x8000)] {
        b.write32(base + size - 4, 0x12345678);
        b.write16(base + 2 * size - 2, 0xabcd);
        assert_eq!(b.read32(base + size - 4), 0xabcd5678);
    }
}

#[test]
fn opaque_row_matches_full_compositor() {
    let mut b = Bus::new(Arc::from(&[][..]));
    b.write16(0x05000002, 0x001f);
    b.write16(0x05000202, 0x03e0);
    b.write16(0x06000000, 0x1111);
    b.write16(0x06010000, 0x0011);
    b.set_io16(8, 0x0101);
    b.set_io16(0, 0x1100);
    let mut fast = [0; WIDTH];
    let mut full = [0; WIDTH];
    render_scanline(&mut b, 0, &mut fast);
    b.set_io16(0, 0x3100);
    b.set_io16(0x48, 0x3f);
    b.set_io16(0x4a, 0x3f);
    render_scanline(&mut b, 0, &mut full);
    assert_ne!(fast[0], fast[3]);
    assert_ne!(fast[3], fast[7]);
    assert_eq!(fast, full);
}

#[test]
fn janela_tudo_visivel_equivale_sem_janela() {
    // Compositor de 6 vagas fixas (pré-0.20): WIN0 cobrindo a linha
    // com tudo visível (inclusive wrap x1>x2) tem que dar a mesma
    // imagem do caminho sem janela; WINOUT escondendo BG0 revela o
    // backdrop atrás dele.
    let mut b = Bus::new(Arc::from(&[][..]));
    b.write16(0x05000002, 0x001f);
    b.write16(0x06000000, 0x1111);
    b.set_io16(8, 0x0101);
    b.set_io16(0, 0x0100); // BG0
    let mut sem = [0; WIDTH];
    render_scanline(&mut b, 0, &mut sem);
    b.set_io16(0, 0x2100); // BG0 + WIN0
    b.set_io16(0x040, (200 << 8) | 100); // WIN0H com wrap: x>=200 ou x<100
    b.set_io16(0x044, 0x00a0); // WIN0V y 0..160
    b.set_io16(0x048, 0x003f); // dentro: tudo
    b.set_io16(0x04a, 0x003f); // fora: tudo
    let mut com = [0; WIDTH];
    render_scanline(&mut b, 0, &mut com);
    assert_eq!(sem, com);
    b.set_io16(0x04a, 0x003e); // fora: sem BG0
    render_scanline(&mut b, 0, &mut com);
    assert_eq!(com[48], sem[48]); // dentro da janela (wrap) igual
    assert_ne!(com[152], sem[152]); // fora: BG0 escondido
}

#[test]
fn fused_bus_paths_match_inner_and_cost() {
    // 0.15.0: caminho fundido cobra e devolve igual ao caminho geral.
    let mut rom = vec![0u8; 0x8000];
    rom[0x100..0x104].copy_from_slice(&0x89ab_cdefu32.to_le_bytes());
    let mut b = Bus::new(rom.into());
    b.write32(0x0200_0010, 0x1234_5678);
    b.write16(0x0300_0020, 0x9abc);
    b.write8(0x0200_0014, 0x5a);
    assert_eq!(b.read32(0x0200_0010), 0x1234_5678);
    assert_eq!(b.read16(0x0300_0020), 0x9abc);
    assert_eq!(b.read8(0x0200_0014), 0x5a);
    assert_eq!(b.read32(0x0800_0100), 0x89ab_cdef);
    assert_eq!(b.read16(0x0800_0102), 0x89ab);
    // Custos: EWRAM32=6, IWRAM16=1, ROM16 não-seq=2, seq=1.
    b.access_cycles = 0; b.last_access = 0;
    let _ = b.read32(0x0200_0000);
    assert_eq!(b.access_cycles, 6);
    b.access_cycles = 0;
    let _ = b.read16(0x0300_0000);
    assert_eq!(b.access_cycles, 1);
    b.access_cycles = 0; b.last_access = 0;
    let _ = b.read16(0x0800_0000);
    let _ = b.read16(0x0800_0002);
    assert_eq!(b.access_cycles, 6); // ROM16 WAITCNT=0: nao-seq 4 + seq 2
    // Escrita em ROM comum ignorada, sem quebrar prefetch accounting.
    b.write32(0x0800_0100, 0);
    assert_eq!(b.read32(0x0800_0100), 0x89ab_cdef);
}

#[test]
fn region_counts_include_block_copies_but_exclude_speculative_reads() {
    let mut b = Bus::new(vec![0; 512].into());
    b.profile.enabled = true;
    b.fetch32_decoded(0x08000000);
    b.fetch32_decoded(0x08000004);
    b.fetch16_decoded(0x08000000);
    b.read16(0x04000000);
    assert!(b.copy_block(0x02000000, 0x03000000, 4, 4, false));
    let p = &b.profile;
    assert_eq!((p.fetch_arm, p.fetch_thumb), (2, 1));
    // Buscas ARM e Thumb leem direto (sem icache desde 21/12).
    assert_eq!((p.cache_hits, p.cache_misses), (0, 0));
    assert_eq!((p.regions[2], p.regions[3], p.regions[4], p.regions[8]), (4, 4, 1, 3));
    assert_eq!(p.regions.iter().sum::<u64>(), p.bus_accesses);
    b.profile.reset();
    assert!(b.profile.enabled);
    assert_eq!(b.profile.regions, [0; 17]);
    assert_eq!(b.profile.cache_hits + b.profile.cache_misses, 0);
}

#[test]
fn bios_ram_reset_and_irq_mirror_invalidate_cached_code() {
    let mut b = Bus::new(Arc::from(&[][..]));
    let mut cpu = Cpu::new();
    for a in [0x02000000, 0x03000000] {
        b.write32(a, 0x12345678);
        assert_eq!(b.fetch32_decoded(a).0, 0x12345678);
        cpu.regs[0] = 3;
        cpu.handle_swi(&mut b, 1, 0);
        assert_eq!(b.fetch32_decoded(a).0, 0);
    }
    assert_eq!(b.fetch16_decoded(0x03007ff8).0, 0);
    b.request_irq(8);
    assert_eq!(b.fetch16_decoded(0x03007ff8).0, 8);
}

#[test]
fn code_fill_matches_uncached_at_boundaries() {
    let rom: Arc<[u8]> = (0..259).map(|i| i as u8).collect::<Vec<_>>().into();
    let mut b = Bus::new(rom.clone());
    let mut reference = Bus::new(rom);
    for prefetch in [0, 0x4000] {
        b.write_io16(0x204, prefetch);
        reference.write_io16(0x204, prefetch);
        for base in [0x02003ffc, 0x030007fc, 0x03007ffc, 0x080000c0, 0x080000fc, 0x09fffffc] {
            for a in (base..base + 16).step_by(4) {
                reference.charge_fetch(a, 4);
                assert_eq!(b.fetch32_decoded(a).0, reference.read32_inner(a));
                for h in [a, a + 2] {
                    reference.charge_fetch(h, 2);
                    assert_eq!(b.fetch16_decoded(h).0, reference.read16_inner(h));
                }
                assert_eq!(b.access_cycles, reference.access_cycles);
                assert_eq!(b.prefetch_halfwords, reference.prefetch_halfwords);
            }
        }
    }
}

#[test]
fn bulk_timing_matches_individual_accesses() {
    let mut fast = Bus::new(vec![1; 4096].into());
    let mut slow = Bus::new(vec![1; 4096].into());
    let dst = 0x06000000;
    for src in [0x02000000, 0x03000000, 0x08000100, 0x0a000100] {
        for width in [2, 4] {
            for fixed in [false, true] {
                for count in [1, 3, 128] {
                    for b in [&mut fast, &mut slow] {
                        b.write_io16(0x204, 0x4014);
                        b.fetch16_decoded(0x08000000);
                        b.last_access = src - width;
                        b.access_cycles = 0;
                    }
                    assert!(fast.copy_block(src, dst, count, width, fixed));
                    for i in 0..count {
                        slow.charge(if fixed { src } else { src + i * width }, width);
                        slow.charge(dst + i * width, width);
                    }
                    assert_eq!(fast.access_cycles, slow.access_cycles);
                    assert_eq!(fast.last_access, slow.last_access);
                    assert_eq!(fast.prefetch_start, slow.prefetch_start);
                    assert_eq!(fast.prefetch_halfwords, slow.prefetch_halfwords);
                }
            }
        }
    }
    assert!(!fast.copy_block(0x080000c0, dst, 4, 4, false));
}

#[test]
fn text_tiles_match_pixel_reference_across_wrap_flip_and_mosaic() {
    let mut b = Bus::new(Arc::from(&[][..]));
    for (i, byte) in b.vram.iter_mut().enumerate() {
        *byte = (i * 37 + (i >> 3)) as u8;
    }
    for (i, color) in b.palette_cache.iter_mut().enumerate() {
        *color = i as u32;
    }
    let blank = ppu::Pixel::new(0, 0, 0, false);
    for wide in [false, true] {
        for depth in [4, 8] {
            let ctrl = 0x1000 | if wide { 0x4000 } else { 0 } | if depth == 8 { 128 } else { 0 };
            for scroll in [0, 5, 253, 509] {
                b.set_io16(0x10, scroll);
                for mosaic in [1, 3, 8, 13, 16] {
                    let mut layers = [[blank; 1]; WIDTH];
                    ppu::render_text_scanline(&b, 0, ctrl, 3, mosaic > 1, mosaic,
                        &mut |line, x, c| line[x][0] = ppu::Pixel::new(c, 0, 0, false), &mut layers);
                    for (x, pixel) in layers.iter().enumerate() {
                        let px = (scroll as usize + x / mosaic * mosaic) % if wide { 512 } else { 256 };
                        let map = 0x8000 + px / 256 * 2048 + (px % 256) / 8 * 2;
                        let tile = u16::from_le_bytes([b.vram[map], b.vram[map+1]]) as usize;
                        let y = if tile & 2048 == 0 { 3 } else { 4 };
                        let col = if tile & 1024 == 0 { px % 8 } else { 7 - px % 8 };
                        let pos = (tile & 1023) * 64 + y * 8 + col;
                        let expected = if depth == 8 {
                            b.vram[pos] as usize
                        } else {
                            let nib = (b.vram[pos / 2] >> (4 * (pos % 2))) & 15;
                            if nib == 0 { 0 } else { (tile >> 12) * 16 + nib as usize }
                        };
                        assert_eq!(pixel[0].color(), expected as u32);
                    }
                }
            }
        }
    }
}

/// Bench manual (0.18.4): cargo test --release bench_hot_paths -- --ignored --nocapture
#[test]
#[ignore]
fn bench_hot_paths() {
    use std::time::Instant;
    let mut rom = vec![0u8; 0x100000];
    for (i, b) in rom.iter_mut().enumerate() { *b = ((i * 37) >> 3) as u8; }
    let mut b = Bus::new(rom.into());
    let med = |mut v: Vec<f64>| { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[v.len() / 2] };
    // IWRAM read32/write32/read16 (região dominante nos CSVs do R36S)
    let mut ts = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let mut acc = 0u32;
        for i in 0..2_000_000u32 {
            let a = 0x0300_0000 + (i & 0x3ffc);
            acc = acc.wrapping_add(b.read32(a));
            b.write32(a, acc);
            acc = acc.wrapping_add(b.read16(a + 2) as u32);
        }
        ts.push(t.elapsed().as_secs_f64() * 1e3);
        std::hint::black_box(acc);
    }
    println!("iwram r32/w32/r16 2M: {:.2} ms", med(ts));
    // Fetch ARM em ROM e IWRAM (direto, sem icache)
    for (name, base) in [("rom", 0x0800_1000u32), ("iwram", 0x0300_1000)] {
        let mut ts = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            let mut acc = 0u32;
            for i in 0..2_000_000u32 {
                acc = acc.wrapping_add(b.fetch32_decoded(base + (i & 0xffc)).0);
            }
            ts.push(t.elapsed().as_secs_f64() * 1e3);
            std::hint::black_box(acc);
        }
        println!("fetch32 {name} 2M: {:.2} ms", med(ts));
    }
    // PPU densa: 4 BG texto + 64 OBJ 16x16 semitransparentes desligados
    for i in 0..b.vram.len() { b.vram[i] = ((i * 37) >> 3) as u8; }
    for i in 0..512 { b.palette_cache[i] = i as u32 * 0x010101; }
    for i in 0..64usize {
        let off = i * 8;
        let y = (i % 8) * 16;
        let x = (i / 8) * 28;
        b.oam[off..off + 2].copy_from_slice(&(y as u16).to_le_bytes());
        b.oam[off + 2..off + 4].copy_from_slice(&((x as u16) | (1 << 14)).to_le_bytes());
        b.oam[off + 4..off + 6].copy_from_slice(&((i as u16) | ((i as u16 & 3) << 10)).to_le_bytes());
    }
    b.obj_list_dirty = true;
    b.set_io16(0, 0x1f00); // BG0-3 + OBJ, modo 0, sem janela/blending
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    let mut ts = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        for _ in 0..2000 {
            for y in 0..HEIGHT { render_scanline(&mut b, y, &mut fb); }
        }
        ts.push(t.elapsed().as_secs_f64() * 1e3);
    }
    println!("ppu densa 2000 frames: {:.2} ms (hash {:#x})", med(ts),
        fb.iter().fold(0u32, |a, p| a.wrapping_add(*p).rotate_left(1)));
    // PPU densa com janela + blending (intros/diálogos/fades): mesmo
    // cenário, mas WIN0 cobrindo metade da tela e alpha BG0 sobre BG1.
    // É o caminho de 6 camadas por pixel do compositor.
    b.set_io16(0, 0x1f00 | 0x2000); // + WIN0
    b.set_io16(0x040, (16 << 8) | 200); // WIN0H x 16..200
    b.set_io16(0x044, (8 << 8) | 150); // WIN0V y 8..150
    b.set_io16(0x048, 0x003f); // WININ: tudo + blending dentro
    b.set_io16(0x04a, 0x003f); // WINOUT idem
    // BLDCNT alpha: alvo1 OBJ+BG0, alvo2 BG0+BG1 (blend de verdade)
    b.set_io16(0x050, (1 << 4) | 1 | 0x40 | (1 << 8) | (1 << 9));
    b.set_io16(0x052, 8 | (8 << 8)); // BLDALPHA EVA=EVB=8
    let mut ts = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        for _ in 0..2000 {
            for y in 0..HEIGHT { render_scanline(&mut b, y, &mut fb); }
        }
        ts.push(t.elapsed().as_secs_f64() * 1e3);
    }
    println!("ppu janela+blend 2000 frames: {:.2} ms (hash {:#x})", med(ts),
        fb.iter().fold(0u32, |a, p| a.wrapping_add(*p).rotate_left(1)));
}

/// Bench manual 0.19.5 (itens 2/3/6): Thumb sequencial em ROM,
/// leitura ROM/IWRAM e cena tipo Hobbit (modo 1: 2 BG texto +
/// BG2 afim + OBJ; variantes janela que restringe e semitransparente).
/// cargo test --release bench_thumb_hobbit -- --ignored --nocapture
#[test]
#[ignore]
fn bench_thumb_hobbit() {
    use std::time::Instant;
    let med = |mut v: Vec<f64>| { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[v.len() / 2] };
    let mut rom = vec![0u8; 0x100000];
    for (i, b) in rom.iter_mut().enumerate() { *b = ((i * 37) >> 3) as u8; }
    let mut b = Bus::new(rom.into());
    b.write_io16(0x204, 0x4014); // WAITCNT típico + prefetch
    // Thumb sequencial em ROM (64-78 mil buscas/quadro nos lentos)
    let mut ts = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let mut acc = 0u32;
        for i in 0..2_000_000u32 {
            acc = acc.wrapping_add(b.fetch16_decoded(0x0800_1000 + (i & 0xffe)).0 as u32);
        }
        ts.push(t.elapsed().as_secs_f64() * 1e3);
        std::hint::black_box(acc);
    }
    println!("fetch16 thumb rom seq 2M: {:.2} ms", med(ts));
    // Thumb + carga IWRAM intercalada (laço típico de jogo)
    let mut ts = Vec::new();
    for _ in 0..5 {
        let t = Instant::now();
        let mut acc = 0u32;
        for i in 0..1_000_000u32 {
            acc = acc.wrapping_add(b.fetch16_decoded(0x0800_1000 + (i & 0xffe)).0 as u32);
            acc = acc.wrapping_add(b.read32(0x0300_0000 + (i & 0x3ffc)));
            b.write32(0x0300_0000 + (i & 0x3ffc), acc);
        }
        ts.push(t.elapsed().as_secs_f64() * 1e3);
        std::hint::black_box(acc);
    }
    println!("thumb+iwram r32/w32 1M: {:.2} ms", med(ts));
    // Leitura sequencial ROM 16/32
    for width in [2u32, 4] {
        let mut ts = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            let mut acc = 0u32;
            for i in 0..2_000_000u32 {
                let a = 0x0800_1000 + ((i * width) & 0xffc);
                acc = acc.wrapping_add(if width == 2 { b.read16(a) as u32 } else { b.read32(a) });
            }
            ts.push(t.elapsed().as_secs_f64() * 1e3);
            std::hint::black_box(acc);
        }
        println!("read{width} rom seq 2M: {:.2} ms", med(ts));
    }
    // Cena tipo Hobbit
    for i in 0..b.vram.len() { b.vram[i] = ((i * 37) >> 3) as u8; }
    for i in 0..512 { b.palette_cache[i] = i as u32 * 0x010101; }
    for i in 0..64usize {
        let off = i * 8;
        let y = (i % 8) * 16;
        let x = (i / 8) * 28;
        b.oam[off..off + 2].copy_from_slice(&(y as u16).to_le_bytes());
        b.oam[off + 2..off + 4].copy_from_slice(&((x as u16) | (1 << 14)).to_le_bytes());
        b.oam[off + 4..off + 6].copy_from_slice(&((i as u16) | ((i as u16 & 3) << 10)).to_le_bytes());
    }
    b.obj_list_dirty = true;
    // BG0/BG1 texto, BG2 afim (ctrl: char/screen base, tamanho)
    b.set_io16(0x008, 0x0000);
    b.set_io16(0x00a, 0x0101);
    b.set_io16(0x00c, 0x4282); // afim: wrap + tamanho 64 tiles
    b.set_io16(0x020, 0x00c0); // PA rotação/escala isométrica aprox.
    b.set_io16(0x022, 0x0040); // PB
    b.set_io16(0x024, 0xffc0); // PC
    b.set_io16(0x026, 0x00c0); // PD
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    for (name, dispcnt, semi) in [
        ("hobbit modo1 afim+texto+obj", 0x1701u16, false),
        ("hobbit janela restringe", 0x3701, false),
        ("hobbit obj semitransparente", 0x1701, true),
    ] {
        // semitransparente: mode=1 nos OBJ (attr0 bits 10-11)
        for i in 0..64usize {
            let off = i * 8;
            let mut a0 = u16::from_le_bytes([b.oam[off], b.oam[off + 1]]);
            a0 = if semi { a0 | (1 << 10) } else { a0 & !(1 << 10) };
            b.oam[off..off + 2].copy_from_slice(&a0.to_le_bytes());
        }
        b.obj_list_dirty = true;
        b.set_io16(0, dispcnt);
        b.set_io16(0x040, (16 << 8) | 200);
        b.set_io16(0x044, (8 << 8) | 150);
        b.set_io16(0x048, 0x003d); // WININ esconde BG1: restringe
        b.set_io16(0x04a, 0x003f);
        b.set_io16(0x050, 0);
        let mut ts = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            for _ in 0..1000 {
                b.bg_ref = [[0, 0], [0, 0]];
                for y in 0..HEIGHT {
                    render_scanline(&mut b, y, &mut fb);
                    b.bg_ref[0][0] += 0x40;
                    b.bg_ref[0][1] += 0xc0;
                }
            }
            ts.push(t.elapsed().as_secs_f64() * 1e3);
        }
        println!("{name} 1000 frames: {:.2} ms (hash {:#x})", med(ts),
            fb.iter().fold(0u32, |a, p| a.wrapping_add(*p).rotate_left(1)));
    }
}

/// Bench manual de diagnóstico do caminho janela/blending:
/// cargo test --release bench_ppu_partes -- --ignored --nocapture
#[test]
#[ignore]
fn bench_ppu_partes() {
    use std::time::Instant;
    let mut b = Bus::new(vec![0u8; 0x100000].into());
    for i in 0..b.vram.len() { b.vram[i] = ((i * 37) >> 3) as u8; }
    for i in 0..512 { b.palette_cache[i] = i as u32 * 0x010101; }
    for i in 0..64usize {
        let off = i * 8;
        let y = (i % 8) * 16;
        let x = (i / 8) * 28;
        b.oam[off..off + 2].copy_from_slice(&(y as u16).to_le_bytes());
        b.oam[off + 2..off + 4].copy_from_slice(&((x as u16) | (1 << 14)).to_le_bytes());
        b.oam[off + 4..off + 6].copy_from_slice(&((i as u16) | ((i as u16 & 3) << 10)).to_le_bytes());
    }
    b.obj_list_dirty = true;
    b.set_io16(0x040, (16 << 8) | 200);
    b.set_io16(0x044, (8 << 8) | 150);
    b.set_io16(0x048, 0x003f);
    b.set_io16(0x04a, 0x003f);
    let mut fb = vec![0u32; WIDTH * HEIGHT];
    let med = |mut v: Vec<f64>| { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[v.len() / 2] };
    for (name, dispcnt, bldcnt) in [
        ("janela vazia", 0x2000u16, 0u16),
        ("janela BG0", 0x2100, 0),
        ("janela 4BG", 0x2f00, 0),
        ("janela 4BG+OBJ", 0x3f00, 0),
        ("blend 4BG+OBJ sem janela", 0x1f00, (1 << 4) | 1 | 0x40 | (1 << 8) | (1 << 9)),
        ("janela+blend 4BG+OBJ", 0x3f00, (1 << 4) | 1 | 0x40 | (1 << 8) | (1 << 9)),
        ("sem nada 4BG+OBJ", 0x1f00, 0),
    ] {
        b.set_io16(0, dispcnt);
        b.set_io16(0x050, bldcnt);
        b.set_io16(0x052, 8 | (8 << 8));
        let mut ts = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            for _ in 0..1000 {
                for y in 0..HEIGHT { render_scanline(&mut b, y, &mut fb); }
            }
            ts.push(t.elapsed().as_secs_f64() * 1e3);
        }
        println!("{name} 1000 frames: {:.2} ms (hash {:#x})", med(ts),
            fb.iter().fold(0u32, |a, p| a.wrapping_add(*p).rotate_left(1)));
    }
}

/// Bench manual 0.19.6: acesso misto a dados (EWRAM/IWRAM/ROM/VRAM/
/// palette/OAM) + fetch Thumb, padrão pseudo-aleatório determinístico
/// — é o regime dos jogos lentos (bus dominante), não região única.
/// cargo test --release bench_mixed_bus -- --ignored --nocapture
#[test]
#[ignore]
fn bench_mixed_bus() {
    use std::time::Instant;
    let med = |mut v: Vec<f64>| { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[v.len() / 2] };
    let mut rom = vec![0u8; 0x100000];
    for (i, b) in rom.iter_mut().enumerate() { *b = ((i * 37) >> 3) as u8; }
    let mut b = Bus::new(rom.into());
    b.write_io16(0x204, 0x4014);
    let bases = [0x0200_0000u32, 0x0300_0000, 0x0800_0000, 0x0600_0000, 0x0500_0000, 0x0700_0000];
    let mut ts = Vec::new();
    let mut hash = 0u32;
    for _ in 0..5 {
        let t = Instant::now();
        let mut acc = 0u32;
        let mut x = 0x1234_5678u32;
        for i in 0..1_000_000u32 {
            x ^= x << 13; x ^= x >> 17; x ^= x << 5;
            let base = bases[(x >> 28) as usize % 6];
            let a = base + (x & 0x3ffc);
            acc = acc.wrapping_add(b.read32(a));
            acc = acc.wrapping_add(b.read16(a + 2) as u32);
            if i & 3 == 0 { b.write32(0x0300_0000 + (x & 0x3ffc), acc); }
            acc = acc.wrapping_add(b.fetch16_decoded(0x0800_1000 + (i & 0xffe)).0 as u32);
        }
        ts.push(t.elapsed().as_secs_f64() * 1e3);
        hash = acc;
        std::hint::black_box(acc);
    }
    println!("mixed bus+thumb 1M: {:.2} ms (hash {:#x})", med(ts), hash);
}
