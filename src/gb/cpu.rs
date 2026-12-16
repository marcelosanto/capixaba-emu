//! CPU SM83 (incl. CB), timer de acesso e tick de periféricos.

use super::*;

// ---------- CPU SM83 ----------
impl Gb {
    pub(super) fn af(&self) -> u16 { ((self.a as u16) << 8) | (self.f & 0xF0) as u16 }
    pub(super) fn bc(&self) -> u16 { ((self.b as u16) << 8) | self.c as u16 }
    pub(super) fn de(&self) -> u16 { ((self.d as u16) << 8) | self.e as u16 }
    pub(super) fn hl(&self) -> u16 { ((self.h as u16) << 8) | self.l as u16 }
    pub(super) fn set_af(&mut self, v: u16) { self.a = (v >> 8) as u8; self.f = (v as u8) & 0xF0; }
    pub(super) fn set_bc(&mut self, v: u16) { self.b = (v >> 8) as u8; self.c = v as u8; }
    pub(super) fn set_de(&mut self, v: u16) { self.d = (v >> 8) as u8; self.e = v as u8; }
    pub(super) fn set_hl(&mut self, v: u16) { self.h = (v >> 8) as u8; self.l = v as u8; }

    pub(super) fn flag(&self, bit: u8) -> bool { self.f & bit != 0 }
    pub(super) fn set_flags(&mut self, z: Option<bool>, n: Option<bool>, h: Option<bool>, c: Option<bool>) {
        for (bit, v) in [(0x80, z), (0x40, n), (0x20, h), (0x10, c)] {
            if let Some(v) = v {
                if v { self.f |= bit; } else { self.f &= !bit; }
            }
        }
        self.f &= 0xF0;
    }

    pub(super) fn get_r(&mut self, i: u8) -> u8 {
        match i {
            0 => self.b, 1 => self.c, 2 => self.d, 3 => self.e,
            4 => self.h, 5 => self.l, 6 => self.read(self.hl()), _ => self.a,
        }
    }
    pub(super) fn set_r(&mut self, i: u8, v: u8) {
        match i {
            0 => self.b = v, 1 => self.c = v, 2 => self.d = v, 3 => self.e = v,
            4 => self.h = v, 5 => self.l = v,
            6 => { let a = self.hl(); self.write(a, v); }
            _ => self.a = v,
        }
    }
    pub(super) fn get_rp(&self, i: u8) -> u16 {
        match i { 0 => self.bc(), 1 => self.de(), 2 => self.hl(), _ => self.sp }
    }
    pub(super) fn set_rp(&mut self, i: u8, v: u16) {
        match i { 0 => self.set_bc(v), 1 => self.set_de(v), 2 => self.set_hl(v), _ => self.sp = v }
    }
    pub(super) fn get_rp2(&self, i: u8) -> u16 {
        match i { 0 => self.bc(), 1 => self.de(), 2 => self.hl(), _ => self.af() }
    }
    pub(super) fn set_rp2(&mut self, i: u8, v: u16) {
        match i { 0 => self.set_bc(v), 1 => self.set_de(v), 2 => self.set_hl(v), _ => self.set_af(v) }
    }
    pub(super) fn cond(&self, i: u8) -> bool {
        match i {
            0 => !self.flag(0x80), // NZ
            1 => self.flag(0x80),  // Z
            2 => !self.flag(0x10), // NC
            _ => self.flag(0x10),  // C
        }
    }
    pub(super) fn fetch8(&mut self) -> u8 {
        let v = self.read(self.pc);
        if self.halt_bug {
            // HALT bug: PC não incrementa na leitura seguinte
            self.halt_bug = false;
        } else {
            self.pc = self.pc.wrapping_add(1);
        }
        v
    }
    pub(super) fn fetch16(&mut self) -> u16 {
        let lo = self.fetch8() as u16;
        let hi = self.fetch8() as u16;
        (hi << 8) | lo
    }
    pub(super) fn push16(&mut self, v: u16) {
        self.sp = self.sp.wrapping_sub(1);
        self.write(self.sp, (v >> 8) as u8);
        self.sp = self.sp.wrapping_sub(1);
        self.write(self.sp, v as u8);
    }
    pub(super) fn pop16(&mut self) -> u16 {
        let lo = self.read(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        let hi = self.read(self.sp) as u16;
        self.sp = self.sp.wrapping_add(1);
        (hi << 8) | lo
    }

    pub(super) fn alu(&mut self, op: u8, val: u8) {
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

    pub(super) fn inc8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_add(1);
        self.set_flags(Some(r == 0), Some(false), Some(v & 0xF == 0xF), None);
        r
    }
    pub(super) fn dec8(&mut self, v: u8) -> u8 {
        let r = v.wrapping_sub(1);
        self.set_flags(Some(r == 0), Some(true), Some(v & 0xF == 0), None);
        r
    }
    pub(super) fn add_hl(&mut self, v: u16) {
        let hl = self.hl();
        let r = hl as u32 + v as u32;
        self.set_flags(None, Some(false),
            Some((hl & 0xFFF) + (v & 0xFFF) > 0xFFF), Some(r > 0xFFFF));
        self.set_hl(r as u16);
    }
    pub(super) fn add_sp_e(&mut self, e: i8) -> u16 {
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
    pub(super) fn cpu_access_tick(&mut self) {
        if self.cpu_ticking && !self.in_peripheral_tick {
            self.access_cycles += 4;
            self.tick_peripherals(4);
        }
    }

    pub(super) fn tick_peripherals(&mut self, cpu_cycles: u32) {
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

    pub(super) fn step_cpu(&mut self) -> u32 {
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

    pub(super) fn step_cpu_inner(&mut self) -> u32 {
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

    pub(super) fn step_cb(&mut self) -> u32 {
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

