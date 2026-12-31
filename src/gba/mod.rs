//! Core Game Boy Advance — porte do core Kotlin do Marcelo
//! (com.capixabaapps.emulator) pra Rust, com os gaps conhecidos fechados:
//! DirectSound FIFO, windows/blending/mosaic na PPU, cheat WRITE_32.
//!
//! Inclui: ARM7TDMI completo (ARM+Thumb, banking, exceções), HLE de BIOS
//! (SWI), DMA (incl. FIFO), timers com cascade, IRQ/HALT, PPU modos 0-5
//! com BG texto/afim, sprites afim, windows, blending e mosaic,
//! áudio PSG + DirectSound, saves SRAM/Flash64/128/EEPROM e cheats.


mod apu;
mod bus;
mod cpu;
mod dma;
mod idle;
mod ppu;
mod state;
#[cfg(feature = "pc-hist")]
mod pc_hist;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod perf_tests;

use apu::Sound;
pub use bus::Bus;
use bus::{Dma, ObjEntry, SaveKind, Timer};
pub use cpu::Cpu;
use bus::read_u16_at;
use cpu::sign_extend28;
#[cfg(test)]
use cpu::mode_index;
#[cfg(test)]
use cpu::{MODE_IRQ, MODE_SYS};
use ppu::render_scanline;
#[cfg(test)]
use ppu::palette_color;
use crate::{Input, System};
use std::collections::VecDeque;
use std::sync::Arc;

const CPU_HZ: u64 = 16_777_216;
const SAMPLE_RATE: u64 = 44_100;

pub const WIDTH: usize = 240;
pub const HEIGHT: usize = 160;
const CYCLES_PER_FRAME: u32 = 280_896;
const CYCLES_PER_LINE: u32 = 1232;
const HBLANK_START: u32 = 1006;

#[derive(Clone, Copy, Debug)]
pub enum CheatWrite {
    Write8(u32, u8),
    Write16(u32, u16),
    Write32(u32, u32),
}

/// Compila códigos GameShark/Action Replay. Tipos 2/3 são WRITE_32
/// (correção do bug confirmado pelos probes do gba-core-lab).
pub fn compile_cheat(code: &str) -> Option<CheatWrite> {
    // Mesma semântica do CheatEngine Kotlin corrigido:
    // GameShark/AR com valor de 8 dígitos é sempre WRITE_32;
    // CodeBreaker com valor de 4 dígitos: 3=WRITE_8, 8=WRITE_16.
    let parts: Vec<&str> = code.split_whitespace().collect();
    if parts.len() != 2 {
        return None;
    }
    let word = u32::from_str_radix(parts[0], 16).ok()?;
    let value = u32::from_str_radix(parts[1], 16).ok()?;
    if parts[1].len() == 8 {
        match word >> 24 {
            0 => Some(CheatWrite::Write32(0x0200_0000 | word, value)),
            2 | 3 => Some(CheatWrite::Write32(word, value)),
            _ => None,
        }
    } else if parts[1].len() == 4 {
        match word >> 28 {
            3 if value <= 0xff => Some(CheatWrite::Write8(word & 0x0FFF_FFFF, value as u8)),
            8 => Some(CheatWrite::Write16(word & 0x0FFF_FFFF, value as u16)),
            _ => None,
        }
    } else {
        None
    }
}


pub struct Gba {
    pub(super) cpu: Cpu,
    pub(super) bus: Bus,
    pub(super) fb: Vec<u32>,
    pub(super) audio: Vec<i16>,
    pub(super) audio_spare: Vec<i16>,
    pub(super) cheats: Vec<CheatWrite>,
    title: String,
    input: Input,
    pub(super) skip_render: bool,
    #[cfg(feature = "pc-hist")]
    pc_hist: Option<Box<pc_hist::PcHist>>,
}

impl Gba {
    pub fn new(rom: Vec<u8>) -> Self {
        Self::new_arc(rom.into())
    }

    #[cfg(feature = "dev-tools")]
    const BENCHMARK_DATE: [u8; 7] = [0, 1, 1, 6, 0, 0, 0];

