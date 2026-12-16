//! Core Game Boy Advance — porte do core Kotlin do Marcelo
//! (com.capixabaapps.emulator) pra Rust, com os gaps conhecidos fechados:
//! DirectSound FIFO, windows/blending/mosaic na PPU, cheat WRITE_32.
//!
//! Inclui: ARM7TDMI completo (ARM+Thumb, banking, exceções), HLE de BIOS
//! (SWI), DMA (incl. FIFO), timers com cascade, IRQ/HALT, PPU modos 0-5
//! com BG texto/afim, sprites afim, windows, blending e mosaic,
//! áudio PSG + DirectSound, saves SRAM/Flash64/128/EEPROM e cheats.

mod state;
use crate::{Input, System};
const CPU_HZ: u64 = 16_777_216;
const SAMPLE_RATE: u64 = 44_100;
use std::collections::VecDeque;
use std::sync::Arc;

pub const WIDTH: usize = 240;
pub const HEIGHT: usize = 160;
const CYCLES_PER_FRAME: u32 = 280_896;
const CYCLES_PER_LINE: u32 = 1232;
const HBLANK_START: u32 = 1006;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SaveKind {
    Sram,
    Flash64,
    Flash128,
    Eeprom,
}

fn detect_save_kind(rom: &[u8]) -> SaveKind {
    let has = |needle: &[u8]| rom.windows(needle.len()).any(|w| w == needle);
    if has(b"FLASH1M_V") {
        SaveKind::Flash128
    } else if has(b"FLASH512_V") || has(b"FLASH_V") {
        SaveKind::Flash64
    } else if has(b"EEPROM_V") {
        SaveKind::Eeprom
    } else {
        SaveKind::Sram
    }
}

#[derive(Clone, Copy, Default)]
struct Dma {
    src: u32,
    dst: u32,
    count: u16,
    control: u16,
    internal_src: u32,
    internal_dst: u32,
    internal_count: u32,
}

#[derive(Clone, Copy, Default)]
struct Timer {
    reload: u16,
    counter: u16,
    control: u16,
    prescale_acc: u32,
}


/// GPIO + RTC Seiko S-3511A (Pokémon Ruby/Sapphire/Emerald).
/// Registradores em 0x080000C4 (dados), C6 (direção), C8 (controle).
/// Pinos: bit0 SCK, bit1 SIO, bit2 CS. Protocolo serial LSB-first:
/// comando 0110 + registrador(3 bits) + R/W, depois bytes em BCD.
/// Só existe se a ROM traz a string "SIIRTC_V"; sem RTC, os endereços
/// leem como ROM comum e escritas são ignoradas.
#[derive(Clone)]
struct Rtc {
    present: bool,
    data: u16,
    direction: u16,
    control: u16,
    // relógio: ano(0-99), mês, dia, dia da semana, hora, min, seg
    datetime: [u8; 7],
    status: u8,
    alarm: [u8; 2], // hora, minuto (BCD)
    cycle_acc: u32,
    // estado serial
    cs: bool,
    sck: bool,
    bits: u32,
    bit_count: u8,
    command: Option<u8>,
    out_bytes: Vec<u8>,
    in_bytes: Vec<u8>,
    sio_out: bool,
}

fn bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}
fn unbcd(v: u8) -> u8 {
    ((v >> 4) * 10) + (v & 0xF)
}

impl Rtc {
    fn new(rom: &[u8]) -> Self {
        let present = rom.windows(8).any(|w| w == b"SIIRTC_V");
        // Relógio inicial no fuso local do sistema (task 37).
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
            + crate::local_offset_secs();
        let days = secs.div_euclid(86400);
        let tod = secs.rem_euclid(86400);
        // civil-from-days (Howard Hinnant)
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = if m <= 2 { y + 1 } else { y };
        let dow = (days + 4).rem_euclid(7); // 1970-01-01 = quinta (4)
        Self {
            present,
            data: 0,
            direction: 0,
            control: 0,
            datetime: [
                (year.rem_euclid(100)) as u8,
                m as u8,
                d as u8,
                dow as u8,
                (tod / 3600) as u8,
                ((tod / 60) % 60) as u8,
                (tod % 60) as u8,
            ],
            status: 0x02, // 24h
            alarm: [0, 0],
            cycle_acc: 0,
            cs: false,
            sck: false,
            bits: 0,
            bit_count: 0,
            command: None,
            out_bytes: Vec::new(),
            in_bytes: Vec::new(),
            sio_out: false,
        }
    }

    fn tick(&mut self, cycles: u32) -> bool {
        if !self.present {
            return false;
        }
        self.cycle_acc += cycles;
        let mut irq = false;
        while self.cycle_acc >= CPU_HZ as u32 {
            self.cycle_acc -= CPU_HZ as u32;
            irq |= self.advance_second();
        }
        irq
    }

    fn advance_second(&mut self) -> bool {
        let dt = &mut self.datetime;
        dt[6] += 1;
        if dt[6] >= 60 {
            dt[6] = 0;
            dt[5] += 1;
            if dt[5] >= 60 {
                dt[5] = 0;
                dt[4] += 1;
                if dt[4] >= 24 {
                    dt[4] = 0;
                    dt[3] = (dt[3] + 1) % 7;
                    dt[2] += 1;
                    let leap = dt[0] % 4 == 0;
                    let dim = match dt[1] {
                        2 => if leap { 29 } else { 28 },
                        4 | 6 | 9 | 11 => 30,
                        _ => 31,
                    };
                    if dt[2] > dim {
                        dt[2] = 1;
                        dt[1] += 1;
                        if dt[1] > 12 {
                            dt[1] = 1;
                            dt[0] = (dt[0] + 1) % 100;
                        }
                    }
                }
            }
        }
        // alarme: status bit2 = IRQ enable; dispara no minuto certo, seg 0
        self.status & 0x04 != 0
            && self.datetime[6] == 0
            && bcd(self.datetime[4]) == self.alarm[0]
            && bcd(self.datetime[5]) == self.alarm[1]
    }

    fn read_reg(&self, addr: u32) -> Option<u16> {
        if !self.present || self.control & 1 == 0 {
            return None; // sem RTC ou leitura desabilitada: lê como ROM
        }
        Some(match addr & 0xFF {
            0xC4 => {
                let mut v = self.data & !0x2;
                if self.sio_out {
                    v |= 0x2;
                }
                v & 0xF
            }
            0xC6 => self.direction & 0xF,
            0xC8 => self.control & 1,
            _ => return None,
        })
    }

    fn write_reg(&mut self, addr: u32, val: u16) {
        if !self.present {
            return;
        }
        match addr & 0xFF {
            0xC4 => self.write_data(val & 0xF),
            0xC6 => self.direction = val & 0xF,
            0xC8 => self.control = val & 1,
            _ => {}
        }
    }

    fn write_data(&mut self, val: u16) {
        let sck = val & 1 != 0;
        let sio = val & 2 != 0;
        let cs = val & 4 != 0;
        self.data = val;
        if cs && !self.cs {
            // início de transferência
            self.bits = 0;
            self.bit_count = 0;
            self.command = None;
            self.out_bytes.clear();
            self.in_bytes.clear();
        }
        if cs && sck && !self.sck {
            // borda de subida do SCK com CS ativo: um bit
            if self.command.is_none() {
                if sio {
                    self.bits |= 1 << self.bit_count;
                }
                self.bit_count += 1;
                if self.bit_count == 8 {
                    self.start_command(self.bits as u8);
                }
            } else if !self.out_bytes.is_empty() {
                // leitura: apresenta o próximo bit no SIO
                let total = self.bit_count as usize;
                let byte = self.out_bytes[total / 8];
                self.sio_out = (byte >> (total % 8)) & 1 != 0;
                self.bit_count += 1;
            } else {
                // escrita: acumula bits LSB-first
                if sio {
                    self.bits |= 1 << (self.bit_count % 8);
                }
                self.bit_count += 1;
                if self.bit_count % 8 == 0 {
                    self.in_bytes.push(self.bits as u8);
                    self.bits = 0;
                    self.apply_write();
                }
            }
        }
        self.cs = cs;
        self.sck = sck;
    }

    fn start_command(&mut self, cmd: u8) {
        self.command = Some(cmd);
        self.bits = 0;
        self.bit_count = 0;
        // comando: 0110 no nibble alto (LSB-first chega como 0x6x),
        // registrador nos bits 3..1, bit0 = leitura
        let reg = (cmd >> 1) & 7;
        let read = cmd & 1 != 0;
        if cmd & 0xF0 != 0x60 {
            return;
        }
        match (reg, read) {
            (0, _) => {
                // reset: status volta a 24h, alarme limpo
                self.status = 0x02;
                self.alarm = [0, 0];
            }
            (1, true) => self.out_bytes = vec![self.status],
            (2, true) => {
                self.out_bytes = self.datetime.iter().map(|&v| bcd(v)).collect();
            }
            (3, true) => {
                self.out_bytes = self.datetime[4..].iter().map(|&v| bcd(v)).collect();
            }
            (4, true) => self.out_bytes = self.alarm.to_vec(),
            _ => {}
        }
    }

    fn apply_write(&mut self) {
        let Some(cmd) = self.command else { return };
        if cmd & 0xF0 != 0x60 || cmd & 1 != 0 {
            return;
        }
        let reg = (cmd >> 1) & 7;
        match reg {
            1 if !self.in_bytes.is_empty() => {
                self.status = self.in_bytes[0] & 0x0E | 0x02; // força 24h
            }
            2 if self.in_bytes.len() >= 7 => {
                for i in 0..7 {
                    self.datetime[i] = unbcd(self.in_bytes[i]);
                }
                self.datetime[3] %= 7;
            }
            3 if self.in_bytes.len() >= 3 => {
                for i in 0..3 {
                    self.datetime[4 + i] = unbcd(self.in_bytes[i]);
                }
            }
            4 if self.in_bytes.len() >= 2 => {
                self.alarm = [self.in_bytes[0], self.in_bytes[1]];
            }
            _ => {}
        }
    }
}

pub struct Bus {
    rom: Arc<[u8]>,
    rom_fingerprint: u64,
    bios: Box<[u8; 0x4000]>,
    ewram: Box<[u8; 0x4_0000]>,
    iwram: Box<[u8; 0x8000]>,
    io: Box<[u8; 0x400]>,
    palette: Box<[u8; 0x400]>,
    vram: Box<[u8; 0x1_8000]>,
    oam: Box<[u8; 0x400]>,
    save_kind: SaveKind,
    save: Vec<u8>,
    flash_state: u8,
    flash_bank: usize,
    eeprom_bits: Vec<u8>,
    eeprom_read: VecDeque<u8>,
    dma: [Dma; 4],
    timers: [Timer; 4],
    // Ciclos desde a última sincronização e prazo absoluto relativo a ela.
    timer_pending: u32,
    timer_deadline: u32,
    profile: crate::CoreProfile,
    fifo: [VecDeque<i8>; 2],
    halted: bool,
    last_bios_word: u32,
    current_pc: u32,
    key_state: u16,
    bg_ref: [[i32; 2]; 2],
    sound: Sound,
    /// Ciclos de barramento (waitstates) acumulados no passo atual (task 18).
    access_cycles: u32,
    /// Ciclos gastos por DMA: a CPU fica parada (contenção básica).
    dma_cycles: u32,
    /// Último endereço acessado, pra distinguir acesso sequencial (S)
    /// de não-sequencial (N) nos waitstates de ROM.
    last_access: u32,
    /// Prefetch do WAITCNT (bit 14, task 38): buffer de até 8 halfwords
    /// a partir de prefetch_start, enchido durante ciclos livres.
    prefetch_start: u32,
    prefetch_halfwords: u8,
    /// Cache de paleta já convertida pra RGB888 (task 09).
    palette_cache: Box<[u32; 512]>,
    rtc: Rtc,
    /// WAITCNT decodificado (task 46): custo de halfword ROM por região
    /// [WS0/WS1/WS2][não-sequencial/sequencial], SRAM e prefetch ligado.
    /// Recalculado só na escrita em 0x204, não a cada acesso.
    rom_half_cost: [[u32; 2]; 3],
    sram_cost: u32,
    prefetch_on: bool,
    /// IRQ pendente cacheado (task 46): IE & IF & IME sem reler o IO
    /// a cada instrução. Atualizado em escrita 0x200/0x202/0x208 e
    /// em request_irq; recalculado ao restaurar estado.
    irq_pending_cached: bool,
    /// Cache de instruções pré-decodificadas + blocos (tasks 44/48):
    /// direct-mapped por PC+estado, guarda opcode e classe decodificada.
    /// ROM é imutável; EWRAM/IWRAM invalidam por geração de sub-região
    /// (16 fatias cada), então escrita na pilha não derruba código em
    /// outra fatia nem o cache da ROM. O custo de fetch (WAITCNT/
    /// prefetch) continua cobrado exatamente como antes em cada busca.
    icache: Box<[ICacheEntry; ICACHE_SIZE]>,
    ewram_gen: [u32; 16],
    iwram_gen: [u32; 16],
    /// Lista de OBJ ativos parseada uma vez por mudança de OAM (task 50).
    obj_list: Vec<ObjEntry>,
    obj_list_dirty: bool,
}

/// Entrada do cache de instruções: tag = PC com bit0 = Thumb.
#[derive(Clone, Copy)]
struct ICacheEntry {
    tag: u32,
    op: u32,
    gen: u32,
    /// Classe pré-decodificada: ARM = cond<<3 | grupo; Thumb = hi nibble.
    kind: u8,
}

const ICACHE_SIZE: usize = 4096;
const ICACHE_EMPTY: ICacheEntry = ICacheEntry { tag: u32::MAX, op: 0, gen: 0, kind: 0 };

/// OBJ já parseado pra scanline (task 50): evita reler/redecodificar os
/// 128 atributos a cada uma das 160 linhas quando a OAM não mudou.
#[derive(Clone, Copy)]
struct ObjEntry {
    x: i32,
    y: i32,
    w: usize,
    h: usize,
    bw: usize,
    bh: usize,
    affine: bool,
    mosaic: bool,
    color256: bool,
    mode: u16,
    priority: u8,
    palette: usize,
    tile_base: usize,
    flip_x: bool,
    flip_y: bool,
    group: usize,
}

impl Bus {
    fn new(rom: Arc<[u8]>) -> Self {
        let rom_fingerprint = crate::fingerprint(&rom);
        let save_kind = detect_save_kind(&rom);
        let save_size = match save_kind {
            SaveKind::Sram => 0x8000,
            SaveKind::Flash64 => 0x1_0000,
            SaveKind::Flash128 => 0x2_0000,
            SaveKind::Eeprom => 0x2000,
        };
        let mut bus = Self {
            rom,
            rom_fingerprint,
            bios: Box::new([0; 0x4000]),
            ewram: Box::new([0; 0x4_0000]),
            iwram: Box::new([0; 0x8000]),
            io: Box::new([0; 0x400]),
            palette: Box::new([0; 0x400]),
            vram: Box::new([0; 0x1_8000]),
            oam: Box::new([0; 0x400]),
            save_kind,
            save: vec![0xFF; save_size],
            flash_state: 0,
            flash_bank: 0,
            eeprom_bits: Vec::new(),
            eeprom_read: VecDeque::new(),
            dma: [Dma::default(); 4],
            timers: [Timer::default(); 4],
            timer_pending: 0,
            timer_deadline: u32::MAX,
            profile: crate::CoreProfile::default(),
            fifo: [VecDeque::new(), VecDeque::new()],
            halted: false,
            last_bios_word: 0xE129_F000,
            current_pc: 0x0800_0000,
            key_state: 0x03FF,
            bg_ref: [[0; 2]; 2],
            sound: Sound::new(),
            access_cycles: 0,
            dma_cycles: 0,
            last_access: 0,
            prefetch_start: 0,
            prefetch_halfwords: 0,
            palette_cache: Box::new([0; 512]),
            rtc: Rtc::new(&[]),
            rom_half_cost: [[4, 2], [4, 4], [4, 8]],
            sram_cost: 4,
            prefetch_on: false,
            irq_pending_cached: false,
            icache: Box::new([ICACHE_EMPTY; ICACHE_SIZE]),
            ewram_gen: [0; 16],
            iwram_gen: [0; 16],
            obj_list: Vec::new(),
            obj_list_dirty: true,
        };
        bus.rtc = Rtc::new(&bus.rom);
        bus.init_hle_bios();
        bus.reset_io();
        bus
    }

    fn init_hle_bios(&mut self) {
        let put = |bios: &mut [u8; 0x4000], addr: usize, word: u32| {
            bios[addr..addr + 4].copy_from_slice(&word.to_le_bytes());
        };
        put(&mut self.bios, 0x00, 0xEA00_001E);
        put(&mut self.bios, 0x18, 0xEA00_0042);
        put(&mut self.bios, 0x128, 0xE92D_500F);
        put(&mut self.bios, 0x12C, 0xE3A0_0301);
        put(&mut self.bios, 0x130, 0xE28F_E000);
        put(&mut self.bios, 0x134, 0xE510_F004);
        put(&mut self.bios, 0x138, 0xE8BD_500F);
        put(&mut self.bios, 0x13C, 0xE25E_F004);
        put(&mut self.bios, 0x140, 0xEF02_0000);
        put(&mut self.bios, 0x144, 0xE3A0_1301);
        put(&mut self.bios, 0x148, 0xE151_20B8);
        put(&mut self.bios, 0x14C, 0xE112_0000);
        put(&mut self.bios, 0x150, 0x0AFF_FFFA);
        put(&mut self.bios, 0x154, 0xE1C2_2000);
        put(&mut self.bios, 0x158, 0xE141_20B8);
        put(&mut self.bios, 0x15C, 0xE1B0_F00E);
    }

    fn reset_io(&mut self) {
        let set16 = |io: &mut [u8; 0x400], off: usize, v: u16| {
            io[off..off + 2].copy_from_slice(&v.to_le_bytes());
        };
        set16(&mut self.io, 0x020, 0x0100);
        set16(&mut self.io, 0x026, 0x0100);
        set16(&mut self.io, 0x030, 0x0100);
        set16(&mut self.io, 0x036, 0x0100);
        set16(&mut self.io, 0x088, 0x0200);
        set16(&mut self.io, 0x130, 0x03FF);
        set16(&mut self.io, 0x134, 0x8000);
        set16(&mut self.io, 0x300, 0x0001);
        self.refresh_waitcnt();
        self.refresh_irq_pending();
    }

    /// Decodifica o WAITCNT uma vez por escrita (task 46).
    fn refresh_waitcnt(&mut self) {
        let w = self.io16(0x204) as u32;
        let first = [4u32, 3, 2, 8];
        let seq_tables = [[2u32, 1], [4, 1], [8, 1]];
        let f_bits = [(w >> 2) & 3, (w >> 5) & 3, (w >> 8) & 3];
        let s_bits = [(w >> 4) & 1, (w >> 7) & 1, (w >> 10) & 1];
        for r in 0..3 {
            self.rom_half_cost[r] = [
                first[f_bits[r] as usize],
                seq_tables[r][s_bits[r] as usize],
            ];
        }
        self.sram_cost = first[(w & 3) as usize];
        self.prefetch_on = w & (1 << 14) != 0;
    }

    #[inline]
    fn refresh_irq_pending(&mut self) {
        self.irq_pending_cached =
            self.io16(0x208) & 1 != 0 && (self.io16(0x200) & self.io16(0x202)) != 0;
    }

    #[inline]
    fn io16(&self, off: usize) -> u16 {
        u16::from_le_bytes([self.io[off], self.io[off + 1]])
    }
    #[inline]
    fn set_io16(&mut self, off: usize, v: u16) {
        self.io[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn request_irq(&mut self, mask: u16) {
        let f = self.io16(0x202) | mask;
        self.set_io16(0x202, f);
        let cur = u16::from_le_bytes([self.iwram[0x7FF8], self.iwram[0x7FF9]]) | mask;
        self.iwram[0x7FF8..0x7FFA].copy_from_slice(&cur.to_le_bytes());
        if mask != 0 {
            self.halted = false;
        }
        self.refresh_irq_pending();
    }

    #[inline]
    fn irq_pending(&self) -> bool {
        self.irq_pending_cached
    }

    /// Custo em ciclos de um acesso ao barramento (tasks 18/46/49).
    /// Regiões internas: IWRAM/IO/OAM 1 ciclo; EWRAM 3 (16 bits) ou 6
    /// (32 bits, barramento de 16); palette/VRAM 1, ou 2 em 32 bits.
    /// ROM/SRAM usam a tabela do WAITCNT já decodificada em
    /// refresh_waitcnt, com sequencial mais barato que não-sequencial.
    #[inline]
    fn access_cost(&self, addr: u32, width: u32) -> u32 {
        match addr >> 24 {
            0x02 => if width == 4 { 6 } else { 3 },
            0x05 | 0x06 => if width == 4 { 2 } else { 1 },
            0x08..=0x0D => {
                let region = (((addr >> 24) - 0x08) >> 1) as usize;
                let costs = self.rom_half_cost[region];
                let seq = addr == self.last_access.wrapping_add(width);
                let half = costs[seq as usize];
                // ROM é barramento de 16 bits: 32 bits = dois acessos
                if width == 4 { half + costs[1] } else { half }
            }
            0x0E | 0x0F => self.sram_cost,
            _ => 1,
        }
    }

    fn clear_prefetch(&mut self) {
        self.prefetch_start = 0;
        self.prefetch_halfwords = 0;
    }

    #[inline]
    fn charge(&mut self, addr: u32, width: u32) {
        let cost = self.access_cost(addr, width);
        self.access_cycles += cost;
        self.last_access = addr;
        if self.profile.enabled {
            self.profile.bus_accesses += 1;
            self.profile.bus_cycles += cost as u64;
        }
        if (0x08..=0x0D).contains(&(addr >> 24)) {
            // Dado em ROM ocupa o barramento: buffer se perde.
            self.clear_prefetch();
        } else if self.prefetch_halfwords > 0 && self.prefetch_on {
            // Ciclos livres fora da ROM enchem o buffer (task 38):
            // ~1 halfword a cada 2 ciclos, teto de 8 como no hardware.
            let fill = ((cost + 1) / 2) as u8;
            self.prefetch_halfwords = (self.prefetch_halfwords + fill).min(8);
        }
    }

    /// Contabiliza um acesso já decodificado (0.15.0): os caminhos
    /// quentes de leitura/escrita fundem cobrança + acesso num único
    /// match de região, sem repetir a decodificação em access_cost,
    /// note_write e *_inner. Custo, last_access, profiler e prefetch
    /// ficam idênticos aos de charge().
    #[inline]
    fn account(&mut self, addr: u32, cost: u32, in_rom: bool) {
        self.access_cycles += cost;
        self.last_access = addr;
        if self.profile.enabled {
            self.profile.bus_accesses += 1;
            self.profile.bus_cycles += cost as u64;
        }
        if in_rom {
            self.clear_prefetch();
        } else if self.prefetch_halfwords > 0 && self.prefetch_on {
            let fill = ((cost + 1) / 2) as u8;
            self.prefetch_halfwords = (self.prefetch_halfwords + fill).min(8);
        }
    }

    /// Custo de halfword em ROM pela tabela WAITCNT (0.15.0), com
    /// sequencial detectado pelo último acesso — mesmo cálculo de
    /// access_cost, sem o match de região.
    #[inline]
    fn rom_cost(&self, addr: u32, width: u32) -> u32 {
        let region = (((addr >> 24) - 0x08) >> 1) as usize;
        let costs = self.rom_half_cost[region];
        let seq = addr == self.last_access.wrapping_add(width);
        let half = costs[seq as usize];
        if width == 4 { half + costs[1] } else { half }
    }

    /// Busca de opcode com prefetch do WAITCNT (bit 14, task 38).
    /// Buffer de até 8 halfwords: opcode já bufferizado custa 1 ciclo;
    /// a cada busca o buffer avança e repõe 1 halfword (busca sequencial
    /// durante a execução). Branch fora do buffer e dado em ROM/DMA
    /// invalidam. Bit 14 = 0: custo cheio, como antes.
    #[inline]
    fn charge_fetch(&mut self, addr: u32, width: u32) {
        let in_rom = (0x08..=0x0D).contains(&(addr >> 24));
        let cost = if self.prefetch_on && in_rom {
            let end = self.prefetch_start.wrapping_add(self.prefetch_halfwords as u32 * 2);
            if self.prefetch_halfwords > 0 && addr >= self.prefetch_start && addr < end {
                let consumed = ((addr - self.prefetch_start) / 2) as u8 + (width / 2) as u8;
                self.prefetch_halfwords = self.prefetch_halfwords.saturating_sub(consumed);
                self.prefetch_start = addr.wrapping_add(width);
                self.prefetch_halfwords = (self.prefetch_halfwords + 1).min(8);
                1
            } else {
                let c = self.access_cost(addr, width);
                self.prefetch_start = addr.wrapping_add(width);
                self.prefetch_halfwords = 1;
                c
            }
        } else {
            let c = self.access_cost(addr, width);
            self.clear_prefetch();
            c
        };
        self.access_cycles += cost;
        self.last_access = addr;
        if self.profile.enabled {
            self.profile.bus_accesses += 1;
            self.profile.bus_cycles += cost as u64;
        }
    }

    /// Geração da sub-região de RAM do endereço (invalidação do icache,
    /// task 48). ROM/BIOS: geração fixa 0 (imutáveis). None = não cacheia
    /// (IO, VRAM, OAM, GPIO, EEPROM, save).
    #[inline]
    fn code_gen(&self, addr: u32) -> Option<u32> {
        match addr >> 24 {
            0x00 if addr < 0x4000 => Some(0),
            0x02 => Some(self.ewram_gen[((addr >> 14) & 0xF) as usize]),
            0x03 => Some(self.iwram_gen[((addr >> 11) & 0xF) as usize]),
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C9).contains(&addr) => Some(0),
            _ => None,
        }
    }

    /// Escrita em RAM invalida o bloco cacheado daquela sub-região
    /// (task 48); escrita em OAM marca a lista de OBJ pra reparsear.
    #[inline]
    fn note_write(&mut self, addr: u32) {
        match addr >> 24 {
            0x02 => self.ewram_gen[((addr >> 14) & 0xF) as usize] =
                self.ewram_gen[((addr >> 14) & 0xF) as usize].wrapping_add(1),
            0x03 => self.iwram_gen[((addr >> 11) & 0xF) as usize] =
                self.iwram_gen[((addr >> 11) & 0xF) as usize].wrapping_add(1),
            0x07 => self.obj_list_dirty = true,
            _ => {}
        }
    }

    #[inline]
    fn icache_index(tag: u32) -> usize {
        ((tag >> 1) ^ (tag >> 13)) as usize & (ICACHE_SIZE - 1)
    }

    /// Busca com cache pré-decodificado (tasks 44/48). O custo de
    /// barramento já foi cobrado por charge_fetch antes da consulta;
    /// o cache só evita reler e redecodificar o opcode. Em miss em
    /// região cacheável, pré-busca o bloco sequencial seguinte
    /// (4 instruções) sem cobrar nada — a cobrança acontece na busca
    /// de cada uma, exatamente como sem cache.
    fn fetch_cached(&mut self, addr: u32, thumb: bool) -> Option<(u32, u8)> {
        let gen = self.code_gen(addr)?;
        let tag = addr | thumb as u32;
        let entry = self.icache[Self::icache_index(tag)];
        if entry.tag == tag && entry.gen == gen {
            return Some((entry.op, entry.kind));
        }
        let width = if thumb { 2 } else { 4 };
        let mut result = None;
        for i in 0..4u32 {
            let a = addr.wrapping_add(i * width);
            // Não cruza região nem entra em GPIO/EEPROM.
            if self.code_gen(a) != Some(gen) && i > 0 {
                break;
            }
            let op = if thumb {
                self.read16_inner(a) as u32
            } else {
                self.read32_inner(a)
            };
            let kind = if thumb {
                (op >> 12) as u8
            } else {
                (((op >> 28) << 3) | ((op >> 25) & 7)) as u8
            };
            let t = a | thumb as u32;
            self.icache[Self::icache_index(t)] = ICacheEntry { tag: t, op, gen, kind };
            if i == 0 {
                result = Some((op, kind));
            }
        }
        result
    }

    /// Busca Thumb: (opcode, hi nibble pré-decodificado).
    #[inline]
    pub fn fetch16_decoded(&mut self, addr: u32) -> (u16, u8) {
        let addr = addr & !1;
        self.charge_fetch(addr, 2);
        if let Some((op, kind)) = self.fetch_cached(addr, true) {
            return (op as u16, kind);
        }
        let op = self.read16_inner(addr);
        (op, (op >> 12) as u8)
    }

    /// Busca ARM: (opcode, cond<<3 | grupo pré-decodificado).
    #[inline]
    pub fn fetch32_decoded(&mut self, addr: u32) -> (u32, u8) {
        let addr = addr & !3;
        self.charge_fetch(addr, 4);
        if let Some(hit) = self.fetch_cached(addr, false) {
            return hit;
        }
        let op = self.read32_inner(addr);
        (op, (((op >> 28) << 3) | ((op >> 25) & 7)) as u8)
    }

    fn refresh_palette_entry(&mut self, off: usize) {
        let idx = (off & 0x3FE) / 2;
        let v = u16::from_le_bytes([self.palette[idx * 2], self.palette[idx * 2 + 1]]) as u32;
        let r = (v & 0x1F) * 255 / 31;
        let g = ((v >> 5) & 0x1F) * 255 / 31;
        let b = ((v >> 10) & 0x1F) * 255 / 31;
        self.palette_cache[idx] = (r << 16) | (g << 8) | b;
    }

    pub(super) fn refresh_palette_cache(&mut self) {
        for i in 0..512 {
            self.refresh_palette_entry(i * 2);
        }
    }

    #[inline]
    pub fn read8(&mut self, addr: u32) -> u8 {
        // Caminho quente fundido (0.15.0): um match só.
        match addr >> 24 {
            0x02 => { self.account(addr, 3, false); self.ewram[(addr as usize) & 0x3_FFFF] }
            0x03 => { self.account(addr, 1, false); self.iwram[(addr as usize) & 0x7FFF] }
            0x05 => { self.account(addr, 1, false); self.palette[(addr as usize) & 0x3FF] }
            0x06 => { self.account(addr, 1, false); self.vram[vram_offset(addr)] }
            0x07 => { self.account(addr, 1, false); self.oam[(addr as usize) & 0x3FF] }
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C9).contains(&addr) => {
                let cost = self.rom_cost(addr, 1);
                self.account(addr, cost, true);
                let off = (addr as usize) & 0x01FF_FFFF;
                self.rom.get(off).copied().unwrap_or(0xFF)
            }
            _ => { self.charge(addr, 1); self.read8_inner(addr) }
        }
    }

