//! Core Game Boy / Game Boy Color.
//!
//! Já funciona: CPU SM83 completa (incl. CB), MBC1/MBC3/MBC5 + RAM de save,
//! PPU (BG, janela, sprites, paletas DMG e CGB, bancos de VRAM/WRAM),
//! timer, joypad, DMA de OAM, HDMA, interrupções, double-speed (KEY1),
//! APU completa (4 canais, 44,1 kHz estéreo).
//! RTC do MBC3 incluído. Ainda não: link cable real, timing fino de
//! PPU (FIFO) — o render é por scanline, suficiente pra maioria dos jogos.

use crate::{Input, System};
use std::sync::Arc;

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 144;
const CYCLES_PER_FRAME: u32 = 70_224; // 154 linhas * 456 dots
const DMG_SHADES: [u32; 4] = [0xE0F8D0, 0x88C070, 0x346856, 0x081820];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Mbc {
    None,
    Mbc1,
    Mbc3,
    Mbc5,
}

#[derive(Clone)]
pub struct Gb {
    cheats: Vec<(u16, u8)>,
    rom: Arc<[u8]>,
    rom_fingerprint: u64,
    mbc: Mbc,
    cgb: bool,
    rom_bank: usize,
    ram_bank: usize,
    ram_enabled: bool,
    banking_mode: u8,
    cart_ram: Vec<u8>,
    vram: [[u8; 0x2000]; 2],
    vram_bank: usize,
    wram: [[u8; 0x1000]; 8],
    wram_bank: usize,
    oam: [u8; 0xA0],
    io: [u8; 0x80],
    hram: [u8; 0x7F],
    ie: u8,
    // CPU
    a: u8,
    f: u8,
    b: u8,
    c: u8,
    d: u8,
    e: u8,
    h: u8,
    l: u8,
    sp: u16,
    pc: u16,
    ime: bool,
    ime_delay: u8,
    halted: bool,
    halt_bug: bool,
    // periféricos
    input: Input,
    div_counter: u32,
    tima_counter: u32,
    ppu_dot: u32,
    window_line: u8,
    skip_render: bool,
    stat_int_line: bool,
    double_speed: bool,
    key1_prepare: bool,
    bg_pal: [u8; 64],
    obj_pal: [u8; 64],
    hdma_src: u16,
    hdma_dst: u16,
    hdma_remaining: Option<u8>, // blocos de 16 bytes (modo HBlank)
    pub serial_out: Vec<u8>,    // captura do link serial (test ROMs)
    apu: crate::apu::Apu,
    rtc: [u8; 5],          // S, M, H, dia baixo, dia alto/flags (MBC3)
    rtc_latched: [u8; 5],
    rtc_latch_prev: u8,
    rtc_cycle_acc: u32,
    cpu_ticking: bool,
    in_peripheral_tick: bool,
    access_cycles: u32,
    frame_dots: u32,
    audio_buf: Vec<i16>,
    audio_spare: Vec<i16>,
    fb: Vec<u32>,
}

impl Gb {
    pub fn new(rom: Vec<u8>) -> Self {
        Self::new_arc(rom.into())
    }

    pub fn new_arc(rom: Arc<[u8]>) -> Self {
        let rom_fingerprint = crate::fingerprint(&rom);
        let cart_type = *rom.get(0x147).unwrap_or(&0);
        let mbc = match cart_type {
            0x01..=0x03 => Mbc::Mbc1,
            0x0F..=0x13 => Mbc::Mbc3,
            0x19..=0x1E => Mbc::Mbc5,
            _ => Mbc::None,
        };
        let cgb = rom.get(0x143).map(|v| v & 0x80 != 0).unwrap_or(false);
        let ram_size = match rom.get(0x149).copied().unwrap_or(0) {
            1 => 0x800,
            2 => 0x2000,
            3 => 0x8000,
            4 => 0x2_0000,
            5 => 0x1_0000,
            _ if mbc != Mbc::None => 0x2000,
            _ => 0,
        };
        let mut io = [0u8; 0x80];
        // Estado pós-boot (sem rodar a boot ROM)
        io[0x00] = 0xCF; // JOYP
        io[0x40] = 0x91; // LCDC
        io[0x41] = 0x85; // STAT
        io[0x47] = 0xFC; // BGP
        io[0x48] = 0xFF; // OBP0
        io[0x49] = 0xFF; // OBP1
        io[0x4D] = 0xFF; // KEY1
        io[0x4F] = 0xFF; // VBK
        io[0x70] = 0xF8; // SVBK
        let (a, f, b, c, d, e, h, l) = if cgb {
            (0x11, 0x80, 0x00, 0x00, 0xFF, 0x56, 0x00, 0x0D)
        } else {
            (0x01, 0xB0, 0x00, 0x13, 0x00, 0xD8, 0x01, 0x4D)
        };
        Self {
            cheats: Vec::new(),
            rom,
            rom_fingerprint,
            mbc,
            cgb,
            rom_bank: 1,
            ram_bank: 0,
            ram_enabled: false,
            banking_mode: 0,
            cart_ram: vec![0; ram_size],
            vram: [[0; 0x2000]; 2],
            vram_bank: 0,
            wram: [[0; 0x1000]; 8],
            wram_bank: 1,
            oam: [0; 0xA0],
            io,
            hram: [0; 0x7F],
            ie: 0,
            a,
            f,
            b,
            c,
            d,
            e,
            h,
            l,
            sp: 0xFFFE,
            pc: 0x0100,
            ime: false,
            ime_delay: 0,
            halted: false,
            halt_bug: false,
            input: Input::default(),
            div_counter: 0,
            tima_counter: 0,
            ppu_dot: 0,
            window_line: 0,
            skip_render: false,
            stat_int_line: false,
            double_speed: false,
            key1_prepare: false,
            bg_pal: [0xFF; 64],
            obj_pal: [0xFF; 64],
            hdma_src: 0,
            hdma_dst: 0,
            hdma_remaining: None,
            serial_out: Vec::new(),
            apu: crate::apu::Apu::new(),
            rtc: {
                let secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                // Fuso local do sistema (task 37), não mais UTC-3 fixo.
                let local = (secs as i64 + crate::local_offset_secs()).rem_euclid(86400);
                [
                    (local % 60) as u8,
                    ((local / 60) % 60) as u8,
                    ((local / 3600) % 24) as u8,
                    0,
                    0,
                ]
            },
            rtc_latched: [0; 5],
            rtc_latch_prev: 0,
            rtc_cycle_acc: 0,
            cpu_ticking: false,
            in_peripheral_tick: false,
            access_cycles: 0,
            frame_dots: 0,
            audio_buf: Vec::with_capacity(4096),
            audio_spare: Vec::new(),
            fb: vec![DMG_SHADES[0]; WIDTH * HEIGHT],
        }
    }

    /// Leitura de memória pra harness de testes/debug (sem tick).
    pub fn peek(&mut self, addr: u16) -> u8 {
        self.read(addr)
    }

    pub fn is_cgb(&self) -> bool {
        self.cgb
    }

    fn rom_banks(&self) -> usize {
        (self.rom.len() / 0x4000).max(1)
    }

    fn read(&mut self, addr: u16) -> u8 {
        self.cpu_access_tick();
        match addr {
            0x0000..=0x3FFF => {
                let bank = if self.mbc == Mbc::Mbc1 && self.banking_mode == 1 {
                    (self.ram_bank << 5) % self.rom_banks()
                } else {
                    0
                };
                self.rom
                    .get(bank * 0x4000 + addr as usize)
                    .copied()
                    .unwrap_or(0xFF)
            }
            0x4000..=0x7FFF => {
                let bank = self.rom_bank % self.rom_banks();
                self.rom
                    .get(bank * 0x4000 + (addr as usize - 0x4000))
                    .copied()
                    .unwrap_or(0xFF)
            }
            0x8000..=0x9FFF => self.vram[self.vram_bank][addr as usize - 0x8000],
            0xA000..=0xBFFF => {
                if self.mbc == Mbc::Mbc3 && self.ram_bank >= 0x08 {
                    if self.ram_enabled && self.ram_bank <= 0x0C {
                        self.rtc_latched[self.ram_bank - 0x08]
                    } else {
                        0xFF
                    }
                } else if self.ram_enabled && !self.cart_ram.is_empty() {
                    let i = self.ram_bank * 0x2000 + (addr as usize - 0xA000);
                    self.cart_ram.get(i % self.cart_ram.len()).copied().unwrap_or(0xFF)
                } else {
                    0xFF
                }
            }
            0xC000..=0xCFFF => self.wram[0][addr as usize - 0xC000],
            0xD000..=0xDFFF => self.wram[self.wram_bank][addr as usize - 0xD000],
            0xE000..=0xEFFF => self.wram[0][addr as usize - 0xE000],
            0xF000..=0xFDFF => self.wram[self.wram_bank][addr as usize - 0xF000],
            0xFE00..=0xFE9F => self.oam[addr as usize - 0xFE00],
            0xFEA0..=0xFEFF => 0xFF,
            0xFF00..=0xFF7F => self.read_io((addr - 0xFF00) as u8),
            0xFF80..=0xFFFE => self.hram[addr as usize - 0xFF80],
            0xFFFF => self.ie,
        }
    }