    /// Época reproduzível exclusiva do benchmark (sábado, 01/01/2000).
    #[cfg(feature = "dev-tools")]
    pub fn benchmark_boot(rom: Arc<[u8]>) -> Self {
        let mut gba = Self::new_arc(rom);
        gba.bus.rtc.datetime = Self::BENCHMARK_DATE;
        gba
    }

    pub fn new_arc(rom: Arc<[u8]>) -> Self {
        let title = rom
            .get(0xA0..0xAC)
            .map(|b| String::from_utf8_lossy(b).trim().to_string())
            .unwrap_or_default();
        Self {
            cpu: Cpu::new(),
            bus: Bus::new(rom),
            fb: vec![0; WIDTH * HEIGHT],
            audio: Vec::with_capacity(4096),
            audio_spare: Vec::new(),
            cheats: Vec::new(),
            title,
            input: Input::default(),
            skip_render: false,
            #[cfg(feature = "pc-hist")]
            pc_hist: None,
        }
    }

    fn tick_audio_rtc(&mut self, cycles: u32) {
        let stamp = self.bus.profile.begin();
        if self.bus.rtc.tick(cycles) { self.bus.request_irq(0x2000); }
        // Força a sincronização dos timers e gera o áudio da janela
        // fatiando nas trocas de amostra do DirectSound registradas
        // em ds_events — sem isto, passo longo (DMA/SWI) gerava a
        // janela inteira com a última amostra (som repetido/agarrado
        // e chiado). Sem eventos, o caminho é o de antes.
        self.bus.sync_timers();
        let total = std::mem::take(&mut self.bus.audio_window_cycles);
        if self.bus.ds_events.is_empty() {
            if total > 0 {
                self.bus.sound.tick(total, &self.bus.io, &mut self.audio);
            }
        } else {
            self.bus.sound.ds_current = self.bus.ds_audio_start;
            let mut generated = 0u32;
            while let Some((offset, value)) = self.bus.ds_events.pop_front() {
                let offset = offset.min(total);
                if offset > generated {
                    self.bus.sound.tick(offset - generated, &self.bus.io, &mut self.audio);
                    generated = offset;
                }
                self.bus.sound.ds_current = value;
            }
            if generated < total {
                self.bus.sound.tick(total - generated, &self.bus.io, &mut self.audio);
            }
        }
        self.bus.ds_audio_start = self.bus.sound.ds_current;
        self.bus.profile.end(stamp, crate::SOUND);
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    /// Estado interno pra diagnóstico de jogo que não desenha.
    pub fn set_trace(&mut self, on: bool) {
        self.cpu.trace_enabled = on;
    }

    pub fn diag(&self) -> String {
        let b = &self.bus;
        let mut counts = std::collections::HashMap::new();
        for &px in &self.fb {
            *counts.entry(px).or_insert(0usize) += 1;
        }
        let (cor_dom, cor_dom_n) = counts
            .into_iter()
            .max_by_key(|&(_, n)| n)
            .unwrap_or((0, 0));
        format!(
            "PC={:#010x} CPSR={:#010x} halted={} DISPCNT={:#06x} BGCNT=[{:#06x},{:#06x},{:#06x},{:#06x}] WININ={:#06x} WINOUT={:#06x} MOSAIC={:#06x} BLDCNT={:#06x} BLDALPHA={:#06x} BLDY={:#06x} DISPSTAT={:#06x} VCOUNT={} IE={:#06x} IF={:#06x} IME={} save={:?} backdrop={:#06x} cor_dominante={:#08x}({}) vram_nz_f0={} vram_nz_f1={} pixels_nao_pretos={} undef={} ultimo_undef_pc={:#010x} op={:#010x} ultimo_swi={:#04x}@{:#010x} swis={}",
            self.cpu.regs[15],
            self.cpu.cpsr,
            b.halted,
            b.io16(0x000),
            b.io16(0x008),
            b.io16(0x00A),
            b.io16(0x00C),
            b.io16(0x00E),
            b.io16(0x048),
            b.io16(0x04A),
            b.io16(0x04C),
            b.io16(0x050),
            b.io16(0x052),
            b.io16(0x054),
            b.io16(0x004),
            b.io16(0x006),
            b.io16(0x200),
            b.io16(0x202),
            b.io16(0x208) & 1,
            b.save_kind,
            u16::from_le_bytes([b.palette[0], b.palette[1]]),
            cor_dom,
            cor_dom_n,
            b.vram[..0xA000].iter().filter(|&&x| x != 0).count(),
            b.vram[0xA000..0x14000].iter().filter(|&&x| x != 0).count(),
            self.fb.iter().filter(|&&p| p != 0).count(),
            self.cpu.undef_count,
            self.cpu.last_undef_pc,
            self.cpu.last_undef_op,
            self.cpu.last_swi_num,
            self.cpu.last_swi_pc,
            self.cpu.swi_count,
        ) + &format!(
            "\n  regs_undef={:08x?}\n  branches_undef={:08x?}",
            self.cpu.undef_regs, self.cpu.undef_branches
        )
    }

    pub fn set_cheats(&mut self, codes: &[&str]) {
        if !self.configure_cheats(codes) { self.cheats.clear(); }
    }

    pub fn save_data(&self) -> &[u8] {
        &self.bus.save
    }

    pub fn load_save(&mut self, data: &[u8]) {
        if self.bus.save_kind == SaveKind::Eeprom && matches!(data.len(), 512 | 8192) {
            // Chip conhecido de 8 KiB (Minish Cap): .sav antigo de
            // 512 B é aproveitado como prefixo, completado com 0xFF,
            // nunca encolhe o chip (senão a largura vira 6 bits e o
            // jogo lê/escreve blocos errados).
            let size = if self.bus.eeprom_fixo_8k { 8192 } else { data.len() };
            self.bus.save.resize(size, 0xff);
        }
        let n = data.len().min(self.bus.save.len());
        self.bus.save[..n].copy_from_slice(&data[..n]);
    }

    fn apply_cheats(&mut self) {
        for &cheat in &self.cheats {
            match cheat {
                CheatWrite::Write8(a, v) => self.bus.write8(a, v),
                CheatWrite::Write16(a, v) => self.bus.write16(a, v),
                CheatWrite::Write32(a, v) => self.bus.write32(a, v),
            }
        }
    }
}

/// Fotografia do estado pra ferramenta gráfica de compatibilidade
/// (feature `pc-hist`): registradores, últimas instruções executadas
/// (pc, opcode, thumb), histograma e SWIs — sem custo no release.
#[cfg(feature = "pc-hist")]
pub struct DebugSnapshot {
    pub regs: [u32; 16],
    pub cpsr: u32,
    pub thumb: bool,
    pub halted: bool,
    pub trace: Vec<(u32, u32, bool)>,
    pub top_pcs: Vec<(u32, bool, u64)>,
    pub swis: Vec<((u32, u32), u64)>,
    pub steps: u64,
    pub halted_steps: u64,
    /// Janela móvel dos últimos 120 quadros fechados.
    pub recent_top_pcs: Vec<(u32, bool, u64)>,
    pub recent_swis: Vec<((u32, u32), u64)>,
    pub recent_steps: u64,
    pub recent_halted_steps: u64,
    pub recent_frames: usize,
    pub undef_count: u64,
    pub last_undef_pc: u32,
    pub last_undef_op: u32,
    pub swi_count: u64,
    pub last_swi_num: u32,
    pub last_swi_pc: u32,
    pub dispcnt: u16,
    pub dispstat: u16,
    pub vcount: u16,
    pub ie: u16,
    pub if_: u16,
    pub ime: u16,
    pub keyinput: u16,
    /// (src, dst, count, control, internal_src, internal_dst, internal_count)
    pub dma: [(u32, u32, u16, u16, u32, u32, u32); 4],
    /// (reload, counter, control)
    pub timers: [(u16, u16, u16); 4],
    pub irq_requests: [u64; 14],
    pub dma_runs: [u64; 4],
    pub dma_units: [u64; 4],
    pub timer_overflows: [u64; 4],
    pub keyinput_reads: u64,
}

#[cfg(feature = "pc-hist")]
impl Gba {
    pub fn pc_hist_start(&mut self) { self.pc_hist = Some(Box::default()); }
    /// Fecha o quadro na janela móvel de 120 quadros do pc-hist.
    pub fn pc_hist_frame_end(&mut self) {
        if let Some(h) = self.pc_hist.as_mut() { h.frame_end(); }
    }
    pub fn debug_snapshot(&self) -> DebugSnapshot {
        self.debug_snapshot_inner(true)
    }
    /// Snapshot leve pra GUI a cada quadro: registradores, trace e
    /// contadores, SEM ordenar histogramas (top/SWI vêm vazios).
    /// Ordenar dezenas de milhares de PCs 3x/quadro era a
    /// regressão de desempenho da GUI após o update do tester.
    pub fn debug_snapshot_light(&self) -> DebugSnapshot {
        self.debug_snapshot_inner(false)
    }
    fn debug_snapshot_inner(&self, hist: bool) -> DebugSnapshot {
        let (top_pcs, swis, steps, halted_steps, recent_top_pcs, recent_swis,
             recent_steps, recent_halted_steps, recent_frames) = match &self.pc_hist {
            Some(h) if hist => (
                h.top_pcs(16), h.swi_list(16), h.steps(), h.halted_steps(),
                h.recent_top_pcs(16), h.recent_swi_list(16),
                h.recent_steps(), h.recent_halted_steps(), h.recent_frames(),
            ),
            Some(h) => (
                Vec::new(), Vec::new(), h.steps(), h.halted_steps(),
                Vec::new(), Vec::new(),
                h.recent_steps(), h.recent_halted_steps(), h.recent_frames(),
            ),
            None => (Vec::new(), Vec::new(), 0, 0, Vec::new(), Vec::new(), 0, 0, 0),
        };
        DebugSnapshot {
            regs: self.cpu.regs, cpsr: self.cpu.cpsr, thumb: self.cpu.thumb(),
            halted: self.bus.halted, trace: self.cpu.trace.iter().copied().collect(),
            top_pcs, swis, steps, halted_steps,
            recent_top_pcs, recent_swis, recent_steps, recent_halted_steps, recent_frames,
            undef_count: self.cpu.undef_count, last_undef_pc: self.cpu.last_undef_pc,
            last_undef_op: self.cpu.last_undef_op, swi_count: self.cpu.swi_count,
            last_swi_num: self.cpu.last_swi_num, last_swi_pc: self.cpu.last_swi_pc,
            dispcnt: self.bus.io16(0x000),
            dispstat: self.bus.io16(0x004), vcount: self.bus.io16(0x006),
            ie: self.bus.io16(0x200), if_: self.bus.io16(0x202), ime: self.bus.io16(0x208),
            keyinput: self.bus.key_state,
            dma: std::array::from_fn(|ch| {
                let d = &self.bus.dma[ch];
                (d.src, d.dst, d.count, d.control, d.internal_src, d.internal_dst, d.internal_count)
            }),
            timers: std::array::from_fn(|t| {
                let t = &self.bus.timers[t];
                (t.reload, t.counter, t.control)
            }),
            irq_requests: self.bus.debug_irq_requests,
            dma_runs: self.bus.debug_dma_runs,
            dma_units: self.bus.debug_dma_units,
            timer_overflows: self.bus.debug_timer_overflows,
            keyinput_reads: self.bus.debug_keyinput_reads,
        }
    }
    /// Relatório do histograma sem consumir (a GUI gera no meio da sessão).
    pub fn pc_hist_report_ref(&mut self, frames: usize) -> String {
        let Some(hist) = self.pc_hist.take() else { return "histograma de PC não foi ligado".into(); };
        let out = self.pc_hist_report_inner(frames, &hist);
        self.pc_hist = Some(hist);
        out
    }
    /// Relatório só dos últimos 120 quadros fechados.
    pub fn pc_hist_recent_report_ref(&mut self) -> String {
        let Some(hist) = self.pc_hist.take() else { return "histograma de PC não foi ligado".into(); };
        let extra = self.pc_hist_extra();
        let bus = &mut self.bus;
        let mut peek = |pc: u32, thumb: bool| if thumb { bus.read16(pc) as u32 } else { bus.read32(pc) };
        let out = hist.recent_report(&mut peek, &extra);
        self.pc_hist = Some(hist);
        out
    }
    pub fn pc_hist_report(&mut self, frames: usize) -> String {
        let Some(hist) = self.pc_hist.take() else { return "histograma de PC não foi ligado".into(); };
        self.pc_hist_report_inner(frames, &hist)
    }
    fn pc_hist_extra(&self) -> Vec<String> {
        let r = &self.cpu.regs;
        let mut extra = vec![format!("modo {:02X} thumb={} I={} F={} halted={}", self.cpu.mode(), self.cpu.thumb() as u8, self.cpu.flag(7) as u8, self.cpu.flag(6) as u8, self.bus.halted as u8)];
        for i in (0..16).step_by(4) { extra.push(format!("R{:<2}={:08X} R{:<2}={:08X} R{:<2}={:08X} R{:<2}={:08X}", i,r[i],i+1,r[i+1],i+2,r[i+2],i+3,r[i+3])); }
        extra.push(format!("DISPCNT={:04X} DISPSTAT={:04X} VCOUNT={:04X} IE={:04X} IF={:04X} IME={:04X}", self.bus.io16(0),self.bus.io16(4),self.bus.io16(6),self.bus.io16(0x200),self.bus.io16(0x202),self.bus.io16(0x208)));
        extra.push(format!("SWIs total={} última=0x{:02X} de {:08X} | undef={} último_undef={:08X} op={:08X}", self.cpu.swi_count,self.cpu.last_swi_num,self.cpu.last_swi_pc,self.cpu.undef_count,self.cpu.last_undef_pc,self.cpu.last_undef_op));
        extra
    }
    fn pc_hist_report_inner(&mut self, frames: usize, hist: &pc_hist::PcHist) -> String {
        let extra = self.pc_hist_extra();
        let bus=&mut self.bus;
        let mut peek=|pc:u32,thumb:bool| if thumb {bus.read16(pc) as u32} else {bus.read32(pc)};
        hist.report(frames,&mut peek,&extra)
    }
}

impl System for Gba {
    fn profile(&mut self) -> Option<&mut crate::CoreProfile> { Some(&mut self.bus.profile) }


