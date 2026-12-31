//! Idle genérico provado para laços de polling em ROM.
//!
//! Ideia (reimplementação limpa, sem código de terceiros): em vez de
//! reconhecer formas específicas de espera, analisar o laço uma vez,
//! cachear o veredito por (PC do branch, modo) e, a cada acerto,
//! simular uma iteração inteira com o estado vivo. Só agrupa se a
//! simulação reproduz exatamente registradores, flags NZCV e o estado
//! de contabilidade do bus (prefetch/last_access) — por indução, todas
//! as iterações puladas são idênticas à simulada, com o período exato
//! do modelo WAITCNT/prefetch atual. Na dúvida, rejeita e executa.
//!
//! Só código em ROM nesta fase: código em RAM continua nos padrões
//! específicos (repeat_ram_wait/iwram_word_wait), sem invalidação SMC.
//! Loads só de EWRAM/IWRAM, sem stores nem efeitos colaterais.

#![cfg_attr(feature = "pc-hist", allow(dead_code))]

use super::cpu::sub_with_flags;
use super::*;

/// Motivo de rejeição (estatística em dev-tools).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum IdleReject {
    Unsupported = 0,
    Store = 1,
    NoLoad = 2,
    TooLong = 3,
    LiveState = 4,
    Prefetch = 5,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LoadKind {
    Word,
    Byte,
    Half,
    SignedByte,
    SignedHalf,
}

impl LoadKind {
    fn width(self) -> u32 {
        match self {
            LoadKind::Word => 4,
            LoadKind::Half | LoadKind::SignedHalf => 2,
            LoadKind::Byte | LoadKind::SignedByte => 1,
        }
    }
}

