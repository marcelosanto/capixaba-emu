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
    assert_eq!((p.cache_hits, p.cache_misses), (1, 2));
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
                        &mut |line, x, c| line[x][0].color = c, &mut layers);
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
                        assert_eq!(pixel[0].color, expected as u32);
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
    // Fetch ARM em ROM e IWRAM (icache quente)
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
}