    fn read_io(&self, reg: u8) -> u8 {
        match reg {
            0x10..=0x26 | 0x30..=0x3F => self.apu.read(reg),
            0x00 => {
                // JOYP: bits baixos = botão apertado (ativo baixo)
                let select = self.io[0] & 0x30;
                let mut bits = 0x0F;
                if select & 0x10 == 0 {
                    if self.input.right { bits &= !1; }
                    if self.input.left { bits &= !2; }
                    if self.input.up { bits &= !4; }
                    if self.input.down { bits &= !8; }
                }
                if select & 0x20 == 0 {
                    if self.input.a { bits &= !1; }
                    if self.input.b { bits &= !2; }
                    if self.input.select { bits &= !4; }
                    if self.input.start { bits &= !8; }
                }
                0xC0 | select | bits
            }
            0x4D if self.cgb => {
                (if self.double_speed { 0x80 } else { 0 })
                    | (if self.key1_prepare { 1 } else { 0 })
                    | 0x7E
            }
            0x4F if self.cgb => 0xFE | self.vram_bank as u8,
            0x55 if self.cgb => self.hdma_remaining.unwrap_or(0xFF),
            0x68 if self.cgb => self.io[0x68] | 0x40,
            0x69 if self.cgb => self.bg_pal[(self.io[0x68] & 0x3F) as usize],
            0x6A if self.cgb => self.io[0x6A] | 0x40,
            0x6B if self.cgb => self.obj_pal[(self.io[0x6A] & 0x3F) as usize],
            0x70 if self.cgb => 0xF8 | self.wram_bank as u8,
            _ => self.io[reg as usize],
        }
    }

    fn write(&mut self, addr: u16, val: u8) {
        self.cpu_access_tick();
        match addr {
            0x0000..=0x1FFF => self.ram_enabled = val & 0x0F == 0x0A,
            0x2000..=0x3FFF => match self.mbc {
                Mbc::Mbc1 => {
                    let low = (val & 0x1F).max(1) as usize;
                    self.rom_bank = (self.rom_bank & !0x1F) | low;
                }
                Mbc::Mbc3 => self.rom_bank = (val & 0x7F).max(1) as usize,
                Mbc::Mbc5 => {
                    if addr < 0x3000 {
                        self.rom_bank = (self.rom_bank & 0x100) | val as usize;
                    } else {
                        self.rom_bank = (self.rom_bank & 0xFF) | ((val as usize & 1) << 8);
                    }
                }
                Mbc::None => {}
            },
            0x4000..=0x5FFF => match self.mbc {
                Mbc::Mbc1 => {
                    self.ram_bank = (val & 3) as usize;
                    self.rom_bank = (self.rom_bank & 0x1F) | ((val as usize & 3) << 5);
                }
                Mbc::Mbc3 => self.ram_bank = val as usize, // >=0x08 = RTC
                Mbc::Mbc5 => {
                    if val < 0x10 {
                        self.ram_bank = val as usize;
                    }
                }
                Mbc::None => {}
            },
            0x6000..=0x7FFF => {
                if self.mbc == Mbc::Mbc1 {
                    self.banking_mode = val & 1;
                }
                if self.mbc == Mbc::Mbc3 {
                    // Latch do RTC na transição 0 -> 1
                    if self.rtc_latch_prev == 0 && val == 1 {
                        self.rtc_latched = self.rtc;
                    }
                    self.rtc_latch_prev = val;
                }
            }
            0x8000..=0x9FFF => self.vram[self.vram_bank][addr as usize - 0x8000] = val,
            0xA000..=0xBFFF => {
                if self.mbc == Mbc::Mbc3 && (0x08..=0x0C).contains(&self.ram_bank) {
                    if self.ram_enabled {
                        self.rtc[self.ram_bank - 0x08] = val;
                        self.rtc_latched[self.ram_bank - 0x08] = val;
                    }
                } else if self.ram_enabled && !self.cart_ram.is_empty() {
                    let i = self.ram_bank * 0x2000 + (addr as usize - 0xA000);
                    let len = self.cart_ram.len();
                    self.cart_ram[i % len] = val;
                }
            }
            0xC000..=0xCFFF => self.wram[0][addr as usize - 0xC000] = val,
            0xD000..=0xDFFF => self.wram[self.wram_bank][addr as usize - 0xD000] = val,
            0xE000..=0xEFFF => self.wram[0][addr as usize - 0xE000] = val,
            0xF000..=0xFDFF => self.wram[self.wram_bank][addr as usize - 0xF000] = val,
            0xFE00..=0xFE9F => self.oam[addr as usize - 0xFE00] = val,
            0xFEA0..=0xFEFF => {}
            0xFF00..=0xFF7F => self.write_io((addr - 0xFF00) as u8, val),
            0xFF80..=0xFFFE => self.hram[addr as usize - 0xFF80] = val,
            0xFFFF => self.ie = val,
        }
    }

    fn write_io(&mut self, reg: u8, val: u8) {
        match reg {
            0x10..=0x26 | 0x30..=0x3F => {
                let cgb = self.cgb;
                self.apu.write(reg, val, cgb);
                self.io[reg as usize] = val;
            }
            0x00 => self.io[0] = (self.io[0] & !0x30) | (val & 0x30),
            0x02 => {
                self.io[0x02] = val;
                if val & 0x81 == 0x81 {
                    // Transferência serial interna: captura e completa (stub)
                    let byte = self.io[0x01];
                    self.serial_out.push(byte);
                    self.io[0x01] = 0xFF;
                    self.io[0x02] = val & !0x80;
                    self.io[0x0F] |= 0x08;
                }
            }
            0x04 => {
                // Zerar o DIV com o sinal do timer em 1 gera borda de
                // descida: TIMA incrementa (glitch do hardware).
                let before = self.timer_signal();
                self.div_counter = 0;
                self.io[0x04] = 0;
                if before && !self.timer_signal() {
                    self.increment_tima();
                }
            }
            0x07 => {
                let before = self.timer_signal();
                self.io[0x07] = val;
                if before && !self.timer_signal() {
                    self.increment_tima();
                }
            }
            0x41 => self.io[0x41] = (self.io[0x41] & 0x07) | (val & 0x78) | 0x80,
            0x44 => {} // LY é somente leitura
            0x46 => {
                let src = (val as u16) << 8;
                let mut data = [0u8; 0xA0];
                for (i, b) in data.iter_mut().enumerate() {
                    *b = self.read(src + i as u16);
                }
                self.oam.copy_from_slice(&data);
                self.io[0x46] = val;
            }
            0x4D if self.cgb => self.key1_prepare = val & 1 != 0,
            0x4F if self.cgb => self.vram_bank = (val & 1) as usize,
            0x51..=0x54 if self.cgb => self.io[reg as usize] = val,
            0x55 if self.cgb => {
                let src = ((self.io[0x51] as u16) << 8) | (self.io[0x52] as u16 & 0xF0);
                let dst = 0x8000 | ((self.io[0x53] as u16 & 0x1F) << 8) | (self.io[0x54] as u16 & 0xF0);
                if val & 0x80 == 0 {
                    if self.hdma_remaining.is_some() {
                        self.hdma_remaining = None; // cancela HDMA
                    } else {
                        let blocks = (val & 0x7F) as u16 + 1;
                        for i in 0..blocks * 16 {
                            let b = self.read(src.wrapping_add(i));
                            let d = dst.wrapping_add(i);
                            self.vram[self.vram_bank][(d - 0x8000) as usize & 0x1FFF] = b;
                        }
                    }
                } else {
                    self.hdma_src = src;
                    self.hdma_dst = dst;
                    self.hdma_remaining = Some(val & 0x7F);
                }
            }
            0x68 if self.cgb => self.io[0x68] = val & 0xBF,
            0x69 if self.cgb => {
                let idx = (self.io[0x68] & 0x3F) as usize;
                self.bg_pal[idx] = val;
                if self.io[0x68] & 0x80 != 0 {
                    self.io[0x68] = 0x80 | ((self.io[0x68] + 1) & 0x3F);
                }
            }
            0x6A if self.cgb => self.io[0x6A] = val & 0xBF,
            0x6B if self.cgb => {
                let idx = (self.io[0x6A] & 0x3F) as usize;
                self.obj_pal[idx] = val;
                if self.io[0x6A] & 0x80 != 0 {
                    self.io[0x6A] = 0x80 | ((self.io[0x6A] + 1) & 0x3F);
                }
            }
            0x70 if self.cgb => {
                let bank = (val & 7) as usize;
                self.wram_bank = if bank == 0 { 1 } else { bank };
            }
            _ => self.io[reg as usize] = val,
        }
    }
}

// ---------- CPU SM83 ----------
impl Gb {
    fn af(&self) -> u16 { ((self.a as u16) << 8) | (self.f & 0xF0) as u16 }
    fn bc(&self) -> u16 { ((self.b as u16) << 8) | self.c as u16 }
    fn de(&self) -> u16 { ((self.d as u16) << 8) | self.e as u16 }
    fn hl(&self) -> u16 { ((self.h as u16) << 8) | self.l as u16 }
    fn set_af(&mut self, v: u16) { self.a = (v >> 8) as u8; self.f = (v as u8) & 0xF0; }
    fn set_bc(&mut self, v: u16) { self.b = (v >> 8) as u8; self.c = v as u8; }
    fn set_de(&mut self, v: u16) { self.d = (v >> 8) as u8; self.e = v as u8; }
    fn set_hl(&mut self, v: u16) { self.h = (v >> 8) as u8; self.l = v as u8; }