    fn accepts_save_size(&self, size: usize) -> bool {
        if self.bus.save_kind == SaveKind::Eeprom { matches!(size, 512 | 8192) }
        else { size == self.bus.save.len() }
    }

    fn configure_cheats(&mut self, codes: &[&str]) -> bool {
        let mut writes = Vec::new();
        for code in codes {
            if code.split_whitespace().next().map(str::len) != Some(8)
                || !code.bytes().all(|b| b.is_ascii_hexdigit() || b.is_ascii_whitespace()) {
                return false;
            }
            let Some(write) = compile_cheat(code) else { return false };
            let (addr, width) = match write {
                CheatWrite::Write8(a, _) => (a, 1),
                CheatWrite::Write16(a, _) => (a, 2),
                CheatWrite::Write32(a, _) => (a, 4),
            };
            if addr % width != 0 || !matches!(addr, 0x02000000..=0x0203ffff | 0x03000000..=0x03007fff) {
                return false;
            }
            writes.push(write);
        }
        self.cheats = writes;
        true
    }

    fn set_solar_level(&mut self, level: u8) {
        self.bus.rtc.set_solar_level(level);
    }

    fn has_solar_sensor(&self) -> bool {
        self.bus.rtc.solar_present
    }

    fn run_frame_skip_render(&mut self, skip_render: bool) {
        self.skip_render = skip_render;
        self.run_frame();
        self.skip_render = false;
    }