#[derive(Clone, Copy)]
enum Operand {
    Reg(u8),
    Imm(u32),
    /// Registrador com shift imediato (ARM): (rm, tipo, quantidade).
    ShiftedReg(u8, u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AluKind {
    And,
    Tst,
    Mov,
    Cmp,
}

#[derive(Clone, Copy)]
enum Instr {
    Load {
        rd: u8,
        rn: u8,
        /// Deslocamento imediato ou registrador (Thumb reg-offset).
        off: Operand,
        kind: LoadKind,
    },
    Alu {
        kind: AluKind,
        rd: u8,
        rn: u8,
        operand: Operand,
        set_flags: bool,
        /// Carry do shifter quando imediato rotacionado (ARM);
        /// None = carry preservado.
        imm_carry: Option<bool>,
    },
}

#[derive(Clone, Copy)]
struct LoopBody {
    head: u32,
    instrs: [Option<Instr>; 15],
    len: u8,
}

enum Verdict {
    Reject(IdleReject),
    Accept(Box<LoopBody>),
}

struct Entry {
    key: u32,
    verdict: Option<Verdict>,
    /// Após rejeição ao vivo, espera N acertos antes de simular de
    /// novo: laço de contagem não paga simulação por iteração.
    cooldown: u16,
}

/// Cache fixo de 256 vereditos; alocação só ao analisar um laço novo.
pub(super) struct IdleCache {
    entries: Box<[Entry; 256]>,
}

impl IdleCache {
    pub(super) fn new() -> Self {
        Self {
            entries: Box::new(std::array::from_fn(|_| Entry {
                key: 0,
                verdict: None,
                cooldown: 0,
            })),
        }
    }
}

fn analyze_thumb(rom: &[u8], head: u32, branch_pc: u32) -> Result<LoopBody, IdleReject> {
    let count = ((branch_pc - head) / 2 + 1) as usize;
    if !(2..=16).contains(&count) {
        return Err(IdleReject::TooLong);
    }
    let base = (head & 0x01FF_FFFF) as usize;
    let mut body = LoopBody {
        head,
        instrs: [None; 15],
        len: (count - 1) as u8,
    };
    let mut loads = 0;
    for i in 0..count - 1 {
        let off = base + i * 2;
        let op = u16::from_le_bytes(
            rom.get(off..off + 2)
                .ok_or(IdleReject::Unsupported)?
                .try_into()
                .unwrap(),
        ) as u32;
        let rd = (op & 7) as u8;
        let rn = ((op >> 3) & 7) as u8;
        let instr = if op & 0xF800 == 0x6800 {
            // LDR rd, [rn, #imm5*4]
            loads += 1;
            Instr::Load {
                rd,
                rn,
                off: Operand::Imm(((op >> 6) & 0x1F) * 4),
                kind: LoadKind::Word,
            }
        } else if op & 0xF800 == 0x7800 {
            loads += 1;
            Instr::Load {
                rd,
                rn,
                off: Operand::Imm((op >> 6) & 0x1F),
                kind: LoadKind::Byte,
            }
        } else if op & 0xF800 == 0x8800 {
            loads += 1;
            Instr::Load {
                rd,
                rn,
                off: Operand::Imm(((op >> 6) & 0x1F) * 2),
                kind: LoadKind::Half,
            }
        } else if op & 0xF200 == 0x5200 {
            // Load/store reg-offset: só loads (tipos 3..7)
            let kind = match (op >> 9) & 7 {
                3 => LoadKind::SignedByte,
                4 => LoadKind::Word,
                5 => LoadKind::Half,
                6 => LoadKind::Byte,
                7 => LoadKind::SignedHalf,
                _ => return Err(IdleReject::Store),
            };
            loads += 1;
            Instr::Load {
                rd,
                rn,
                off: Operand::Reg(((op >> 6) & 7) as u8),
                kind,
            }
        } else if op & 0xFFC0 == 0x4000 {
            Instr::Alu {
                kind: AluKind::And,
                rd,
                rn: rd,
                operand: Operand::Reg(((op >> 3) & 7) as u8),
                set_flags: true,
                imm_carry: None,
            }
        } else if op & 0xFFC0 == 0x4200 {
            Instr::Alu {
                kind: AluKind::Tst,
                rd,
                rn: rd,
                operand: Operand::Reg(((op >> 3) & 7) as u8),
                set_flags: true,
                imm_carry: None,
            }
        } else if op & 0xF800 == 0x2000 {
            Instr::Alu {
                kind: AluKind::Mov,
                rd: ((op >> 8) & 7) as u8,
                rn: 0,
                operand: Operand::Imm(op & 0xFF),
                set_flags: true,
                imm_carry: None,
            }
        } else if op & 0xF800 == 0x2800 {
            Instr::Alu {
                kind: AluKind::Cmp,
                rd: ((op >> 8) & 7) as u8,
                rn: ((op >> 8) & 7) as u8,
                operand: Operand::Imm(op & 0xFF),
                set_flags: true,
                imm_carry: None,
            }
        } else if op & 0xFF00 == 0x4600 || op & 0xFF00 == 0x4500 {
            // MOV/CMP registradores altos (sem PC)
            let rd = ((op & 7) | ((op >> 4) & 8)) as u8;
            let rm = ((op >> 3) & 0xF) as u8;
            if rd == 15 || rm == 15 {
                return Err(IdleReject::Unsupported);
            }
            Instr::Alu {
                kind: if op & 0xFF00 == 0x4600 {
                    AluKind::Mov
                } else {
                    AluKind::Cmp
                },
                rd,
                rn: rd,
                operand: Operand::Reg(rm),
                set_flags: op & 0xFF00 == 0x4500,
                imm_carry: None,
            }
        } else if matches!(op & 0xF800, 0x6000 | 0x7000 | 0x8000)
            || op & 0xF600 == 0xB400
            || op & 0xF000 == 0xC000
        {
            return Err(IdleReject::Store);
        } else {
            return Err(IdleReject::Unsupported);
        };
        body.instrs[i] = Some(instr);
    }
    if loads == 0 {
        return Err(IdleReject::NoLoad);
    }
    Ok(body)
}

fn analyze_arm(rom: &[u8], head: u32, branch_pc: u32) -> Result<LoopBody, IdleReject> {
    let count = ((branch_pc - head) / 4 + 1) as usize;
    if !(2..=8).contains(&count) {
        return Err(IdleReject::TooLong);
    }
    let base = (head & 0x01FF_FFFF) as usize;
    let mut body = LoopBody {
        head,
        instrs: [None; 15],
        len: (count - 1) as u8,
    };
    let mut loads = 0;
    for i in 0..count - 1 {
        let off = base + i * 4;
        let op = u32::from_le_bytes(
            rom.get(off..off + 4)
                .ok_or(IdleReject::Unsupported)?
                .try_into()
                .unwrap(),
        );
        if op >> 28 != 0xE {
            return Err(IdleReject::Unsupported);
        }
        let rn = ((op >> 16) & 0xF) as u8;
        let rd = ((op >> 12) & 0xF) as u8;
        let instr = if op & 0x0C00_0000 == 0 {
            // Data processing: só AND/TST/CMP/MOV
            let opcode = (op >> 21) & 0xF;
            let kind = match opcode {
                0x0 => AluKind::And,
                0x8 => AluKind::Tst,
                0xA => AluKind::Cmp,
                0xD => AluKind::Mov,
                _ => return Err(IdleReject::Unsupported),
            };
            let set_flags = op & (1 << 20) != 0;
            if matches!(kind, AluKind::Tst | AluKind::Cmp) && !set_flags {
                return Err(IdleReject::Unsupported);
            }
            if rd == 15 || (rn == 15 && kind != AluKind::Mov) {
                return Err(IdleReject::Unsupported);
            }
            let (operand, imm_carry) = if op & (1 << 25) != 0 {
                let rot = ((op >> 8) & 0xF) * 2;
                let value = (op & 0xFF).rotate_right(rot);
                (
                    Operand::Imm(value),
                    if rot == 0 {
                        None
                    } else {
                        Some(value & 0x8000_0000 != 0)
                    },
                )
            } else {
                if op & (1 << 4) != 0 {
                    return Err(IdleReject::Unsupported); // shift por registrador
                }
                let rm = (op & 0xF) as u8;
                if rm == 15 {
                    return Err(IdleReject::Unsupported);
                }
                (
                    Operand::ShiftedReg(rm, (op >> 5) & 3, (op >> 7) & 0x1F),
                    None,
                )
            };
            Instr::Alu {
                kind,
                rd,
                rn,
                operand,
                set_flags,
                imm_carry,
            }
        } else if op & 0x0E00_0000 == 0x0400_0000 {
            // Single transfer imediato: só LDR/LDRB pré-indexado sem writeback
            if op & (1 << 20) == 0 {
                return Err(IdleReject::Store);
            }
            if op & (1 << 24) == 0 || op & (1 << 21) != 0 || rn == 15 || rd == 15 {
                return Err(IdleReject::Unsupported);
            }
            loads += 1;
            let imm = (op & 0xFFF) as i32;
            Instr::Load {
                rd,
                rn,
                off: Operand::Imm(if op & (1 << 23) != 0 {
                    imm as u32
                } else {
                    (-imm) as u32
                }),
                kind: if op & (1 << 22) != 0 {
                    LoadKind::Byte
                } else {
                    LoadKind::Word
                },
            }
        } else if op & 0x0E40_0090 == 0x0040_0090 {
            // Halfword/signed imediato: só loads pré-indexados sem writeback
            if op & (1 << 20) == 0 {
                return Err(IdleReject::Store);
            }
            if op & (1 << 24) == 0 || op & (1 << 21) != 0 || rn == 15 || rd == 15 {
                return Err(IdleReject::Unsupported);
            }
            let kind = match (op >> 5) & 3 {
                1 => LoadKind::Half,
                2 => LoadKind::SignedByte,
                3 => LoadKind::SignedHalf,
                _ => return Err(IdleReject::Unsupported),
            };
            loads += 1;
            let imm = (((op >> 4) & 0xF0) | (op & 0xF)) as i32;
            Instr::Load {
                rd,
                rn,
                off: Operand::Imm(if op & (1 << 23) != 0 {
                    imm as u32
                } else {
                    (-imm) as u32
                }),
                kind,
            }
        } else if op & 0x0E00_0000 == 0x0800_0000 {
            return Err(IdleReject::Store); // LDM/STM
        } else {
            return Err(IdleReject::Unsupported);
        };
        body.instrs[i] = Some(instr);
    }
    if loads == 0 {
        return Err(IdleReject::NoLoad);
    }
    Ok(body)
}

/// Estado de contabilidade do bus relevante ao período do laço.
#[derive(Clone, Copy, PartialEq, Eq)]
struct BusState {
    prefetch_start: u32,
    prefetch_halfwords: u8,
    last_access: u32,
}

impl BusState {
    fn rom_cost(&self, bus: &Bus, addr: u32, width: u32) -> u32 {
        let region = (((addr >> 24) - 0x08) >> 1) as usize;
        let costs = bus.rom_half_cost[region];
        let seq = addr == self.last_access.wrapping_add(width);
        let half = costs[seq as usize];
        if width == 4 {
            half + costs[1]
        } else {
            half
        }
    }

    /// Réplica pura de charge_external_fetch para fetch em ROM.
    fn fetch(&mut self, bus: &Bus, addr: u32, width: u32) -> u32 {
        let cost = if bus.prefetch_on
            && self.prefetch_halfwords > 0
            && self.prefetch_start == addr
        {
            self.prefetch_start = addr.wrapping_add(width);
            self.prefetch_halfwords =
                (self.prefetch_halfwords.saturating_sub((width / 2) as u8) + 1).min(8);
            1
        } else if !bus.prefetch_on && addr == self.last_access.wrapping_add(width) {
            self.prefetch_start = 0;
            self.prefetch_halfwords = 0;
            let region = (((addr >> 24) - 0x08) >> 1) as usize;
            bus.rom_half_cost[region][1] * (width / 2)
        } else if bus.prefetch_on {
            let end = self
                .prefetch_start
                .wrapping_add(self.prefetch_halfwords as u32 * 2);
            if self.prefetch_halfwords > 0 && addr >= self.prefetch_start && addr < end {
                let consumed = ((addr - self.prefetch_start) / 2) as u8 + (width / 2) as u8;
                self.prefetch_halfwords = self.prefetch_halfwords.saturating_sub(consumed);
                self.prefetch_start = addr.wrapping_add(width);
                self.prefetch_halfwords = (self.prefetch_halfwords + 1).min(8);
                1
            } else {
                let c = self.rom_cost(bus, addr, width);
                self.prefetch_start = addr.wrapping_add(width);
                self.prefetch_halfwords = 1;
                c
            }
        } else {
            let c = self.rom_cost(bus, addr, width);
            self.prefetch_start = 0;
            self.prefetch_halfwords = 0;
            c
        };
        self.last_access = addr;
        cost
    }

    /// Réplica pura de account() para acesso de dados fora da ROM.
    fn data(&mut self, bus: &Bus, addr: u32, cost: u32) {
        self.last_access = addr;
        if bus.prefetch_on && self.prefetch_halfwords > 0 && self.prefetch_halfwords < 8 {
            let fill = ((cost + 1) / 2) as u8;
            self.prefetch_halfwords = (self.prefetch_halfwords + fill).min(8);
        }
    }
}

fn set_nz(cpsr: &mut u32, r: u32) {
    *cpsr = (*cpsr & 0x3FFF_FFFF) | (r & 0x8000_0000) | if r == 0 { 0x4000_0000 } else { 0 };
}

fn set_flag(cpsr: &mut u32, bit: u32, v: bool) {
    if v {
        *cpsr |= 1 << bit;
    } else {
        *cpsr &= !(1 << bit);
    }
}

/// Simula uma iteração com o estado vivo; Ok = (período exato,
/// primeiro endereço lido, nº de instruções do corpo).
fn simulate(
    cpu: &Cpu,
    bus: &Bus,
    body: &LoopBody,
    branch_pc: u32,
    thumb: bool,
) -> Result<(u32, u32, u8), IdleReject> {
    let head = body.head;
    // Simula uma iteração com o estado vivo.
    let start_state = BusState {
        prefetch_start: bus.prefetch_start,
        prefetch_halfwords: bus.prefetch_halfwords,
        last_access: bus.last_access,
    };
    let mut state = start_state;
    let mut regs = cpu.regs;
    let mut cpsr = cpu.cpsr;
    let width = if thumb { 2 } else { 4 };
    let mut period = 0u32;
    let mut first_load_addr = 0u32;
    for i in 0..body.len as usize {
        let pc = head + i as u32 * width;
        let fetch = state.fetch(bus, pc, width);
        match body.instrs[i].unwrap() {
            Instr::Load { rd, rn, off, kind } => {
                let offset = match off {
                    Operand::Imm(v) => v,
                    Operand::Reg(rm) => regs[rm as usize],
                    Operand::ShiftedReg(..) => return Err(IdleReject::Unsupported),
                };
                let addr = regs[rn as usize].wrapping_add(offset);
                let (ram, cost): (&[u8], u32) = match addr >> 24 {
                    2 => (&*bus.ewram, if kind.width() == 4 { 6 } else { 3 }),
                    3 => (&*bus.iwram, 1),
                    _ => return Err(IdleReject::LiveState),
                };
                if addr & (kind.width() - 1) != 0 && kind != LoadKind::SignedByte {
                    // Desalinhado tem rotação própria; fora da prova.
                    return Err(IdleReject::LiveState);
                }
                if first_load_addr == 0 {
                    first_load_addr = addr;
                }
                let off_ram = addr as usize & (ram.len() - 1);
                let value = match kind {
                    LoadKind::Word => u32::from_le_bytes(
                        ram[off_ram..off_ram + 4].try_into().unwrap(),
                    ),
                    LoadKind::Byte => ram[off_ram] as u32,
                    LoadKind::Half => {
                        u16::from_le_bytes(ram[off_ram..off_ram + 2].try_into().unwrap())
                            as u32
                    }
                    LoadKind::SignedByte => ram[off_ram] as i8 as i32 as u32,
                    LoadKind::SignedHalf => {
                        u16::from_le_bytes(ram[off_ram..off_ram + 2].try_into().unwrap())
                            as i16 as i32 as u32
                    }
                };
                state.data(bus, addr, cost);
                regs[rd as usize] = value;
                period += 3 - 1 + fetch + cost;
            }
            Instr::Alu {
                kind,
                rd,
                rn,
                operand,
                set_flags,
                imm_carry,
            } => {
                let (b, carry) = match operand {
                    Operand::Imm(v) => (v, imm_carry),
                    Operand::Reg(rm) => (regs[rm as usize], None),
                    Operand::ShiftedReg(rm, shift_kind, amount) => {
                        let (v, c) = cpu.shift(regs[rm as usize], shift_kind, amount, true);
                        (v, Some(c))
                    }
                };
                let a = regs[rn as usize];
                let result = match kind {
                    AluKind::And | AluKind::Tst => a & b,
                    AluKind::Mov => b,
                    AluKind::Cmp => a.wrapping_sub(b),
                };
                if set_flags {
                    set_nz(&mut cpsr, result);
                    if kind == AluKind::Cmp {
                        let (_, c, v) = sub_with_flags(a, b);
                        set_flag(&mut cpsr, 29, c);
                        set_flag(&mut cpsr, 28, v);
                    } else if let Some(c) = carry {
                        // AND/TST/MOV com S: carry do shifter; sem
                        // shifter (Thumb) o carry é preservado.
                        if !thumb {
                            set_flag(&mut cpsr, 29, c);
                        }
                    }
                }
                if matches!(kind, AluKind::And | AluKind::Mov) {
                    regs[rd as usize] = result;
                }
                period += fetch;
            }
        }
    }
    // Branch de fechamento da iteração simulada.
    let fetch = state.fetch(bus, branch_pc, width);
    period += 3 - 1 + fetch;

    if regs[..15] != cpu.regs[..15] || cpsr >> 28 != cpu.cpsr >> 28 {
        return Err(IdleReject::LiveState);
    }
    if state != start_state {
        return Err(IdleReject::Prefetch);
    }
    if period == 0 {
        return Err(IdleReject::Unsupported);
    }
    Ok((period, first_load_addr, body.len))
}

impl Cpu {
    /// Agrupa iterações inteiras de um laço de polling em ROM já
    /// provado, devolvendo os ciclos agrupados (0 = não agrupar).
    /// Chamado no branch para trás já tomado, com regs[15] no início
    /// do laço; a última iteração sempre executa de verdade depois.
    #[cfg(not(feature = "pc-hist"))]
    #[inline(never)]
    pub(super) fn idle_generic_skip(
        &mut self,
        bus: &mut Bus,
        branch_pc: u32,
        thumb: bool,
        remaining: u32,
    ) -> u32 {
        let head = self.regs[15];
        if self.trace_enabled
            || bus.halted
            || bus.dma_cycles != 0
            || (bus.irq_pending_cached && self.cpsr & 0x80 == 0)
            || !(0x0800_0000..0x0D00_0000).contains(&head)
            || !(0x0800_0000..0x0D00_0000).contains(&branch_pc)
            || head >> 24 != branch_pc >> 24
            || head >= branch_pc
        {
            return 0;
        }
        let key = branch_pc | ((thumb as u32) << 31);
        let slot = (((branch_pc >> 1).wrapping_mul(0x9E37_79B1)) >> 24) as usize;
        if self.idle_cache.entries[slot].key == key
            && self.idle_cache.entries[slot].cooldown > 0
        {
            self.idle_cache.entries[slot].cooldown -= 1;
            return 0;
        }
        if self.idle_cache.entries[slot].key != key {
            let verdict = match if thumb {
                analyze_thumb(&bus.rom, head, branch_pc)
            } else {
                analyze_arm(&bus.rom, head, branch_pc)
            } {
                Ok(body) => Verdict::Accept(Box::new(body)),
                Err(reason) => Verdict::Reject(reason),
            };
            self.idle_cache.entries[slot] = Entry {
                key,
                verdict: Some(verdict),
                cooldown: 0,
            };
        }
        let sim = match &self.idle_cache.entries[slot].verdict {
            Some(Verdict::Accept(body)) if body.head == head => {
                simulate(self, bus, body, branch_pc, thumb)
            }
            Some(Verdict::Reject(reason)) => {
                let reason = *reason;
                #[cfg(feature = "dev-tools")]
                if bus.profile.enabled {
                    bus.profile.idle_rejects[reason as usize] += 1;
                }
                let _ = reason;
                return 0;
            }
            _ => return 0,
        };
        let (period, first_load_addr, body_len) = match sim {
            Ok(v) => v,
            Err(reason) => return self.idle_reject(bus, slot, reason),
        };

        // Teto: orçamento do slice e próximo overflow de timer, já
        // descontando o custo total do branch corrente.
        let timer_left = bus
            .timer_deadline
            .saturating_sub(bus.timer_pending);
        let limit = remaining.min(timer_left);
        let current = 3 + bus.access_cycles.saturating_sub(1);
        let grouped = limit.saturating_sub(current) / period * period;
        if grouped == 0 {
            return 0;
        }
        let _ = (first_load_addr, body_len);
        #[cfg(feature = "dev-tools")]
        if bus.profile.enabled {
            bus.profile.poll_cycles[3] += grouped as u64;
            bus.profile.poll_pc[3] = head;
            bus.profile.ram_addr = first_load_addr;
            bus.profile.instructions +=
                (grouped / period * (body_len as u32 + 1)) as u64;
            bus.profile.idle_hits += 1;
            bus.profile.idle_grouped_cycles += grouped as u64;
        }
        grouped
    }

    #[cfg(not(feature = "pc-hist"))]
    fn idle_reject(&mut self, bus: &mut Bus, slot: usize, reason: IdleReject) -> u32 {
        self.idle_cache.entries[slot].cooldown = 128;
        #[cfg(feature = "dev-tools")]
        if bus.profile.enabled {
            bus.profile.idle_rejects[reason as usize] += 1;
        }
        let _ = (bus, reason);
        0
    }
}