    fn read8_inner(&mut self, addr: u32) -> u8 {
        match addr >> 24 {
            0x00 => {
                if addr < 0x4000 && self.current_pc < 0x4000 {
                    self.bios[addr as usize]
                } else {
                    (self.last_bios_word >> ((addr & 3) * 8)) as u8
                }
            }
            0x02 => self.ewram[(addr as usize) & 0x3_FFFF],
            0x03 => self.iwram[(addr as usize) & 0x7FFF],
            0x04 => self.read_io8((addr as usize) & 0x3FF),
            0x05 => self.palette[(addr as usize) & 0x3FF],
            0x06 => self.vram[vram_offset(addr)],
            0x07 => self.oam[(addr as usize) & 0x3FF],
            0x08..=0x0D => {
                if (0x0800_00C4..=0x0800_00C9).contains(&addr) {
                    if let Some(v) = self.rtc.read_reg(addr & !1) {
                        return (v >> ((addr & 1) * 8)) as u8;
                    }
                }
                if self.save_kind == SaveKind::Eeprom && self.is_eeprom_addr(addr) {
                    self.eeprom_read.pop_front().unwrap_or(1)
                } else {
                    let off = (addr as usize) & 0x01FF_FFFF;
                    self.rom.get(off).copied().unwrap_or(0xFF)
                }
            }
            0x0E | 0x0F => self.read_backup((addr as usize) & 0xFFFF),
            _ => 0,
        }
    }

    #[inline]
    pub fn read16(&mut self, addr: u32) -> u16 {
        let addr = addr & !1;
        match addr >> 24 {
            0x02 => { self.account(addr, 3, false); read_u16_at(&*self.ewram, (addr as usize) & 0x3_FFFE) }
            0x03 => { self.account(addr, 1, false); read_u16_at(&*self.iwram, (addr as usize) & 0x7FFE) }
            0x05 => { self.account(addr, 1, false); read_u16_at(&*self.palette, (addr as usize) & 0x3FE) }
            0x06 => { self.account(addr, 1, false); read_u16_at(&*self.vram, vram_offset(addr) & !1) }
            0x07 => { self.account(addr, 1, false); read_u16_at(&*self.oam, (addr as usize) & 0x3FE) }
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C8).contains(&addr) => {
                let cost = self.rom_cost(addr, 2);
                self.account(addr, cost, true);
                let o = (addr as usize) & 0x01FF_FFFE;
                if o + 2 <= self.rom.len() { read_u16_at(&self.rom, o) } else { 0xFFFF }
            }
            _ => { self.charge(addr, 2); self.read16_inner(addr) }
        }
    }

    fn read16_inner(&mut self, addr: u32) -> u16 {
        // Caminho rápido direto nas fatias (task 09), sem 2x read8.
        match addr >> 24 {
            0x02 => return read_u16_at(&*self.ewram, (addr as usize) & 0x3_FFFE),
            0x03 => return read_u16_at(&*self.iwram, (addr as usize) & 0x7FFE),
            0x05 => return read_u16_at(&*self.palette, (addr as usize) & 0x3FE),
            0x06 => return read_u16_at(&*self.vram, vram_offset(addr) & !1),
            0x07 => return read_u16_at(&*self.oam, (addr as usize) & 0x3FE),
            0x08..=0x0C => {
                if (0x0800_00C4..=0x0800_00C8).contains(&addr) {
                    if let Some(v) = self.rtc.read_reg(addr) {
                        return v;
                    }
                }
                let o = (addr as usize) & 0x01FF_FFFE;
                return if o + 2 <= self.rom.len() {
                    read_u16_at(&self.rom, o)
                } else {
                    0xFFFF
                };
            }
            _ => {}
        }
        if (0x0D00_0000..0x0E00_0000).contains(&addr)
            && self.save_kind == SaveKind::Eeprom
            && self.is_eeprom_addr(addr)
        {
            return self.eeprom_read.pop_front().unwrap_or(1) as u16;
        }
        if addr >> 24 == 0x0E || addr >> 24 == 0x0F {
            let b = self.read8_inner(addr) as u16;
            return b | (b << 8);
        }
        u16::from_le_bytes([self.read8_inner(addr), self.read8_inner(addr + 1)])
    }

    #[inline]
    pub fn read32(&mut self, addr: u32) -> u32 {
        let addr = addr & !3;
        match addr >> 24 {
            0x02 => { self.account(addr, 6, false); read_u32_at(&*self.ewram, (addr as usize) & 0x3_FFFC) }
            0x03 => { self.account(addr, 1, false); read_u32_at(&*self.iwram, (addr as usize) & 0x7FFC) }
            0x05 => { self.account(addr, 2, false); read_u32_at(&*self.palette, (addr as usize) & 0x3FC) }
            0x06 => { self.account(addr, 2, false); read_u32_at(&*self.vram, vram_offset(addr) & !3) }
            0x07 => { self.account(addr, 2, false); read_u32_at(&*self.oam, (addr as usize) & 0x3FC) }
            0x08..=0x0C if addr != 0x0800_00C4 => {
                let cost = self.rom_cost(addr, 4);
                self.account(addr, cost, true);
                let o = (addr as usize) & 0x01FF_FFFC;
                if o + 4 <= self.rom.len() { read_u32_at(&self.rom, o) } else { 0xFFFF_FFFF }
            }
            _ => { self.charge(addr, 4); self.read32_inner(addr) }
        }
    }

    fn read32_inner(&mut self, addr: u32) -> u32 {
        match addr >> 24 {
            0x02 => return read_u32_at(&*self.ewram, (addr as usize) & 0x3_FFFC),
            0x03 => return read_u32_at(&*self.iwram, (addr as usize) & 0x7FFC),
            0x05 => return read_u32_at(&*self.palette, (addr as usize) & 0x3FC),
            0x06 => return read_u32_at(&*self.vram, vram_offset(addr) & !3),
            0x07 => return read_u32_at(&*self.oam, (addr as usize) & 0x3FC),
            0x08..=0x0D => {
                if addr == 0x0800_00C4 {
                    if let Some(v) = self.rtc.read_reg(addr) {
                        let hi = self.rtc.read_reg(addr + 2).unwrap_or(0);
                        return v as u32 | ((hi as u32) << 16);
                    }
                }
                if self.save_kind == SaveKind::Eeprom && self.is_eeprom_addr(addr) {
                    return self.eeprom_read.pop_front().unwrap_or(1) as u32;
                }
                let o = (addr as usize) & 0x01FF_FFFC;
                if o + 4 <= self.rom.len() {
                    return read_u32_at(&self.rom, o);
                }
                return 0xFFFF_FFFF;
            }
            0x0E | 0x0F => {
                let b = self.read8_inner(addr) as u32;
                return b * 0x0101_0101;
            }
            _ => {}
        }
        u32::from_le_bytes([
            self.read8_inner(addr),
            self.read8_inner(addr + 1),
            self.read8_inner(addr + 2),
            self.read8_inner(addr + 3),
        ])
    }

    fn read_io8(&mut self, off: usize) -> u8 {
        if (0x100..0x110).contains(&off) { self.sync_timers(); }
        match off {
            0x130 => self.key_state as u8,
            0x131 => (self.key_state >> 8) as u8,
            0x060..=0x0A7 => self.sound.read(off, &self.io),
            _ => self.io[off],
        }
    }

    fn is_eeprom_addr(&self, addr: u32) -> bool {
        addr >> 24 == 0x0D && (self.rom.len() <= 0x0100_0000 || addr >= 0x0DFF_FF00)
    }

    fn read_backup(&mut self, off: usize) -> u8 {
        match self.save_kind {
            SaveKind::Flash64 | SaveKind::Flash128 => {
                if self.flash_state == 3 {
                    return match off {
                        0 => 0x62,
                        1 => 0x13,
                        _ => 0xFF,
                    };
                }
                let base = self.flash_bank * 0x1_0000;
                self.save.get(base + off).copied().unwrap_or(0xFF)
            }
            SaveKind::Eeprom => 0xFF,
            SaveKind::Sram => self.save.get(off & 0x7FFF).copied().unwrap_or(0xFF),
        }
    }

    #[inline]
    pub fn write8(&mut self, addr: u32, val: u8) {
        match addr >> 24 {
            0x02 => {
                self.account(addr, 3, false);
                let g = ((addr >> 14) & 0xF) as usize;
                self.ewram_gen[g] = self.ewram_gen[g].wrapping_add(1);
                self.ewram[(addr as usize) & 0x3_FFFF] = val;
            }
            0x03 => {
                self.account(addr, 1, false);
                let g = ((addr >> 11) & 0xF) as usize;
                self.iwram_gen[g] = self.iwram_gen[g].wrapping_add(1);
                self.iwram[(addr as usize) & 0x7FFF] = val;
            }
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C9).contains(&addr) => {
                // Escrita em ROM comum é ignorada (GPIO/EEPROM caem no geral).
                let cost = self.rom_cost(addr, 1);
                self.account(addr, cost, true);
            }
            _ => { self.charge(addr, 1); self.note_write(addr); self.write8_inner(addr, val); }
        }
    }

    fn write8_inner(&mut self, addr: u32, val: u8) {
        match addr >> 24 {
            0x02 => self.ewram[(addr as usize) & 0x3_FFFF] = val,
            0x03 => self.iwram[(addr as usize) & 0x7FFF] = val,
            0x04 => self.write_io8((addr as usize) & 0x3FF, val),
            0x05 => {
                let off = (addr as usize) & 0x3FE;
                self.palette[off] = val;
                self.palette[off + 1] = val;
                self.refresh_palette_entry(off);
            }
            0x06 => {
                let off = vram_offset(addr);
                let mode = self.io16(0x000) & 7;
                let obj_base = if mode >= 3 { 0x1_4000 } else { 0x1_0000 };
                if off < obj_base {
                    let off = off & !1;
                    self.vram[off] = val;
                    self.vram[off + 1] = val;
                }
            }
            0x07 => {}
            0x08..=0x0D => {
                if (0x0800_00C4..=0x0800_00C9).contains(&addr) && addr & 1 == 0 {
                    self.rtc.write_reg(addr, val as u16);
                } else if self.save_kind == SaveKind::Eeprom && self.is_eeprom_addr(addr) {
                    self.eeprom_write_bit(val & 1);
                }
            }
            0x0E | 0x0F => self.write_backup((addr as usize) & 0xFFFF, val),
            _ => {}
        }
    }

    #[inline]
    pub fn write16(&mut self, addr: u32, val: u16) {
        let a = addr & !1;
        match a >> 24 {
            0x02 => {
                self.account(a, 3, false);
                let g = ((addr >> 14) & 0xF) as usize;
                self.ewram_gen[g] = self.ewram_gen[g].wrapping_add(1);
                write_u16_at(&mut *self.ewram, (a as usize) & 0x3_FFFE, val);
            }
            0x03 => {
                self.account(a, 1, false);
                let g = ((addr >> 11) & 0xF) as usize;
                self.iwram_gen[g] = self.iwram_gen[g].wrapping_add(1);
                write_u16_at(&mut *self.iwram, (a as usize) & 0x7FFE, val);
            }
            0x05 => {
                self.account(a, 1, false);
                let off = (a as usize) & 0x3FE;
                write_u16_at(&mut *self.palette, off, val);
                self.refresh_palette_entry(off);
            }
            0x06 => {
                self.account(a, 1, false);
                write_u16_at(&mut *self.vram, vram_offset(a) & !1, val);
            }
            0x07 => {
                self.account(a, 1, false);
                self.obj_list_dirty = true;
                write_u16_at(&mut *self.oam, (a as usize) & 0x3FE, val);
            }
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C8).contains(&a) => {
                let cost = self.rom_cost(a, 2);
                self.account(a, cost, true);
            }
            _ => { self.charge(a, 2); self.note_write(addr); self.write16_inner(addr, val); }
        }
    }

    fn write16_inner(&mut self, addr: u32, val: u16) {
        if addr >> 24 == 0x0E || addr >> 24 == 0x0F {
            // SRAM/Flash: só um byte é escrito, o da posição do endereço
            self.write_backup((addr as usize) & 0xFFFF, (val >> ((addr & 1) * 8)) as u8);
            return;
        }
        let addr = addr & !1;
        if (0x0D00_0000..0x0E00_0000).contains(&addr)
            && self.save_kind == SaveKind::Eeprom
            && self.is_eeprom_addr(addr)
        {
            self.eeprom_write_bit((val & 1) as u8);
            return;
        }
        if (0x0800_00C4..=0x0800_00C8).contains(&addr) {
            self.rtc.write_reg(addr, val);
            return;
        }
        match addr >> 24 {
            0x02 => write_u16_at(&mut *self.ewram, (addr as usize) & 0x3_FFFE, val),
            0x03 => write_u16_at(&mut *self.iwram, (addr as usize) & 0x7FFE, val),
            0x04 => self.write_io16((addr as usize) & 0x3FE, val),
            0x05 => {
                let off = (addr as usize) & 0x3FE;
                self.palette[off..off + 2].copy_from_slice(&val.to_le_bytes());
                self.refresh_palette_entry(off);
            }
            0x06 => {
                let off = vram_offset(addr) & !1;
                self.vram[off..off + 2].copy_from_slice(&val.to_le_bytes());
            }
            0x07 => {
                let off = (addr as usize) & 0x3FE;
                self.oam[off..off + 2].copy_from_slice(&val.to_le_bytes());
            }
            0x0E | 0x0F => self.write_backup((addr as usize) & 0xFFFF, (val >> ((addr & 1) * 8)) as u8),
            _ => {
                self.write8_inner(addr, val as u8);
                self.write8_inner(addr + 1, (val >> 8) as u8);
            }
        }
    }

    #[inline]
    pub fn write32(&mut self, addr: u32, val: u32) {
        // Caminho quente fundido (0.15.0) pra RAM/ROM.
        let a = addr & !3;
        match a >> 24 {
            0x02 => {
                self.account(a, 6, false);
                let g = ((addr >> 14) & 0xF) as usize;
                self.ewram_gen[g] = self.ewram_gen[g].wrapping_add(1);
                write_u32_at(&mut *self.ewram, (a as usize) & 0x3_FFFC, val);
                return;
            }
            0x03 => {
                self.account(a, 1, false);
                let g = ((addr >> 11) & 0xF) as usize;
                self.iwram_gen[g] = self.iwram_gen[g].wrapping_add(1);
                write_u32_at(&mut *self.iwram, (a as usize) & 0x7FFC, val);
                return;
            }
            0x08..=0x0C if a != 0x0800_00C4 => {
                let cost = self.rom_cost(a, 4);
                self.account(a, cost, true);
                return;
            }
            _ => {}
        }
        self.charge(addr & !3, 4);
        self.note_write(addr);
        if addr >> 24 == 0x0E || addr >> 24 == 0x0F {
            self.write_backup((addr as usize) & 0xFFFF, (val >> ((addr & 3) * 8)) as u8);
            return;
        }
        let addr = addr & !3;
        match addr >> 24 {
            0x02 => write_u32_at(&mut *self.ewram, (addr as usize) & 0x3_FFFC, val),
            0x03 => write_u32_at(&mut *self.iwram, (addr as usize) & 0x7FFC, val),
            0x04 => {
                self.write_io16((addr as usize) & 0x3FE, val as u16);
                self.write_io16(((addr as usize) & 0x3FE) + 2, (val >> 16) as u16);
            }
            0x0E | 0x0F => self.write_backup((addr as usize) & 0xFFFF, (val >> ((addr & 3) * 8)) as u8),
            0x05..=0x07 => {
                self.write16_inner(addr, val as u16);
                self.write16_inner(addr + 2, (val >> 16) as u16);
            }
            _ => {
                for (i, b) in val.to_le_bytes().iter().enumerate() {
                    self.write8_inner(addr + i as u32, *b);
                }
            }
        }
    }

    fn write_backup(&mut self, off: usize, val: u8) {
        match self.save_kind {
            SaveKind::Sram => self.save[off & 0x7FFF] = val,
            SaveKind::Eeprom => {}
            SaveKind::Flash64 | SaveKind::Flash128 => match self.flash_state {
                0 => {
                    if off == 0x5555 && val == 0xAA {
                        self.flash_state = 1;
                    }
                }
                1 => self.flash_state = if off == 0x2AAA && val == 0x55 { 2 } else { 0 },
                2 => {
                    self.flash_state = match val {
                        0x90 => 3,
                        0x80 => 4,
                        0xA0 => 5,
                        0xB0 if self.save_kind == SaveKind::Flash128 => 6,
                        _ => 0,
                    };
                }
                3 => {
                    if val == 0xF0 {
                        self.flash_state = 0;
                    } else if off == 0x5555 && val == 0xAA {
                        self.flash_state = 1;
                    }
                }
                4 => self.flash_state = if off == 0x5555 && val == 0xAA { 7 } else { 0 },
                7 => self.flash_state = if off == 0x2AAA && val == 0x55 { 8 } else { 0 },
                8 => {
                    self.flash_state = 0;
                    let base = self.flash_bank * 0x1_0000;
                    if val == 0x10 {
                        for b in &mut self.save[base..base + 0x1_0000] {
                            *b = 0xFF;
                        }
                    } else if val == 0x30 {
                        let sector = base + (off & 0xF000);
                        for b in &mut self.save[sector..sector + 0x1000] {
                            *b = 0xFF;
                        }
                    }
                }
                5 => {
                    let base = self.flash_bank * 0x1_0000;
                    if let Some(slot) = self.save.get_mut(base + off) {
                        *slot &= val;
                    }
                    self.flash_state = 0;
                }
                6 => {
                    if off == 0 {
                        self.flash_bank = (val & 1) as usize;
                    }
                    self.flash_state = 0;
                }
                _ => self.flash_state = 0,
            },
        }
    }

    /// Cópia em bloco pro CpuSet/CpuFastSet (task 49): mesmo resultado
    /// e mesma cobrança de ciclos da sequência read/write, sem passar
    /// pelo match de região a cada elemento. Só regiões sem efeito
    /// colateral: fonte ROM/EWRAM/IWRAM, destino EWRAM/IWRAM/VRAM/
    /// palette/OAM, sem wrap, sem overlap, sem cruzar espelho.
    /// Fora disso retorna false e o chamador faz o laço clássico.
    fn copy_block(&mut self, src: u32, dst: u32, count: u32, width: u32, fixed: bool) -> bool {
        if count == 0 {
            return true;
        }
        let bytes = count as usize * width as usize;
        let src_region = src >> 24;
        let dst_region = dst >> 24;
        // Origem: (offset, limite) dentro da região física.
        let (src_off, src_ok) = match src_region {
            0x02 => ((src as usize) & 0x3_FFFF, ((src as usize) & 0x3_FFFF) + bytes <= 0x4_0000),
            0x03 => ((src as usize) & 0x7FFF, ((src as usize) & 0x7FFF) + bytes <= 0x8000),
            0x08..=0x0C => {
                let off = (src as usize) & 0x01FF_FFFF;
                (off, off + bytes <= self.rom.len()
                    && !(0x0800_00C4..=0x0800_00C9).contains(&src))
            }
            _ => return false,
        };
        if !src_ok && !fixed {
            return false;
        }
        if fixed && src_region >= 0x08 && src_off + width as usize > self.rom.len() {
            return false;
        }
        let (dst_off, dst_ok) = match dst_region {
            0x02 => ((dst as usize) & 0x3_FFFF, ((dst as usize) & 0x3_FFFF) + bytes <= 0x4_0000),
            0x03 => ((dst as usize) & 0x7FFF, ((dst as usize) & 0x7FFF) + bytes <= 0x8000),
            0x05 => ((dst as usize) & 0x3FF, ((dst as usize) & 0x3FF) + bytes <= 0x400),
            0x06 => {
                let raw = (dst as usize) & 0x1_FFFF;
                (vram_offset(dst), raw + bytes <= 0x1_8000)
            }
            0x07 => ((dst as usize) & 0x3FF, ((dst as usize) & 0x3FF) + bytes <= 0x400),
            _ => return false,
        };
        if !dst_ok {
            return false;
        }
        // Overlap na mesma região física: laço clássico (semântica
        // elemento a elemento difere de copy_from_slice).
        if src_region == dst_region && !fixed {
            let (a, b) = (src_off, dst_off);
            if a < b + bytes && b < a + bytes {
                return false;
            }
        }
        // Cobrança idêntica à sequência read/write, simulando
        // last_access/prefetch sem tocar memória.
        let mut total_cost = 0u32;
        let mut s = src;
        let mut d = dst;
        for _ in 0..count {
            let rc = self.access_cost(s, width);
            total_cost += rc;
            self.last_access = s;
            if (0x08..=0x0D).contains(&(s >> 24)) {
                self.clear_prefetch();
            } else if self.prefetch_halfwords > 0 && self.prefetch_on {
                self.prefetch_halfwords =
                    (self.prefetch_halfwords + ((rc + 1) / 2) as u8).min(8);
            }
            let wc = self.access_cost(d, width);
            total_cost += wc;
            self.last_access = d;
            if self.prefetch_halfwords > 0 && self.prefetch_on {
                self.prefetch_halfwords =
                    (self.prefetch_halfwords + ((wc + 1) / 2) as u8).min(8);
            }
            if !fixed {
                s = s.wrapping_add(width);
            }
            d = d.wrapping_add(width);
        }
        self.access_cycles += total_cost;
        if self.profile.enabled {
            self.profile.bus_accesses += count as u64 * 2;
            self.profile.bus_cycles += total_cost as u64;
        }
        // Invalidação de icache/OAM nas sub-regiões tocadas (task 48).
        match dst_region {
            0x02 => {
                for sub in (dst_off >> 14)..=((dst_off + bytes - 1) >> 14) {
                    self.ewram_gen[sub & 0xF] = self.ewram_gen[sub & 0xF].wrapping_add(1);
                }
            }
            0x03 => {
                for sub in (dst_off >> 11)..=((dst_off + bytes - 1) >> 11) {
                    self.iwram_gen[sub & 0xF] = self.iwram_gen[sub & 0xF].wrapping_add(1);
                }
            }
            0x07 => self.obj_list_dirty = true,
            _ => {}
        }
        // Cópia propriamente dita, campo a campo pra satisfazer o borrow.
        macro_rules! do_copy {
            ($src_mem:expr, $dst_mem:expr) => {{
                if fixed {
                    let w = width as usize;
                    let mut pat = [0u8; 4];
                    pat[..w].copy_from_slice(&$src_mem[src_off..src_off + w]);
                    for chunk in $dst_mem[dst_off..dst_off + bytes].chunks_mut(w) {
                        chunk.copy_from_slice(&pat[..chunk.len()]);
                    }
                } else {
                    $dst_mem[dst_off..dst_off + bytes]
                        .copy_from_slice(&$src_mem[src_off..src_off + bytes]);
                }
            }};
        }
        match (src_region, dst_region) {
            (0x02, 0x02) => {
                // sem overlap (checado acima): copy_within resolve
                if fixed {
                    let w = width as usize;
                    let mut pat = [0u8; 4];
                    pat[..w].copy_from_slice(&self.ewram[src_off..src_off + w]);
                    for chunk in self.ewram[dst_off..dst_off + bytes].chunks_mut(w) {
                        chunk.copy_from_slice(&pat[..chunk.len()]);
                    }
                } else {
                    self.ewram.copy_within(src_off..src_off + bytes, dst_off);
                }
            }
            (0x03, 0x03) => {
                if fixed {
                    let w = width as usize;
                    let mut pat = [0u8; 4];
                    pat[..w].copy_from_slice(&self.iwram[src_off..src_off + w]);
                    for chunk in self.iwram[dst_off..dst_off + bytes].chunks_mut(w) {
                        chunk.copy_from_slice(&pat[..chunk.len()]);
                    }
                } else {
                    self.iwram.copy_within(src_off..src_off + bytes, dst_off);
                }
            }
            (0x02, 0x03) => do_copy!(self.ewram, self.iwram),
            (0x02, 0x05) => do_copy!(self.ewram, self.palette),
            (0x02, 0x06) => do_copy!(self.ewram, self.vram),
            (0x02, 0x07) => do_copy!(self.ewram, self.oam),
            (0x03, 0x02) => do_copy!(self.iwram, self.ewram),
            (0x03, 0x05) => do_copy!(self.iwram, self.palette),
            (0x03, 0x06) => do_copy!(self.iwram, self.vram),
            (0x03, 0x07) => do_copy!(self.iwram, self.oam),
            (0x08..=0x0C, 0x02) => do_copy!(self.rom, self.ewram),
            (0x08..=0x0C, 0x03) => do_copy!(self.rom, self.iwram),
            (0x08..=0x0C, 0x05) => do_copy!(self.rom, self.palette),
            (0x08..=0x0C, 0x06) => do_copy!(self.rom, self.vram),
            (0x08..=0x0C, 0x07) => do_copy!(self.rom, self.oam),
            _ => return false,
        }
        if dst_region == 0x05 {
            for off in (dst_off..dst_off + bytes).step_by(2) {
                self.refresh_palette_entry(off);
            }
        }
        true
    }

    fn eeprom_write_bit(&mut self, bit: u8) {
        self.eeprom_bits.push(bit);
        let n = self.eeprom_bits.len();
        if n < 2 {
            return;
        }
        let cmd = (self.eeprom_bits[0] << 1) | self.eeprom_bits[1];
        // O tamanho do DMA já distingue comandos curtos e longos.
        // Nunca consumir os 9 primeiros bits de um comando de 17 bits.
        let width = if self.save.len() == 512 { 6 } else { 14 };
        self.finish_eeprom(cmd, n, width);
    }

    fn finish_eeprom(&mut self, cmd: u8, n: usize, width: usize) {
        let expected = match cmd {
            2 => width + 67,
            3 => width + 3,
            _ => { self.eeprom_bits.clear(); return; }
        };
        if n < expected { return; }
        if n == expected && self.eeprom_bits[n - 1] == 0 {
            let addr = self.eeprom_bits[2..2 + width].iter()
                .fold(0usize, |a, &bit| (a << 1) | bit as usize);
            let base = (addr * 8) % self.save.len();
            let block = &mut self.save[base..base + 8];
            self.eeprom_read.clear();
            if cmd == 3 {
                self.eeprom_read.extend([0; 4]);
                for &byte in block.iter() {
                    self.eeprom_read.extend((0..8).rev().map(|i| (byte >> i) & 1));
                }
            } else {
                for (byte,bits) in block.iter_mut().zip(self.eeprom_bits[2 + width..].chunks_exact(8)) {
                    *byte = bits.iter().fold(0, |v, &bit| (v << 1) | bit);
                }
            }
        }
        self.eeprom_bits.clear();
    }
}