    fn run_frame(&mut self) {
        let input = self.input;
        // KEYINPUT ativo baixo: A,B,Select,Start,Direita,Esquerda,Cima,Baixo,R,L
        let mut keys = 0x03FFu16;
        let mut clear = |bit: u16, pressed: bool| {
            if pressed {
                keys &= !bit;
            }
        };
        clear(0x0001, input.a);
        clear(0x0002, input.b);
        clear(0x0004, input.select);
        clear(0x0008, input.start);
        clear(0x0010, input.right);
        clear(0x0020, input.left);
        clear(0x0040, input.up);
        clear(0x0080, input.down);
        clear(0x0100, input.r);
        clear(0x0200, input.l);
        self.bus.key_state = keys;

        self.apply_cheats();
        self.audio.clear();
        // recarrega referências afim no início do frame
        for bg in 0..2 {
            let base = if bg == 0 { 0x028 } else { 0x038 };
            self.bus.bg_ref[bg][0] = sign_extend28(
                self.bus.io16(base) as i32 | ((self.bus.io16(base + 2) as i32) << 16),
            );
            self.bus.bg_ref[bg][1] = sign_extend28(
                self.bus.io16(base + 4) as i32 | ((self.bus.io16(base + 6) as i32) << 16),
            );
        }
        let mut cycles = 0u32;
        // Áudio/RTC agrupados: tick a cada instrução custava caro no
        // A35 (divisões e laço de eventos por passo de poucos ciclos).
        // 512 ciclos = ~30 µs, abaixo do período de amostra (380) em
        // granularidade audível; contagem de amostras continua exata.
        let mut pending_tick = 0u32;
        let mut line = 0u32;
        let mut line_cycles = 0u32;
        let mut hblank_done = false;
        self.bus.set_io16(0x006, 0);
        while cycles < CYCLES_PER_FRAME {
            // Execução em bloco (task 48): roda instruções seguidas até
            // a próxima fronteira de evento (HBlank, fim de linha,
            // overflow de timer ou bloco de áudio de 512 ciclos), sem
            // voltar ao laço do quadro a cada instrução. IRQ continua
            // sendo testada antes de cada instrução dentro do bloco, e
            // timers só sincronizam no deadline — mesmo ponto de antes.
            let mut budget = if hblank_done {
                CYCLES_PER_LINE.saturating_sub(line_cycles)
            } else {
                HBLANK_START.saturating_sub(line_cycles)
            };
            budget = budget.min(512 - pending_tick);
            if self.bus.timer_deadline != u32::MAX {
                budget = budget.min(
                    self.bus.timer_deadline.saturating_sub(self.bus.timer_pending).max(1),
                );
            }
            budget = budget.max(1);
            // Slice interno da CPU até a fronteira de evento; com
            // pc-hist o gancho por instrução mantém o laço antigo
            // (ferramenta de diagnóstico, nunca em build de medição).
            #[cfg(feature = "pc-hist")]
            let step = {
                let mut step = 0u32;
                while step < budget {
                    let swi_antes = self.cpu.swi_count;
                    if let Some(h) = self.pc_hist.as_mut() {
                        h.hit(self.cpu.regs[15], self.cpu.thumb(), self.bus.halted);
                    }
                    step += self.cpu.step_until(&mut self.bus, budget - step).max(1);
                    if self.cpu.swi_count != swi_antes {
                        if let Some(h) = self.pc_hist.as_mut() {
                            h.swi(self.cpu.last_swi_num, self.cpu.last_swi_pc);
                        }
                    }
                }
                step
            };
            #[cfg(not(feature = "pc-hist"))]
            let step = self.cpu.run_slice(&mut self.bus, budget);
            cycles += step;
            line_cycles += step;
            pending_tick += step;
            if pending_tick >= 512 {
                let chunk = std::mem::take(&mut pending_tick);
                self.tick_audio_rtc(chunk);
            }
            // Processa TODAS as fronteiras cruzadas pelo passo: um
            // passo longo (DMA imediato/SWI de cópia) pode atravessar
            // várias linhas de uma vez; antes só uma era processada
            // por volta e as demais ficavam com o quadro anterior —
            // linha velha (ex.: roxa do backdrop/transição) piscando
            // no fim da tela. O excesso além do fim do quadro é
            // descartado como antes (sem renderizar o quadro de novo).
            let max_line_cycles = (228 - line) * CYCLES_PER_LINE;
            if line_cycles > max_line_cycles {
                line_cycles = max_line_cycles;
            }
            loop {
                if !hblank_done && line_cycles >= HBLANK_START {
                    hblank_done = true;
                    let mut stat = self.bus.io16(0x004);
                    stat |= 0x0002;
                    self.bus.set_io16(0x004, stat);
                    if line < HEIGHT as u32 {
                        if !self.skip_render {
                            let stamp = self.bus.profile.begin();
                            render_scanline(&mut self.bus, line as usize, &mut self.fb);
                            self.bus.profile.end(stamp, crate::PPU);
                        }
                        // avança referência afim pra próxima linha
                        for bg in 0..2 {
                            let base = if bg == 0 { 0x020 } else { 0x030 };
                            let pb = self.bus.io16(base + 2) as i16 as i32;
                            let pd = self.bus.io16(base + 6) as i16 as i32;
                            self.bus.bg_ref[bg][0] += pb;
                            self.bus.bg_ref[bg][1] += pd;
                        }
                        self.bus.dma_timing_trigger(2); // HBlank
                    }
                    if stat & 0x0010 != 0 {
                        self.bus.request_irq(0x0002);
                    }
                } else if line_cycles >= CYCLES_PER_LINE {
                    line_cycles -= CYCLES_PER_LINE;
                    line += 1;
                    hblank_done = false;
                    if line >= 228 {
                        line = 0;
                    }
                    self.bus.set_io16(0x006, line as u16);
                    let mut stat = self.bus.io16(0x004) & !0x0003;
                    if line >= 160 {
                        stat |= 0x0001;
                    }
                    // VCOUNT compare
                    let compare = (stat >> 8) & 0xFF;
                    if line == compare as u32 {
                        stat |= 0x0004;
                        if stat & 0x0020 != 0 {
                            self.bus.request_irq(0x0004);
                        }
                    } else {
                        stat &= !0x0004;
                    }
                    self.bus.set_io16(0x004, stat);
                    if line == 160 {
                        if stat & 0x0008 != 0 {
                            self.bus.request_irq(0x0001);
                        }
                        self.bus.dma_timing_trigger(1); // VBlank
                    }
                } else {
                    break;
                }
            }
        }
        self.bus.sync_timers();
        if pending_tick > 0 { self.tick_audio_rtc(pending_tick); }
    }