    fn flag(&self, bit: u8) -> bool { self.f & bit != 0 }
    fn set_flags(&mut self, z: Option<bool>, n: Option<bool>, h: Option<bool>, c: Option<bool>) {
        for (bit, v) in [(0x80, z), (0x40, n), (0x20, h), (0x10, c)] {
            if let Some(v) = v {
                if v { self.f |= bit; } else { self.f &= !bit; }
            }
        }
        self.f &= 0xF0;
    }

    fn get_r(&mut self, i: u8) -> u8 {
        match i {
            0 => self.b, 1 => self.c, 2 => self.d, 3 => self.e,
            4 => self.h, 5 => self.l, 6 => self.read(self.hl()), _ => self.a,
        }
    }
    fn set_r(&mut self, i: u8, v: u8) {
        match i {
            0 => self.b = v, 1 => self.c = v, 2 => self.d = v, 3 => self.e = v,
            4 => self.h = v, 5 => self.l = v,
            6 => { let a = self.hl(); self.write(a, v); }
            _ => self.a = v,
        }
    }
    fn get_rp(&self, i: u8) -> u16 {
        match i { 0 => self.bc(), 1 => self.de(), 2 => self.hl(), _ => self.sp }
    }
    fn set_rp(&mut self, i: u8, v: u16) {
        match i { 0 => self.set_bc(v), 1 => self.set_de(v), 2 => self.set_hl(v), _ => self.sp = v }
    }
    fn get_rp2(&self, i: u8) -> u16 {
        match i { 0 => self.bc(), 1 => self.de(), 2 => self.hl(), _ => self.af() }
    }
    fn set_rp2(&mut self, i: u8, v: u16) {
        match i { 0 => self.set_bc(v), 1 => self.set_de(v), 2 => self.set_hl(v), _ => self.set_af(v) }
    }
    fn cond(&self, i: u8) -> bool {
        match i {
            0 => !self.flag(0x80), // NZ
            1 => self.flag(0x80),  // Z
            2 => !self.flag(0x10), // NC
            _ => self.flag(0x10),  // C
        }
    }
    fn fetch8(&mut self) -> u8 {
        let v = self.read(self.pc);
        if self.halt_bug {
            // HALT bug: PC não incrementa na leitura seguinte
            self.halt_bug = false;
        } else {
            self.pc = self.pc.wrapping_add(1);
        }
        v
    }
    fn fetch16(&mut self) -> u16 {
        let lo = self.fetch8() as u16;
        let hi = self.fetch8() as u16;
        (hi << 8) | lo
    }
    fn push16(&mut self, v: u16) {
        self.sp = self.sp.wrapping_sub(1);
        self.write(self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        self.write(self.sp, v as u8);
    }
    fn pop16(&mut self) -> u16 {
        let lo = self.read(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        let hi = self.read(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        (hi << 8) | lo
    }

    fn alu(&mut self, op: u8, val: u8) {
        let a = self.a;
        match op {
            0 => { // ADD
                let r = a as u16 + val as u16;
                self.set_flags(Some(r as u8 == 0), Some(false),
                    Some((a & 0xF) + (val & 0xF) > 0xF), Some(r > 0xFF));
                self.a = r as u8;
            }
            1 => { // ADC
                let carry = self.flag(0x10) as u16;
                let r = a as u16 + val as u16 + carry;
                self.set_flags(Some(r as u8 == 0), Some(false),
                    Some((a & 0xF) + (val & 0xF) + carry as u8 > 0xF), Some(r > 0xFF));
                self.a = r as u8;
            }
            2 => { // SUB
                let r = a.wrapping_sub(val);
                self.set_flags(Some(r == 0), Some(true),
                    Some((a & 0xF) < (val & 0xF)), Some(a < val));
                self.a = r;
            }
            3 => { // SBC
                let carry = self.flag(0x10) as u8;
                let sub = val as u16 + carry as u16;
                let r = a.wrapping_sub(sub as u8);
                self.set_flags(Some(r == 0), Some(true),
                    Some((a & 0xF) < (val & 0xF) + carry), Some((a as u16) < sub));
                self.a = r;
            }
            4 => { self.a &= val; let z = self.a == 0;
                   self.set_flags(Some(z), Some(false), Some(true), Some(false)); }
            5 => { self.a ^= val; let z = self.a == 0;
                   self.set_flags(Some(z), Some(false), Some(false), Some(false)); }
            6 => { self.a |= val; let z = self.a == 0;
                   self.set_flags(Some(z), Some(false), Some(false), Some(false)); }
            _ => { // CP
                let r = a.wrapping_sub(val);
                self.set_flags(Some(r == 0), Some(true),
                    Some((a & 0xF) < (val & 0xF)), Some(a < val));
            }
        }
    }

    fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.set_flags(Some(r == 0), Some(false), Some(v & 0xF == 0xF), None);
        r
    }
    fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.set_flags(Some(r == 0), Some(true), Some(v & 0xF == 0), None);
        r
    }
    fn add_hl(&mut self, v: u16) {
        let hl = self.hl();
        let r = hl as u32 + v as u32;
        self.set_flags(None, Some(false),
            Some((hl & 0xFFF) + (v & 0xFFF) > 0xFFF), Some(r > 0xFFFF));
        self.set_hl(r as u16);
    }
    fn add_sp_e(&mut self, e: i8) -> u16 {
        let sp = self.sp;
        let r = sp.wrapping_add(e as i16 as u16);
        self.set_flags(Some(false), Some(false),
            Some((sp & 0xF) + ((e as u8) & 0xF) as u16 > 0xF),
            Some((sp & 0xFF) + (e as u8) as u16 > 0xFF));
        r
    }

    /// Cada acesso de memória da CPU custa 4 ciclos e avança os
    /// periféricos na hora — é o que dá o timing de acesso correto
    /// (Blargg mem_timing) em vez de executar a instrução atomicamente.
    fn cpu_access_tick(&mut self) {
        if self.cpu_ticking && !self.in_peripheral_tick {
            self.access_cycles += 4;
            self.tick_peripherals(4);
        }
    }

    fn tick_peripherals(&mut self, cpu_cycles: u32) {
        let peripheral = if self.double_speed { cpu_cycles / 2 } else { cpu_cycles };
        if peripheral == 0 {
            return;
        }
        self.in_peripheral_tick = true;
        if self.mbc == Mbc::Mbc3 && self.rtc[4] & 0x40 == 0 {
            self.rtc_cycle_acc += peripheral;
            while self.rtc_cycle_acc >= 4_194_304 {
                self.rtc_cycle_acc -= 4_194_304;
                self.rtc[0] += 1;
                if self.rtc[0] >= 60 {
                    self.rtc[0] = 0;
                    self.rtc[1] += 1;
                    if self.rtc[1] >= 60 {
                        self.rtc[1] = 0;
                        self.rtc[2] += 1;
                        if self.rtc[2] >= 24 {
                            self.rtc[2] = 0;
                            let day = (self.rtc[3] as u16)
                                | (((self.rtc[4] & 1) as u16) << 8);
                            let day = day + 1;
                            self.rtc[3] = day as u8;
                            self.rtc[4] = (self.rtc[4] & !1) | ((day >> 8) as u8 & 1);
                            if day > 0x1FF {
                                self.rtc[4] |= 0x80; // carry
                                self.rtc[3] = 0;
                                self.rtc[4] &= !1;
                            }
                        }
                    }
                }
            }
        }
        // DIV e TIMA seguem a CPU, enquanto PPU, APU e RTC seguem os dots.
        self.tick_timer(cpu_cycles);
        self.tick_ppu(peripheral);
        let mut buf = std::mem::take(&mut self.audio_buf);
        self.apu.tick(peripheral, &mut buf);
        self.audio_buf = buf;
        self.in_peripheral_tick = false;
    }

    fn step_cpu(&mut self) -> u32 {
        self.cpu_ticking = true;
        self.access_cycles = 0;
        let total = self.step_cpu_inner();
        self.cpu_ticking = false;
        let remaining = total.saturating_sub(self.access_cycles);
        if remaining > 0 {
            self.tick_peripherals(remaining);
        }
        total.max(self.access_cycles)
    }

    fn step_cpu_inner(&mut self) -> u32 {
        // EI só vale depois da instrução seguinte
        if self.ime_delay > 0 {
            self.ime_delay -= 1;
            if self.ime_delay == 0 {
                self.ime = true;
            }
        }
        // Interrupções
        let pending = self.ie & self.io[0x0F] & 0x1F;
        if pending != 0 {
            self.halted = false;
            if self.ime {
                self.ime = false;
                let bit = pending.trailing_zeros();
                self.io[0x0F] &= !(1 << bit);
                let pc = self.pc;
                self.push16(pc);
                self.pc = 0x40 + (bit as u16) * 8;
                return 20;
            }
        }
        if self.halted {
            return 4;
        }

        let op = self.fetch8();
        match op {
            0x00 => 4, // NOP
            0x10 => { // STOP
                let _ = self.fetch8();
                if self.cgb && self.key1_prepare {
                    self.div_counter = 0;
                    self.io[0x04] = 0;
                    self.tima_counter = 0;
                    self.double_speed = !self.double_speed;
                    self.key1_prepare = false;
                } else {
                    self.halted = true;
                }
                4
            }
            0x01 | 0x11 | 0x21 | 0x31 => { let v = self.fetch16(); self.set_rp(op >> 4, v); 12 }
            0x02 => { let a = self.bc(); self.write(a, self.a); 8 }
            0x12 => { let a = self.de(); self.write(a, self.a); 8 }
            0x22 => { let a = self.hl(); self.write(a, self.a); self.set_hl(a.wrapping_add(1)); 8 }
            0x32 => { let a = self.hl(); self.write(a, self.a); self.set_hl(a.wrapping_sub(1)); 8 }
            0x0A => { let a = self.bc(); self.a = self.read(a); 8 }
            0x1A => { let a = self.de(); self.a = self.read(a); 8 }
            0x2A => { let a = self.hl(); self.a = self.read(a); self.set_hl(a.wrapping_add(1)); 8 }
            0x3A => { let a = self.hl(); self.a = self.read(a); self.set_hl(a.wrapping_sub(1)); 8 }
            0x03 | 0x13 | 0x23 | 0x33 => {
                let i = op >> 4; let v = self.get_rp(i).wrapping_add(1); self.set_rp(i, v); 8
            }
            0x0B | 0x1B | 0x2B | 0x3B => {
                let i = op >> 4; let v = self.get_rp(i).wrapping_sub(1); self.set_rp(i, v); 8
            }
            0x09 | 0x19 | 0x29 | 0x39 => { let v = self.get_rp(op >> 4); self.add_hl(v); 8 }
            0x04 | 0x0C | 0x14 | 0x1C | 0x24 | 0x2C | 0x34 | 0x3C => {
                let i = (op >> 3) & 7; let cur = self.get_r(i); let v = self.inc8(cur); self.set_r(i, v);
                if i == 6 { 12 } else { 4 }
            }
            0x05 | 0x0D | 0x15 | 0x1D | 0x25 | 0x2D | 0x35 | 0x3D => {
                let i = (op >> 3) & 7; let cur = self.get_r(i); let v = self.dec8(cur); self.set_r(i, v);
                if i == 6 { 12 } else { 4 }
            }
            0x06 | 0x0E | 0x16 | 0x1E | 0x26 | 0x2E | 0x36 | 0x3E => {
                let i = (op >> 3) & 7; let v = self.fetch8(); self.set_r(i, v);
                if i == 6 { 12 } else { 8 }
            }
            0x07 => { // RLCA
                let c = self.a >> 7;
                self.a = self.a.rotate_left(1);
                self.set_flags(Some(false), Some(false), Some(false), Some(c != 0));
                4
            }
            0x0F => { // RRCA
                let c = self.a & 1;
                self.a = self.a.rotate_right(1);
                self.set_flags(Some(false), Some(false), Some(false), Some(c != 0));
                4
            }
            0x17 => { // RLA
                let old_c = self.flag(0x10) as u8;
                let c = self.a >> 7;
                self.a = (self.a << 1) | old_c;
                self.set_flags(Some(false), Some(false), Some(false), Some(c != 0));
                4
            }
            0x1F => { // RRA
                let old_c = self.flag(0x10) as u8;
                let c = self.a & 1;
                self.a = (self.a >> 1) | (old_c << 7);
                self.set_flags(Some(false), Some(false), Some(false), Some(c != 0));
                4
            }
            0x08 => { // LD (a16),SP
                let addr = self.fetch16();
                self.write(addr, self.sp as u8);
                self.write(addr.wrapping_add(1), (self.sp >> 8) as u8);
                20
            }
            0x18 => { let e = self.fetch8() as i8; self.pc = self.pc.wrapping_add(e as i16 as u16); 12 }
            0x20 | 0x28 | 0x30 | 0x38 => { // JR cc
                let e = self.fetch8() as i8;
                if self.cond((op >> 3) & 3) {
                    self.pc = self.pc.wrapping_add(e as i16 as u16);
                    12
                } else { 8 }
            }
            0x27 => { // DAA
                let mut a = self.a as u16;
                if !self.flag(0x40) {
                    if self.flag(0x10) || a > 0x99 { a += 0x60; self.set_flags(None, None, None, Some(true)); }
                    if self.flag(0x20) || (a & 0xF) > 9 { a += 0x06; }
                } else {
                    if self.flag(0x10) { a = a.wrapping_sub(0x60); }
                    if self.flag(0x20) { a = a.wrapping_sub(0x06); }
                }
                self.a = a as u8;
                let z = self.a == 0;
                self.set_flags(Some(z), None, Some(false), None);
                4
            }
            0x2F => { self.a = !self.a; self.set_flags(None, Some(true), Some(true), None); 4 }
            0x37 => { self.set_flags(None, Some(false), Some(false), Some(true)); 4 }
            0x3F => { let c = !self.flag(0x10);
                      self.set_flags(None, Some(false), Some(false), Some(c)); 4 }
            0x40..=0x7F if op != 0x76 => { // LD r,r'
                let dst = (op >> 3) & 7;
                let src = op & 7;
                let v = self.get_r(src);
                self.set_r(dst, v);
                if dst == 6 || src == 6 { 8 } else { 4 }
            }
            0x76 => { // HALT
                let pending = self.ie & self.io[0x0F] & 0x1F;
                if !self.ime && pending != 0 {
                    self.halt_bug = true; // não para, e o próximo byte repete
                } else {
                    self.halted = true;
                }
                4
            }
            0x80..=0xBF => { // ALU A,r
                let src = op & 7;
                let v = self.get_r(src);
                self.alu((op >> 3) & 7, v);
                if src == 6 { 8 } else { 4 }
            }
            0xC0 | 0xC8 | 0xD0 | 0xD8 => { // RET cc
                if self.cond((op >> 3) & 3) { self.pc = self.pop16(); 20 } else { 8 }
            }
            0xC1 | 0xD1 | 0xE1 | 0xF1 => { let v = self.pop16(); self.set_rp2((op >> 4) & 3, v); 12 }
            0xC5 | 0xD5 | 0xE5 | 0xF5 => { let v = self.get_rp2((op >> 4) & 3); self.push16(v); 16 }
            0xC2 | 0xCA | 0xD2 | 0xDA => { // JP cc,a16
                let addr = self.fetch16();
                if self.cond((op >> 3) & 3) { self.pc = addr; 16 } else { 12 }
            }
            0xC3 => { self.pc = self.fetch16(); 16 }
            0xC4 | 0xCC | 0xD4 | 0xDC => { // CALL cc
                let addr = self.fetch16();
                if self.cond((op >> 3) & 3) {
                    let pc = self.pc; self.push16(pc); self.pc = addr; 24
                } else { 12 }
            }
            0xC6 | 0xCE | 0xD6 | 0xDE | 0xE6 | 0xEE | 0xF6 | 0xFE => {
                let v = self.fetch8();
                self.alu((op >> 3) & 7, v);
                8
            }
            0xC7 | 0xCF | 0xD7 | 0xDF | 0xE7 | 0xEF | 0xF7 | 0xFF => { // RST
                let pc = self.pc; self.push16(pc);
                self.pc = (op & 0x38) as u16;
                16
            }
            0xC9 => { self.pc = self.pop16(); 16 } // RET
            0xD9 => { self.pc = self.pop16(); self.ime = true; 16 } // RETI
            0xCB => self.step_cb(),
            0xCD => { let addr = self.fetch16(); let pc = self.pc;
                      self.push16(pc); self.pc = addr; 24 }
            0xE0 => { let a = 0xFF00 + self.fetch8() as u16; self.write(a, self.a); 12 }
            0xF0 => { let a = 0xFF00 + self.fetch8() as u16; self.a = self.read(a); 12 }
            0xE2 => { let a = 0xFF00 + self.c as u16; self.write(a, self.a); 8 }
            0xF2 => { let a = 0xFF00 + self.c as u16; self.a = self.read(a); 8 }
            0xE8 => { let e = self.fetch8() as i8; self.sp = self.add_sp_e(e); 16 }
            0xF8 => { let e = self.fetch8() as i8; let v = self.add_sp_e(e); self.set_hl(v); 12 }
            0xE9 => { self.pc = self.hl(); 4 }
            0xF9 => { self.sp = self.hl(); 8 }
            0xEA => { let a = self.fetch16(); self.write(a, self.a); 16 }
            0xFA => { let a = self.fetch16(); self.a = self.read(a); 16 }
            0xF3 => { self.ime = false; self.ime_delay = 0; 4 } // DI
            0xFB => { self.ime_delay = 2; 4 } // EI (vale após a próxima instrução)
            _ => 4, // opcodes inválidos: NOP
        }
    }

    fn step_cb(&mut self) -> u32 {
        let op = self.fetch8();
        let i = op & 7;
        let bit = (op >> 3) & 7;
        match op >> 6 {
            0 => { // rotações/shifts
                let v = self.get_r(i);
                let (r, carry) = match bit {
                    0 => (v.rotate_left(1), v >> 7 != 0),                    // RLC
                    1 => (v.rotate_right(1), v & 1 != 0),                   // RRC
                    2 => ((v << 1) | self.flag(0x10) as u8, v >> 7 != 0),   // RL
                    3 => ((v >> 1) | ((self.flag(0x10) as u8) << 7), v & 1 != 0), // RR
                    4 => (v << 1, v >> 7 != 0),                             // SLA
                    5 => (((v as i8) >> 1) as u8, v & 1 != 0),              // SRA
                    6 => (v.rotate_left(4), false),                          // SWAP
                    _ => (v >> 1, v & 1 != 0),                              // SRL
                };
                self.set_r(i, r);
                self.set_flags(Some(r == 0), Some(false), Some(false), Some(carry));
                if i == 6 { 16 } else { 8 }
            }
            1 => { // BIT
                let v = self.get_r(i);
                self.set_flags(Some(v & (1 << bit) == 0), Some(false), Some(true), None);
                if i == 6 { 12 } else { 8 }
            }
            2 => { let v = self.get_r(i) & !(1 << bit); self.set_r(i, v);
                   if i == 6 { 16 } else { 8 } }
            _ => { let v = self.get_r(i) | (1 << bit); self.set_r(i, v);
                   if i == 6 { 16 } else { 8 } }
        }
    }
}

// ---------- PPU, timer e frame ----------
impl Gb {
    /// Sinal do timer: TAC ligado E bit selecionado do DIV em 1.
    /// TIMA incrementa na borda de descida desse sinal (task 21) —
    /// é isso que faz escrita em DIV/TAC gerar incremento espúrio,
    /// como no hardware (e nos testes de timer do Blargg/mooneye).
    fn timer_signal(&self) -> bool {
        let tac = self.io[0x07];
        if tac & 0x04 == 0 {
            return false;
        }
        let bit = [9u32, 3, 5, 7][(tac & 3) as usize];
        self.div_counter & (1 << bit) != 0
    }

