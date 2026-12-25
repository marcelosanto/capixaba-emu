//! Core Game Boy / Game Boy Color.
//!
//! Já funciona: CPU SM83 completa (incl. CB), MBC1/MBC3/MBC5 + RAM de save,
//! PPU (BG, janela, sprites, paletas DMG e CGB, bancos de VRAM/WRAM),
//! timer, joypad, DMA de OAM, HDMA, interrupções, double-speed (KEY1),
//! APU completa (4 canais, 44,1 kHz estéreo).
//! RTC do MBC3 incluído. Ainda não: link cable real, timing fino de
//! PPU (FIFO) — o render é por scanline, suficiente pra maioria dos jogos.

mod cpu;
mod mbc;
mod ppu;
mod state;
#[cfg(test)]
mod tests;

use crate::{Input, System};
use std::sync::Arc;

pub const WIDTH: usize = 160;
pub const HEIGHT: usize = 144;
pub(super) const CYCLES_PER_FRAME: u32 = 70_224; // 154 linhas * 456 dots
pub(super) const DMG_SHADES: [u32; 4] = [0xE0F8D0, 0x88C070, 0x346856, 0x081820];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Mbc {
    None,
    Mbc1,
    Mbc3,
    Mbc5,
}

#[derive(Clone)]
pub struct Gb {
    pub(super) cheats: Vec<(u16, u8)>,
    pub(super) rom: Arc<[u8]>,
    pub(super) rom_fingerprint: u64,
    pub(super) mbc: Mbc,
    pub(super) cgb: bool,
    pub(super) rom_bank: usize,
    pub(super) ram_bank: usize,
    pub(super) ram_enabled: bool,
    pub(super) banking_mode: u8,
    pub(super) cart_ram: Vec<u8>,
    pub(super) vram: [[u8; 0x2000]; 2],
    pub(super) vram_bank: usize,
    pub(super) wram: [[u8; 0x1000]; 8],
    pub(super) wram_bank: usize,
    pub(super) oam: [u8; 0xA0],
    pub(super) io: [u8; 0x80],
    pub(super) hram: [u8; 0x7F],
    pub(super) ie: u8,
    // CPU
    pub(super) a: u8,
    pub(super) f: u8,
    pub(super) b: u8,
    pub(super) c: u8,
    pub(super) d: u8,
    pub(super) e: u8,
    pub(super) h: u8,
    pub(super) l: u8,
    pub(super) sp: u16,
    pub(super) pc: u16,
    pub(super) ime: bool,
    pub(super) ime_delay: u8,
    pub(super) halted: bool,
    pub(super) halt_bug: bool,
    // periféricos
    pub(super) input: Input,
    pub(super) div_counter: u32,
    pub(super) tima_counter: u32,
    pub(super) ppu_dot: u32,
    pub(super) window_line: u8,
    pub(super) skip_render: bool,
    pub(super) stat_int_line: bool,
    pub(super) double_speed: bool,
    pub(super) key1_prepare: bool,
    pub(super) bg_pal: [u8; 64],
    pub(super) obj_pal: [u8; 64],
    pub(super) hdma_src: u16,
    pub(super) hdma_dst: u16,
    pub(super) hdma_remaining: Option<u8>, // blocos de 16 bytes (modo HBlank)
    pub serial_out: Vec<u8>,    // captura do link serial (test ROMs)
    apu: crate::apu::Apu,
    pub(super) rtc: [u8; 5],          // S, M, H, dia baixo, dia alto/flags (MBC3)
    pub(super) rtc_latched: [u8; 5],
    pub(super) rtc_latch_prev: u8,
    pub(super) rtc_cycle_acc: u32,
    pub(super) cpu_ticking: bool,
    pub(super) in_peripheral_tick: bool,
    pub(super) access_cycles: u32,
    pub(super) frame_dots: u32,
    pub(super) audio_buf: Vec<i16>,
    pub(super) audio_spare: Vec<i16>,
    pub(super) fb: Vec<u32>,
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


#[cfg(feature = "dev-tools")]
impl Gb {
    pub fn benchmark_boot(rom: std::sync::Arc<[u8]>) -> Self {
        let mut gb = Self::new_arc(rom);
        gb.rtc = [0; 5];
        gb
    }

    pub fn double_speed_active(&self) -> bool {
        self.double_speed
    }
}