/// Leitura direta de região fixa com máscara (task 49): o offset já
/// vem mascarado pro tamanho da região, então dispensa bounds check e
/// montagem byte a byte. `off + largura <= len` é garantido pela
/// máscara de cada região (EWRAM 256K, IWRAM 32K, palette/OAM 1K,
/// VRAM via vram_offset alinhado).
#[inline]
fn read_u16_at(mem: &[u8], off: usize) -> u16 {
    debug_assert!(off + 2 <= mem.len());
    unsafe { (mem.as_ptr().add(off) as *const u16).read_unaligned() }.to_le()
}

#[inline]
fn read_u32_at(mem: &[u8], off: usize) -> u32 {
    debug_assert!(off + 4 <= mem.len());
    unsafe { (mem.as_ptr().add(off) as *const u32).read_unaligned() }.to_le()
}

#[inline]
fn write_u16_at(mem: &mut [u8], off: usize, val: u16) {
    debug_assert!(off + 2 <= mem.len());
    unsafe { (mem.as_mut_ptr().add(off) as *mut u16).write_unaligned(val.to_le()) }
}

#[inline]
fn write_u32_at(mem: &mut [u8], off: usize, val: u32) {
    debug_assert!(off + 4 <= mem.len());
    unsafe { (mem.as_mut_ptr().add(off) as *mut u32).write_unaligned(val.to_le()) }
}

fn vram_offset(addr: u32) -> usize {
    let off = (addr as usize) & 0x1_FFFF;
    if off >= 0x1_8000 {
        off - 0x8000
    } else {
        off
    }
}

impl Bus {
    fn write_io8(&mut self, off: usize, val: u8) {
        if (0x100..0x110).contains(&off) { self.sync_timers(); }
        if off == 0x301 {
            // HALTCNT: bit7=0 halt, bit7=1 stop
            self.halted = true;
            return;
        }
        let cur = self.io16(off & !1);
        let v = if off & 1 == 0 {
            (cur & 0xFF00) | val as u16
        } else {
            (cur & 0x00FF) | ((val as u16) << 8)
        };
        self.write_io16(off & !1, v);
    }

    fn write_io16(&mut self, off: usize, val: u16) {
        match off {
            // DISPSTAT: só bits de IRQ enable + VCOUNT compare são graváveis
            0x004 => {
                let cur = self.io16(off);
                self.set_io16(off, (cur & 0x0007) | (val & 0xFFF8));
            }
            0x006 => {} // VCOUNT read-only
            // Referências afim: escrita recarrega o registrador interno
            0x028 | 0x02A => {
                self.set_io16(off, val);
                self.bg_ref[0][0] = sign_extend28(self.io16(0x028) as i32 | ((self.io16(0x02A) as i32) << 16));
            }
            0x02C | 0x02E => {
                self.set_io16(off, val);
                self.bg_ref[0][1] = sign_extend28(self.io16(0x02C) as i32 | ((self.io16(0x02E) as i32) << 16));
            }
            0x038 | 0x03A => {
                self.set_io16(off, val);
                self.bg_ref[1][0] = sign_extend28(self.io16(0x038) as i32 | ((self.io16(0x03A) as i32) << 16));
            }
            0x03C | 0x03E => {
                self.set_io16(off, val);
                self.bg_ref[1][1] = sign_extend28(self.io16(0x03C) as i32 | ((self.io16(0x03E) as i32) << 16));
            }
            // Som PSG + controle
            0x060..=0x0A7 => {
                self.set_io16(off, val);
                self.sound.write(off, val, &mut self.fifo);
            }
            // DMA
            0x0B0..=0x0DE => {
                let ch = (off - 0x0B0) / 12;
                let reg = (off - 0x0B0) % 12;
                self.set_io16(off, val);
                match reg {
                    0 => self.dma[ch].src = (self.dma[ch].src & 0xFFFF_0000) | val as u32,
                    2 => self.dma[ch].src = (self.dma[ch].src & 0xFFFF) | ((val as u32) << 16),
                    4 => self.dma[ch].dst = (self.dma[ch].dst & 0xFFFF_0000) | val as u32,
                    6 => self.dma[ch].dst = (self.dma[ch].dst & 0xFFFF) | ((val as u32) << 16),
                    8 => self.dma[ch].count = val,
                    10 => {
                        let was_enabled = self.dma[ch].control & 0x8000 != 0;
                        self.dma[ch].control = val;
                        if val & 0x8000 != 0 && !was_enabled {
                            self.dma[ch].internal_src = self.dma[ch].src;
                            self.dma[ch].internal_dst = self.dma[ch].dst;
                            self.dma[ch].internal_count = if self.dma[ch].count == 0 {
                                if ch == 3 { 0x1_0000 } else { 0x4000 }
                            } else {
                                self.dma[ch].count as u32
                            };
                            let timing = (val >> 12) & 3;
                            if timing == 0 {
                                self.run_dma(ch);
                            }
                        }
                    }
                    _ => {}
                }
            }
            // Timers
            0x100..=0x10E => {
                self.sync_timers();
                let t = (off - 0x100) / 4;
                let reg = (off - 0x100) % 4;
                if reg == 0 {
                    self.timers[t].reload = val;
                    self.set_io16(off, val);
                } else {
                    let was = self.timers[t].control;
                    self.timers[t].control = val;
                    self.set_io16(off, val);
                    if val & 0x80 != 0 && was & 0x80 == 0 {
                        self.timers[t].counter = self.timers[t].reload;
                        self.timers[t].prescale_acc = 0;
                    }
                }
                self.schedule_timers();
            }
            0x130 | 0x132 => {} // KEYINPUT/KEYCNT: KEYCNT é gravável abaixo
            0x200 | 0x208 => {
                // IE / IME
                self.set_io16(off, val);
                self.refresh_irq_pending();
            }
            0x202 => {
                // IF: escrita limpa bits
                let cur = self.io16(off);
                self.set_io16(off, cur & !val);
                self.refresh_irq_pending();
            }
            0x204 => {
                // WAITCNT: decodifica uma vez (task 46)
                self.set_io16(off, val);
                self.refresh_waitcnt();
            }
            0x301 => {
                // HALTCNT (byte alto de 0x300)
                self.set_io16(0x300, (self.io16(0x300) & 0xFF) | (val & 0xFF00));
                if val & 0x8000 == 0 {
                    self.halted = true;
                }
            }
            0x300 => {
                // POSTFLG + HALTCNT juntos numa escrita de 16 bits
                self.set_io16(off, val);
                if val & 0x8000 == 0 && val & 0xFF00 != 0 {
                    // escrita típica de HALT: 0x0000 no byte alto via STRH em 0x301;
                    // aqui só halta se o byte alto veio zerado explicitamente
                }
            }
            _ => self.set_io16(off, val),
        }
        // KEYCNT gravável
        if off == 0x132 {
            self.set_io16(off, val);
        }
    }

    fn dma_timing_trigger(&mut self, timing: u16) {
        for ch in 0..4 {
            let c = self.dma[ch].control;
            if c & 0x8000 != 0 && (c >> 12) & 3 == timing {
                if timing == 3 && ch < 3 {
                    // DMA1/2 timing especial = FIFO; tratado no timer.
                    // DMA0 especial não existe; DMA3 especial = vídeo (ignorado)
                    continue;
                }
                self.run_dma(ch);
            }
        }
    }

    fn run_dma(&mut self, ch: usize) {
        let stamp = self.profile.begin();
        let cycles_before = self.access_cycles;
        let control = self.dma[ch].control;
        let dst_adj = (control >> 5) & 3;
        let src_adj = (control >> 7) & 3;
        let repeat = control & 0x0200 != 0;
        let word = control & 0x0400 != 0;
        let timing = (control >> 12) & 3;
        let irq = control & 0x4000 != 0;
        let is_fifo = timing == 3 && (ch == 1 || ch == 2);
        let count = if is_fifo {
            4
        } else {
            self.dma[ch].internal_count
        };
        let step = if word || is_fifo { 4i32 } else { 2i32 };
        let src_step = match src_adj {
            0 => step,
            1 => -step,
            _ => 0,
        };
        let dst_step = if is_fifo {
            0
        } else {
            match dst_adj {
                0 | 3 => step,
                1 => -step,
                _ => 0,
            }
        };
        let mut src = self.dma[ch].internal_src;
        let mut dst = self.dma[ch].internal_dst;
        // DMA3 transfere um bit por halfword. Só altere a capacidade
        // após receber um comando válido, preservando saves antigos com padding.
        let eeprom_dma = ch == 3 && !word && self.save_kind == SaveKind::Eeprom
            && self.is_eeprom_addr(dst) && matches!(count, 9 | 17 | 73 | 81);
        if eeprom_dma { self.eeprom_bits.clear(); }
        for _ in 0..count {
            if word || is_fifo {
                let v = self.read32(src);
                self.write32(dst, v);
            } else {
                let v = self.read16(src);
                if eeprom_dma {
                    self.eeprom_bits.push((v & 1) as u8);
                } else {
                    self.write16(dst, v);
                }
            }
            src = src.wrapping_add(src_step as u32);
            dst = dst.wrapping_add(dst_step as u32);
        }
        if eeprom_dma {
            let n = count as usize;
            let cmd = self.eeprom_bits[0] * 2 + self.eeprom_bits[1];
            let width = if matches!(count, 9 | 73) { 6 } else { 14 };
            if self.eeprom_bits[n - 1] == 0 && matches!((cmd,count), (2,73|81) | (3,9|17)) {
                if width == 14 {
                    self.save.resize(8192, 0xff);
                } else if self.save[512..].iter().all(|&byte| byte == 0xff) {
                    self.save.truncate(512);
                }
                self.finish_eeprom(cmd, n, width);
            } else {
                self.eeprom_bits.clear();
            }
        }
        self.dma[ch].internal_src = src;
        self.dma[ch].internal_dst = if dst_adj == 3 && !is_fifo {
            self.dma[ch].dst
        } else {
            dst
        };
        if irq {
            self.request_irq(0x0100 << ch);
        }
        if !repeat || timing == 0 {
            self.dma[ch].control &= !0x8000;
            let off = 0x0B0 + ch * 12 + 10;
            let cur = self.io16(off);
            self.set_io16(off, cur & !0x8000);
        } else if !is_fifo {
            self.dma[ch].internal_count = if self.dma[ch].count == 0 {
                if ch == 3 { 0x1_0000 } else { 0x4000 }
            } else {
                self.dma[ch].count as u32
            };
        }
        // Contenção: a CPU espera o DMA terminar (task 18). O custo sai
        // dos acessos reais + 2 ciclos de setup por transferência.
        let spent = self.access_cycles - cycles_before;
        self.access_cycles = cycles_before;
        self.dma_cycles += spent + 2;
        self.profile.end(stamp, crate::DMA);
        self.clear_prefetch(); // DMA ocupa o barramento (task 38)
    }

    fn schedule_timers(&mut self) {
        self.timer_deadline = u32::MAX;
        for (i,t) in self.timers.iter().enumerate() {
            if t.control & 0x80 == 0 || (i != 0 && t.control & 4 != 0) { continue; }
            let shift = [0,6,8,10][(t.control & 3) as usize];
            let until = ((65536 - t.counter as u32) << shift)
                .saturating_sub(t.prescale_acc).max(1);
            self.timer_deadline = self.timer_deadline.min(until);
        }
    }

    /// Quantos ciclos dá pra pular num loop de espera sem mudar o
    /// estado observável (task 45): teto de 128 ciclos e nunca além
    /// do próximo overflow de timer — IRQ/DMA de FIFO continuam
    /// disparando no ciclo certo; VBlank/HBlank são processados pelo
    /// run_frame ao fim do passo, com atraso máximo do teto.
    #[inline]
    fn idle_skip(&self) -> u32 {
        if self.timer_deadline == u32::MAX {
            128
        } else {
            self.timer_deadline
                .saturating_sub(self.timer_pending)
                .clamp(1, 128)
        }
    }

    #[inline]
    fn advance_timers(&mut self, cycles: u32) {
        if self.timer_deadline == u32::MAX { return; }
        self.timer_pending += cycles;
        if self.timer_pending >= self.timer_deadline { self.sync_timers(); }
    }

    // Sem consultar o relógio do host a cada instrução. O overflow continua
    // visível após a mesma instrução, antes da próxima verificação de IRQ.
    fn sync_timers(&mut self) {
        let pending = std::mem::take(&mut self.timer_pending);
        if pending == 0 { return; }
        let stamp = self.profile.begin();
        self.step_timers(pending);
        self.schedule_timers();
        self.profile.end(stamp, crate::TIMERS);
    }