    fn increment_tima(&mut self) {
        let (v, overflow) = self.io[0x05].overflowing_add(1);
        if overflow {
            self.io[0x05] = self.io[0x06]; // TMA
            self.io[0x0F] |= 0x04;
        } else {
            self.io[0x05] = v;
        }
    }

    fn tick_timer(&mut self, cycles: u32) {
        // Ciclo a ciclo: os chunks são pequenos (acessos de 4 ciclos)
        // e a borda precisa ser exata.
        for _ in 0..cycles {
            let before = self.timer_signal();
            self.div_counter = self.div_counter.wrapping_add(1);
            if before && !self.timer_signal() {
                self.increment_tima();
            }
        }
        self.io[0x04] = (self.div_counter >> 8) as u8;
        // tima_counter mantido só pra compatibilidade de estado salvo
        self.tima_counter = self.div_counter % 1024;
    }

    fn ppu_mode(&self) -> u8 {
        let ly = self.io[0x44];
        if self.io[0x40] & 0x80 == 0 {
            0
        } else if ly >= 144 {
            1
        } else if self.ppu_dot < 80 {
            2
        } else if self.ppu_dot < 252 {
            3
        } else {
            0
        }
    }

    fn tick_ppu(&mut self, cycles: u32) {
        if self.io[0x40] & 0x80 == 0 {
            self.ppu_dot = 0;
            self.io[0x44] = 0;
            self.window_line = 0;
            self.update_stat();
            return;
        }
        let mut remaining = cycles;
        while remaining > 0 {
            let step = remaining.min(4);
            remaining -= step;
            let prev_dot = self.ppu_dot;
            self.ppu_dot += step;
            // Fim do desenho da linha -> renderiza a scanline
            if prev_dot < 252 && self.ppu_dot >= 252 && self.io[0x44] < 144 {
                let ly = self.io[0x44];
                if self.skip_render {
                    // Frameskip: mantém window_line como se desenhasse.
                    let lcdc = self.io[0x40];
                    if lcdc & 0x20 != 0 && ly >= self.io[0x4A] && self.io[0x4B] <= 166 {
                        self.window_line = self.window_line.wrapping_add(1);
                    }
                } else {
                    self.render_scanline(ly);
                }
                self.hdma_hblank();
            }
            if self.ppu_dot >= 456 {
                self.ppu_dot -= 456;
                self.io[0x44] += 1;
                if self.io[0x44] == 144 {
                    self.io[0x0F] |= 0x01; // VBlank
                }
                if self.io[0x44] > 153 {
                    self.io[0x44] = 0;
                    self.window_line = 0;
                }
            }
            self.update_stat();
        }
    }

