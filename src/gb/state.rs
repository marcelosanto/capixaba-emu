//! Decodificação de savestate (formatos legados e atual).

use super::*;

impl Gb {
    pub(super) fn decode_state(&mut self, data: &[u8]) -> bool {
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