    fn step_timers(&mut self, cycles: u32) {
        // Caminho rápido: nenhum timer ligado (task 09).
        if self.timers.iter().all(|t| t.control & 0x80 == 0) {
            return;
        }
        let mut overflowed = [0u32; 4];
        for t in 0..4 {
            let control = self.timers[t].control;
            if control & 0x80 == 0 {
                continue;
            }
            let cascade = control & 0x04 != 0 && t > 0;
            let ticks = if cascade {
                overflowed[t - 1]
            } else {
                let shift = [0u32, 6, 8, 10][(control & 3) as usize];
                self.timers[t].prescale_acc += cycles;
                let ticks = self.timers[t].prescale_acc >> shift;
                self.timers[t].prescale_acc &= (1u32 << shift) - 1;
                ticks
            };
            if ticks == 0 {
                continue;
            }
            let mut counter = self.timers[t].counter as u32 + ticks;
            let mut overflows = 0u32;
            if counter >= 65536 {
                let reload = self.timers[t].reload as u32;
                let period = 65536 - reload;
                let extra = counter - 65536;
                overflows = 1 + extra / period;
                counter = reload + extra % period;
            }
            self.timers[t].counter = counter as u16;
            let off = 0x100 + t * 4;
            self.set_io16(off, self.timers[t].counter);
            if overflows > 0 {
                overflowed[t] = overflows;
                if control & 0x40 != 0 {
                    self.request_irq(0x0008 << t);
                }
                // DirectSound: timer 0/1 alimenta FIFO A/B conforme SOUNDCNT_H
                let sndcnt_h = self.io16(0x082);
                for fifo_idx in 0..2 {
                    let timer_sel = if fifo_idx == 0 {
                        (sndcnt_h >> 10) & 1
                    } else {
                        (sndcnt_h >> 14) & 1
                    };
                    if timer_sel as usize == t {
                        for _ in 0..overflows {
                            self.sound.ds_current[fifo_idx] =
                                self.fifo[fifo_idx].pop_front().unwrap_or(0);
                        }
                        if self.fifo[fifo_idx].len() <= 16 {
                            let ch = fifo_idx + 1;
                            let c = self.dma[ch].control;
                            if c & 0x8000 != 0 && (c >> 12) & 3 == 3 {
                                self.run_dma(ch);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn sign_extend28(v: i32) -> i32 {
    (v << 4) >> 4
}

// ============================== CPU ARM7TDMI ==============================

const MODE_USR: u32 = 0x10;
const MODE_FIQ: u32 = 0x11;
const MODE_IRQ: u32 = 0x12;
const MODE_SVC: u32 = 0x13;
const MODE_ABT: u32 = 0x17;
const MODE_UND: u32 = 0x1B;
const MODE_SYS: u32 = 0x1F;

pub struct Cpu {
    regs: [u32; 16],
    cpsr: u32,
    // bancos: [fiq r8-r14, irq r13-14, svc, abt, und] + spsr por modo
    pub undef_count: u64,
    pub last_undef_pc: u32,
    pub last_undef_op: u32,
    pub trace: VecDeque<(u32, u32)>,
    pub undef_trace: Vec<(u32, u32)>,
    pub undef_regs: [u32; 16],
    pub prev_pc: u32,
    pub prev_op: u32,
    pub branches: VecDeque<(u32, u32, u32)>,
    pub trace_enabled: bool,
    pub undef_branches: Vec<(u32, u32, u32)>,
    pub last_swi_num: u32,
    pub last_swi_pc: u32,
    pub swi_count: u64,
    banked: [[u32; 7]; 6], // índice por modo: 0 usr/sys,1 fiq,2 irq,3 svc,4 abt,5 und (r8..r14)
    spsr: [u32; 6],
}

fn mode_index(mode: u32) -> usize {
    match mode {
        MODE_FIQ => 1,
        MODE_IRQ => 2,
        MODE_SVC => 3,
        MODE_ABT => 4,
        MODE_UND => 5,
        _ => 0,
    }
}

impl Cpu {
    fn new() -> Self {
        let mut cpu = Self {
            regs: [0; 16],
            cpsr: MODE_SVC | 0xC0, // IRQ+FIQ desabilitados no boot
            undef_count: 0,
            last_undef_pc: 0,
            last_undef_op: 0,
            trace: VecDeque::new(),
            undef_trace: Vec::new(),
            undef_regs: [0; 16],
            prev_pc: 0,
            prev_op: 0,
            branches: VecDeque::new(),
            trace_enabled: false,
            undef_branches: Vec::new(),
            last_swi_num: 0xFFFF,
            last_swi_pc: 0,
            swi_count: 0,
            banked: [[0; 7]; 6],
            spsr: [0; 6],
        };
        cpu.regs[13] = 0x0300_7F00; // SP usr/sys (modo inicial)
        cpu.banked[2][5] = 0x0300_7FA0; // SP irq (r13)
        cpu.banked[0][5] = 0x0300_7F00; // SP usr/sys
        cpu.banked[3][5] = 0x0300_7FE0; // SP svc (igual ao core Kotlin/BIOS)
        cpu.regs[15] = 0x0800_0000; // pula direto pro cartucho (skip BIOS logo)
        cpu.cpsr = MODE_SYS;
        cpu
    }

    fn mode(&self) -> u32 {
        self.cpsr & 0x1F
    }
    fn thumb(&self) -> bool {
        self.cpsr & 0x20 != 0
    }
    fn flag(&self, bit: u32) -> bool {
        self.cpsr & (1 << bit) != 0
    }
    #[inline]
    fn set_flag(&mut self, bit: u32, v: bool) {
        if v {
            self.cpsr |= 1 << bit;
        } else {
            self.cpsr &= !(1 << bit);
        }
    }
    #[inline]
    fn set_nz(&mut self, r: u32) {
        self.cpsr = (self.cpsr & 0x3FFF_FFFF)
            | (r & 0x8000_0000)
            | if r == 0 { 0x4000_0000 } else { 0 };
    }

    fn switch_mode(&mut self, new_mode: u32) {
        let old = mode_index(self.mode());
        let new = mode_index(new_mode);
        if old != new {
            // salva: FIQ tem r8-r14 próprios; demais modos compartilham
            // r8-r12 com o usuário e têm só r13-r14 próprios
            if old == 1 {
                for i in 0..7 {
                    self.banked[1][i] = self.regs[8 + i];
                }
            } else {
                for i in 0..5 {
                    self.banked[0][i] = self.regs[8 + i];
                }
                self.banked[old][5] = self.regs[13];
                self.banked[old][6] = self.regs[14];
            }
            if new == 1 {
                for i in 0..7 {
                    self.regs[8 + i] = self.banked[1][i];
                }
            } else {
                for i in 0..5 {
                    self.regs[8 + i] = self.banked[0][i];
                }
                self.regs[13] = self.banked[new][5];
                self.regs[14] = self.banked[new][6];
            }
        }
        self.cpsr = (self.cpsr & !0x1F) | new_mode;
    }

    fn undefined(&mut self, pc: u32, op: u32) {
        self.undef_count += 1;
        self.last_undef_pc = pc;
        self.last_undef_op = op;
        self.undef_trace = self.trace.iter().copied().collect();
        self.undef_regs = self.regs;
        self.undef_branches = self.branches.iter().copied().collect();
        let ret = pc.wrapping_add(if self.thumb() { 2 } else { 4 });
        self.enter_exception(MODE_UND, 0x04, ret);
    }

    fn enter_exception(&mut self, mode: u32, vector: u32, return_addr: u32) {
        let old_cpsr = self.cpsr;
        self.switch_mode(mode);
        self.spsr[mode_index(mode)] = old_cpsr;
        self.regs[14] = return_addr;
        self.set_flag(7, true); // desabilita IRQ
        self.set_flag(5, false); // ARM state
        self.regs[15] = vector;
    }

    fn check_irq(&mut self, bus: &Bus) -> bool {
        if self.cpsr & 0x80 == 0 && bus.irq_pending() {
            // O retorno SUBS PC, LR, #4 retoma o PC pendente também em Thumb.
            let ret = self.regs[15].wrapping_add(4);
            self.enter_exception(MODE_IRQ, 0x18, ret);
            true
        } else {
            false
        }
    }

    #[inline]
    fn condition(&self, cond: u32) -> bool {
        let f = self.cpsr;
        let (n, z, c, v) = (f & 0x8000_0000 != 0, f & 0x4000_0000 != 0,
                            f & 0x2000_0000 != 0, f & 0x1000_0000 != 0);
        match cond {
            0x0 => z,
            0x1 => !z,
            0x2 => c,
            0x3 => !c,
            0x4 => n,
            0x5 => !n,
            0x6 => v,
            0x7 => !v,
            0x8 => c && !z,
            0x9 => !c || z,
            0xA => n == v,
            0xB => n != v,
            0xC => !z && n == v,
            0xD => z || n != v,
            0xE => true,
            _ => false,
        }
    }

    #[inline]
    fn reg(&self, r: usize, pc: u32) -> u32 {
        if r == 15 {
            pc.wrapping_add(8)
        } else {
            self.regs[r]
        }
    }

    fn set_reg(&mut self, r: usize, v: u32) {
        self.regs[r] = v;
        if r == 15 {
            // branch: alinha conforme estado
            if self.thumb() {
                self.regs[15] &= !1;
            } else {
                self.regs[15] &= !3;
            }
        }
    }

    #[inline]
    fn step(&mut self, bus: &mut Bus) -> u32 {
        bus.access_cycles = 0;
        let base = self.step_inner(bus);
        // O custo base já inclui 1 ciclo de acesso típico; somamos só o
        // excedente dos waitstates + o tempo em que o DMA ocupou o
        // barramento. Instrução em IWRAM sem acesso externo: base puro.
        let extra = bus.access_cycles.saturating_sub(1);
        let dma = std::mem::take(&mut bus.dma_cycles);
        let total = base + extra + dma;
        // Timers avançam por instrução (leitura de registrador no meio
        // do bloco de execução precisa do contador atual); o sync só
        // acontece no deadline, como antes.
        bus.advance_timers(total);
        if bus.profile.enabled {
            bus.profile.total_cycles += total as u64;
            bus.profile.instructions += 1;
        }
        total
    }

    fn step_inner(&mut self, bus: &mut Bus) -> u32 {
        bus.current_pc = self.regs[15];
        if bus.halted {
            if bus.irq_pending() || (bus.io16(0x200) & bus.io16(0x202)) != 0 {
                bus.halted = false;
            } else {
                // HALT: nada muda até IRQ/timer — pula em blocos (task 45)
                return bus.idle_skip();
            }
        }
        if self.cpsr & 0x80 == 0 && bus.irq_pending() {
            if self.trace_enabled && self.prev_pc != 0 {
                self.branches.push_back((self.prev_pc, 0x18, self.prev_op));
                if self.branches.len() > 128 {
                    self.branches.pop_front();
                }
                self.prev_pc = 0x18;
                self.prev_op = 0xEA00_0042;
            }
            if bus.profile.enabled {
                bus.profile.irq_entries += 1;
            }
            self.check_irq(bus);
            return 3;
        }
        if self.thumb() {
            self.step_thumb(bus)
        } else {
            self.step_arm(bus)
        }
    }

    // Usa a instrução já buscada: uma segunda leitura alteraria WAITCNT e prefetch.
    fn record_op(&mut self, pc_now: u32, op_now: u32) {
        if self.prev_pc != 0 && pc_now != self.prev_pc.wrapping_add(2)
            && pc_now != self.prev_pc.wrapping_add(4)
        {
            self.branches.push_back((self.prev_pc, pc_now, self.prev_op));
            if self.branches.len() > 128 {
                self.branches.pop_front();
            }
        }
        self.prev_pc = pc_now;
        self.prev_op = op_now;
        self.trace.push_back((pc_now, op_now));
        if self.trace.len() > 256 {
            self.trace.pop_front();
        }
    }

    // shift com carry: retorna (valor, carry)
    fn shift(&self, val: u32, kind: u32, amount: u32, immediate: bool) -> (u32, bool) {
        let old_c = self.flag(29);
        match kind {
            0 => {
                // LSL
                if amount == 0 {
                    (val, old_c)
                } else if amount < 32 {
                    (val << amount, (val >> (32 - amount)) & 1 != 0)
                } else if amount == 32 {
                    (0, val & 1 != 0)
                } else {
                    (0, false)
                }
            }
            1 => {
                // LSR (imediato 0 = 32)
                let amount = if immediate && amount == 0 { 32 } else { amount };
                if amount == 0 {
                    (val, old_c)
                } else if amount < 32 {
                    (val >> amount, (val >> (amount - 1)) & 1 != 0)
                } else if amount == 32 {
                    (0, val & 0x8000_0000 != 0)
                } else {
                    (0, false)
                }
            }
            2 => {
                // ASR (imediato 0 = 32)
                let amount = if immediate && amount == 0 { 32 } else { amount };
                if amount == 0 {
                    (val, old_c)
                } else if amount < 32 {
                    (
                        ((val as i32) >> amount) as u32,
                        (val >> (amount - 1)) & 1 != 0,
                    )
                } else {
                    let sign = val & 0x8000_0000 != 0;
                    (if sign { 0xFFFF_FFFF } else { 0 }, sign)
                }
            }
            _ => {
                // ROR / RRX
                if immediate && amount == 0 {
                    (((old_c as u32) << 31) | (val >> 1), val & 1 != 0)
                } else if amount == 0 {
                    (val, old_c)
                } else {
                    let amount = amount % 32;
                    if amount == 0 {
                        (val, val & 0x8000_0000 != 0)
                    } else {
                        let r = val.rotate_right(amount);
                        (r, r & 0x8000_0000 != 0)
                    }
                }
            }
        }
    }
}

impl Cpu {
    fn step_arm(&mut self, bus: &mut Bus) -> u32 {
        let pc = self.regs[15];
        if pc == 0x13C {
            // retorno do trampolim de IRQ: próximo valor "visto" da BIOS
            bus.last_bios_word = 0xE55E_C002;
        } else if (0x128..0x4000).contains(&pc) {
            bus.last_bios_word = 0xE25E_F004;
        }
        let (op, kind) = bus.fetch32_decoded(pc);
        if self.trace_enabled { self.record_op(pc, op); }
        self.regs[15] = pc.wrapping_add(4);
        let cond = (kind >> 3) as u32;
        if cond == 0xF {
            // BLX imediato (ARMv5) — não existe no ARM7TDMI; trata como undefined
            self.undefined(pc, op);
            return 3;
        }
        if cond != 0xE && !self.condition(cond) {
            return 1;
        }
        // Só os grupos 000 e 001 podem conter BX, PSR e multiplicação.
        let group = (kind & 7) as u32;
        if group <= 1 {
            // BX / BLX registrador
            if op & 0x0FFF_FFF0 == 0x012F_FF10 || op & 0x0FFF_FFF0 == 0x012F_FF30 {
                let rm = (op & 0xF) as usize;
                let target = self.reg(rm, pc);
                if op & 0x0FFF_FFF0 == 0x012F_FF30 {
                    self.regs[14] = pc.wrapping_add(4);
                }
                self.set_flag(5, target & 1 != 0);
                self.regs[15] = target & !1;
                if !self.thumb() {
                    self.regs[15] &= !3;
                }
                return 3;
            }
            // MRS / MSR
            if op & 0x0FBF_0FFF == 0x010F_0000 {
                let rd = ((op >> 12) & 0xF) as usize;
                let v = if op & (1 << 22) != 0 {
                    self.spsr[mode_index(self.mode())]
                } else {
                    self.cpsr
                };
                self.set_reg(rd, v);
                return 1;
            }
            if op & 0x0FB0_FFF0 == 0x0120_F000 {
                // MSR registrador
                let rm = (op & 0xF) as usize;
                let v = self.reg(rm, pc);
                self.write_psr(op, v);
                return 1;
            }
            if op & 0x0FB0_F000 == 0x0320_F000 {
                // MSR imediato
                let imm = (op & 0xFF).rotate_right(((op >> 8) & 0xF) * 2);
                self.write_psr(op, imm);
                return 1;
            }
            // Multiply / multiply long / swap / halfword transfer: bits 27-25=000 e bits 7,4 = 1
            if op & 0x0E00_0090 == 0x0000_0090 {
                return self.exec_arm_special(bus, op, pc);
            }
        }
        match group {
            0 | 1 => self.exec_arm_data_processing(bus, op, pc),
            2 | 3 => {
                if op & 0x0200_0010 == 0x0200_0010 {
                    // undefined
                    self.undefined(pc, op);
                    3
                } else {
                    self.exec_arm_single_transfer(bus, op, pc)
                }
            }
            4 => self.exec_arm_block_transfer(bus, op, pc),
            5 => {
                // B / BL. B pra si mesmo é loop de espera: registradores
                // e flags não mudam, só IRQ/timer tiram daqui (task 45).
                if op & 0x0FFF_FFFF == 0x0AFF_FFFE {
                    self.regs[15] = pc;
                    return bus.idle_skip();
                }
                let offset = ((op & 0x00FF_FFFF) as i32) << 8 >> 6;
                if op & (1 << 24) != 0 {
                    self.regs[14] = pc.wrapping_add(4);
                }
                self.regs[15] = (pc as i32).wrapping_add(8).wrapping_add(offset) as u32;
                3
            }
            6 => {
                // coprocessador: undefined no GBA
                self.undefined(pc, op);
                3
            }
            _ => {
                // SWI
                let num = (op >> 16) & 0xFF;
                self.handle_swi(bus, num, pc);
                3
            }
        }
    }

    fn write_psr(&mut self, op: u32, v: u32) {
        let fields = (op >> 16) & 0xF;
        let mut mask = 0u32;
        if fields & 1 != 0 { mask |= 0x0000_00FF; }
        if fields & 2 != 0 { mask |= 0x0000_FF00; }
        if fields & 4 != 0 { mask |= 0x00FF_0000; }
        if fields & 8 != 0 { mask |= 0xFF00_0000; }
        if op & (1 << 22) != 0 {
            let idx = mode_index(self.mode());
            if idx != 0 {
                self.spsr[idx] = (self.spsr[idx] & !mask) | (v & mask);
            }
        } else {
            let privileged = self.mode() != MODE_USR;
            let mut mask = mask;
            if !privileged {
                mask &= 0xFF00_0000; // usuário só flags
            }
            let new_cpsr = (self.cpsr & !mask) | (v & mask);
            let new_mode = new_cpsr & 0x1F;
            if privileged && new_mode != self.mode() {
                self.switch_mode(new_mode);
                self.cpsr = (self.cpsr & !mask) | (v & mask);
            } else {
                self.cpsr = new_cpsr;
            }
        }
    }

    fn operand2(&self, op: u32, pc: u32) -> (u32, bool) {
        if op & (1 << 25) != 0 {
            let imm = op & 0xFF;
            let rot = ((op >> 8) & 0xF) * 2;
            let v = imm.rotate_right(rot);
            let carry = if rot == 0 {
                self.flag(29)
            } else {
                v & 0x8000_0000 != 0
            };
            (v, carry)
        } else {
            let rm = (op & 0xF) as usize;
            let kind = (op >> 5) & 3;
            if op & (1 << 4) != 0 {
                let val = if rm == 15 { pc.wrapping_add(12) } else { self.regs[rm] };
                let rs = ((op >> 8) & 0xF) as usize;
                let amount = self.reg(rs, pc) & 0xFF;
                self.shift(val, kind, amount, false)
            } else {
                let val = self.reg(rm, pc);
                let amount = (op >> 7) & 0x1F;
                self.shift(val, kind, amount, true)
            }
        }
    }

    fn exec_arm_data_processing(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
        let opcode = (op >> 21) & 0xF;
        let set_flags = op & (1 << 20) != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let a = if rn == 15 && op & (1 << 25) == 0 && op & (1 << 4) != 0 {
            pc.wrapping_add(12)
        } else {
            self.reg(rn, pc)
        };
        let (b, shifter_carry) = self.operand2(op, pc);
        let old_c = self.flag(29) as u32;
        let result;
        let mut carry = shifter_carry;
        let mut overflow = self.flag(28);
        let mut write = true;
        match opcode {
            0x0 => result = a & b,                       // AND
            0x1 => result = a ^ b,                       // EOR
            0x2 => {                                     // SUB
                let (r, c, v) = sub_with_flags(a, b);
                result = r; carry = c; overflow = v;
            }
            0x3 => {                                     // RSB
                let (r, c, v) = sub_with_flags(b, a);
                result = r; carry = c; overflow = v;
            }
            0x4 => {                                     // ADD
                let (r, c, v) = add_with_flags(a, b, 0);
                result = r; carry = c; overflow = v;
            }
            0x5 => {                                     // ADC
                let (r, c, v) = add_with_flags(a, b, old_c);
                result = r; carry = c; overflow = v;
            }
            0x6 => {                                     // SBC
                let (r, c, v) = sub_with_flags(a, b.wrapping_add(1 - old_c));
                result = r; carry = c; overflow = v;
            }
            0x7 => {                                     // RSC
                let (r, c, v) = sub_with_flags(b, a.wrapping_add(1 - old_c));
                result = r; carry = c; overflow = v;
            }
            0x8 => { result = a & b; write = false; }    // TST
            0x9 => { result = a ^ b; write = false; }    // TEQ
            0xA => {                                     // CMP
                let (r, c, v) = sub_with_flags(a, b);
                result = r; carry = c; overflow = v; write = false;
            }
            0xB => {                                     // CMN
                let (r, c, v) = add_with_flags(a, b, 0);
                result = r; carry = c; overflow = v; write = false;
            }
            0xC => result = a | b,                       // ORR
            0xD => result = b,                           // MOV
            0xE => result = a & !b,                      // BIC
            _ => result = !b,                            // MVN
        }
        let _ = bus;
        if set_flags {
            if rd == 15 {
                // MOVS PC, LR / CMP PC,...: restaura CPSR do SPSR
                let idx = mode_index(self.mode());
                if idx != 0 {
                    let spsr = self.spsr[idx];
                    self.switch_mode(spsr & 0x1F);
                    self.cpsr = spsr;
                }
            } else {
                self.set_nz(result);
                self.set_flag(29, carry);
                if matches!(opcode, 0x2 | 0x3 | 0x4 | 0x5 | 0x6 | 0x7 | 0xA | 0xB) {
                    self.set_flag(28, overflow);
                }
            }
        }
        if write {
            self.set_reg(rd, result);
        }
        if rd == 15 && write {
            3
        } else {
            1
        }
    }

    fn exec_arm_special(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
        // Halfword/signed transfer: bits 27-25=000, bit22 opcional, bits 6-5 != 00
        if (op >> 5) & 3 != 0 {
            return self.exec_arm_halfword_transfer(bus, op, pc);
        }
        if op & 0x0FC0_00F0 == 0x0000_0090 {
            // MUL / MLA
            let rd = ((op >> 16) & 0xF) as usize;
            let rn = ((op >> 12) & 0xF) as usize;
            let rs = ((op >> 8) & 0xF) as usize;
            let rm = (op & 0xF) as usize;
            let mut result = self.reg(rm, pc).wrapping_mul(self.reg(rs, pc));
            if op & (1 << 21) != 0 {
                result = result.wrapping_add(self.reg(rn, pc));
            }
            if op & (1 << 20) != 0 {
                self.set_nz(result);
            }
            self.set_reg(rd, result);
            return 3;
        }
        if op & 0x0FB0_00F0 == 0x0100_0090 {
            // SWP / SWPB
            let rn = ((op >> 16) & 0xF) as usize;
            let rd = ((op >> 12) & 0xF) as usize;
            let rm = (op & 0xF) as usize;
            let addr = self.reg(rn, pc);
            let val = self.reg(rm, pc);
            if op & (1 << 22) != 0 {
                let old = bus.read8(addr);
                bus.write8(addr, val as u8);
                self.set_reg(rd, old as u32);
            } else {
                let old = bus.read32(addr).rotate_right((addr & 3) * 8);
                bus.write32(addr, val);
                self.set_reg(rd, old);
            }
            return 4;
        }
        // Multiply long
        if op & 0x0F80_00F0 == 0x0080_0090 {
            let signed = op & (1 << 22) != 0;
            let accumulate = op & (1 << 21) != 0;
            let rd_hi = ((op >> 16) & 0xF) as usize;
            let rd_lo = ((op >> 12) & 0xF) as usize;
            let rs = ((op >> 8) & 0xF) as usize;
            let rm = (op & 0xF) as usize;
            let a = self.reg(rm, pc);
            let b = self.reg(rs, pc);
            let mut result: u64 = if signed {
                ((a as i32 as i64) * (b as i32 as i64)) as u64
            } else {
                a as u64 * b as u64
            };
            if accumulate {
                let acc = ((self.reg(rd_hi, pc) as u64) << 32) | self.reg(rd_lo, pc) as u64;
                result = result.wrapping_add(acc);
            }
            if op & (1 << 20) != 0 {
                self.set_flag(31, result & (1 << 63) != 0);
                self.set_flag(30, result == 0);
            }
            self.set_reg(rd_lo, result as u32);
            self.set_reg(rd_hi, (result >> 32) as u32);
            return 4;
        }
        self.undefined(pc, op);
        3
    }

    fn exec_arm_halfword_transfer(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
        let pre = op & (1 << 24) != 0;
        let up = op & (1 << 23) != 0;
        let immediate = op & (1 << 22) != 0;
        let writeback = op & (1 << 21) != 0;
        let load = op & (1 << 20) != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let kind = (op >> 5) & 3; // 1=H, 2=SB, 3=SH
        let offset = if immediate {
            ((op >> 4) & 0xF0) | (op & 0xF)
        } else {
            self.reg((op & 0xF) as usize, pc)
        };
        let base = self.reg(rn, pc);
        let addr = if pre {
            if up { base.wrapping_add(offset) } else { base.wrapping_sub(offset) }
        } else {
            base
        };
        if load {
            let v = match kind {
                1 => (bus.read16(addr) as u32).rotate_right((addr & 1) * 8),
                2 => bus.read8(addr) as i8 as i32 as u32,
                _ => {
                    if addr & 1 != 0 {
                        bus.read8(addr) as i8 as i32 as u32
                    } else {
                        bus.read16(addr) as i16 as i32 as u32
                    }
                }
            };
            self.set_reg(rd, v);
        } else {
            let v = self.reg(rd, pc);
            bus.write16(addr, v as u16);
        }
        if (!pre || writeback) && !(load && rn == rd) {
            let new_base = if up {
                base.wrapping_add(offset)
            } else {
                base.wrapping_sub(offset)
            };
            if rn != 15 {
                self.regs[rn] = new_base;
            }
        }
        3
    }

    fn exec_arm_single_transfer(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
        let immediate_offset = op & (1 << 25) == 0;
        let pre = op & (1 << 24) != 0;
        let up = op & (1 << 23) != 0;
        let byte = op & (1 << 22) != 0;
        let writeback = op & (1 << 21) != 0;
        let load = op & (1 << 20) != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let rd = ((op >> 12) & 0xF) as usize;
        let offset = if immediate_offset {
            op & 0xFFF
        } else {
            let rm = (op & 0xF) as usize;
            let val = self.reg(rm, pc);
            self.shift(val, (op >> 5) & 3, (op >> 7) & 0x1F, true).0
        };
        let base = self.reg(rn, pc);
        let addr = if pre {
            if up { base.wrapping_add(offset) } else { base.wrapping_sub(offset) }
        } else {
            base
        };
        if load {
            let v = if byte {
                bus.read8(addr) as u32
            } else {
                bus.read32(addr).rotate_right((addr & 3) * 8)
            };
            self.set_reg(rd, v);
        } else {
            let v = if rd == 15 { pc.wrapping_add(12) } else { self.regs[rd] };
            if byte {
                bus.write8(addr, v as u8);
            } else {
                bus.write32(addr, v);
            }
        }
        if (!pre || writeback) && rn != 15 && !(load && rn == rd) {
            self.regs[rn] = if up {
                base.wrapping_add(offset)
            } else {
                base.wrapping_sub(offset)
            };
        }
        3
    }

    fn exec_arm_block_transfer(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
        let pre = op & (1 << 24) != 0;
        let up = op & (1 << 23) != 0;
        let psr_or_user = op & (1 << 22) != 0;
        let writeback = op & (1 << 21) != 0;
        let load = op & (1 << 20) != 0;
        let rn = ((op >> 16) & 0xF) as usize;
        let list = if op & 0xFFFF == 0 { 0x8000 } else { op & 0xFFFF };
        let count = if op & 0xFFFF == 0 { 16 } else { list.count_ones() };
        let base = self.reg(rn, pc);
        let mut addr = match (pre, up) {
            (false, true) => base,
            (true, true) => base.wrapping_add(4),
            (false, false) => base.wrapping_sub(count * 4 - 4),
            (true, false) => base.wrapping_sub(count * 4),
        };
        let user_bank = psr_or_user && !(load && list & 0x8000 != 0);
        let saved_mode = self.mode();
        if user_bank && saved_mode != MODE_USR {
            // acessa banco do usuário: troca temporária sem mexer no CPSR final
            let cur = self.cpsr;
            self.switch_mode(MODE_USR);
            self.cpsr = (cur & !0x1F) | MODE_USR;
        }
        for r in 0..16usize {
            if list & (1 << r) == 0 {
                continue;
            }
            if load {
                let v = bus.read32(addr);
                if r == 15 {
                    // LDM {...,PC}^: restaura o CPSR antes de alinhar o PC,
                    // senão um retorno pra Thumb perde o bit 1 do endereço.
                    if psr_or_user {
                        let idx = mode_index(saved_mode);
                        if idx != 0 {
                            let spsr = self.spsr[idx];
                            self.switch_mode(spsr & 0x1F);
                            self.cpsr = spsr;
                        }
                    }
                    self.regs[15] = if self.thumb() { v & !1 } else { v & !3 };
                } else {
                    self.regs[r] = v;
                }
            } else {
                let v = if r == 15 {
                    pc.wrapping_add(12)
                } else if r == rn && writeback {
                    if list & ((1 << r) - 1) != 0 {
                        // base na lista mas não primeiro: grava valor pós-writeback
                        if up {
                            base.wrapping_add(count * 4)
                        } else {
                            base.wrapping_sub(count * 4)
                        }
                    } else {
                        base
                    }
                } else {
                    self.regs[r]
                };
                bus.write32(addr, v);
            }
            addr = addr.wrapping_add(4);
        }
        if user_bank && saved_mode != MODE_USR && self.mode() == MODE_USR {
            let cur = self.cpsr;
            self.switch_mode(saved_mode);
            self.cpsr = (cur & !0x1F) | saved_mode;
        }
        if writeback && !(load && list & (1 << rn) != 0) {
            self.regs[rn] = if up {
                base.wrapping_add(count * 4)
            } else {
                base.wrapping_sub(count * 4)
            };
        }
        2 + count
    }
}

fn add_with_flags(a: u32, b: u32, carry_in: u32) -> (u32, bool, bool) {
    let sum = a as u64 + b as u64 + carry_in as u64;
    let r = sum as u32;
    let overflow = ((a ^ r) & (b ^ r)) & 0x8000_0000 != 0;
    (r, sum > 0xFFFF_FFFF, overflow)
}

fn sub_with_flags(a: u32, b: u32) -> (u32, bool, bool) {
    let r = a.wrapping_sub(b);
    let carry = a >= b;
    let overflow = ((a ^ b) & (a ^ r)) & 0x8000_0000 != 0;
    (r, carry, overflow)
}

impl Cpu {
    fn step_thumb(&mut self, bus: &mut Bus) -> u32 {
        let pc = self.regs[15];
        let (op16, hi) = bus.fetch16_decoded(pc);
        let op = op16 as u32;
        if self.trace_enabled { self.record_op(pc, op); }
        self.regs[15] = pc.wrapping_add(2);
        // Desvios Thumb frequentes em loops: não passar pelo decoder da ALU.
        let hi = hi as u32;
        if hi == 0xD || hi == 0xE {
            return match hi {
                0xD => {
                    let cond = (op >> 8) & 0xF;
                    if cond == 0xF {
                        // SWI
                        self.handle_swi(bus, op & 0xFF, pc);
                        3
                    } else if cond == 0xE {
                        self.undefined(pc, op);
                        3
                    } else if self.condition(cond) {
                        if op & 0xFF == 0xFE {
                            self.regs[15] = pc;
                            return bus.idle_skip();
                        }
                        let offset = ((op & 0xFF) as i32) << 24 >> 23;
                        self.regs[15] = (pc as i32).wrapping_add(4).wrapping_add(offset) as u32;
                        3
                    } else {
                        1
                    }
                }
                0xE => {
                    // B incondicional (E7FE = B pra si mesmo, task 45)
                    if op & 0x7FF == 0x7FE {
                        self.regs[15] = pc;
                        return bus.idle_skip();
                    }
                    let offset = ((op & 0x7FF) as i32) << 21 >> 20;
                    self.regs[15] = (pc as i32).wrapping_add(4).wrapping_add(offset) as u32;
                    3
                }
                _ => unreachable!(),
            };
        }
        match hi {
            0x0 | 0x1 => {
                if op & 0xF800 == 0x1800 {
                    // ADD/SUB registrador ou imediato de 3 bits
                    let rn = ((op >> 3) & 7) as usize;
                    let rd = (op & 7) as usize;
                    let b = if op & 0x0400 != 0 {
                        (op >> 6) & 7
                    } else {
                        self.regs[((op >> 6) & 7) as usize]
                    };
                    let a = self.regs[rn];
                    let (r, c, v) = if op & 0x0200 != 0 {
                        sub_with_flags(a, b)
                    } else {
                        add_with_flags(a, b, 0)
                    };
                    self.set_nz(r);
                    self.set_flag(29, c);
                    self.set_flag(28, v);
                    self.regs[rd] = r;
                } else {
                    // shift imediato
                    let kind = (op >> 11) & 3;
                    let amount = (op >> 6) & 0x1F;
                    let rm = ((op >> 3) & 7) as usize;
                    let rd = (op & 7) as usize;
                    let (r, c) = self.shift(self.regs[rm], kind, amount, true);
                    self.set_nz(r);
                    self.set_flag(29, c);
                    self.regs[rd] = r;
                }
                1
            }
            0x2 | 0x3 => {
                // MOV/CMP/ADD/SUB imediato de 8 bits
                let rd = ((op >> 8) & 7) as usize;
                let imm = op & 0xFF;
                match (op >> 11) & 3 {
                    0 => {
                        self.regs[rd] = imm;
                        self.set_nz(imm);
                    }
                    1 => {
                        let (r, c, v) = sub_with_flags(self.regs[rd], imm);
                        self.set_nz(r);
                        self.set_flag(29, c);
                        self.set_flag(28, v);
                    }
                    2 => {
                        let (r, c, v) = add_with_flags(self.regs[rd], imm, 0);
                        self.set_nz(r);
                        self.set_flag(29, c);
                        self.set_flag(28, v);
                        self.regs[rd] = r;
                    }
                    _ => {
                        let (r, c, v) = sub_with_flags(self.regs[rd], imm);
                        self.set_nz(r);
                        self.set_flag(29, c);
                        self.set_flag(28, v);
                        self.regs[rd] = r;
                    }
                }
                1
            }
            0x4 if op & 0xFC00 == 0x4000 => {
                // operações ALU registrador (010000)
                let rm = ((op >> 3) & 7) as usize;
                let rd = (op & 7) as usize;
                let a = self.regs[rd];
                let b = self.regs[rm];
                match (op >> 6) & 0xF {
                    0x0 => { let r = a & b; self.set_nz(r); self.regs[rd] = r; }
                    0x1 => { let r = a ^ b; self.set_nz(r); self.regs[rd] = r; }
                    0x2 => {
                        let (r, c) = self.shift(a, 0, b & 0xFF, false);
                        self.set_nz(r); self.set_flag(29, c); self.regs[rd] = r;
                    }
                    0x3 => {
                        let (r, c) = self.shift(a, 1, b & 0xFF, false);
                        self.set_nz(r); self.set_flag(29, c); self.regs[rd] = r;
                    }
                    0x4 => {
                        let (r, c) = self.shift(a, 2, b & 0xFF, false);
                        self.set_nz(r); self.set_flag(29, c); self.regs[rd] = r;
                    }
                    0x5 => {
                        let (r, c, v) = add_with_flags(a, b, self.flag(29) as u32);
                        self.set_nz(r); self.set_flag(29, c); self.set_flag(28, v);
                        self.regs[rd] = r;
                    }
                    0x6 => {
                        let (r, c, v) = sub_with_flags(a, b.wrapping_add(1 - self.flag(29) as u32));
                        self.set_nz(r); self.set_flag(29, c); self.set_flag(28, v);
                        self.regs[rd] = r;
                    }
                    0x7 => {
                        let (r, c) = self.shift(a, 3, b & 0xFF, false);
                        self.set_nz(r); self.set_flag(29, c); self.regs[rd] = r;
                    }
                    0x8 => { let r = a & b; self.set_nz(r); }
                    0x9 => {
                        let (r, c, v) = sub_with_flags(0, b);
                        self.set_nz(r); self.set_flag(29, c); self.set_flag(28, v);
                        self.regs[rd] = r;
                    }
                    0xA => {
                        let (r, c, v) = sub_with_flags(a, b);
                        self.set_nz(r); self.set_flag(29, c); self.set_flag(28, v);
                    }
                    0xB => {
                        let (r, c, v) = add_with_flags(a, b, 0);
                        self.set_nz(r); self.set_flag(29, c); self.set_flag(28, v);
                    }
                    0xC => { let r = a | b; self.set_nz(r); self.regs[rd] = r; }
                    0xD => {
                        let r = a.wrapping_mul(b);
                        self.set_nz(r);
                        self.regs[rd] = r;
                    }
                    0xE => { let r = a & !b; self.set_nz(r); self.regs[rd] = r; }
                    _ => { let r = !b; self.set_nz(r); self.regs[rd] = r; }
                }
                1
            }
            0x4 => {
                if op & 0xFC00 == 0x4400 {
                    // ADD/CMP/MOV registradores altos
                    let rm = ((op >> 3) & 0xF) as usize;
                    let rd = ((op & 7) | ((op >> 4) & 8)) as usize;
                    let a = if rd == 15 { pc.wrapping_add(4) } else { self.regs[rd] };
                    let b = if rm == 15 { pc.wrapping_add(4) } else { self.regs[rm] };
                    match (op >> 8) & 3 {
                        0 => {
                            let r = a.wrapping_add(b);
                            if rd == 15 {
                                self.regs[15] = r & !1;
                            } else {
                                self.regs[rd] = r;
                            }
                        }
                        1 => {
                            let (r, c, v) = sub_with_flags(a, b);
                            self.set_nz(r);
                            self.set_flag(29, c);
                            self.set_flag(28, v);
                        }
                        2 => {
                            if rd == 15 {
                                self.regs[15] = b & !1;
                            } else {
                                self.regs[rd] = b;
                            }
                        }
                        _ => {
                            // BX / BLX
                            if op & 0x0080 != 0 {
                                self.regs[14] = pc.wrapping_add(3);
                            }
                            self.set_flag(5, b & 1 != 0);
                            self.regs[15] = b & !1;
                            if !self.thumb() {
                                self.regs[15] &= !3;
                            }
                        }
                    }
                    2
                } else {
                    // LDR literal
                    let rd = ((op >> 8) & 7) as usize;
                    let addr = (pc.wrapping_add(4) & !3).wrapping_add((op & 0xFF) * 4);
                    self.regs[rd] = bus.read32(addr);
                    3
                }
            }
            0x5 => {
                // load/store registrador offset
                let rm = ((op >> 6) & 7) as usize;
                let rn = ((op >> 3) & 7) as usize;
                let rd = (op & 7) as usize;
                let addr = self.regs[rn].wrapping_add(self.regs[rm]);
                match (op >> 9) & 7 {
                    0 => bus.write32(addr, self.regs[rd]),
                    1 => bus.write16(addr, self.regs[rd] as u16),
                    2 => bus.write8(addr, self.regs[rd] as u8),
                    3 => self.regs[rd] = bus.read8(addr) as i8 as i32 as u32,
                    4 => self.regs[rd] = bus.read32(addr).rotate_right((addr & 3) * 8),
                    5 => self.regs[rd] = (bus.read16(addr) as u32).rotate_right((addr & 1) * 8),
                    6 => self.regs[rd] = bus.read8(addr) as u32,
                    _ => {
                        self.regs[rd] = if addr & 1 != 0 {
                            bus.read8(addr) as i8 as i32 as u32
                        } else {
                            bus.read16(addr) as i16 as i32 as u32
                        }
                    }
                }
                3
            }
            0x6 | 0x7 => {
                // load/store imediato offset (word/byte)
                let byte = op & 0x1000 != 0;
                let load = op & 0x0800 != 0;
                let imm = (op >> 6) & 0x1F;
                let offset = if byte { imm } else { imm * 4 };
                let rn = ((op >> 3) & 7) as usize;
                let rd = (op & 7) as usize;
                let addr = self.regs[rn].wrapping_add(offset);
                if load {
                    self.regs[rd] = if byte {
                        bus.read8(addr) as u32
                    } else {
                        bus.read32(addr).rotate_right((addr & 3) * 8)
                    };
                } else if byte {
                    bus.write8(addr, self.regs[rd] as u8);
                } else {
                    bus.write32(addr, self.regs[rd]);
                }
                3
            }
            0x8 => {
                // load/store halfword imediato
                let load = op & 0x0800 != 0;
                let offset = ((op >> 6) & 0x1F) * 2;
                let rn = ((op >> 3) & 7) as usize;
                let rd = (op & 7) as usize;
                let addr = self.regs[rn].wrapping_add(offset);
                if load {
                    self.regs[rd] = (bus.read16(addr) as u32).rotate_right((addr & 1) * 8);
                } else {
                    bus.write16(addr, self.regs[rd] as u16);
                }
                3
            }
            0x9 => {
                // load/store SP relativo
                let load = op & 0x0800 != 0;
                let rd = ((op >> 8) & 7) as usize;
                let addr = self.regs[13].wrapping_add((op & 0xFF) * 4);
                if load {
                    self.regs[rd] = bus.read32(addr).rotate_right((addr & 3) * 8);
                } else {
                    bus.write32(addr, self.regs[rd]);
                }
                3
            }
            0xA => {
                // ADD PC/SP relativo
                let rd = ((op >> 8) & 7) as usize;
                let base = if op & 0x0800 != 0 {
                    self.regs[13]
                } else {
                    pc.wrapping_add(4) & !3
                };
                self.regs[rd] = base.wrapping_add((op & 0xFF) * 4);
                1
            }
            0xB => {
                if op & 0xFF00 == 0xB000 {
                    // ADD SP imediato
                    let imm = ((op & 0x7F) * 4) as i32;
                    self.regs[13] = if op & 0x80 != 0 {
                        self.regs[13].wrapping_sub(imm as u32)
                    } else {
                        self.regs[13].wrapping_add(imm as u32)
                    };
                    1
                } else if op & 0xF600 == 0xB400 {
                    // PUSH/POP
                    let load = op & 0x0800 != 0;
                    let extra = op & 0x0100 != 0;
                    let list = op & 0xFF;
                    let count = list.count_ones() + extra as u32;
                    if load {
                        let mut addr = self.regs[13];
                        for r in 0..8usize {
                            if list & (1 << r) != 0 {
                                self.regs[r] = bus.read32(addr);
                                addr = addr.wrapping_add(4);
                            }
                        }
                        if extra {
                            // POP PC no ARM7TDMI não troca de estado
                            let v = bus.read32(addr);
                            self.regs[15] = v & !1;
                        }
                        self.regs[13] = self.regs[13].wrapping_add(count * 4);
                    } else {
                        let mut addr = self.regs[13].wrapping_sub(count * 4);
                        self.regs[13] = addr;
                        for r in 0..8usize {
                            if list & (1 << r) != 0 {
                                bus.write32(addr, self.regs[r]);
                                addr = addr.wrapping_add(4);
                            }
                        }
                        if extra {
                            bus.write32(addr, self.regs[14]);
                        }
                    }
                    2 + count
                } else {
                    // undefined (BKPT etc.)
                    self.undefined(pc, op);
                    3
                }
            }
            0xC => {
                // LDMIA/STMIA
                let load = op & 0x0800 != 0;
                let rn = ((op >> 8) & 7) as usize;
                let list = op & 0xFF;
                if list == 0 {
                    // lista vazia: carrega/salva PC e base avança 0x40
                    if load {
                        self.regs[15] = bus.read32(self.regs[rn]) & !1;
                    } else {
                        bus.write32(self.regs[rn], pc.wrapping_add(6));
                    }
                    self.regs[rn] = self.regs[rn].wrapping_add(0x40);
                    return 3;
                }
                let count = list.count_ones();
                let mut addr = self.regs[rn];
                let base = self.regs[rn];
                for r in 0..8usize {
                    if list & (1 << r) != 0 {
                        if load {
                            self.regs[r] = bus.read32(addr);
                        } else {
                            let v = if r == rn && list & ((1 << r) - 1) != 0 {
                                base.wrapping_add(count * 4)
                            } else {
                                self.regs[r]
                            };
                            bus.write32(addr, v);
                        }
                        addr = addr.wrapping_add(4);
                    }
                }
                if !load || list & (1 << rn) == 0 {
                    self.regs[rn] = self.regs[rn].wrapping_add(count * 4);
                }
                2 + count
            }
            0xD | 0xE => unreachable!(),
            _ => {
                // BL (duas metades)
                if op & 0x0800 == 0 {
                    let offset = ((op & 0x7FF) as i32) << 21 >> 9;
                    self.regs[14] = (pc as i32).wrapping_add(4).wrapping_add(offset) as u32;
                } else {
                    let target = self.regs[14].wrapping_add((op & 0x7FF) * 2);
                    self.regs[14] = pc.wrapping_add(2) | 1;
                    self.regs[15] = target & !1;
                }
                3
            }
        }
    }
}

impl Cpu {
    fn handle_swi(&mut self, bus: &mut Bus, num: u32, pc: u32) {
        if !(num == 0x02 && pc == 0x140) {
            self.last_swi_num = num;
            self.last_swi_pc = pc;
            self.swi_count += 1;
        }
        bus.last_bios_word = 0xE3A0_2004;
        // HLE: executa direto e volta, sem passar pelo vetor (exceto IntrWait,
        // que usa o trampolim em 0x140 igual ao core Kotlin)
        match num {
            0x00 => {
                // SoftReset: volta pro cartucho
                self.regs[15] = 0x0800_0000;
                self.set_flag(5, false);
            }
            0x01 => {
                // RegisterRamReset: limpa áreas conforme flags em R0
                let flags = self.regs[0];
                if flags & 0x01 != 0 {
                    bus.ewram.fill(0);
                }
                if flags & 0x02 != 0 {
                    for b in &mut bus.iwram[..0x7E00] {
                        *b = 0;
                    }
                }
                if flags & 0x04 != 0 {
                    bus.palette.fill(0);
                }
                if flags & 0x08 != 0 {
                    bus.vram.fill(0);
                }
                if flags & 0x10 != 0 {
                    bus.oam.fill(0);
                    bus.obj_list_dirty = true;
                }
                if flags & 0x20 != 0 {
                    // SIO regs
                    for off in 0x120..0x160 {
                        bus.io[off] = 0;
                    }
                }
                if flags & 0x40 != 0 {
                    for off in 0x060..0x0B0 {
                        bus.io[off] = 0;
                    }
                }
                if flags & 0x80 != 0 {
                    for off in 0x000..0x060 {
                        bus.io[off] = 0;
                    }
                    bus.reset_io();
                }
            }
            0x02 | 0x03 => {
                // Halt / Stop
                bus.halted = true;
            }
            0x04 | 0x05 => {
                // IntrWait / VBlankIntrWait (semântica do core Kotlin/BIOS):
                // VBlank limpa a flag antes e espera a próxima; IntrWait com
                // R0=0 volta na hora se a flag já estiver setada.
                let clear_existing = num == 0x05 || self.regs[0] != 0;
                let mask = if num == 0x05 { 1 } else { self.regs[1] & 0x3FFF };
                if mask == 0 {
                    return;
                }
                // a BIOS garante IME=1 pra IRQ esperada poder disparar
                bus.set_io16(0x208, 1);
                bus.refresh_irq_pending();
                let cur = u16::from_le_bytes([bus.iwram[0x7FF8], bus.iwram[0x7FF9]]);
                if clear_existing {
                    let v = cur & !(mask as u16);
                    bus.iwram[0x7FF8..0x7FFA].copy_from_slice(&v.to_le_bytes());
                } else if cur & (mask as u16) != 0 {
                    let v = cur & !(mask as u16);
                    bus.iwram[0x7FF8..0x7FFA].copy_from_slice(&v.to_le_bytes());
                    return;
                }
                // entra no trampolim HLE em modo SVC
                let ret = self.regs[15];
                let old_cpsr = self.cpsr;
                self.switch_mode(MODE_SVC);
                self.spsr[mode_index(MODE_SVC)] = old_cpsr;
                self.regs[14] = ret;
                self.regs[0] = mask;
                self.set_flag(5, false);
                self.set_flag(7, false);
                self.regs[15] = 0x140;
            }
            0x06 => {
                // Div: R0/R1 -> R0 quociente, R1 resto, R3 |quociente|
                let (n, d) = (self.regs[0] as i32, self.regs[1] as i32);
                if d != 0 {
                    self.regs[0] = (n / d) as u32;
                    self.regs[1] = (n % d) as u32;
                    self.regs[3] = (n / d).unsigned_abs();
                }
            }
            0x07 => {
                // DivArm: R1/R0
                let (n, d) = (self.regs[1] as i32, self.regs[0] as i32);
                if d != 0 {
                    self.regs[0] = (n / d) as u32;
                    self.regs[1] = (n % d) as u32;
                    self.regs[3] = (n / d).unsigned_abs();
                }
            }
            0x08 => {
                self.regs[0] = (self.regs[0] as f64).sqrt() as u32;
            }
            0x09 => {
                // ArcTan
                let x = self.regs[0] as i16 as f64 / 16384.0;
                self.regs[0] = ((x.atan() / (2.0 * std::f64::consts::PI)) * 65536.0) as i32 as u32 & 0xFFFF;
            }
            0x0A => {
                // ArcTan2: R0=x, R1=y (1.14 fixo)
                let x = self.regs[0] as i16 as f64;
                let y = self.regs[1] as i16 as f64;
                let mut ang = y.atan2(x) / (2.0 * std::f64::consts::PI) * 65536.0;
                if ang < 0.0 {
                    ang += 65536.0;
                }
                self.regs[0] = ang as u32 & 0xFFFF;
            }
            0x0B => {
                // CpuSet: R0 src, R1 dst, R2 controle
                let (mut src, mut dst, ctrl) = (self.regs[0], self.regs[1], self.regs[2]);
                let count = ctrl & 0x1F_FFFF;
                let fixed = ctrl & (1 << 24) != 0;
                let word = ctrl & (1 << 26) != 0;
                if !bus.copy_block(src, dst, count, if word { 4 } else { 2 }, fixed) {
                    for _ in 0..count {
                    if word {
                        let v = bus.read32(src);
                        bus.write32(dst, v);
                        dst = dst.wrapping_add(4);
                        if !fixed {
                            src = src.wrapping_add(4);
                        }
                    } else {
                        let v = bus.read16(src);
                        bus.write16(dst, v);
                        dst = dst.wrapping_add(2);
                        if !fixed {
                            src = src.wrapping_add(2);
                        }
                    }
                    }
                }
            }
            0x0C => {
                // CpuFastSet: blocos de 8 words
                let (mut src, mut dst, ctrl) = (self.regs[0], self.regs[1], self.regs[2]);
                let count = (ctrl & 0x1F_FFFF).div_ceil(8) * 8;
                let fixed = ctrl & (1 << 24) != 0;
                if !bus.copy_block(src, dst, count, 4, fixed) {
                    for _ in 0..count {
                    let v = bus.read32(src);
                    bus.write32(dst, v);
                    dst = dst.wrapping_add(4);
                    if !fixed {
                        src = src.wrapping_add(4);
                    }
                    }
                }
            }
            0x0D => {
                self.regs[0] = 0xBAAE_187F; // checksum BIOS (valor conhecido)
            }
            0x0E => {
                // BgAffineSet: R0 src, R1 dst, R2 count
                let (mut src, mut dst, count) = (self.regs[0], self.regs[1], self.regs[2]);
                for _ in 0..count {
                    let cx = bus.read32(src) as i32;
                    let cy = bus.read32(src + 4) as i32;
                    let dx = bus.read16(src + 8) as i16 as i32;
                    let dy = bus.read16(src + 10) as i16 as i32;
                    let sx = bus.read16(src + 12) as i16 as i32;
                    let sy = bus.read16(src + 14) as i16 as i32;
                    let theta = (bus.read16(src + 16) >> 8) as f64 * 2.0 * std::f64::consts::PI / 256.0;
                    let (sin, cos) = theta.sin_cos();
                    let pa = if sx != 0 { (cos * 65536.0 / sx as f64) as i32 } else { 0 };
                    let pb = if sx != 0 { (-sin * 65536.0 / sx as f64) as i32 } else { 0 };
                    let pc_ = if sy != 0 { (sin * 65536.0 / sy as f64) as i32 } else { 0 };
                    let pd = if sy != 0 { (cos * 65536.0 / sy as f64) as i32 } else { 0 };
                    bus.write16(dst, pa as u16);
                    bus.write16(dst + 2, pb as u16);
                    bus.write16(dst + 4, pc_ as u16);
                    bus.write16(dst + 6, pd as u16);
                    let ref_x = cx - (pa * dx + pb * dy) / 16;
                    let ref_y = cy - (pc_ * dx + pd * dy) / 16;
                    bus.write32(dst + 8, ref_x as u32);
                    bus.write32(dst + 12, ref_y as u32);
                    src = src.wrapping_add(20);
                    dst = dst.wrapping_add(16);
                }
            }
            0x0F => {
                // ObjAffineSet: R0 src, R1 dst, R2 count, R3 offset
                let (mut src, mut dst, count, offset) =
                    (self.regs[0], self.regs[1], self.regs[2], self.regs[3]);
                for _ in 0..count {
                    let sx = bus.read16(src) as i16 as i32;
                    let sy = bus.read16(src + 2) as i16 as i32;
                    let theta = (bus.read16(src + 4) >> 8) as f64 * 2.0 * std::f64::consts::PI / 256.0;
                    let (sin, cos) = theta.sin_cos();
                    let pa = if sx != 0 { (cos * 65536.0 / sx as f64) as i32 } else { 0 };
                    let pb = if sx != 0 { (-sin * 65536.0 / sx as f64) as i32 } else { 0 };
                    let pc_ = if sy != 0 { (sin * 65536.0 / sy as f64) as i32 } else { 0 };
                    let pd = if sy != 0 { (cos * 65536.0 / sy as f64) as i32 } else { 0 };
                    bus.write16(dst, pa as u16);
                    bus.write16(dst + offset, pb as u16);
                    bus.write16(dst + offset * 2, pc_ as u16);
                    bus.write16(dst + offset * 3, pd as u16);
                    src = src.wrapping_add(8);
                    dst = dst.wrapping_add(offset * 4);
                }
            }
            0x10 => {
                // BitUnPack
                let (src, dst, info) = (self.regs[0], self.regs[1], self.regs[2]);
                let len = bus.read16(info) as u32;
                let src_bits = bus.read8(info + 2) as u32;
                let dst_bits = bus.read8(info + 3) as u32;
                let data_offset = bus.read32(info + 4);
                let zero_flag = data_offset & 0x8000_0000 != 0;
                let offset_val = data_offset & 0x7FFF_FFFF;
                if src_bits > 0 && dst_bits > 0 {
                    let total_units = len * 8 / src_bits;
                    let mut out_word = 0u32;
                    let mut out_filled = 0u32;
                    let mut dst_addr = dst;
                    for i in 0..total_units {
                        let bit_pos = i * src_bits;
                        let byte = bus.read8(src + bit_pos / 8) as u32;
                        let shift = bit_pos % 8;
                        let mut unit = (byte >> shift) & ((1 << src_bits) - 1);
                        if shift + src_bits > 8 {
                            let byte2 = bus.read8(src + bit_pos / 8 + 1) as u32;
                            unit |= (byte2 << (8 - shift)) & ((1 << src_bits) - 1);
                        }
                        if unit != 0 || zero_flag {
                            unit = unit.wrapping_add(offset_val);
                        }
                        out_word |= (unit & ((1 << dst_bits) - 1)) << out_filled;
                        out_filled += dst_bits;
                        if out_filled >= 32 {
                            bus.write32(dst_addr, out_word);
                            dst_addr = dst_addr.wrapping_add(4);
                            out_word = 0;
                            out_filled = 0;
                        }
                    }
                    if out_filled > 0 {
                        bus.write32(dst_addr, out_word);
                    }
                }
            }
            0x11 | 0x12 => {
                // LZ77UnComp: 0x11 escreve 8-bit (WRAM), 0x12 16-bit (VRAM)
                let out = lz77_decompress(bus, self.regs[0]);
                write_decompressed(bus, self.regs[1], &out, num == 0x12);
            }
            0x13 => {
                // HuffUnComp
                let out = huffman_decompress(bus, self.regs[0]);
                write_decompressed(bus, self.regs[1], &out, true);
            }
            0x14 | 0x15 => {
                // RLUnComp: 0x14 WRAM (8-bit), 0x15 VRAM (16-bit)
                let out = rle_decompress(bus, self.regs[0]);
                write_decompressed(bus, self.regs[1], &out, num == 0x15);
            }
            0x16 | 0x17 => {
                // Diff8bitUnFilter: 0x16 WRAM, 0x17 VRAM (escrita 16-bit)
                let (src, dst) = (self.regs[0], self.regs[1]);
                let size = (bus.read32(src) >> 8) as usize;
                let mut prev = bus.read8(src + 4);
                bus.write8(dst, prev);
                for i in 1..size {
                    prev = prev.wrapping_add(bus.read8(src + 4 + i as u32));
                    bus.write8(dst + i as u32, prev);
                }
            }
            0x18 => {
                // Diff16bitUnFilter
                let (src, dst) = (self.regs[0], self.regs[1]);
                let size = ((bus.read32(src) >> 8) as usize) / 2;
                let mut prev = bus.read16(src + 4);
                bus.write16(dst, prev);
                for i in 1..size {
                    prev = prev.wrapping_add(bus.read16(src + 4 + (i * 2) as u32));
                    bus.write16(dst + (i * 2) as u32, prev);
                }
            }
            0x19 => {
                // SoundBias
                let v = if self.regs[0] != 0 { 0x200 } else { 0x000 };
                bus.set_io16(0x088, v);
            }
            0x27 => {
                // CustomHalt
                bus.halted = true;
            }
            _ => {
                let _ = pc;
            }
        }
    }
}

fn write_decompressed(bus: &mut Bus, dst: u32, out: &[u8], as16: bool) {
    if as16 {
        let mut i = 0;
        while i < out.len() {
            let lo = out[i] as u16;
            let hi = out.get(i + 1).copied().unwrap_or(0) as u16;
            bus.write16(dst + i as u32, lo | (hi << 8));
            i += 2;
        }
    } else {
        for (i, b) in out.iter().enumerate() {
            bus.write8(dst + i as u32, *b);
        }
    }
}

fn lz77_decompress(bus: &mut Bus, src: u32) -> Vec<u8> {
    let header = bus.read32(src);
    let size = (header >> 8) as usize;
    let mut out = Vec::with_capacity(size);
    let mut pos = src + 4;
    while out.len() < size {
        let flags = bus.read8(pos);
        pos += 1;
        for bit in (0..8).rev() {
            if out.len() >= size {
                break;
            }
            if flags & (1 << bit) == 0 {
                out.push(bus.read8(pos));
                pos += 1;
            } else {
                let b0 = bus.read8(pos) as usize;
                let b1 = bus.read8(pos + 1) as usize;
                pos += 2;
                let len = (b0 >> 4) + 3;
                let disp = ((b0 & 0xF) << 8) | b1;
                let start = out.len().saturating_sub(disp + 1);
                for i in 0..len {
                    let v = out.get(start + i).copied().unwrap_or(0);
                    out.push(v);
                    if out.len() >= size {
                        break;
                    }
                }
            }
        }
    }
    out
}

fn rle_decompress(bus: &mut Bus, src: u32) -> Vec<u8> {
    let header = bus.read32(src);
    let size = (header >> 8) as usize;
    let mut out = Vec::with_capacity(size);
    let mut pos = src + 4;
    while out.len() < size {
        let flag = bus.read8(pos);
        pos += 1;
        if flag & 0x80 != 0 {
            let len = (flag & 0x7F) as usize + 3;
            let v = bus.read8(pos);
            pos += 1;
            for _ in 0..len {
                out.push(v);
            }
        } else {
            let len = (flag & 0x7F) as usize + 1;
            for _ in 0..len {
                out.push(bus.read8(pos));
                pos += 1;
            }
        }
    }
    out.truncate(size);
    out
}

fn huffman_decompress(bus: &mut Bus, src: u32) -> Vec<u8> {
    let header = bus.read32(src);
    let size = (header >> 8) as usize;
    let data_bits = header & 0xF;
    if data_bits != 4 && data_bits != 8 {
        return vec![0; size];
    }
    let tree_size = bus.read8(src + 4) as usize;
    let tree_start = src + 5;
    let mut pos = tree_start + (tree_size as u32 + 1) * 2;
    let mut out = Vec::with_capacity(size);
    let mut node_offset = 0usize; // offset em bytes a partir de tree_start
    let mut bit_buffer = 0u32;
    let mut bits_left = 0u32;
    while out.len() < size {
        if bits_left == 0 {
            bit_buffer = bus.read32(pos);
            pos += 4;
            bits_left = 32;
        }
        let bit = (bit_buffer >> 31) & 1;
        bit_buffer <<= 1;
        bits_left -= 1;
        let node = bus.read8(tree_start + node_offset as u32);
        let child_is_leaf = if bit == 0 {
            node & 0x80 != 0
        } else {
            node & 0x40 != 0
        };
        let next = (node_offset & !1) + ((node & 0x3F) as usize + 1) * 2 + bit as usize;
        if child_is_leaf {
            let value = bus.read8(tree_start + next as u32);
            if data_bits == 8 {
                out.push(value);
            } else {
                // dois nibbles por byte: primeiro o baixo
                if out.len() % 2 == 0 {
                    out.push(value & 0xF);
                } else {
                    let last = out.len() - 1;
                    out[last] |= (value & 0xF) << 4;
                }
            }
            node_offset = 0;
        } else {
            node_offset = next;
        }
    }
    out.truncate(size);
    out
}

// ============================== PPU ==============================

fn palette_color(bus: &Bus, index: usize) -> u32 {
    bus.palette_cache[index & 0x1FF]
}

fn blend_colors(a: u32, b: u32, eva: u32, evb: u32) -> u32 {
    let mix = |ca: u32, cb: u32| ((ca * eva + cb * evb) / 16).min(255);
    let r = mix((a >> 16) & 0xFF, (b >> 16) & 0xFF);
    let g = mix((a >> 8) & 0xFF, (b >> 8) & 0xFF);
    let bl = mix(a & 0xFF, b & 0xFF);
    (r << 16) | (g << 8) | bl
}

fn brightness(color: u32, evy: u32, brighten: bool) -> u32 {
    let adj = |c: u32| {
        if brighten {
            c + (255 - c) * evy / 16
        } else {
            c - c * evy / 16
        }
    };
    (adj((color >> 16) & 0xFF) << 16) | (adj((color >> 8) & 0xFF) << 8) | adj(color & 0xFF)
}

#[derive(Clone, Copy)]
struct Pixel {
    color: u32,
    priority: u8,
    layer: u8, // 0-3 BG, 4 OBJ, 5 backdrop
    semi_transparent: bool,
}

impl Pixel {
    #[inline]
    fn in_front_of(self, other: Self) -> bool {
        // No empate: OBJ, BG0, BG1, BG2, BG3. IDs de camada também
        // indexam BLDCNT e as janelas, por isso mantemos os IDs originais.
        // Chave única: prioridade manda; no empate OBJ(0) < BG0..3(1..4)
        // < backdrop(5). Comparar a chave é o mesmo que a regra antiga.
        const RANK: [u8; 6] = [1, 2, 3, 4, 0, 5];
        ((self.priority << 3) | RANK[self.layer as usize])
            < ((other.priority << 3) | RANK[other.layer as usize])
    }
}

fn render_scanline(bus: &mut Bus, y: usize, fb: &mut [u32]) {
    let dispcnt = bus.io16(0x000);
    let mode = dispcnt & 7;
    let forced_blank = dispcnt & 0x0080 != 0;
    let row = &mut fb[y * WIDTH..(y + 1) * WIDTH];
    if forced_blank {
        row.fill(0xFF_FFFF);
        return;
    }
    let backdrop = palette_color(bus, 0);
    let bldcnt = bus.io16(0x050);
    // OBJ semitransparente ainda pode precisar do segundo alvo no modo 0.
    if dispcnt & 0xe000 == 0 && bldcnt & 0x3fc0 == 0 {
        let mut layers = [[Pixel { color: backdrop, priority: 4, layer: 5, semi_transparent: false }]; WIDTH];
        compose_layers(bus, y, dispcnt, mode, &mut layers, &mut [false; WIDTH]);
        for (out, pixel) in row.iter_mut().zip(layers.iter()) { *out = pixel[0].color; }
        return;
    }
    let mut layers = [[Pixel { color: backdrop, priority: 4, layer: 5, semi_transparent: false }; 3]; WIDTH];
    let mut obj_window_mask = [false; WIDTH];
    compose_layers(bus, y, dispcnt, mode, &mut layers, &mut obj_window_mask);
    let win0 = dispcnt & 0x2000 != 0;
    let win1 = dispcnt & 0x4000 != 0;
    let winobj = dispcnt & 0x8000 != 0;
    let any_window = win0 || win1 || winobj;
    let win_in = [bus.io16(0x048) as u8, (bus.io16(0x048) >> 8) as u8];
    let win_out = bus.io16(0x04A) as u8;
    let win_obj_ctrl = (bus.io16(0x04A) >> 8) as u8;
    let in_window = |bus: &Bus, x: usize, which: usize| -> bool {
        let (h, v) = if which == 0 {
            (bus.io16(0x040), bus.io16(0x044))
        } else {
            (bus.io16(0x042), bus.io16(0x046))
        };
        let (x1, x2) = ((h >> 8) as usize, (h & 0xFF) as usize);
        let (y1, y2) = ((v >> 8) as usize, (v & 0xFF) as usize);
        let in_x = if x1 <= x2 { x >= x1 && x < x2 } else { x >= x1 || x < x2 };
        let in_y = if y1 <= y2 { y >= y1 && y < y2 } else { y >= y1 || y < y2 };
        in_x && in_y
    };
    let bldalpha = bus.io16(0x052);
    let bldy = bus.io16(0x054) & 0x1F;
    let blend_mode = (bldcnt >> 6) & 3;
    let eva = (bldalpha & 0x1F).min(16) as u32;
    let evb = ((bldalpha >> 8) & 0x1F).min(16) as u32;
    let evy = bldy.min(16) as u32;

    for x in 0..WIDTH {
        // controle de janela pro pixel
        let ctrl_bits: u8 = if !any_window {
            0x3F
        } else if win0 && in_window(bus, x, 0) {
            win_in[0]
        } else if win1 && in_window(bus, x, 1) {
            win_in[1]
        } else if winobj && obj_window_mask[x] {
            win_obj_ctrl
        } else {
            win_out
        };
        // escolhe topo visível conforme janela
        let visible = |p: &Pixel| -> bool {
            if p.layer == 5 {
                return true;
            }
            ctrl_bits & (1 << p.layer) != 0
        };
        // Topo e segundo visíveis conforme a janela (task 19): com 3
        // camadas guardadas, esconder o topo não perde o segundo pro
        // blending (antes caía direto no backdrop).
        let mut vis = layers[x].iter().filter(|p| visible(p));
        let top = vis.next().copied().unwrap_or(Pixel {
            color: backdrop, priority: 4, layer: 5, semi_transparent: false,
        });
        let second = vis.next().copied().unwrap_or(Pixel {
            color: backdrop, priority: 5, layer: 5, semi_transparent: false,
        });
        let blend_enabled = ctrl_bits & 0x20 != 0;
        let top_is_target1 = bldcnt & (1 << top.layer) != 0;
        let second_is_target2 = bldcnt & (0x100 << second.layer) != 0;
        let color = if blend_enabled && top.semi_transparent && second_is_target2 {
            blend_colors(top.color, second.color, eva, evb)
        } else if !blend_enabled || !top_is_target1 {
            top.color
        } else {
            match blend_mode {
                1 => {
                    if second_is_target2 {
                        blend_colors(top.color, second.color, eva, evb)
                    } else {
                        top.color
                    }
                }
                2 => brightness(top.color, evy, true),
                3 => brightness(top.color, evy, false),
                _ => top.color,
            }
        };
        row[x] = color;
    }
}

// N=1 evita inicializar/copiar as camadas ocultas. N=3 preserva o compositor
// de janelas e transparência. Os dois usam a mesma regra de prioridade.
fn compose_layers<const N: usize>(bus: &mut Bus, y: usize, dispcnt: u16, mode: u16,
    layers: &mut [[Pixel; N]; WIDTH], obj_window_mask: &mut [bool; WIDTH]) {
    let mosaic = bus.io16(0x04C);
    let bg_mosaic_h = (mosaic & 0xF) as usize + 1;
    let bg_mosaic_v = ((mosaic >> 4) & 0xF) as usize + 1;
    let obj_mosaic_h = ((mosaic >> 8) & 0xF) as usize + 1;
    let obj_mosaic_v = ((mosaic >> 12) & 0xF) as usize + 1;

    let mut put_pixel = |layers: &mut [[Pixel; N]; WIDTH], x: usize, p: Pixel| {
        if N == 1 {
            if p.in_front_of(layers[x][0]) { layers[x][0] = p; }
        } else if p.in_front_of(layers[x][0]) {
            layers[x][2] = layers[x][1];
            layers[x][1] = layers[x][0];
            layers[x][0] = p;
        } else if p.in_front_of(layers[x][1]) {
            layers[x][2] = layers[x][1];
            layers[x][1] = p;
        } else if p.in_front_of(layers[x][2]) {
            layers[x][2] = p;
        }
    };

    // BGs
    for bg in 0..4usize {
        if dispcnt & (0x0100 << bg) == 0 {
            continue;
        }
        let active = match mode {
            0 => true,
            1 => bg < 3,
            2 => bg >= 2,
            3..=5 => bg == 2,
            _ => false,
        };
        if !active {
            continue;
        }
        render_bg_scanline(
            bus, bg, mode, dispcnt, y, bg_mosaic_h, bg_mosaic_v,
            layers, &mut put_pixel,
        );
    }

    // OBJ
    if dispcnt & 0x1000 != 0 {
        render_obj_scanline(
            bus,
            y,
            dispcnt,
            obj_mosaic_h,
            obj_mosaic_v,
            layers,
            obj_window_mask,
            &mut put_pixel,
        );
    }

}

/// Renderiza um BG na scanline com parâmetros lidos uma vez e cache
/// de tile (antes: bg_pixel relia DISPCNT/ctrl/scroll e fazia
/// divisões/módulos por pixel — caro no Cortex-A35).
#[allow(clippy::too_many_arguments)]
fn render_bg_scanline<const N: usize>(
    bus: &mut Bus,
    bg: usize,
    mode: u16,
    dispcnt: u16,
    y: usize,
    mosaic_h: usize,
    mosaic_v: usize,
    layers: &mut [[Pixel; N]; WIDTH],
    put_pixel: &mut impl FnMut(&mut [[Pixel; N]; WIDTH], usize, Pixel),
) {
    let ctrl = bus.io16(0x008 + bg * 2);
    let priority = (ctrl & 3) as u8;
    let use_mosaic = ctrl & 0x40 != 0;
    let sample_y = if use_mosaic { y - (y % mosaic_v) } else { y };
    let mut put = |layers: &mut [[Pixel; N]; WIDTH], x: usize, color: u32| {
        put_pixel(
            layers,
            x,
            Pixel { color, priority, layer: bg as u8, semi_transparent: false },
        );
    };
    match mode {
        3 => {
            // Bitmap 240x160 RGB555 direto
            let base = sample_y * WIDTH * 2;
            for x in 0..WIDTH {
                let sx = if use_mosaic { x - (x % mosaic_h) } else { x };
                let off = base + sx * 2;
                let v = u16::from_le_bytes([bus.vram[off], bus.vram[off + 1]]) as u32;
                put(layers, x, rgb555(v));
            }
        }
        4 => {
            let frame = if dispcnt & 0x0010 != 0 { 0xA000 } else { 0 };
            let base = frame + sample_y * WIDTH;
            for x in 0..WIDTH {
                let sx = if use_mosaic { x - (x % mosaic_h) } else { x };
                let idx = bus.vram[base + sx] as usize;
                if idx != 0 {
                    put(layers, x, bus.palette_cache[idx]);
                }
            }
        }
        5 => {
            if sample_y >= 128 {
                return;
            }
            let frame = if dispcnt & 0x0010 != 0 { 0xA000 } else { 0 };
            let base = frame + sample_y * 160 * 2;
            for x in 0..160usize {
                let sx = if use_mosaic { x - (x % mosaic_h) } else { x };
                if sx >= 160 {
                    continue;
                }
                let off = base + sx * 2;
                let v = u16::from_le_bytes([bus.vram[off], bus.vram[off + 1]]) as u32;
                put(layers, x, rgb555(v));
            }
        }
        _ => {
            let affine = (mode == 1 && bg == 2) || mode == 2;
            if affine {
                render_affine_scanline(bus, bg, ctrl, y, use_mosaic, mosaic_h, &mut put, layers);
            } else {
                render_text_scanline(
                    bus, bg, ctrl, sample_y, use_mosaic, mosaic_h, &mut put, layers,
                );
            }
        }
    }
}

#[inline]
fn rgb555(v: u32) -> u32 {
    // *255/31 exato via (c*527+23)>>6, sem divisão
    let conv = |c: u32| (c * 527 + 23) >> 6;
    (conv(v & 0x1F) << 16) | (conv((v >> 5) & 0x1F) << 8) | conv((v >> 10) & 0x1F)
}

#[allow(clippy::too_many_arguments)]
fn render_text_scanline<const N: usize>(
    bus: &Bus,
    bg: usize,
    ctrl: u16,
    sample_y: usize,
    use_mosaic: bool,
    mosaic_h: usize,
    put: &mut impl FnMut(&mut [[Pixel; N]; WIDTH], usize, u32),
    layers: &mut [[Pixel; N]; WIDTH],
) {
    let char_base = ((ctrl >> 2) & 3) as usize * 0x4000;
    let color256 = ctrl & 0x80 != 0;
    let screen_base = ((ctrl >> 8) & 0x1F) as usize * 0x800;
    let size = (ctrl >> 14) & 3;
    let (w, h) = match size {
        0 => (256usize, 256usize),
        1 => (512, 256),
        2 => (256, 512),
        _ => (512, 512),
    };
    let scroll_x = (bus.io16(0x010 + bg * 4) & 0x1FF) as usize;
    let scroll_y = (bus.io16(0x012 + bg * 4) & 0x1FF) as usize;
    let py = (sample_y + scroll_y) & (h - 1);
    let screen_row = screen_base + ((py >> 8) * (w >> 8)) * 0x800 + ((py & 0xFF) >> 3) * 64;
    let ty = py & 7;
    // Cache do tile corrente: entrada + linha de pixels já localizada
    let mut cached_col = usize::MAX;
    let mut tile_row_off = 0usize;
    let mut flip_x = false;
    let mut palette = 0usize;
    // px avança incrementalmente (task 50), sem somar scroll por pixel.
    let mut px = scroll_x & (w - 1);
    for x in 0..WIDTH {
        let sample_px = if use_mosaic {
            ((x - (x % mosaic_h)) + scroll_x) & (w - 1)
        } else {
            px
        };
        px = (px + 1) & (w - 1);
        let px = sample_px;
        let col = px >> 3;
        if col != cached_col {
            cached_col = col;
            let entry_off = screen_row + ((px & 0xFF) >> 3) * 2 + (px >> 8) * 0x800;
            let entry = read_u16_at(&*bus.vram, entry_off);
            let tile = (entry & 0x3FF) as usize;
            flip_x = entry & 0x0400 != 0;
            let flip_y = entry & 0x0800 != 0;
            palette = (entry >> 12) as usize;
            let tyy = if flip_y { 7 - ty } else { ty };
            tile_row_off = if color256 {
                char_base + tile * 64 + tyy * 8
            } else {
                char_base + tile * 32 + tyy * 4
            };
        }
        let mut tx = px & 7;
        if flip_x {
            tx = 7 - tx;
        }
        let idx = if color256 {
            bus.vram[tile_row_off + tx] as usize
        } else {
            let byte = bus.vram[tile_row_off + tx / 2];
            let nib = if tx % 2 == 0 { byte & 0xF } else { byte >> 4 };
            if nib == 0 {
                continue;
            }
            palette * 16 + nib as usize
        };
        if idx != 0 {
            put(layers, x, bus.palette_cache[idx]);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_affine_scanline<const N: usize>(
    bus: &Bus,
    bg: usize,
    ctrl: u16,
    y: usize,
    use_mosaic: bool,
    mosaic_h: usize,
    put: &mut impl FnMut(&mut [[Pixel; N]; WIDTH], usize, u32),
    layers: &mut [[Pixel; N]; WIDTH],
) {
    let _ = y;
    let char_base = ((ctrl >> 2) & 3) as usize * 0x4000;
    let screen_base = ((ctrl >> 8) & 0x1F) as usize * 0x800;
    let wrap = ctrl & 0x2000 != 0;
    let size_tiles = [16usize, 32, 64, 128][((ctrl >> 14) & 3) as usize];
    let size_px = (size_tiles * 8) as i32;
    let base = if bg == 2 { 0x020 } else { 0x030 };
    let pa = bus.io16(base) as i16 as i32;
    let pb = bus.io16(base + 2) as i16 as i32;
    // referência interna avança por linha (atualizada no fim da scanline)
    let mut fx = bus.bg_ref[bg - 2][0];
    let mut fy = bus.bg_ref[bg - 2][1];
    let mut cached_tile = usize::MAX;
    let mut tile_off = 0usize;
    for x in 0..WIDTH {
        // mosaic afim: amostra a coluna do bloco (aproximação igual à
        // anterior, que amostava sample_x na fórmula)
        let (px, py) = if use_mosaic {
            let sx = (x - (x % mosaic_h)) as i32;
            ((bus.bg_ref[bg - 2][0] + pa * sx) >> 8, (bus.bg_ref[bg - 2][1] + pb * sx) >> 8)
        } else {
            let p = (fx >> 8, fy >> 8);
            fx += pa;
            fy += pb;
            p
        };
        let (px, py) = if wrap {
            (px & (size_px - 1), py & (size_px - 1))
        } else {
            if px < 0 || py < 0 || px >= size_px || py >= size_px {
                continue;
            }
            (px, py)
        };
        let tile_idx = (py as usize / 8) * size_tiles + (px as usize / 8);
        if tile_idx != cached_tile {
            cached_tile = tile_idx;
            let tile = bus.vram[screen_base + tile_idx] as usize;
            tile_off = char_base + tile * 64;
        }
        let idx = bus.vram[tile_off + (py as usize & 7) * 8 + (px as usize & 7)] as usize;
        if idx != 0 {
            put(layers, x, bus.palette_cache[idx]);
        }
    }
}

fn obj_size(shape: u16, size: u16) -> (usize, usize) {
    match (shape, size) {
        (0, 0) => (8, 8),
        (0, 1) => (16, 16),
        (0, 2) => (32, 32),
        (0, _) => (64, 64),
        (1, 0) => (16, 8),
        (1, 1) => (32, 8),
        (1, 2) => (32, 16),
        (1, _) => (64, 32),
        (2, 0) => (8, 16),
        (2, 1) => (8, 32),
        (2, 2) => (16, 32),
        _ => (32, 64),
    }
}

/// Reparseia os 128 OBJ uma vez por mudança de OAM (task 50).
/// Desabilitados e modo proibido ficam fora; a ordem de OAM (que
/// decide orçamento e empate) é preservada.
fn rebuild_obj_list(bus: &mut Bus) {
    bus.obj_list.clear();
    for i in 0..128usize {
        let off = i * 8;
        let attr0 = read_u16_at(&*bus.oam, off);
        let attr1 = read_u16_at(&*bus.oam, off + 2);
        let attr2 = read_u16_at(&*bus.oam, off + 4);
        let affine = attr0 & 0x0100 != 0;
        let double_size = attr0 & 0x0200 != 0;
        if !affine && double_size {
            continue;
        }
        let mode = (attr0 >> 10) & 3;
        if mode == 3 {
            continue;
        }
        let (w, h) = obj_size((attr0 >> 14) & 3, (attr1 >> 14) & 3);
        let (bw, bh) = if affine && double_size { (w * 2, h * 2) } else { (w, h) };
        let mut y = (attr0 & 0xFF) as i32;
        if y >= 160 { y -= 256; }
        let mut x = (attr1 & 0x1FF) as i32;
        if x >= 240 { x -= 512; }
        bus.obj_list.push(ObjEntry {
            x,
            y,
            w,
            h,
            bw,
            bh,
            affine,
            mosaic: attr0 & 0x1000 != 0,
            color256: attr0 & 0x2000 != 0,
            mode,
            priority: ((attr2 >> 10) & 3) as u8,
            palette: (attr2 >> 12) as usize,
            tile_base: (attr2 & 0x3FF) as usize,
            flip_x: attr1 & 0x1000 != 0,
            flip_y: attr1 & 0x2000 != 0,
            group: ((attr1 >> 9) & 0x1F) as usize,
        });
    }
    bus.obj_list_dirty = false;
}

fn render_obj_scanline<const N: usize>(
    bus: &mut Bus,
    y: usize,
    dispcnt: u16,
    mosaic_h: usize,
    mosaic_v: usize,
    layers: &mut [[Pixel; N]; WIDTH],
    obj_window_mask: &mut [bool; WIDTH],
    put_pixel: &mut impl FnMut(&mut [[Pixel; N]; WIDTH], usize, Pixel),
) {
    if bus.obj_list_dirty {
        rebuild_obj_list(bus);
    }
    let one_dim = dispcnt & 0x0040 != 0;
    let mode = dispcnt & 7;
    let obj_base = if mode >= 3 { 0x1_4000 } else { 0x1_0000 };
    // Limite de OBJ por scanline (task 19): ~1210 ciclos de avaliação
    // por linha (954 no HBlank forçado); coluna custa 1, afim custa 2.
    let mut obj_budget: i32 = if dispcnt & 0x0020 != 0 { 954 } else { 1210 };
    // Copia a lista (Copy, tipicamente dezenas) pra não segurar o
    // empréstimo do bus enquanto compõe.
    let mut entries = [ObjEntry {
        x: 0, y: 0, w: 0, h: 0, bw: 0, bh: 0, affine: false, mosaic: false,
        color256: false, mode: 0, priority: 0, palette: 0, tile_base: 0,
        flip_x: false, flip_y: false, group: 0,
    }; 128];
    let count = bus.obj_list.len();
    entries[..count].copy_from_slice(&bus.obj_list);
    for e in &entries[..count] {
        let sample_y = if e.mosaic { y - (y % mosaic_v) } else { y } as i32;
        if sample_y < e.y || sample_y >= e.y + e.bh as i32 {
            continue;
        }
        obj_budget -= e.bw as i32 * if e.affine { 2 } else { 1 };
        if obj_budget < 0 {
            break;
        }
        // Recorte horizontal uma vez, não por pixel.
        let sx_start = (-e.x).max(0) as usize;
        let sx_end = e.bw.min((WIDTH as i32 - e.x).max(0) as usize);
        if sx_start >= sx_end {
            continue;
        }
        if !e.affine {
            // Caminho comum (task 50): linha de tile fixa, sem divisão
            // por pixel; offset do tile só muda a cada 8 colunas.
            let mut ty = (sample_y - e.y) as usize;
            if e.flip_y {
                ty = e.h - 1 - ty;
            }
            let tile_y = ty >> 3;
            let row_in_tile = ty & 7;
            let mut cached_tile_x = usize::MAX;
            let mut tile_off = 0usize;
            for sx in sx_start..sx_end {
                let sample_sx = if e.mosaic { sx - (sx % mosaic_h) } else { sx };
                let tx = if e.flip_x { e.w - 1 - sample_sx } else { sample_sx };
                let tile_x = tx >> 3;
                if tile_x != cached_tile_x {
                    cached_tile_x = tile_x;
                    let tile = if one_dim {
                        if e.color256 {
                            e.tile_base + (tile_y * (e.w >> 3) + tile_x) * 2
                        } else {
                            e.tile_base + tile_y * (e.w >> 3) + tile_x
                        }
                    } else if e.color256 {
                        (e.tile_base & !1) + tile_y * 32 + tile_x * 2
                    } else {
                        e.tile_base + tile_y * 32 + tile_x
                    };
                    tile_off = obj_base + tile * 32;
                }
                let idx = if e.color256 {
                    let off = tile_off + row_in_tile * 8 + (tx & 7);
                    if off >= bus.vram.len() {
                        continue;
                    }
                    let v = bus.vram[off] as usize;
                    if v == 0 { continue; }
                    256 + v
                } else {
                    let off = tile_off + row_in_tile * 4 + ((tx & 7) >> 1);
                    if off >= bus.vram.len() {
                        continue;
                    }
                    let byte = bus.vram[off];
                    let nib = if tx & 1 == 0 { byte & 0xF } else { byte >> 4 };
                    if nib == 0 {
                        continue;
                    }
                    256 + e.palette * 16 + nib as usize
                };
                let screen_x = (e.x + sx as i32) as usize;
                if e.mode == 2 {
                    obj_window_mask[screen_x] = true;
                    continue;
                }
                put_pixel(layers, screen_x, Pixel {
                    color: palette_color(bus, idx),
                    priority: e.priority,
                    layer: 4,
                    semi_transparent: e.mode == 1,
                });
            }
            continue;
        }
        // Afim: matriz lida ao vivo da OAM (pode mudar sem mudar attr).
        let get = |bus: &Bus, idx: usize| -> i32 {
            let o = e.group * 32 + idx * 8 + 6;
            read_u16_at(&*bus.oam, o) as i16 as i32
        };
        let (pa, pb, pc, pd) = (get(bus, 0), get(bus, 1), get(bus, 2), get(bus, 3));
        let cy = sample_y - e.y - (e.bh / 2) as i32;
        for sx in sx_start..sx_end {
            let sample_sx = if e.mosaic { sx - (sx % mosaic_h) } else { sx };
            let cx = sample_sx as i32 - (e.bw / 2) as i32;
            let tx = ((pa * cx + pb * cy) >> 8) + (e.w / 2) as i32;
            let ty = ((pc * cx + pd * cy) >> 8) + (e.h / 2) as i32;
            if tx < 0 || ty < 0 || tx >= e.w as i32 || ty >= e.h as i32 {
                continue;
            }
            let (tx, ty) = (tx as usize, ty as usize);
            let tile_x = tx >> 3;
            let tile_y = ty >> 3;
            let tile = if one_dim {
                if e.color256 {
                    e.tile_base + (tile_y * (e.w >> 3) + tile_x) * 2
                } else {
                    e.tile_base + tile_y * (e.w >> 3) + tile_x
                }
            } else if e.color256 {
                (e.tile_base & !1) + tile_y * 32 + tile_x * 2
            } else {
                e.tile_base + tile_y * 32 + tile_x
            };
            let idx = if e.color256 {
                let off = obj_base + tile * 32 + (ty & 7) * 8 + (tx & 7);
                if off >= bus.vram.len() {
                    continue;
                }
                let v = bus.vram[off] as usize;
                if v == 0 { continue; }
                256 + v
            } else {
                let off = obj_base + tile * 32 + (ty & 7) * 4 + ((tx & 7) >> 1);
                if off >= bus.vram.len() {
                    continue;
                }
                let byte = bus.vram[off];
                let nib = if tx & 1 == 0 { byte & 0xF } else { byte >> 4 };
                if nib == 0 {
                    continue;
                }
                256 + e.palette * 16 + nib as usize
            };
            let screen_x = (e.x + sx as i32) as usize;
            if e.mode == 2 {
                obj_window_mask[screen_x] = true;
                continue;
            }
            put_pixel(layers, screen_x, Pixel {
                color: palette_color(bus, idx),
                priority: e.priority,
                layer: 4,
                semi_transparent: e.mode == 1,
            });
        }
    }
}

// ============================== ÁUDIO (PSG + DirectSound) ==============================
//
// PSG fiel (v0.7.0): comportamento portado do core Kotlin corrigido
// (GbaAudioEngine.kt) e do APU GB deste projeto (src/apu.rs), mas
// orientado a ciclos de CPU do GBA (16,777216 MHz = 4x o clock do GB,
// então os períodos em ciclos são 4x os T-cycles do GB):
// - frame sequencer de 512 Hz: length 256 Hz, sweep 128 Hz, envelope 64 Hz
// - envelope (volume inicial, direção, período), length counters com
//   quirk de extra clock em passo ímpar, sweep com shadow register,
//   overflow e quirk do negate, duty 12,5/25/50/75%
// - canal wave com DAC, volume 0/25/50/75(force)/100%, dois bancos de
//   wave RAM (32 ou 64 amostras)
// - ruído com LFSR 15/7 bits e clock real pelo divisor/shift
// DirectSound FIFO/timer/DMA continua como estava.

const PSG_DUTY: [[u8; 8]; 4] = [
    [0, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 0, 0, 1],
    [1, 0, 0, 0, 0, 1, 1, 1],
    [0, 1, 1, 1, 1, 1, 1, 0],
];

struct Sound {
    // Canal 1 (quadrada + sweep) e 2 (quadrada). Os campos ch*_vol são o
    // volume corrente do envelope; ch*_phase é o timer de duty em ciclos.
    ch1_freq: u32,
    ch1_phase: u32,
    ch1_vol: i32,
    ch1_duty: u32,
    ch1_len: u32,
    ch1_enabled: bool,
    ch2_freq: u32,
    ch2_phase: u32,
    ch2_vol: i32,
    ch2_duty: u32,
    ch2_len: u32,
    ch2_enabled: bool,
    // Canal 3 (wave). ch3_phase é o timer de amostra em ciclos.
    ch3_freq: u32,
    ch3_phase: u32,
    ch3_len: u32,
    ch3_enabled: bool,
    ch3_pos: u32,
    // Canal 4 (ruído). ch4_phase é o timer do LFSR em ciclos.
    ch4_lfsr: u16,
    ch4_phase: u32,
    ch4_vol: i32,
    ch4_len: u32,
    ch4_enabled: bool,
    wave_ram: [u8; 16],
    wave_ram_b: [u8; 16],
    ds_current: [i8; 2],
    sample_acc: u32,
    // Estado interno do PSG (extensão do savestate, ver state.rs)
    dac_on: [bool; 4],
    len_enable: [bool; 4],
    env_timer: [u32; 4],
    duty_pos: [u32; 2],
    sweep_timer: u32,
    sweep_shadow: u32,
    sweep_enabled: bool,
    sweep_negate_used: bool,
    frame_seq_timer: u32,
    frame_seq_step: u32,
    master_on: bool,
    // Registradores relidos no trigger/clock sem acesso a io:
    // envelope H dos canais 1/2/4, sweep, SOUND3CNT_L e SOUND4CNT_H.
    pending_env: [u16; 4],
    pending_sweep: u16,
    pending_wave: u16,
    pending_noise: u16,
}

impl Sound {
    #[inline]
    fn samples_due(&mut self, cycles: u32) -> u32 {
        let phase = self.sample_acc as u64 + cycles as u64 * SAMPLE_RATE;
        self.sample_acc = (phase % CPU_HZ) as u32;
        (phase / CPU_HZ) as u32
    }

    fn new() -> Self {
        Self {
            ch1_freq: 0, ch1_phase: 0, ch1_vol: 0, ch1_duty: 2, ch1_len: 0, ch1_enabled: false,
            ch2_freq: 0, ch2_phase: 0, ch2_vol: 0, ch2_duty: 2, ch2_len: 0, ch2_enabled: false,
            ch3_freq: 0, ch3_phase: 0, ch3_len: 0, ch3_enabled: false, ch3_pos: 0,
            ch4_lfsr: 0x7FFF, ch4_phase: 0, ch4_vol: 0, ch4_len: 0, ch4_enabled: false,
            wave_ram: [0; 16],
            wave_ram_b: [0; 16],
            ds_current: [0; 2],
            sample_acc: 0,
            dac_on: [false; 4],
            len_enable: [false; 4],
            env_timer: [0; 4],
            duty_pos: [0; 2],
            sweep_timer: 0,
            sweep_shadow: 0,
            sweep_enabled: false,
            sweep_negate_used: false,
            frame_seq_timer: 0,
            frame_seq_step: 0,
            master_on: false,
            pending_env: [0; 4],
            pending_sweep: 0,
            pending_wave: 0,
            pending_noise: 0,
        }
    }

    fn read(&self, off: usize, io: &[u8; 0x400]) -> u8 {
        // Máscaras de leitura GBATEK: a maioria dos registradores PSG é
        // write-only; SOUNDCNT_X devolve master + status dos canais.
        let v = u16::from_le_bytes([io[off & !1], io[(off & !1) + 1]]);
        let masked: u16 = match off & !1 {
            0x060 => v & 0x007F,                    // sweep
            0x062 | 0x068 => v & 0x00C0,            // só duty
            0x064 | 0x06C | 0x074 => v & 0x4000,    // só length enable
            0x070 => v & 0x00E0,                    // banco/modo/DAC wave
            0x072 => v & 0xE000,                    // volume wave
            0x078 => 0,
            0x07C => v & 0x00FF,                    // divisor/shift/largura ruído
            0x084 => {
                (v & 0x0080)
                    | self.ch1_enabled as u16
                    | (self.ch2_enabled as u16) << 1
                    | (self.ch3_enabled as u16) << 2
                    | (self.ch4_enabled as u16) << 3
            }
            0x090..=0x09E => {
                let i = (off - 0x090) & 0xF;
                return self.cpu_wave_bank(io)[i];
            }
            _ => v,
        };
        if off & 1 == 0 {
            masked as u8
        } else {
            (masked >> 8) as u8
        }
    }

    /// Banco da wave RAM acessível pela CPU: em modo dois bancos é o
    /// banco que NÃO está tocando; em modo um banco, o selecionado.
    fn cpu_wave_bank<'a>(&'a self, io: &[u8; 0x400]) -> &'a [u8; 16] {
        let cnt_l = io[0x070];
        let bank = (cnt_l >> 5) & 1;
        let two_banks = cnt_l & 0x40 != 0;
        let cpu_bank = if two_banks { bank ^ 1 } else { bank };
        if cpu_bank == 0 {
            &self.wave_ram
        } else {
            &self.wave_ram_b
        }
    }

    fn cpu_wave_bank_mut(&mut self, bank: u8, two_banks: bool) -> &mut [u8; 16] {
        let cpu_bank = if two_banks { bank ^ 1 } else { bank };
        if cpu_bank == 0 {
            &mut self.wave_ram
        } else {
            &mut self.wave_ram_b
        }
    }

    /// Ligar o length num passo ímpar do frame sequencer (o próximo
    /// passo não clocka length) clocka o length na hora — quirk do
    /// hardware, igual ao APU GB (task 21).
    fn set_len_enable(&mut self, ch: usize, enable: bool, trigger: bool) {
        if enable && !self.len_enable[ch] && self.frame_seq_step % 2 == 1 {
            let (len, enabled) = match ch {
                0 => (&mut self.ch1_len, &mut self.ch1_enabled),
                1 => (&mut self.ch2_len, &mut self.ch2_enabled),
                2 => (&mut self.ch3_len, &mut self.ch3_enabled),
                _ => (&mut self.ch4_len, &mut self.ch4_enabled),
            };
            if *len > 0 {
                *len -= 1;
                if *len == 0 && !trigger {
                    *enabled = false;
                }
            }
        }
        self.len_enable[ch] = enable;
    }

    fn trigger_square(&mut self, ch: usize, env: u16) {
        let (enabled, len, vol, phase, freq) = if ch == 0 {
            (
                &mut self.ch1_enabled, &mut self.ch1_len, &mut self.ch1_vol,
                &mut self.ch1_phase, self.ch1_freq,
            )
        } else {
            (
                &mut self.ch2_enabled, &mut self.ch2_len, &mut self.ch2_vol,
                &mut self.ch2_phase, self.ch2_freq,
            )
        };
        *enabled = self.dac_on[ch];
        if *len == 0 {
            *len = if self.len_enable[ch] && self.frame_seq_step % 2 == 1 {
                63
            } else {
                64
            };
        }
        *phase = (2048 - freq) * 16;
        *vol = (env >> 12) as i32 & 0xF;
        self.env_timer[ch] = ((env >> 8) & 7).max(1) as u32;
        if ch == 0 {
            // Sweep: shadow = freq, timer = período, cálculo imediato se
            // shift != 0 (pode desligar por overflow já no trigger).
            // O registrador de sweep é lido de novo no clock; aqui só
            // preparamos o estado com o valor guardado em sweep_shadow.
            self.sweep_shadow = self.ch1_freq;
            self.sweep_negate_used = false;
        }
    }

    fn sweep_calc(&mut self, sweep: u16) -> u32 {
        let shift = sweep & 7;
        let delta = self.sweep_shadow >> shift;
        let new_freq = if sweep & 0x0008 != 0 {
            self.sweep_negate_used = true;
            self.sweep_shadow.wrapping_sub(delta)
        } else {
            self.sweep_shadow.wrapping_add(delta)
        };
        if new_freq > 2047 {
            self.ch1_enabled = false;
        }
        new_freq
    }

    fn write(&mut self, off: usize, val: u16, fifo: &mut [VecDeque<i8>; 2]) {
        match off {
            0x060 => {
                // SOUND1CNT_L: sweep. Limpar o negate depois de ele ter
                // sido usado desliga o canal 1 (quirk do hardware).
                if val & 0x0008 == 0 && self.sweep_negate_used {
                    self.ch1_enabled = false;
                }
            }
            0x062 => {
                // SOUND1CNT_H: duty/length/envelope. DAC liga se volume
                // inicial ou direção do envelope estiverem setados.
                self.ch1_duty = (val >> 6) as u32 & 3;
                self.ch1_len = 64 - (val & 0x3F) as u32;
                self.dac_on[0] = val & 0xF800 != 0;
                if !self.dac_on[0] {
                    self.ch1_enabled = false;
                }
            }
            0x064 => {
                // SOUND1CNT_X: frequência/trigger/length enable
                self.ch1_freq = val as u32 & 0x7FF;
                let trigger = val & 0x8000 != 0;
                self.set_len_enable(0, val & 0x4000 != 0, trigger);
                if trigger {
                    // envelope vem do registrador H, guardado pelo chamador
                    // em io; aqui usamos o volume inicial via env_timer —
                    // ver write_env abaixo.
                    self.trigger_square(0, self.pending_env[0]);
                    let sweep = self.pending_sweep;
                    self.sweep_timer = ((sweep >> 4) & 7).max(1) as u32;
                    self.sweep_enabled = (sweep >> 4) & 7 != 0 || sweep & 7 != 0;
                    if sweep & 7 != 0 {
                        self.sweep_calc(sweep);
                    }
                }
            }
            0x068 => {
                self.ch2_duty = (val >> 6) as u32 & 3;
                self.ch2_len = 64 - (val & 0x3F) as u32;
                self.dac_on[1] = val & 0xF800 != 0;
                if !self.dac_on[1] {
                    self.ch2_enabled = false;
                }
            }
            0x06C => {
                self.ch2_freq = val as u32 & 0x7FF;
                let trigger = val & 0x8000 != 0;
                self.set_len_enable(1, val & 0x4000 != 0, trigger);
                if trigger {
                    self.trigger_square(1, self.pending_env[1]);
                }
            }
            0x070 => {
                // SOUND3CNT_L: DAC wave (bit7), modo dois bancos (bit6),
                // banco (bit5) — banco/modo lidos de io na hora do uso.
                self.dac_on[2] = val & 0x0080 != 0;
                if !self.dac_on[2] {
                    self.ch3_enabled = false;
                }
            }
            0x072 => {
                // SOUND3CNT_H: length (byte baixo) + volume (bits 13-15)
                self.ch3_len = 256 - (val & 0xFF) as u32;
            }
            0x074 => {
                self.ch3_freq = val as u32 & 0x7FF;
                let trigger = val & 0x8000 != 0;
                self.set_len_enable(2, val & 0x4000 != 0, trigger);
                if trigger {
                    self.ch3_enabled = self.dac_on[2];
                    if self.ch3_len == 0 {
                        self.ch3_len = if self.len_enable[2]
                            && self.frame_seq_step % 2 == 1
                        {
                            255
                        } else {
                            256
                        };
                    }
                    self.ch3_phase = (2048 - self.ch3_freq) * 8;
                    self.ch3_pos = 0;
                }
            }
            0x078 => {
                // SOUND4CNT_L: length/envelope do ruído
                self.ch4_len = 64 - (val & 0x3F) as u32;
                self.dac_on[3] = val & 0xF800 != 0;
                if !self.dac_on[3] {
                    self.ch4_enabled = false;
                }
            }
            0x07C => {
                // SOUND4CNT_H: divisor/shift/largura + trigger/length
                let trigger = val & 0x8000 != 0;
                self.set_len_enable(3, val & 0x4000 != 0, trigger);
                if trigger {
                    self.ch4_enabled = self.dac_on[3];
                    if self.ch4_len == 0 {
                        self.ch4_len = if self.len_enable[3]
                            && self.frame_seq_step % 2 == 1
                        {
                            63
                        } else {
                            64
                        };
                    }
                    self.ch4_phase = Self::noise_period(val);
                    self.ch4_lfsr = 0x7FFF;
                    self.ch4_vol = (self.pending_env[3] >> 12) as i32 & 0xF;
                    self.env_timer[3] = ((self.pending_env[3] >> 8) & 7).max(1) as u32;
                }
            }
            0x082 => {
                // SOUNDCNT_H: reset de FIFO
                if val & 0x0800 != 0 {
                    fifo[0].clear();
                }
                if val & 0x8000 != 0 {
                    fifo[1].clear();
                }
            }
            0x084 => {
                // SOUNDCNT_X: master on/off. Desligar apaga os canais PSG
                // e reseta o frame sequencer (DirectSound também para,
                // pois sample() devolve silêncio sem master).
                let on = val & 0x0080 != 0;
                if on && !self.master_on {
                    self.frame_seq_step = 0;
                    self.frame_seq_timer = 0;
                }
                if !on {
                    self.ch1_enabled = false;
                    self.ch2_enabled = false;
                    self.ch3_enabled = false;
                    self.ch4_enabled = false;
                }
                self.master_on = on;
            }
            0x090..=0x09E => {
                // Wave RAM: banco acessível pela CPU depende de
                // SOUND3CNT_L, que o chamador já gravou em io — mas aqui
                // não temos io; o banco corrente vem de pending_wave.
                let i = (off - 0x090) & 0xF;
                let bank = self.pending_wave;
                let ram = self.cpu_wave_bank_mut(
                    (bank >> 5) as u8 & 1,
                    bank & 0x40 != 0,
                );
                ram[i] = val as u8;
                if i + 1 < 16 {
                    ram[i + 1] = (val >> 8) as u8;
                }
            }
            0x0A0 | 0x0A2 => {
                for b in val.to_le_bytes() {
                    fifo[0].push_back(b as i8);
                }
            }
            0x0A4 | 0x0A6 => {
                for b in val.to_le_bytes() {
                    fifo[1].push_back(b as i8);
                }
            }
            _ => {}
        }
        // Guarda registradores que o trigger/clock precisam reler sem io.
        match off {
            0x060 => self.pending_sweep = val,
            0x062 => self.pending_env[0] = val,
            0x068 => self.pending_env[1] = val,
            0x070 => self.pending_wave = val,
            0x078 => self.pending_env[3] = val,
            0x07C => self.pending_noise = val,
            _ => {}
        }
    }

    fn noise_period(cnt: u16) -> u32 {
        let divisor = [8u32, 16, 32, 48, 64, 80, 96, 112][(cnt & 7) as usize];
        // GB: divisor << shift T-cycles; GBA roda a 4x esse clock.
        (divisor << ((cnt >> 4) & 0xF)) * 4
    }

    fn clock_length(&mut self) {
        macro_rules! len {
            ($ch:expr, $len:ident, $enabled:ident) => {
                if self.len_enable[$ch] && self.$len > 0 {
                    self.$len -= 1;
                    if self.$len == 0 {
                        self.$enabled = false;
                    }
                }
            };
        }
        len!(0, ch1_len, ch1_enabled);
        len!(1, ch2_len, ch2_enabled);
        len!(2, ch3_len, ch3_enabled);
        len!(3, ch4_len, ch4_enabled);
    }

    fn clock_sweep(&mut self) {
        if !self.sweep_enabled {
            return;
        }
        if self.sweep_timer > 0 {
            self.sweep_timer -= 1;
        }
        if self.sweep_timer == 0 {
            let sweep = self.pending_sweep;
            let period = (sweep >> 4) & 7;
            self.sweep_timer = period.max(1) as u32;
            if period != 0 && sweep & 7 != 0 {
                let new_freq = self.sweep_calc(sweep);
                if new_freq <= 2047 {
                    self.sweep_shadow = new_freq;
                    self.ch1_freq = new_freq;
                    self.sweep_calc(sweep); // 2º cálculo só checa overflow
                }
            }
        }
    }

    fn clock_envelope(&mut self) {
        fn env(volume: &mut i32, timer: &mut u32, reg: u16) {
            let period = (reg >> 8) & 7;
            if period == 0 {
                return;
            }
            if *timer > 0 {
                *timer -= 1;
            }
            if *timer == 0 {
                *timer = period as u32;
                if reg & 0x0800 != 0 {
                    if *volume < 15 {
                        *volume += 1;
                    }
                } else if *volume > 0 {
                    *volume -= 1;
                }
            }
        }
        let (e1, e2, e4) = (self.pending_env[0], self.pending_env[1], self.pending_env[3]);
        env(&mut self.ch1_vol, &mut self.env_timer[0], e1);
        env(&mut self.ch2_vol, &mut self.env_timer[1], e2);
        env(&mut self.ch4_vol, &mut self.env_timer[3], e4);
    }

    /// Avança `cycles` ciclos de CPU gerando amostras estéreo em `out`.
    /// Orientado a eventos: pula pro próximo vencimento (frame
    /// sequencer, timer de canal ou próxima amostra), igual ao APU GB.
    #[inline]
    fn tick(&mut self, cycles: u32, io: &[u8; 0x400], out: &mut Vec<i16>) {
        // Caminho rápido: sem master, só silêncio (contagem fracionária
        // continua exata via samples_due).
        if !self.master_on {
            for _ in 0..self.samples_due(cycles) {
                out.push(0);
                out.push(0);
            }
            return;
        }
        // Master ligado mas nenhum canal PSG ativo: avança o frame
        // sequencer em bloco e repete a amostra (DirectSound constante).
        if !self.ch1_enabled && !self.ch2_enabled && !self.ch3_enabled && !self.ch4_enabled {
            let total = self.frame_seq_timer + cycles;
            let steps = total / 32768;
            self.frame_seq_timer = total % 32768;
            self.frame_seq_step = (self.frame_seq_step + steps) % 8;
            let (l, r) = self.sample(io);
            for _ in 0..self.samples_due(cycles) {
                out.push(l);
                out.push(r);
            }
            return;
        }
        let mut remaining = cycles;
        while remaining > 0 {
            let mut chunk = remaining;
            if self.master_on {
                chunk = chunk.min(32768 - self.frame_seq_timer);
                for timer in [
                    self.ch1_phase, self.ch2_phase,
                    self.ch3_phase, self.ch4_phase,
                ] {
                    if timer > 0 {
                        chunk = chunk.min(timer);
                    }
                }
            }
            let to_sample =
                ((CPU_HZ as u32 - self.sample_acc) as u64).div_ceil(SAMPLE_RATE) as u32;
            chunk = chunk.min(to_sample.max(1));
            remaining -= chunk;

            if self.master_on {
                self.frame_seq_timer += chunk;
                if self.frame_seq_timer >= 32768 {
                    self.frame_seq_timer = 0;
                    match self.frame_seq_step {
                        0 | 4 => self.clock_length(),
                        2 | 6 => {
                            self.clock_length();
                            self.clock_sweep();
                        }
                        7 => self.clock_envelope(),
                        _ => {}
                    }
                    self.frame_seq_step = (self.frame_seq_step + 1) % 8;
                }
                // Quadradas: passo de duty a cada (2048-freq)*16 ciclos
                // (freq = 131072/(2048-freq) Hz).
                if self.ch1_phase > 0 {
                    self.ch1_phase -= chunk.min(self.ch1_phase);
                    if self.ch1_phase == 0 {
                        self.ch1_phase = (2048 - self.ch1_freq) * 16;
                        self.duty_pos[0] = (self.duty_pos[0] + 1) % 8;
                    }
                }
                if self.ch2_phase > 0 {
                    self.ch2_phase -= chunk.min(self.ch2_phase);
                    if self.ch2_phase == 0 {
                        self.ch2_phase = (2048 - self.ch2_freq) * 16;
                        self.duty_pos[1] = (self.duty_pos[1] + 1) % 8;
                    }
                }
                // Wave: amostra a cada (2048-freq)*8 ciclos.
                if self.ch3_phase > 0 {
                    self.ch3_phase -= chunk.min(self.ch3_phase);
                    if self.ch3_phase == 0 {
                        self.ch3_phase = (2048 - self.ch3_freq) * 8;
                        let two_banks = self.pending_wave & 0x40 != 0;
                        let total = if two_banks { 64 } else { 32 };
                        self.ch3_pos = (self.ch3_pos + 1) % total;
                    }
                }
                // Ruído: LFSR no clock do divisor/shift.
                if self.ch4_phase > 0 {
                    self.ch4_phase -= chunk.min(self.ch4_phase);
                    if self.ch4_phase == 0 {
                        self.ch4_phase = Self::noise_period(self.pending_noise);
                        let bit = (self.ch4_lfsr & 1) ^ ((self.ch4_lfsr >> 1) & 1);
                        self.ch4_lfsr = (self.ch4_lfsr >> 1) | (bit << 14);
                        if self.pending_noise & 0x0008 != 0 {
                            self.ch4_lfsr = (self.ch4_lfsr & !0x40) | (bit << 6);
                        }
                    }
                }
            }
            self.sample_acc += chunk * SAMPLE_RATE as u32;
            if self.sample_acc >= CPU_HZ as u32 {
                self.sample_acc -= CPU_HZ as u32;
                let (l, r) = self.sample(io);
                out.push(l);
                out.push(r);
            }
        }
    }

    fn sample(&mut self, io: &[u8; 0x400]) -> (i16, i16) {
        let sndcnt_l = u16::from_le_bytes([io[0x080], io[0x081]]);
        let sndcnt_h = u16::from_le_bytes([io[0x082], io[0x083]]);
        if !self.master_on {
            return (0, 0);
        }
        let master_l = ((sndcnt_l >> 4) & 7) as i32 + 1;
        let master_r = (sndcnt_l & 7) as i32 + 1;
        // SOUNDCNT_L: bits 8-11 = canais direita, 12-15 = esquerda.
        let mut psg = [0i32; 2]; // L, R
        let mut add_ch = |ch: usize, v: i32| {
            if sndcnt_l & (0x0100 << ch) != 0 {
                psg[1] += v;
            }
            if sndcnt_l & (0x1000 << ch) != 0 {
                psg[0] += v;
            }
        };
        if self.ch1_enabled && self.dac_on[0] {
            let on = PSG_DUTY[self.ch1_duty as usize][self.duty_pos[0] as usize] != 0;
            add_ch(0, if on { self.ch1_vol } else { -self.ch1_vol });
        }
        if self.ch2_enabled && self.dac_on[1] {
            let on = PSG_DUTY[self.ch2_duty as usize][self.duty_pos[1] as usize] != 0;
            add_ch(1, if on { self.ch2_vol } else { -self.ch2_vol });
        }
        if self.ch3_enabled && self.dac_on[2] {
            let cnt_h = u16::from_le_bytes([io[0x072], io[0x073]]);
            let vol_code = (cnt_h >> 13) & 3;
            let force_75 = cnt_h & 0x8000 != 0;
            // escala em quartos: 0, 4 (100%), 2 (50%), 1 (25%), 3 (75%)
            let scale = if force_75 {
                3
            } else {
                [0, 4, 2, 1][vol_code as usize]
            };
            if scale != 0 {
                let two_banks = self.pending_wave & 0x40 != 0;
                let bank = (self.pending_wave >> 5) & 1;
                let idx = self.ch3_pos as usize;
                let ram = if two_banks {
                    // 64 amostras: começa no banco selecionado e segue
                    // pro outro.
                    let first = if bank == 0 { &self.wave_ram } else { &self.wave_ram_b };
                    let second = if bank == 0 { &self.wave_ram_b } else { &self.wave_ram };
                    if idx < 32 { first } else { second }
                } else if bank == 0 {
                    &self.wave_ram
                } else {
                    &self.wave_ram_b
                };
                let byte = ram[(idx % 32) / 2];
                let nib = if idx % 2 == 0 { byte >> 4 } else { byte & 0xF } as i32;
                add_ch(2, (nib - 8) * scale / 2);
            }
        }
        if self.ch4_enabled && self.dac_on[3] {
            let on = self.ch4_lfsr & 1 == 0;
            add_ch(3, if on { self.ch4_vol } else { -self.ch4_vol });
        }
        let psg_vol = [25, 50, 100][(sndcnt_h & 3) as usize];
        let mut left = psg[0] * master_l * psg_vol / 100 * 12;
        let mut right = psg[1] * master_r * psg_vol / 100 * 12;
        // DirectSound
        for fifo_idx in 0..2 {
            let (enable_r, enable_l, vol_full) = if fifo_idx == 0 {
                (sndcnt_h & 0x0100 != 0, sndcnt_h & 0x0200 != 0, sndcnt_h & 0x0004 != 0)
            } else {
                (sndcnt_h & 0x1000 != 0, sndcnt_h & 0x2000 != 0, sndcnt_h & 0x0008 != 0)
            };
            let v = self.ds_current[fifo_idx] as i32 * if vol_full { 256 } else { 128 };
            if enable_l {
                left += v;
            }
            if enable_r {
                right += v;
            }
        }
        (
            left.clamp(-32768, 32767) as i16,
            right.clamp(-32768, 32767) as i16,
        )
    }
}

// ============================== SISTEMA + CHEATS ==============================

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
    cpu: Cpu,
    bus: Bus,
    fb: Vec<u32>,
    audio: Vec<i16>,
    audio_spare: Vec<i16>,
    cheats: Vec<CheatWrite>,
    title: String,
    input: Input,
    skip_render: bool,
}

impl Gba {
    pub fn new(rom: Vec<u8>) -> Self {
        Self::new_arc(rom.into())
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
        }
    }

    fn tick_audio_rtc(&mut self, cycles: u32) {
        let stamp = self.bus.profile.begin();
        if self.bus.rtc.tick(cycles) { self.bus.request_irq(0x2000); }
        self.bus.sound.tick(cycles, &self.bus.io, &mut self.audio);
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
            self.bus.save.resize(data.len(), 0xff);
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
            let mut step = 0u32;
            while step < budget {
                step += self.cpu.step(&mut self.bus).max(1);
            }
            cycles += step;
            line_cycles += step;
            pending_tick += step;
            if pending_tick >= 512 {
                let chunk = std::mem::take(&mut pending_tick);
                self.tick_audio_rtc(chunk);
            }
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
            }
            if line_cycles >= CYCLES_PER_LINE {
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
        let mut out = Vec::new();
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
        self.restore_state(data).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom_with(code: &[u32]) -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        // header mínimo: entry branch + logo zerado (não validamos)
        for (i, w) in code.iter().enumerate() {
            rom[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
        }
        rom
    }

    #[test]
    fn cheat_write32_fix() {
        // o bug dos probes: 02000018 0000270F compilava WRITE_16
        match compile_cheat("02000018 0000270F") {
            Some(CheatWrite::Write32(addr, val)) => {
                assert_eq!(addr, 0x0200_0018);
                assert_eq!(val, 0x270F);
            }
            other => panic!("esperava Write32, veio {other:?}"),
        }
    }

    #[test]
    fn arm_mov_add_store() {
        // MOV R0,#0x04000000; MOV R1,#0x55; STR R1,[R0,#0x200] (IE) ; B .
        let rom = rom_with(&[0xE3A0_0301, 0xE3A0_1055, 0xE580_1200, 0xEAFF_FFFE]);
        let mut gba = Gba::new(rom);
        gba.run_frame();
        assert_eq!(gba.bus.io16(0x200), 0x55);
    }

    #[test]
    fn directsound_fifo_consumed_by_timer() {
        // Programa: liga som, FIFO A nos dois lados, timer0 overflow rápido,
        // DMA1 FIFO da ROM... aqui simplifica: enche FIFO via registrador e
        // confere que o timer consome.
        let mut gba = Gba::new(rom_with(&[0xEAFF_FFFE]));
        gba.bus.write16(0x0400_0084, 0x0080); // SOUNDCNT_X on
        gba.bus.write16(0x0400_0082, 0x0304); // FIFO A L+R, volume 100%
        gba.bus.write32(0x0400_00A0, 0x1122_3344);
        gba.bus.write32(0x0400_00A0, 0x5566_7788);
        assert_eq!(gba.bus.fifo[0].len(), 8);
        gba.bus.write16(0x0400_0100, 0xFF00); // reload timer0
        gba.bus.write16(0x0400_0102, 0x0080); // timer0 on, prescale 1
        gba.run_frame();
        assert!(
            gba.bus.fifo[0].len() < 8,
            "FIFO deveria ter sido consumida, restam {}",
            gba.bus.fifo[0].len()
        );
        assert!(gba.audio.iter().any(|&s| s != 0), "áudio deveria ter amostras");
    }

    #[test]
    fn msr_flags_and_beq() {
        // MSR cpsr_f, #0x40000000 (Z); BEQ +2; MOV R0,#1; B .; MOV R0,#2; B .
        let rom = rom_with(&[0xE328_F101, 0x0A00_0001, 0xE3A0_0001, 0xEAFF_FFFE, 0xE3A0_0002, 0xEAFF_FFFE]);
        let mut gba = Gba::new(rom);
        gba.run_frame();
        assert_eq!(gba.cpu.regs[0], 2, "cpsr={:08X}", gba.cpu.cpsr);
    }

    #[test]
    fn flash64_write_and_read() {
        let mut rom = rom_with(&[0xEAFF_FFFE]);
        rom[0x1000..0x1000 + 9].copy_from_slice(b"FLASH_V12");
        let mut gba = Gba::new(rom);
        assert_eq!(gba.bus.save_kind, SaveKind::Flash64);
        gba.bus.write8(0x0E00_5555, 0xAA);
        gba.bus.write8(0x0E00_2AAA, 0x55);
        gba.bus.write8(0x0E00_5555, 0xA0);
        gba.bus.write8(0x0E00_0010, 0x42);
        assert_eq!(gba.bus.read8(0x0E00_0010), 0x42);
    }

    #[test]
    fn savestate_roundtrip() {
        let rom = rom_with(&[0xE3A0_002A, 0xEAFF_FFFE]); // MOV R0,#42; B .
        let mut gba = Gba::new(rom);
        gba.run_frame();
        let state = gba.save_state();
        let mut gba2 = Gba::new(rom_with(&[0xEAFF_FFFE]));
        assert!(!gba2.load_state(&state)); // outra ROM
        let mut gba2 = Gba::new_arc(gba.bus.rom.clone());
        assert!(gba2.load_state(&state));
        assert_eq!(gba2.cpu.regs[0], 42);
    }

    #[test]
    fn intrwait_volta_na_hora_se_flag_ja_setada() {
        // MOV R0,#0; MOV R1,#1; SWI 4 (IntrWait); MOV R2,#42; B .
        let rom = rom_with(&[
            0xE3A0_0000, 0xE3A0_1001, 0xEF04_0000, 0xE3A0_202A, 0xEAFF_FFFE,
        ]);
        let mut gba = Gba::new(rom);
        gba.bus.iwram[0x7FF8] = 1; // flag VBlank já setada
        gba.bus.set_io16(0x208, 0); // IME desligado: a BIOS tem que religar
        for _ in 0..10 {
            gba.cpu.step(&mut gba.bus);
        }
        assert_eq!(gba.cpu.regs[2], 42, "IntrWait deveria voltar na hora");
        assert_eq!(gba.bus.io16(0x208) & 1, 1, "IME religado pela BIOS");
        assert_eq!(gba.bus.iwram[0x7FF8], 0, "flag consumida");
    }

    #[test]
    fn vblank_intrwait_limpa_flag_e_espera() {
        // SWI 5 (VBlankIntrWait); MOV R2,#42; B .
        let rom = rom_with(&[0xEF05_0000, 0xE3A0_202A, 0xEAFF_FFFE]);
        let mut gba = Gba::new(rom);
        gba.bus.iwram[0x7FF8] = 1; // flag velha: não pode satisfazer a espera
        gba.cpu.step(&mut gba.bus);
        assert_eq!(gba.cpu.regs[15], 0x140, "entrou no trampolim");
        assert_eq!(gba.bus.iwram[0x7FF8], 0, "flag limpa antes de esperar");
        assert_eq!(gba.cpu.regs[13], 0x0300_7FE0, "SP do modo SVC");
        assert_eq!(gba.cpu.regs[2], 0, "ainda não voltou");
    }

    #[test]
    fn ldm_pc_com_s_restaura_thumb_sem_perder_bit1() {
        // Em modo IRQ com SPSR Thumb: LDMFD SP!,{PC}^ pra 0x08000002
        let mut gba = Gba::new(rom_with(&[0xEAFF_FFFE]));
        gba.bus.write32(0x0300_7F00, 0x0800_0003);
        gba.cpu.switch_mode(MODE_IRQ);
        gba.cpu.spsr[mode_index(MODE_IRQ)] = MODE_SYS | 0x20; // SYS + Thumb
        gba.cpu.regs[13] = 0x0300_7F00;
        gba.cpu.regs[15] = 0x0800_0100;
        // LDMFD SP!, {PC}^  (E8FD8000) direto no vetor da ROM
        let off = 0x100usize;
        let mut rom = gba.bus.rom.to_vec();
        rom[off..off + 4].copy_from_slice(&0xE8FD_8000u32.to_le_bytes());
        gba.bus.rom = rom.into();
        gba.cpu.step(&mut gba.bus);
        assert!(gba.cpu.thumb(), "voltou pra Thumb");
        assert_eq!(gba.cpu.regs[15], 0x0800_0002, "bit 1 do PC preservado");
    }



    fn psg_on(g: &mut Gba) {
        g.bus.write16(0x0400_0084, 0x0080); // SOUNDCNT_X master
        g.bus.write16(0x0400_0080, 0xFF77); // SOUNDCNT_L: tudo L+R, vol máx
        g.bus.write16(0x0400_0082, 0x0002); // SOUNDCNT_H: PSG 100%
    }

    #[test]
    fn psg_envelope_decai_e_sobe() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        psg_on(&mut g);
        // CH2: duty 50%, envelope vol 15 descendo período 1
        g.bus.write16(0x0400_0068, 0xF180);
        g.bus.write16(0x0400_006C, 0x8400); // trigger, freq 1024
        assert_eq!(g.bus.sound.ch2_vol, 15);
        // envelope clocka no passo 7 do frame sequencer (512 Hz):
        // 8 passos = 262144 ciclos pra primeira queda
        let mut out = Vec::new();
        g.bus.sound.tick(262_144, &g.bus.io, &mut out);
        assert_eq!(g.bus.sound.ch2_vol, 14, "envelope desceu 1");
        g.bus.sound.tick(262_144 * 14, &g.bus.io, &mut out);
        assert_eq!(g.bus.sound.ch2_vol, 0, "envelope chegou a zero");
        // envelope subindo: vol inicial 0 + direção up (DAC ligado)
        g.bus.write16(0x0400_0068, 0x0980);
        g.bus.write16(0x0400_006C, 0x8400);
        assert_eq!(g.bus.sound.ch2_vol, 0);
        g.bus.sound.tick(262_144, &g.bus.io, &mut out);
        assert_eq!(g.bus.sound.ch2_vol, 1, "envelope subiu 1");
    }

    #[test]
    fn psg_length_expira_e_desliga() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        psg_on(&mut g);
        // CH1: length load 62 => contador 2, envelope fixo vol 15
        g.bus.write16(0x0400_0062, 0xF0BE);
        g.bus.write16(0x0400_0064, 0xC400); // trigger + length enable
        assert!(g.bus.sound.ch1_enabled);
        assert_eq!(g.bus.sound.ch1_len, 2);
        let mut out = Vec::new();
        // length clocka a 256 Hz: 2 ticks = 131072 ciclos
        g.bus.sound.tick(131_072, &g.bus.io, &mut out);
        assert!(!g.bus.sound.ch1_enabled, "length expirou e desligou");
        // status em SOUNDCNT_X reflete canais ligados
        assert_eq!(g.bus.read8(0x0400_0084) & 0x0F, 0);
    }

    #[test]
    fn psg_sweep_sobe_e_overflow_desliga() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        psg_on(&mut g);
        // sweep período 1, shift 1, subindo; freq 1024
        g.bus.write16(0x0400_0060, 0x0011);
        g.bus.write16(0x0400_0062, 0xF080);
        g.bus.write16(0x0400_0064, 0x8400);
        let mut out = Vec::new();
        // sweep clocka a 128 Hz nos passos 2/6: primeiro em 3 passos
        g.bus.sound.tick(32768 * 3, &g.bus.io, &mut out);
        assert_eq!(g.bus.sound.ch1_freq, 1024 + 512, "sweep somou freq>>1");
        // próximo clock estoura (>2047) e desliga
        g.bus.sound.tick(32768 * 4, &g.bus.io, &mut out);
        assert!(!g.bus.sound.ch1_enabled, "overflow do sweep desligou");
    }

    #[test]
    fn psg_wave_volume_banco_e_dac() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        psg_on(&mut g);
        // wave RAM banco 0: amostras alternando F/0
        for i in 0..8 {
            g.bus.write16(0x0400_0090 + i * 2, 0xF0F0);
        }
        // DAC on, um banco (banco 0); volume 100%, length cheio
        g.bus.write16(0x0400_0070, 0x0080);
        g.bus.write16(0x0400_0072, 0x2000);
        g.bus.write16(0x0400_0074, 0x8700); // trigger freq 1792
        assert!(g.bus.sound.ch3_enabled);
        let mut out = Vec::new();
        g.bus.sound.tick(280_896, &g.bus.io, &mut out);
        assert!(out.iter().any(|&s| s > 1000), "wave audível: {:?}", &out[..8]);
        assert!(out.iter().any(|&s| s < -1000), "wave oscila");
        // volume 0 = mudo
        g.bus.write16(0x0400_0072, 0x0000);
        out.clear();
        g.bus.sound.tick(280_896, &g.bus.io, &mut out);
        assert!(out.iter().all(|&s| s == 0), "volume 0 silencia a wave");
        // DAC off desliga o canal
        g.bus.write16(0x0400_0070, 0x0000);
        assert!(!g.bus.sound.ch3_enabled);
    }

    #[test]
    fn psg_noise_lfsr_clock_e_largura() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        psg_on(&mut g);
        g.bus.write16(0x0400_0078, 0xF000); // envelope vol 15 fixo
        // divisor 8, shift 0 => período 32 ciclos; trigger
        g.bus.write16(0x0400_007C, 0x8000);
        assert!(g.bus.sound.ch4_enabled);
        assert_eq!(g.bus.sound.ch4_lfsr, 0x7FFF);
        let mut out = Vec::new();
        g.bus.sound.tick(32, &g.bus.io, &mut out);
        // bit = 1^1 = 0; lfsr = 0x3FFF
        assert_eq!(g.bus.sound.ch4_lfsr, 0x3FFF);
        g.bus.sound.tick(32 * 14, &g.bus.io, &mut out);
        assert_ne!(g.bus.sound.ch4_lfsr, 0x7FFF, "LFSR evoluiu");
        // largura 7 bits: bit6 espelha o bit calculado
        g.bus.write16(0x0400_007C, 0x8008);
        g.bus.sound.tick(32, &g.bus.io, &mut out);
        assert_eq!(g.bus.sound.ch4_lfsr & 0x40, 0, "7-bit: bit6 = xor(1,1)=0");
        // DAC off (envelope zerado) desliga
        g.bus.write16(0x0400_0078, 0x0000);
        assert!(!g.bus.sound.ch4_enabled);
    }

    #[test]
    fn fractional_sample_rate() {
        let mut s = Sound::new();
        let mut produced = 0;
        for _ in 0..15 {
            produced += s.samples_due(1_000_001);
        }
        produced += s.samples_due(16_777_216 - 15_000_015);
        assert_eq!(produced, 44_100);
        assert_eq!(s.sample_acc, 0);
    }

    #[test]
    fn state_resumes_devices_and_audio() {
        let rom = rom_with(&[0xEAFF_FFFE]);
        let mut g = Gba::new(rom.clone());
        g.bus.write16(0x0400_0084, 0x80);
        g.bus.write16(0x0400_0082, 0x0304);
        g.bus.write32(0x0400_00A0, 0x1234_5678);
        g.bus.write16(0x0400_0100, 0xff00);
        g.bus.write16(0x0400_0102, 0x81);
        g.bus.step_timers(93);
        g.bus.sound.samples_due(319);
        g.bus.sound.wave_ram[4] = 53;
        g.bus.sound.ds_current[0] = -8;
        g.bus.dma[1].internal_src = 0x0200_0020;
        g.bus.dma[1].internal_count = 28;
        g.bus.eeprom_bits = vec![1, 0, 1];
        g.bus.eeprom_read.push_back(1);
        g.bus.halted = true;
        g.bus.bg_ref[0][1] = -56;
        let state = g.save_state();
        let mut restored = Gba::new(rom);
        assert!(restored.load_state(&state));
        assert!(restored.save_state() == state);
        g.run_frame();
        restored.run_frame();
        assert!(g.audio.iter().any(|&v| v != 0));
        assert_eq!(g.audio, restored.audio);
        assert!(g.save_state() == restored.save_state());
        assert!(g.framebuffer() == restored.framebuffer());
    }

    fn rtc_bus() -> Bus {
        let mut rom = rom_with(&[0xEAFF_FFFE]);
        rom[0x100..0x108].copy_from_slice(b"SIIRTC_V");
        let mut b = Bus::new(rom.into());
        b.write16(0x0800_00C8, 1); // habilita leitura GPIO
        b.write16(0x0800_00C6, 0x7); // SCK/SIO/CS como saída
        b
    }

    fn rtc_send_byte(b: &mut Bus, byte: u8) {
        for i in 0..8 {
            let sio = (((byte >> i) & 1) << 1) as u16;
            b.write16(0x0800_00C4, 0x4 | sio); // CS=1, SCK=0
            b.write16(0x0800_00C4, 0x5 | sio); // SCK sobe: bit entra
        }
    }

    fn rtc_recv_byte(b: &mut Bus) -> u8 {
        let mut v = 0u8;
        for i in 0..8 {
            b.write16(0x0800_00C4, 0x4);
            b.write16(0x0800_00C4, 0x5);
            if b.read16(0x0800_00C4) & 2 != 0 {
                v |= 1 << i;
            }
        }
        v
    }

    fn rtc_cmd(b: &mut Bus, cmd: u8) {
        b.write16(0x0800_00C4, 0); // CS baixo: reset da transferência
        rtc_send_byte(b, cmd);
    }

    #[test]
    fn rtc_status_datetime_roundtrip() {
        let mut b = rtc_bus();
        assert!(b.rtc.present);
        // escreve datetime: 2026-12-15 ter(2) 20:40:30 em BCD
        rtc_cmd(&mut b, 0x64);
        for byte in [0x26, 0x12, 0x15, 0x02, 0x20, 0x40, 0x30] {
            rtc_send_byte(&mut b, byte);
        }
        b.write16(0x0800_00C4, 0);
        // lê de volta
        rtc_cmd(&mut b, 0x65);
        let got: Vec<u8> = (0..7).map(|_| rtc_recv_byte(&mut b)).collect();
        assert_eq!(got, vec![0x26, 0x12, 0x15, 0x02, 0x20, 0x40, 0x30]);
        b.write16(0x0800_00C4, 0);
        // time: 3 bytes
        rtc_cmd(&mut b, 0x67);
        let t: Vec<u8> = (0..3).map(|_| rtc_recv_byte(&mut b)).collect();
        assert_eq!(t, vec![0x20, 0x40, 0x30]);
        b.write16(0x0800_00C4, 0);
        // status: 24h ligado
        rtc_cmd(&mut b, 0x63);
        assert_eq!(rtc_recv_byte(&mut b) & 0x02, 0x02);
        b.write16(0x0800_00C4, 0);
        // avança 90 segundos: 20:42:00
        b.rtc.tick(CPU_HZ as u32 * 90);
        rtc_cmd(&mut b, 0x67);
        let t: Vec<u8> = (0..3).map(|_| rtc_recv_byte(&mut b)).collect();
        assert_eq!(t, vec![0x20, 0x42, 0x00]);
    }

    #[test]
    fn rtc_reset_and_absent() {
        let mut b = rtc_bus();
        // liga IRQ no status e seta alarme, depois reset limpa
        rtc_cmd(&mut b, 0x62);
        rtc_send_byte(&mut b, 0x06);
        b.write16(0x0800_00C4, 0);
        rtc_cmd(&mut b, 0x60);
        b.write16(0x0800_00C4, 0);
        rtc_cmd(&mut b, 0x63);
        assert_eq!(rtc_recv_byte(&mut b), 0x02);
        // sem SIIRTC_V: GPIO lê como ROM e escrita não quebra
        let mut plain = Bus::new(rom_with(&[0xEAFF_FFFE]).into());
        assert!(!plain.rtc.present);
        plain.write16(0x0800_00C8, 1);
        plain.write16(0x0800_00C4, 0x7);
        assert_eq!(plain.read16(0x0800_00C4), 0); // byte da ROM zerada
    }

    #[test]
    fn legacy_state_and_truncated_extension() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        let mut state = g.save_state();
        g.cpu.regs[2] = 42;
        assert!(!g.load_state(&state[..state.len() - 1]));
        assert_eq!(g.cpu.regs[2], 42);
        let mut devices = Vec::new();
        g.bus.write_devices(&mut devices);
        state.truncate(state.len() - 16);
        state[..8].copy_from_slice(b"CAPGBA02");
        assert!(g.load_state(&state));
        state.truncate(state.len() - devices.len());
        state[..8].copy_from_slice(b"CAPGBA01");
        assert!(!g.load_state(&state[..state.len() - 1]));
        assert!(g.load_state(&state));
        assert_eq!(g.cpu.regs[2], 0);
    }

    #[test]
    fn irq_resumes_pending_instruction_in_thumb_and_arm() {
        for thumb in [true, false] {
            let mut g = Gba::new(rom_with(&[0xE12F_FF1E])); // handler: BX LR
            let pc = if thumb { 0x0300_7d1e } else { 0x0300_7d20 };
            g.cpu.regs[15] = pc;
            g.cpu.set_flag(5, thumb);
            let cpsr = g.cpu.cpsr;
            g.bus.write32(0x0300_7ffc, 0x0800_0000);
            g.bus.set_io16(0x200, 1);
            g.bus.set_io16(0x208, 1);
            g.bus.request_irq(1);
            g.cpu.step(&mut g.bus);
            assert_eq!(g.cpu.mode(), MODE_IRQ);
            g.bus.set_io16(0x202, 0);
            for _ in 0..12 {
                g.cpu.step(&mut g.bus);
                if g.cpu.mode() == MODE_SYS { break; }
            }
            assert_eq!(g.cpu.cpsr, cpsr);
            assert_eq!(g.cpu.regs[15], pc);
        }
    }

    #[test]
    fn obj_wins_bg_ties_but_respects_foreground_and_transparency() {
        let mut b = Bus::new(Arc::from(&[][..]));
        b.set_io16(0, 0x1400); // BG2 e OBJ
        b.set_io16(0x0c, 0x0102); // mapa em 0x800, prioridade 2
        b.vram[0] = 0x11;
        b.vram[0x10000] = 0x01; // OBJ opaco no primeiro pixel
        b.palette[2] = 31;
        b.palette[515] = 0x7c;
        for attr in b.oam.chunks_exact_mut(8) { attr[1] = 2; }
        b.oam[1] = 0;
        b.oam[5] = 8; // prioridade 2
        let mut row = [0; WIDTH];
        render_scanline(&mut b, 0, &mut row);
        assert_eq!(row[0], palette_color(&b, 257));
        assert_eq!(row[1], palette_color(&b, 1));
        b.set_io16(0x0c, 0x0101); // BG2 em primeiro plano
        render_scanline(&mut b, 0, &mut row);
        assert_eq!(row[0], palette_color(&b, 1));
    }

    fn eeprom_transfer(b: &mut Bus, bits: &[u8]) {
        for (i, &bit) in bits.iter().enumerate() {
            b.write16(0x02000000 + 2 * i as u32, bit as u16);
        }
        b.write32(0x040000d4, 0x02000000);
        b.write32(0x040000d8, 0x0d000000);
        b.write16(0x040000dc, bits.len() as u16);
        b.write16(0x040000de, 0x8040);
    }

    #[test]
    fn dma3_eeprom_roundtrip_both_sizes() {
        for (width, block, size) in [(6, 63, 512), (14, 789, 8192)] {
            let mut g = Gba::new(b"EEPROM_V122".to_vec());
            let address: Vec<_> = (0..width).rev().map(|i| ((block >> i) & 1) as u8).collect();
            let mut bits = vec![1, 0];
            bits.extend(&address);
            let payload = 0x123456789abcdef0u64;
            bits.extend((0..64).rev().map(|i| ((payload >> i) & 1) as u8));
            bits.push(0);
            eeprom_transfer(&mut g.bus, &bits);
            assert_eq!(g.save_ram().len(), size);
            assert_eq!(
                &g.save_ram()[block * 8..block * 8 + 8],
                &payload.to_be_bytes()
            );
            let mut other = Gba::new(b"EEPROM_V122".to_vec());
            other.load_save_ram(g.save_ram());
            let mut read = vec![1, 1];
            read.extend(&address);
            read.push(0);
            eeprom_transfer(&mut other.bus, &read);
            for _ in 0..4 {
                assert_eq!(other.bus.read16(0x0d000000), 0);
            }
            let value = (0..64).fold(0u64, |v, _| v << 1 | other.bus.read16(0x0d000000) as u64);
            assert_eq!(value, payload);
            assert_eq!(other.bus.read16(0x0d000000), 1);
            assert!(g.load_state(&other.save_state()));
        }
    }

    #[test]
    fn eeprom_does_not_shadow_rom_or_truncate_legacy_data() {
        let mut b = Bus::new(b"EEPROM_V122".to_vec().into());
        assert!(!b.is_eeprom_addr(0x09000000));
        assert!(!b.is_eeprom_addr(0x0c000000));
        assert_eq!(b.read8(0x0c000000), b'E');
        b.save[777] = 33;
        eeprom_transfer(&mut b, &[1, 1, 0, 0, 0, 0, 0, 0, 0]);
        assert_eq!(b.save[777], 33);
        let mut big = b.rom.to_vec();
        big.resize(0x1000001, 0);
        b.rom = big.into();
        assert!(!b.is_eeprom_addr(0x0d000000));
        assert!(b.is_eeprom_addr(0x0dffff00));
    }

    #[test]
    fn cheats_apply_to_work_ram_only() {
        let mut g = Gba::new(rom_with(&[0xeafffffe]));
        assert!(!g.configure_cheats(&["3E000000 0001"]));
        assert!(g.configure_cheats(&["02000018 0000270F", "82000020 1234", "32000025 0033"]));
        g.run_frame();
        assert_eq!(g.bus.read32(0x02000018), 9999);
        assert_eq!(g.bus.read16(0x02000020), 0x1234);
        assert_eq!(g.bus.read8(0x02000025), 0x33);
        assert!(g.configure_cheats(&[]));
        g.bus.write32(0x02000018, 0);
        g.run_frame();
        assert_eq!(g.bus.read32(0x02000018), 0);
    }

    #[test]
    fn prefetch_waitcnt_reduz_sequencial_e_branch_invalida() {
        let mut b = Bus::new(vec![0; 0x1000].into());
        // Sem prefetch: fetch sequencial paga S+S = 4 (WAITCNT zerado)
        b.access_cycles = 0;
        b.fetch32_decoded(0x0800_0000);
        b.fetch32_decoded(0x0800_0004);
        assert_eq!(b.access_cycles, 6 + 4);
        // Com prefetch (bit 14): primeiro paga cheio, sequencial custa 1
        b.write_io16(0x204, 1 << 14);
        b.clear_prefetch();
        b.access_cycles = 0;
        b.fetch32_decoded(0x0800_0000);
        b.fetch32_decoded(0x0800_0004);
        b.fetch32_decoded(0x0800_0008);
        assert_eq!(b.access_cycles, 6 + 1 + 1);
        // Branch pra fora da sequência perde o buffer
        b.access_cycles = 0;
        b.fetch32_decoded(0x0800_0100);
        assert_eq!(b.access_cycles, 6);
        // Dado em ROM invalida o buffer
        b.fetch32_decoded(0x0800_0104);
        b.read32(0x0800_0200);
        b.access_cycles = 0;
        b.fetch32_decoded(0x0800_0108);
        assert_eq!(b.access_cycles, 6, "dado em ROM invalida prefetch");
        // Thumb sequencial também
        b.clear_prefetch();
        b.access_cycles = 0;
        b.fetch16_decoded(0x0800_0000);
        b.fetch16_decoded(0x0800_0002);
        assert_eq!(b.access_cycles, 4 + 1);
    }

    #[test]
    fn prefetch_buffer_encha_e_dma_invalida() {
        // Task 38: buffer de até 8 halfwords enche em ciclos livres.
        let mut b = Bus::new(vec![0; 0x1000].into());
        b.write_io16(0x204, 1 << 14);
        b.fetch32_decoded(0x0800_0000);
        assert_eq!(b.prefetch_halfwords, 1);
        for _ in 0..20 { b.read32(0x0200_0000); } // EWRAM: ciclos livres
        assert_eq!(b.prefetch_halfwords, 8, "teto de 8 halfwords");
        // Salto dentro do buffer ainda custa 1
        b.access_cycles = 0;
        b.fetch32_decoded(0x0800_0008);
        assert_eq!(b.access_cycles, 1);
        b.clear_prefetch();
        assert_eq!(b.prefetch_halfwords, 0);
    }

    #[test]
    fn estado_tim1_preserva_temporizacao_e_antigo_le() {
        // Task 36: TIM1 guarda last_access/prefetch/ciclos; sem ele lê.
        let mut g = Gba::new(vec![0; 0x1000]);
        g.bus.last_access = 0x0800_0040;
        g.bus.prefetch_start = 0x0800_0044;
        g.bus.prefetch_halfwords = 5;
        let state = g.save_state();
        let mut g2 = Gba::new(vec![0; 0x1000]);
        assert!(g2.load_state(&state));
        assert_eq!(g2.bus.prefetch_halfwords, 5);
        assert_eq!(g2.bus.last_access, 0x0800_0040);
    }

    #[test]
    fn fuso_local_dentro_do_intervalo() {
        let off = crate::local_offset_secs();
        assert!((-12 * 3600..=14 * 3600).contains(&off));
        assert_eq!(off % 900, 0, "fuso é múltiplo de 15min");
    }

    #[test]
    fn waitcnt_e_custo_por_regiao() {
        let mut b = Bus::new(vec![0; 0x1000].into());
        // EWRAM 32 bits = 6, IWRAM = 1, VRAM 32 bits = 2
        assert_eq!(b.access_cost(0x0200_0000, 4), 6);
        assert_eq!(b.access_cost(0x0300_0000, 4), 1);
        assert_eq!(b.access_cost(0x0600_0000, 4), 2);
        // WAITCNT zerado: WS0 first=4, second=2; 32 bits = 4+2
        b.last_access = 0;
        assert_eq!(b.access_cost(0x0800_0000, 4), 6);
        b.last_access = 0x0800_0000;
        assert_eq!(b.access_cost(0x0800_0004, 4), 4, "sequencial paga S+S");
        // WAITCNT WS0 first=2 (bits 2-3 = 2), second=1 (bit 4)
        b.write_io16(0x204, 0b1_10_00);
        b.last_access = 0;
        assert_eq!(b.access_cost(0x0800_0000, 2), 2);
        b.last_access = 0x0800_0000;
        assert_eq!(b.access_cost(0x0800_0002, 2), 1);
        // SRAM bits 0-1 = 3 -> 8
        b.write_io16(0x204, 3);
        assert_eq!(b.access_cost(0x0E00_0000, 1), 8);
    }

    #[test]
    fn dma_ocupa_o_barramento_e_atrasa_a_cpu() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        // DMA3 imediato: 16 halfwords IWRAM -> IWRAM
        g.bus.write32(0x0400_00D4, 0x0300_0000);
        g.bus.write32(0x0400_00D8, 0x0300_0100);
        g.bus.write16(0x0400_00DC, 16);
        g.bus.write16(0x0400_00DE, 0x8000);
        assert!(g.bus.dma_cycles >= 16 * 2 + 2, "dma_cycles={}", g.bus.dma_cycles);
        let cycles = g.cpu.step(&mut g.bus);
        assert!(cycles > 30, "passo da CPU inclui a espera do DMA: {cycles}");
        assert_eq!(g.bus.dma_cycles, 0);
    }

    #[test]
    fn limite_de_obj_por_scanline() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        g.bus.set_io16(0x000, 0x1000); // OBJ ligado, modo 0
        g.bus.write16(0x0500_0202, 0x001F); // paleta OBJ 1 = vermelho
        g.bus.write16(0x0500_0222, 0x03E0); // paleta OBJ 2 = verde
        // 128 sprites 64x64 na linha 0, prioridade 3 (atrás). O 19º
        // (índice 18) tem prioridade 0 e paleta verde: com orçamento de
        // 1210 ciclos e 64 por sprite cabem 18, então ele NÃO desenha.
        for i in 0..128usize {
            let off = i * 8;
            g.bus.oam[off..off + 2].copy_from_slice(&0x0000u16.to_le_bytes()); // quadrado, y=0
            g.bus.oam[off + 2..off + 4].copy_from_slice(&0xC000u16.to_le_bytes());
            let attr2: u16 = if i == 18 { 0x2000 } else { 0x0C00 };
            g.bus.oam[off + 4..off + 6].copy_from_slice(&attr2.to_le_bytes());
        }
        for i in 0..0x8000 {
            g.bus.vram[0x1_0000 + i] = 0x11;
        }
        let mut fb = vec![0u32; WIDTH * HEIGHT];
        render_scanline(&mut g.bus, 0, &mut fb);
        assert_eq!(fb[0], 0xFF_0000, "vermelho dos primeiros; verde estourou o orçamento");
        assert_eq!(fb[63], 0xFF_0000);
    }