    fn update_stat(&mut self) {
        let mode = self.ppu_mode();
        let lyc_match = self.io[0x44] == self.io[0x45];
        self.io[0x41] = (self.io[0x41] & 0xF8) | mode | if lyc_match { 0x04 } else { 0 };
        let stat = self.io[0x41];
        let line = (stat & 0x40 != 0 && lyc_match)
            || (stat & 0x20 != 0 && mode == 2)
            || (stat & 0x10 != 0 && mode == 1)
            || (stat & 0x08 != 0 && mode == 0);
        if line && !self.stat_int_line {
            self.io[0x0F] |= 0x02;
        }
        self.stat_int_line = line;
    }

    fn hdma_hblank(&mut self) {
        if let Some(remaining) = self.hdma_remaining {
            for i in 0..16u16 {
                let b = self.read(self.hdma_src.wrapping_add(i));
                let d = self.hdma_dst.wrapping_add(i);
                self.vram[self.vram_bank][(d - 0x8000) as usize & 0x1FFF] = b;
            }
            self.hdma_src = self.hdma_src.wrapping_add(16);
            self.hdma_dst = self.hdma_dst.wrapping_add(16);
            self.hdma_remaining = if remaining == 0 { None } else { Some(remaining - 1) };
        }
    }

    fn cgb_color(&self, pal: &[u8; 64], palette: usize, idx: usize) -> u32 {
        let i = palette * 8 + idx * 2;
        let v = pal[i] as u32 | ((pal[i + 1] as u32) << 8);
        let r = (v & 0x1F) << 3;
        let g = ((v >> 5) & 0x1F) << 3;
        let b = ((v >> 10) & 0x1F) << 3;
        (r << 16) | (g << 8) | b
    }