    fn framebuffer(&self) -> &[u32] {
        &self.fb
    }
    fn width(&self) -> usize {
        WIDTH
    }
    fn height(&self) -> usize {
        HEIGHT
    }
    fn set_input(&mut self, input: Input) {
        self.input = input;
    }
    fn discard_audio(&mut self) { self.audio.clear(); }
    fn take_audio(&mut self) -> Vec<i16> {
        std::mem::swap(&mut self.audio, &mut self.audio_spare);
        std::mem::take(&mut self.audio_spare)
    }
    fn recycle_audio(&mut self, mut buf: Vec<i16>) {
        buf.clear();
        if buf.capacity() > self.audio_spare.capacity() {
            self.audio_spare = buf;
        }
    }
    fn save_ram(&self) -> &[u8] {
        &self.bus.save
    }
    fn load_save_ram(&mut self, data: &[u8]) {
        self.load_save(data);
    }

    fn save_state(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(0x8_0000);
        out.extend_from_slice(b"CAPGBA03");
        for r in self.cpu.regs {
            out.extend_from_slice(&r.to_le_bytes());
        }
        out.extend_from_slice(&self.cpu.cpsr.to_le_bytes());
        for bank in self.cpu.banked {
            for r in bank {
                out.extend_from_slice(&r.to_le_bytes());
            }
        }
        for s in self.cpu.spsr {
            out.extend_from_slice(&s.to_le_bytes());
        }
        out.extend_from_slice(&*self.bus.ewram);
        out.extend_from_slice(&*self.bus.iwram);
        out.extend_from_slice(&*self.bus.io);
        out.extend_from_slice(&*self.bus.palette);
        out.extend_from_slice(&*self.bus.vram);
        out.extend_from_slice(&*self.bus.oam);
        out.extend_from_slice(&(self.bus.save.len() as u32).to_le_bytes());
        out.extend_from_slice(&self.bus.save);
        self.bus.write_devices(&mut out);
        crate::seal_state(&mut out, self.bus.rom_fingerprint);
        out
    }

    fn load_state(&mut self, data: &[u8]) -> bool {
        let Some(data) = crate::verify_state(data, self.bus.rom_fingerprint, b"CAPGBA03") else { return false };
        self.restore_state(data, None).is_some()
    }
}