    #[test]
    fn janela_escondendo_topo_preserva_segundo_pro_blending() {
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        // Modo 0, BG0 + BG1 + WIN0; BG0 prioridade 0 (topo), BG1 prioridade 1
        g.bus.set_io16(0x000, 0x2300);
        g.bus.set_io16(0x008, 0x0200); // BG0 prio 0, char 0, screen 2
        g.bus.set_io16(0x00A, 0x0301); // BG1 prio 1, screen base 3 (0x1800)
        // WIN0 cobre tudo; dentro dela só BG1 + blending
        g.bus.set_io16(0x040, 0x00F0);
        g.bus.set_io16(0x044, 0x00A0);
        g.bus.set_io16(0x048, 0x0022); // WIN0: BG1 + efeito
        g.bus.set_io16(0x04A, 0x003F);
        // Blending alpha: BG1 alvo1, backdrop alvo2
        g.bus.set_io16(0x050, 0x2042);
        g.bus.set_io16(0x052, 0x0808);
        // Paletas: backdrop preto, BG0 vermelho, BG1 verde (índice 1)
        g.bus.write16(0x0500_0000, 0x0000);
        g.bus.write16(0x0500_0002, 0x001F);
        // BG1 usa paleta 0 também; diferencia pelo tile: BG1 tile índice 2
        g.bus.write16(0x0500_0004, 0x03E0);
        // Tiles: tile0 todo índice1, tile1 todo índice2
        for i in 0..32 {
            g.bus.vram[i] = 0x11;
            g.bus.vram[32 + i] = 0x22;
        }
        // Screen BG0 (0x1000): tile0; BG1 (0x1800): tile1
        for i in 0..32 {
            g.bus.vram[0x1000 + i * 2] = 0;
            g.bus.vram[0x1000 + i * 2 + 1] = 0;
            g.bus.vram[0x1800 + i * 2] = 1;
            g.bus.vram[0x1800 + i * 2 + 1] = 0;
        }
        let mut fb = vec![0u32; WIDTH * HEIGHT];
        render_scanline(&mut g.bus, 0, &mut fb);
        // BG0 escondido pela janela; BG1 verde misturado 8/16 com backdrop
        // preto = verde médio, não preto puro nem verde puro.
        let px = fb[0];
        assert_eq!(px >> 16, 0, "sem vermelho do BG0 escondido: {px:06x}");
        let green = (px >> 8) & 0xFF;
        assert!(green > 60 && green < 200, "blending com backdrop: {px:06x}");
    }