    fn render_scanline(&mut self, ly: u8) {
        let lcdc = self.io[0x40];
        let mut bg_idx = [0u8; WIDTH];
        let mut bg_prio = [false; WIDTH];
        let bg_enabled = lcdc & 0x01 != 0 || self.cgb;
        let win_enabled = lcdc & 0x20 != 0 && ly >= self.io[0x4A] && self.io[0x4B] <= 166;
        let mut used_window = false;

        for x in 0..WIDTH {
            let mut color = DMG_SHADES[0];
            if bg_enabled {
                let in_window = win_enabled && x as i32 >= self.io[0x4B] as i32 - 7;
                let (px, py, map_bit) = if in_window {
                    used_window = true;
                    (x as i32 - (self.io[0x4B] as i32 - 7), self.window_line as i32, 0x40)
                } else {
                    (x as i32 + self.io[0x43] as i32, ly as i32 + self.io[0x42] as i32, 0x08)
                };
                let map_base = if lcdc & map_bit != 0 { 0x1C00 } else { 0x1800 };
                let tile_x = ((px & 0xFF) / 8) as usize;
                let tile_y = ((py & 0xFF) / 8) as usize;
                let map_i = map_base + tile_y * 32 + tile_x;
                let tile_id = self.vram[0][map_i];
                let attr = if self.cgb { self.vram[1][map_i] } else { 0 };
                let mut tx = (px & 7) as usize;
                let mut ty = (py & 7) as usize;
                if attr & 0x20 != 0 { tx = 7 - tx; }
                if attr & 0x40 != 0 { ty = 7 - ty; }
                let bank = if attr & 0x08 != 0 { 1 } else { 0 };
                let tile_addr = if lcdc & 0x10 != 0 {
                    tile_id as usize * 16
                } else {
                    (0x1000i32 + (tile_id as i8 as i32) * 16) as usize
                };
                let lo = self.vram[bank][tile_addr + ty * 2];
                let hi = self.vram[bank][tile_addr + ty * 2 + 1];
                let bit = 7 - tx;
                let idx = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
                bg_idx[x] = idx;
                bg_prio[x] = attr & 0x80 != 0;
                color = if self.cgb {
                    self.cgb_color(&self.bg_pal, (attr & 7) as usize, idx as usize)
                } else {
                    DMG_SHADES[((self.io[0x47] >> (idx * 2)) & 3) as usize]
                };
            }
            self.fb[ly as usize * WIDTH + x] = color;
        }
        if used_window {
            self.window_line = self.window_line.wrapping_add(1);
        }

        // Sprites (máx. 10 por linha, desenhados de trás pra frente)
        if lcdc & 0x02 == 0 {
            return;
        }
        let height: i32 = if lcdc & 0x04 != 0 { 16 } else { 8 };
        // Sem Vec por linha: array fixo de até 10 sprites.
        let mut sprites = [0usize; 10];
        let mut n = 0;
        for i in 0..40 {
            let sy = self.oam[i * 4] as i32 - 16;
            if ly as i32 >= sy && (ly as i32) < sy + height {
                sprites[n] = i;
                n += 1;
                if n == 10 { break; }
            }
        }
        if !self.cgb {
            // DMG: menor X fica na frente; empate mantém ordem da OAM
            // (sort estável). Desenhamos de trás pra frente abaixo.
            sprites[..n].sort_by_key(|&i| self.oam[i * 4 + 1]);
        }
        for &i in sprites[..n].iter().rev() {
            let sy = self.oam[i * 4] as i32 - 16;
            let sx = self.oam[i * 4 + 1] as i32 - 8;
            let mut tile = self.oam[i * 4 + 2];
            let attr = self.oam[i * 4 + 3];
            if height == 16 { tile &= 0xFE; }
            let mut row = ly as i32 - sy;
            if attr & 0x40 != 0 { row = height - 1 - row; }
            let bank = if self.cgb && attr & 0x08 != 0 { 1 } else { 0 };
            let addr = tile as usize * 16 + row as usize * 2;
            let lo = self.vram[bank][addr];
            let hi = self.vram[bank][addr + 1];
            for px in 0..8i32 {
                let x = sx + px;
                if !(0..WIDTH as i32).contains(&x) { continue; }
                let bit = if attr & 0x20 != 0 { px } else { 7 - px };
                let idx = (((hi >> bit) & 1) << 1) | ((lo >> bit) & 1);
                if idx == 0 { continue; }
                let behind = attr & 0x80 != 0;
                if bg_idx[x as usize] != 0 && (behind || bg_prio[x as usize]) {
                    continue;
                }
                self.fb[ly as usize * WIDTH + x as usize] = if self.cgb {
                    self.cgb_color(&self.obj_pal, (attr & 7) as usize, idx as usize)
                } else {
                    let pal = if attr & 0x10 != 0 { self.io[0x49] } else { self.io[0x48] };
                    DMG_SHADES[((pal >> (idx * 2)) & 3) as usize]
                };
            }
        }
    }
}

impl System for Gb {
    fn configure_cheats(&mut self, codes: &[&str]) -> bool {
        let mut writes = Vec::new();
        for code in codes {
            // GameShark 01VVLLHH, somente RAM de trabalho.
            if code.len() != 8 || !code.starts_with("01") || !code.bytes().all(|b| b.is_ascii_hexdigit()) {
                return false;
            }
            let raw = u32::from_str_radix(code, 16).unwrap();
            let addr = (raw as u16).swap_bytes();
            if !(0xc000..=0xdfff).contains(&addr) { return false; }
            writes.push((addr, (raw >> 16) as u8));
        }
        self.cheats = writes;
        true
    }

    fn run_frame_skip_render(&mut self, skip_render: bool) {
        self.skip_render = skip_render;
        self.run_frame();
        self.skip_render = false;
    }

