//! Barramento, MBC1/MBC3(+RTC)/MBC5, IO e HDMA.

use super::*;
use std::sync::Arc;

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

    pub(super) fn rom_banks(&self) -> usize {
        (self.rom.len() / 0x4000).max(1)
    }

    pub(super) fn read(&mut self, addr: u16) -> u8 {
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

    pub(super) fn read_io(&self, reg: u8) -> u8 {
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

    pub(super) fn write(&mut self, addr: u16, val: u8) {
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

    pub(super) fn write_io(&mut self, reg: u8, val: u8) {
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