    #[test]
    fn icache_invalida_quando_ram_muda() {
        // Tasks 44/48: código em IWRAM cacheado não pode executar a
        // versão velha depois de escrita na mesma sub-região; escrita
        // em outra sub-região (pilha) não derruba o cache.
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        // MOV R0,#1 ; B .  em IWRAM 0x03000000
        g.bus.write32(0x0300_0000, 0xE3A0_0001);
        g.bus.write32(0x0300_0004, 0xEAFF_FFFE);
        g.cpu.regs[15] = 0x0300_0000;
        g.cpu.step(&mut g.bus);
        assert_eq!(g.cpu.regs[0], 1);
        // Pilha no topo da IWRAM: não invalida a sub-região do código.
        let gen_before = g.bus.iwram_gen[0];
        g.bus.write32(0x0300_7F00, 0xDEAD_BEEF);
        assert_eq!(g.bus.iwram_gen[0], gen_before);
        // Reescreve a instrução: MOV R0,#2 — tem que valer na hora.
        g.bus.write32(0x0300_0000, 0xE3A0_0002);
        g.cpu.regs[15] = 0x0300_0000;
        g.cpu.step(&mut g.bus);
        assert_eq!(g.cpu.regs[0], 2);
    }

    #[test]
    fn idle_loop_pula_ciclos_e_acorda_com_timer() {
        // Task 45: B . consome o bloco de espera de uma vez, mas o
        // overflow de timer continua disparando IRQ no prazo.
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        let cycles = g.cpu.step(&mut g.bus);
        assert!(cycles >= 100, "idle skip curto demais: {cycles}");
        assert_eq!(g.cpu.regs[15], 0x0800_0000);
        // Timer 0 com overflow em 16 ciclos + IRQ habilitada.
        g.bus.write_io16(0x100, 0xFFF0);
        g.bus.write_io16(0x102, 0x00C0);
        g.bus.write_io16(0x200, 0x0008);
        g.bus.write_io16(0x208, 1);
        let mut steps = 0;
        while g.cpu.regs[15] == 0x0800_0000 && steps < 10 {
            g.cpu.step(&mut g.bus);
            steps += 1;
        }
        assert!(steps < 10, "IRQ de timer não acordou o idle loop");
        assert_eq!(g.cpu.mode(), MODE_IRQ);
    }

