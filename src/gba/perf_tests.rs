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