    fn run_frame(&mut self) {
        for i in 0..self.cheats.len() {
            let (addr, value) = self.cheats[i];
            self.write(addr, value);
        }
        while self.frame_dots < CYCLES_PER_FRAME {
            // STOP só muda a velocidade após os acessos da instrução.
            let shift = self.double_speed as u32;
            self.frame_dots += self.step_cpu() >> shift;
        }
        self.frame_dots -= CYCLES_PER_FRAME;
    }
    fn framebuffer(&self) -> &[u32] { &self.fb }
    fn width(&self) -> usize { WIDTH }
    fn height(&self) -> usize { HEIGHT }
    fn set_input(&mut self, input: Input) {
        self.input = input;
        if input.a || input.b || input.start || input.select
            || input.up || input.down || input.left || input.right
        {
            self.io[0x0F] |= 0x10; // joypad
        }
    }
    fn discard_audio(&mut self) { self.audio_buf.clear(); }
    fn take_audio(&mut self) -> Vec<i16> {
        // O buffer vazio guardado vira o próximo audio_buf; o cheio
        // sai sem perder a capacidade quando reciclado.
        std::mem::swap(&mut self.audio_buf, &mut self.audio_spare);
        std::mem::take(&mut self.audio_spare)
    }
    fn recycle_audio(&mut self, mut buf: Vec<i16>) {
        buf.clear();
        if buf.capacity() > self.audio_spare.capacity() {
            self.audio_spare = buf;
        }
    }
    fn save_ram(&self) -> &[u8] { &self.cart_ram }
    fn load_save_ram(&mut self, data: &[u8]) {
        let n = data.len().min(self.cart_ram.len());
        self.cart_ram[..n].copy_from_slice(&data[..n]);
    }
    fn save_state(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(0x1_8000);
        out.extend_from_slice(b"CAPGB004");
        out.extend_from_slice(&[self.a, self.f, self.b, self.c, self.d, self.e, self.h, self.l]);
        out.extend_from_slice(&self.sp.to_le_bytes());
        out.extend_from_slice(&self.pc.to_le_bytes());
        out.extend_from_slice(&[
            self.ime as u8, self.halted as u8, self.double_speed as u8,
            self.key1_prepare as u8, self.ram_enabled as u8, self.banking_mode,
            self.vram_bank as u8, self.wram_bank as u8, self.ie, self.window_line,
        ]);
        out.extend_from_slice(&(self.rom_bank as u32).to_le_bytes());
        out.extend_from_slice(&(self.ram_bank as u32).to_le_bytes());
        out.extend_from_slice(&self.div_counter.to_le_bytes());
        out.extend_from_slice(&self.tima_counter.to_le_bytes());
        out.extend_from_slice(&self.ppu_dot.to_le_bytes());
        out.extend_from_slice(&self.io);
        out.extend_from_slice(&self.hram);
        for bank in &self.vram { out.extend_from_slice(bank); }
        for bank in &self.wram { out.extend_from_slice(bank); }
        out.extend_from_slice(&self.oam);
        out.extend_from_slice(&self.bg_pal);
        out.extend_from_slice(&self.obj_pal);
        out.extend_from_slice(&(self.cart_ram.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.cart_ram);
        out.extend_from_slice(&self.apu.to_bytes());
        out.extend_from_slice(&self.rtc);
        out.extend_from_slice(&self.rtc_latched);
        out.extend_from_slice(&self.hdma_src.to_le_bytes());
        out.extend_from_slice(&self.hdma_dst.to_le_bytes());
        out.push(self.hdma_remaining.unwrap_or(0xff));
        out.extend_from_slice(&self.frame_dots.to_le_bytes());
        out.extend_from_slice(&self.rtc_cycle_acc.to_le_bytes());
        out.push(self.rtc_latch_prev);
        out.extend_from_slice(&self.apu.sample_phase().to_le_bytes());
        // Extensão TIM1 (0.11.0, task 36): temporização que faltava.
        out.extend_from_slice(b"TIM1");
        out.push(self.ime_delay);
        out.push(self.halt_bug as u8);
        out.push(self.stat_int_line as u8);
        out.extend_from_slice(&self.access_cycles.to_le_bytes());
        crate::seal_state(&mut out, self.rom_fingerprint);
        out
    }
    fn load_state(&mut self, data: &[u8]) -> bool {
        let Some(data) = crate::verify_state(data, self.rom_fingerprint, b"CAPGB004") else { return false };
        // O decodificador não lê a ROM. Evite duplicá-la no portátil.
        let rom = std::mem::take(&mut self.rom);
        let mut staged = self.clone();
        self.rom = rom;
        if !staged.decode_state(data) { return false; }
        staged.rom = std::mem::take(&mut self.rom);
        *self = staged;
        true
    }
}

impl Gb {
    fn decode_state(&mut self, data: &[u8]) -> bool {
        let mut r = crate::Reader::new(data);
        let magic = r.take(8);
        let v3 = matches!(magic, Some(b"CAPGB003" | b"CAPGB004"));
        if !v3 && magic != Some(b"CAPGB002".as_slice()) && magic != Some(b"CAPGB001".as_slice()) {
            return false;
        }
        let Some(regs) = r.take(8) else { return false };
        self.a = regs[0]; self.f = regs[1] & 0xF0; self.b = regs[2]; self.c = regs[3];
        self.d = regs[4]; self.e = regs[5]; self.h = regs[6]; self.l = regs[7];
        let Some(v) = r.take(2) else { return false };
        self.sp = u16::from_le_bytes([v[0], v[1]]);
        let Some(v) = r.take(2) else { return false };
        self.pc = u16::from_le_bytes([v[0], v[1]]);
        let Some(fl) = r.take(10) else { return false };
        self.ime = fl[0] != 0; self.halted = fl[1] != 0;
        self.double_speed = fl[2] != 0; self.key1_prepare = fl[3] != 0;
        self.ram_enabled = fl[4] != 0; self.banking_mode = fl[5] & 1;
        self.vram_bank = (fl[6] & 1) as usize;
        self.wram_bank = if fl[7] == 0 { 1 } else { (fl[7] & 7) as usize };
        self.ie = fl[8]; self.window_line = fl[9];
        let Some(v) = r.u32() else { return false };
        if v > 511 { return false; }
        self.rom_bank = v as usize;
        let Some(v) = r.u32() else { return false };
        if v > 255 { return false; }
        self.ram_bank = v as usize;
        let Some(v) = r.u32() else { return false };
        self.div_counter = v;
        let Some(v) = r.u32() else { return false };
        if v >= 1024 { return false; }
        self.tima_counter = v;
        let Some(v) = r.u32() else { return false };
        if v >= 456 { return false; }
        self.ppu_dot = v;
        let Some(v) = r.take(0x80) else { return false };
        self.io.copy_from_slice(v);
        let Some(v) = r.take(0x7F) else { return false };
        self.hram.copy_from_slice(v);
        for bank in &mut self.vram {
            let Some(v) = r.take(0x2000) else { return false };
            bank.copy_from_slice(v);
        }
        for bank in &mut self.wram {
            let Some(v) = r.take(0x1000) else { return false };
            bank.copy_from_slice(v);
        }
        let Some(v) = r.take(0xA0) else { return false };
        self.oam.copy_from_slice(v);
        let Some(v) = r.take(64) else { return false };
        self.bg_pal.copy_from_slice(v);
        let Some(v) = r.take(64) else { return false };
        self.obj_pal.copy_from_slice(v);
        let Some(len) = r.u32() else { return false };
        if len as usize != self.cart_ram.len() { return false; }
        let Some(v) = r.take(len as usize) else { return false };
        self.load_save_ram(v);
        let apu_size = self.apu.to_bytes().len();
        let tail = r.remaining();
        if v3 && tail != apu_size + 28 && tail != apu_size + 28 + 11 { return false; }
        if magic == Some(b"CAPGB002".as_slice()) && tail != apu_size + 10 { return false; }
        if tail > 0 || v3 {
            let Some(apu) = r.take(apu_size) else { return false };
            if !self.apu.from_bytes(apu) { return false; }
            if r.remaining() >= 10 {
                self.rtc.copy_from_slice(r.take(5).unwrap());
                self.rtc_latched.copy_from_slice(r.take(5).unwrap());
            }
        }
        self.hdma_remaining = None;
        self.hdma_src = 0;
        self.hdma_dst = 0;
        self.frame_dots = 0;
        self.rtc_cycle_acc = 0;
        self.rtc_latch_prev = 0;
        self.apu.set_sample_phase(0);
        if v3 {
            if r.remaining() != 18 && r.remaining() != 29 { return false; }
            let h = r.take(5).unwrap();
            self.hdma_src = u16::from_le_bytes([h[0], h[1]]);
            self.hdma_dst = u16::from_le_bytes([h[2], h[3]]);
            if h[4] != 0xff {
                if !self.cgb || h[4] > 127 || self.hdma_dst < 0x8000 { return false; }
                self.hdma_remaining = Some(h[4]);
            }
            self.frame_dots = r.u32().unwrap() % CYCLES_PER_FRAME;
            self.rtc_cycle_acc = r.u32().unwrap() % 4_194_304;
            self.rtc_latch_prev = r.take(1).unwrap()[0];
            self.apu.set_sample_phase(r.u32().unwrap());
            // TIM1 opcional: estado antigo termina aqui (task 36).
            self.ime_delay = 0;
            self.halt_bug = false;
            self.stat_int_line = false;
            self.access_cycles = 0;
            if r.remaining() == 11 {
                if r.take(4).unwrap() != b"TIM1" { return false; }
                let f = r.take(3).unwrap();
                if f[0] > 2 || f[1] > 1 || f[2] > 1 { return false; }
                self.ime_delay = f[0];
                self.halt_bug = f[1] != 0;
                self.stat_int_line = f[2] != 0;
                self.access_cycles = r.u32().unwrap();
            }
        }
        self.audio_buf.clear();
        r.remaining() == 0
    }

}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom_with(program: &[u8]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        rom[0x104..0x10C].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B]);
        rom[0x100..0x100 + program.len()].copy_from_slice(program);
        rom
    }

    #[test]
    fn cpu_alu_and_serial() {
        // LD A,40; ADD A,2; LD (FF01),A via LDH; LD A,0x81; LDH (02),A; JR $
        let prog = [0x3E, 40, 0xC6, 2, 0xE0, 0x01, 0x3E, 0x81, 0xE0, 0x02, 0x18, 0xFE];
        let mut gb = Gb::new(rom_with(&prog));
        gb.run_frame();
        assert_eq!(gb.serial_out, vec![42]);
    }

    #[test]
    fn mbc1_bank_switch_and_save_ram() {
        let mut rom = vec![0u8; 0x1_0000]; // 4 bancos
        rom[0x104..0x10C].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B]);
        rom[0x147] = 0x03; // MBC1+RAM+BATT
        rom[0x149] = 0x02; // 8 KB
        rom[0x4000] = 0x11; // banco 1
        rom[0x8000] = 0x22; // banco 2
        // LD A,2; LD (2000),A; LD A,(4000); serial; RAM enable; LD A,0x5A; LD (A000),A; JR $
        let prog = [
            0x3E, 0x02, 0xEA, 0x00, 0x20, 0xFA, 0x00, 0x40, 0xE0, 0x01,
            0x3E, 0x81, 0xE0, 0x02, 0x3E, 0x0A, 0xEA, 0x00, 0x00,
            0x3E, 0x5A, 0xEA, 0x00, 0xA0, 0x18, 0xFE,
        ];
        rom[0x100..0x100 + prog.len()].copy_from_slice(&prog);
        let mut gb = Gb::new(rom);
        gb.run_frame();
        assert_eq!(gb.serial_out, vec![0x22]);
        assert_eq!(gb.save_ram()[0], 0x5A);
    }

    #[test]
    fn dmg_sprite_menor_x_fica_na_frente() {
        // DMG: prioridade por menor X, não pela ordem da OAM.
        // Sprite 0 (OAM primeiro) em x=12 paleta 0; sprite 1 em
        // x=8 paleta 1. Na sobreposição (x=12..16) vence o de x=8.
        let mut gb = Gb::new(rom_with(&[0x18, 0xFE]));
        assert!(!gb.cgb);
        gb.io[0x40] = 0x93; // LCD + BG + sprites, tiles 8000
        gb.io[0x47] = 0xE4; // BGP identidade
        gb.io[0x48] = 0xE4; // OBP0: idx1 -> tom 1
        gb.io[0x49] = 0x1B; // OBP1: idx1 -> tom 2 (invertida)
        // Tile 1 sólido idx=1 (lo=FF, hi=00)
        for row in 0..8 {
            gb.vram[0][16 + row * 2] = 0xFF;
        }
        // OAM: y=16 (linha 0), x, tile 1, attr (bit4 = paleta)
        gb.oam[0..4].copy_from_slice(&[16, 20, 1, 0x00]); // tela x=12
        gb.oam[4..8].copy_from_slice(&[16, 16, 1, 0x10]); // tela x=8
        gb.render_scanline(0);
        // x=13 está nos dois: menor X (paleta 1, tom 2) na frente.
        assert_eq!(gb.fb[13], DMG_SHADES[2]);
        // x=18 só no sprite 0 (paleta 0, tom 1).
        assert_eq!(gb.fb[18], DMG_SHADES[1]);
    }

    #[test]
    fn savestate_roundtrip() {
        let prog = [0x3E, 0x2A, 0xEA, 0x00, 0xC0, 0x18, 0xFE]; // LD A,42; LD (C000),A; JR $
        let mut gb = Gb::new(rom_with(&prog));
        gb.run_frame();
        let state = gb.save_state();
        let mut gb2 = Gb::new(rom_with(&[0x18, 0xFE]));
        assert!(!gb2.load_state(&state)); // outra ROM
        let mut gb2 = Gb::new(rom_with(&prog));
        assert!(gb2.load_state(&state));
        assert_eq!(gb2.read(0xC000), 42);
        assert_eq!(gb2.a, 42);
        assert!(!gb2.load_state(b"lixo"));
    }

    #[test]
    fn apu_square_generates_audio() {
        // Liga APU, volume máx, pan tudo, canal 2 quadrado ~440 Hz
        let prog = [
            0x3E, 0x80, 0xE0, 0x26, // NR52 on
            0x3E, 0x77, 0xE0, 0x24, // NR50
            0x3E, 0xFF, 0xE0, 0x25, // NR51
            0x3E, 0x80, 0xE0, 0x16, // NR21 duty 50%
            0x3E, 0xF0, 0xE0, 0x17, // NR22 volume 15
            0x3E, 0x83, 0xE0, 0x18, // NR23 freq baixa
            0x3E, 0x87, 0xE0, 0x19, // NR24 trigger + freq alta
            0x18, 0xFE,             // JR $
        ];
        let mut gb = Gb::new(rom_with(&prog));
        for _ in 0..10 { gb.run_frame(); }
        let audio = gb.take_audio();
        assert!(audio.len() > 7000, "amostras: {}", audio.len());
        let peak = audio.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!(peak > 1000, "pico baixo demais: {peak}");
        assert_eq!(gb.read(0xFF26) & 0x02, 0x02, "canal 2 deveria estar ativo");
    }

    #[test]
    fn apu_length_counter_disables_channel() {
        // Canal 2 com length curto (1) e length enable: desliga sozinho
        let prog = [
            0x3E, 0x80, 0xE0, 0x26,
            0x3E, 0x77, 0xE0, 0x24,
            0x3E, 0xFF, 0xE0, 0x25,
            0x3E, 0x80, 0xE0, 0x16, // duty 50%, length = 64 (~250 ms)
            0x3E, 0xF0, 0xE0, 0x17,
            0x3E, 0x83, 0xE0, 0x18,
            0x3E, 0xC7, 0xE0, 0x19, // trigger + length enable
            0x18, 0xFE,
        ];
        let mut gb = Gb::new(rom_with(&prog));
        gb.run_frame();
        assert_eq!(gb.read(0xFF26) & 0x02, 0x02);
        for _ in 0..30 { gb.run_frame(); }
        assert_eq!(gb.read(0xFF26) & 0x02, 0x00, "length deveria ter desligado");
    }

    #[test]
    fn mbc3_rtc_latch_and_tick() {
        let mut rom = vec![0u8; 0x8000];
        rom[0x104..0x10C].copy_from_slice(&[0xCE, 0xED, 0x66, 0x66, 0xCC, 0x0D, 0x00, 0x0B]);
        rom[0x147] = 0x10; // MBC3+TIMER+RAM+BATT
        rom[0x149] = 0x03;
        // RAM on; banco RTC segundos (08); zera segundos; latch 0->1; lê p/ serial; JR $
        let prog = [
            0x3E, 0x0A, 0xEA, 0x00, 0x00,
            0x3E, 0x08, 0xEA, 0x00, 0x40,
            0x3E, 0x00, 0xEA, 0x00, 0xA0,
            0x3E, 0x00, 0xEA, 0x00, 0x60,
            0x3E, 0x01, 0xEA, 0x00, 0x60,
            0xFA, 0x00, 0xA0, 0xE0, 0x01,
            0x3E, 0x81, 0xE0, 0x02,
            0x18, 0xFE,
        ];
        rom[0x100..0x100 + prog.len()].copy_from_slice(&prog);
        let mut gb = Gb::new(rom);
        gb.run_frame();
        assert_eq!(gb.serial_out, vec![0]);
        for _ in 0..70 { gb.run_frame(); } // > 1 segundo emulado
        assert!(gb.rtc[0] >= 1, "RTC deveria avançar: {}", gb.rtc[0]);
    }

    #[test]
    fn ppu_draws_tile() {
        // Tile 1 todo preto (idx 3), mapa todo tile 1, LCD ligado
        let prog = [0x18, 0xFE]; // JR $
        let mut gb = Gb::new(rom_with(&prog));
        for i in 0..16 {
            gb.vram[0][16 + i] = 0xFF;
        }
        for i in 0..0x400 {
            gb.vram[0][0x1800 + i] = 1;
        }
        gb.run_frame();
        assert_eq!(gb.framebuffer()[0], DMG_SHADES[3]);
        assert_eq!(gb.framebuffer()[WIDTH * HEIGHT - 1], DMG_SHADES[3]);
    }


    fn cgb(program: &[u8]) -> Gb {
        let mut rom = rom_with(program);
        rom[0x143] = 0x80;
        Gb::new(rom)
    }

    #[test]
    fn double_speed_clocks() {
        let mut gb = cgb(&[]);
        gb.double_speed = true;
        gb.write_io(4, 0);
        gb.write_io(5, 0);
        gb.write_io(7, 5);
        gb.tick_peripherals(256);
        assert_eq!(gb.io[4], 1);
        assert_eq!(gb.io[5], 16);
        assert_eq!(gb.ppu_dot, 128);
        assert_eq!(gb.apu.sample_phase(), 128 * 44100 % 4194304);
    }

    #[test]
    fn stop_switch_keeps_frame_duration() {
        for initial in [false, true] {
            let mut gb = cgb(&[0x10, 0, 0x18, 0xfe]);
            gb.double_speed = initial;
            gb.write_io(0x4d, 1);
            gb.run_frame();
            assert_eq!(gb.double_speed, !initial);
            assert!(!gb.key1_prepare);
            assert_eq!(gb.io[0x44], 0);
            assert_eq!(gb.ppu_dot, gb.frame_dots);
            assert!(gb.frame_dots < 12);
            assert_eq!(gb.audio_buf.len(), 1476);
        }
    }

    #[test]
    fn hdma_continues_after_restore() {
        let mut gb = cgb(&[]);
        gb.write(0xc000, 0x42);
        gb.write(0xc010, 0x77);
        for (reg, val) in [(0x51, 0xc0), (0x52, 0), (0x53, 0), (0x54, 0), (0x55, 0x81)] {
            gb.write_io(reg, val);
        }
        gb.hdma_hblank();
        let mut state = gb.save_state();
        let mut restored = cgb(&[]);
        assert!(restored.load_state(&state));
        assert_eq!(restored.hdma_remaining, Some(0));
        restored.hdma_hblank();
        assert_eq!(restored.vram[0][0], 0x42);
        assert_eq!(restored.vram[0][16], 0x77);
        assert_eq!(restored.hdma_remaining, None);
        state.truncate(state.len() - 16);
        state[..8].copy_from_slice(b"CAPGB003");
        assert!(restored.load_state(&state));
        state.truncate(state.len() - 29); // 18 da v3 + 11 do TIM1
        for magic in [b"CAPGB002", b"CAPGB001"] {
            state[..8].copy_from_slice(magic);
            assert!(restored.load_state(&state));
            assert_eq!(restored.hdma_remaining, None);
        }
    }

    #[test]
    fn headless_reuses_audio_buffer() {
        let mut gb = cgb(&[0x18, 0xfe]);
        let capacity = gb.audio_buf.capacity();
        for _ in 0..8 {
            gb.run_frame();
            assert!(!gb.audio_buf.is_empty());
            gb.discard_audio();
            assert_eq!(gb.audio_buf.capacity(), capacity);
            assert!(gb.audio_buf.is_empty());
        }
    }

    #[test]
    fn gameshark_work_ram() {
        for mut g in [Gb::new(rom_with(&[0x18, 0xfe])), cgb(&[0x18, 0xfe])] {
            assert!(!g.configure_cheats(&["012A00A0"]));
            assert!(g.configure_cheats(&["012A00C0"]));
            g.run_frame();
            assert_eq!(g.peek(0xc000), 42);
        }
    }

    #[test]
    fn halt_bug_repete_proximo_byte() {
        // IME=0 com interrupção pendente: HALT não para e o byte
        // seguinte é lido duas vezes (bug do hardware).
        // Programa: HALT; LD A,0x42; JR $
        let prog = [0x76, 0x3E, 0x42, 0x18, 0xFE];
        let mut gb = Gb::new(rom_with(&prog));
        gb.ie = 0x01;
        gb.io[0x0F] = 0x01;
        gb.ime = false;
        gb.step_cpu(); // HALT com bug
        assert!(!gb.halted);
        gb.step_cpu(); // LD A,0x3E (opcode repetido como imediato)
        assert_eq!(gb.a, 0x3E, "byte após HALT repetido");
    }

    #[test]
    fn estado_tim1_gb_roundtrip_e_antigo() {
        let mut gb = Gb::new(rom_with(&[0x00]));
        gb.ime_delay = 1;
        gb.halt_bug = true;
        gb.stat_int_line = true;
        let state = gb.save_state();
        let mut gb2 = Gb::new(rom_with(&[0x00]));
        assert!(gb2.load_state(&state));
        assert_eq!(gb2.ime_delay, 1);
        assert!(gb2.halt_bug && gb2.stat_int_line);
    }
    #[test]
    fn timer_borda_de_descida_e_glitches() {
        let mut gb = Gb::new(rom_with(&[0x18, 0xFE]));
        gb.io[0x05] = 0; // TIMA
        gb.io[0x06] = 0; // TMA
        gb.write_io(0x07, 0x05); // TAC: ligado, bit 3 do DIV (16 ciclos)
        gb.tick_timer(16);
        assert_eq!(gb.io[0x05], 1, "uma borda de descida em 16 ciclos");
        gb.tick_timer(16);
        assert_eq!(gb.io[0x05], 2);
        // Glitch DIV: sinal em 1 (div=40, bit3=1), zerar incrementa
        gb.div_counter = 40;
        gb.write_io(0x04, 0);
        assert_eq!(gb.io[0x05], 3, "escrita em DIV com sinal alto");
        // Glitch TAC: sinal em 1, desligar o timer incrementa
        gb.div_counter = 40;
        gb.write_io(0x07, 0x01);
        assert_eq!(gb.io[0x05], 4, "escrita em TAC derrubando o sinal");
        // Overflow recarrega TMA e pede interrupção
        gb.io[0x05] = 0xFF;
        gb.io[0x06] = 0x42;
        gb.io[0x0F] = 0;
        gb.increment_tima();
        assert_eq!(gb.io[0x05], 0x42);
        assert_eq!(gb.io[0x0F] & 0x04, 0x04);
    }
}