    #[test]
    fn waitcnt_cache_atualiza_na_escrita() {
        // Task 46: custo muda imediatamente após escrever WAITCNT.
        let mut b = Bus::new(vec![0u8; 0x8000].into());
        b.last_access = 0;
        let slow = b.access_cost(0x0800_0000, 2);
        b.write_io16(0x204, 0b1_10_00); // WS0 first=2, seq=1
        b.last_access = 0;
        assert!(b.access_cost(0x0800_0000, 2) < slow);
        assert!(!b.prefetch_on);
        b.write_io16(0x204, 1 << 14);
        assert!(b.prefetch_on);
    }

    #[test]
    fn copy_block_equivale_ao_laco() {
        // Task 49: bloco ROM->VRAM e fill fixo produzem o mesmo que
        // read/write elemento a elemento, inclusive cobrança.
        let mut rom = vec![0u8; 0x8000];
        for i in 0..256 {
            rom[0x100 + i] = i as u8;
        }
        let mut fast = Bus::new(rom.clone().into());
        let mut slow = Bus::new(rom.into());
        assert!(fast.copy_block(0x0800_0100, 0x0600_0000, 64, 4, false));
        for i in 0..64u32 {
            let v = slow.read32(0x0800_0100 + i * 4);
            slow.write32(0x0600_0000 + i * 4, v);
        }
        assert_eq!(&fast.vram[..256], &slow.vram[..256]);
        assert_eq!(fast.access_cycles, slow.access_cycles);
        assert_eq!(fast.last_access, slow.last_access);
        // Fill fixo em IWRAM.
        fast.write32(0x0300_0000, 0xAABB_CCDD);
        assert!(fast.copy_block(0x0300_0000, 0x0300_1000, 16, 4, true));
        assert!(fast.iwram[0x1000..0x1040].chunks_exact(4)
            .all(|c| c == [0xDD, 0xCC, 0xBB, 0xAA]));
        // Overlap e destino IO caem pro laço clássico.
        assert!(!fast.copy_block(0x0300_1000, 0x0300_1004, 16, 4, false));
        assert!(!fast.copy_block(0x0800_0100, 0x0400_0000, 4, 4, false));
    }

    #[test]
    fn obj_list_reparseia_so_quando_oam_muda() {
        // Task 50: lista cacheada, dirty só com escrita em OAM.
        let mut g = Gba::new(rom_with(&[0xEAFF_FFFE]));
        g.bus.set_io16(0x000, 0x1000); // OBJ ligado, modo 0
        let mut fb = vec![0u32; WIDTH * HEIGHT];
        render_scanline(&mut g.bus, 0, &mut fb);
        assert!(!g.bus.obj_list_dirty);
        let n = g.bus.obj_list.len();
        render_scanline(&mut g.bus, 1, &mut fb);
        assert_eq!(g.bus.obj_list.len(), n);
        g.bus.write16(0x0700_0000, 0x0000);
        assert!(g.bus.obj_list_dirty);
    }

    #[test]
    fn profiler_contadores_cpu_bus_irq() {
        // Tasks 51/52: desligado não conta; ligado separa ciclos de
        // barramento e entradas de IRQ.
        let mut g = Gba::new(rom_with(&[0xE280_0001, 0xEAFF_FFFD]));
        g.run_frame();
        assert_eq!(g.bus.profile.total_cycles, 0);
        g.bus.profile.enabled = true;
        g.bus.profile.reset();
        g.run_frame();
        assert!(g.bus.profile.total_cycles > 0);
        assert!(g.bus.profile.bus_cycles > 0);
        assert!(g.bus.profile.bus_accesses > 0);
        assert!(g.bus.profile.instructions > 0);
    }

    #[test]
    fn trace_does_not_change_execution() {
        for thumb in [false, true] {
            let rom = if thumb {
                rom_with(&[0xe7fd_3001]) // ADD R0,1; B início
            } else {
                rom_with(&[0xe280_0001, 0xeaff_fffd])
            };
            for wait in [0, 0x4000] {
                let mut normal = Gba::new(rom.clone());
                let mut traced = Gba::new(rom.clone());
                traced.set_trace(true);
                for g in [&mut normal, &mut traced] {
                    g.cpu.set_flag(5, thumb);
                    g.bus.write_io16(0x204, wait);
                    g.run_frame();
                }
                assert_eq!(traced.cpu.trace.len(), 256);
                assert!(normal.save_state() == traced.save_state());
                assert!(normal.framebuffer() == traced.framebuffer());
                assert!(normal.take_audio() == traced.take_audio());
            }
        }
    }
}

#[cfg(test)]
mod perf_tests;
