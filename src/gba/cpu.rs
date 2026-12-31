//! CPU ARM7TDMI (ARM+Thumb), exceções, HLE de BIOS/SWI e descompressores.

use super::*;

pub(super) fn sign_extend28(v: i32) -> i32 {
    (v << 4) >> 4
}

// ============================== CPU ARM7TDMI ==============================

pub(super) const MODE_USR: u32 = 0x10;
pub(super) const MODE_FIQ: u32 = 0x11;
pub(super) const MODE_IRQ: u32 = 0x12;
pub(super) const MODE_SVC: u32 = 0x13;
pub(super) const MODE_ABT: u32 = 0x17;
pub(super) const MODE_UND: u32 = 0x1B;
pub(super) const MODE_SYS: u32 = 0x1F;

/// Anel fixo das últimas instruções (trace da ferramenta):
/// push O(1) sem VecDeque por instrução executada.
#[derive(Clone)]
pub struct TraceRing {
    buf: [(u32, u32, bool); 256],
    head: usize,
    len: usize,
}
impl Default for TraceRing {
    fn default() -> Self { Self { buf: [(0, 0, false); 256], head: 0, len: 0 } }
}
impl TraceRing {
    #[inline]
    pub fn push(&mut self, item: (u32, u32, bool)) {
        self.buf[self.head] = item;
        self.head = (self.head + 1) & 255;
        if self.len < 256 { self.len += 1; }
    }
    pub fn len(&self) -> usize { self.len }
    pub fn iter(&self) -> impl Iterator<Item = &(u32, u32, bool)> {
        let start = (self.head + 256 - self.len) & 255;
        (0..self.len).map(move |i| &self.buf[(start + i) & 255])
    }
}

pub struct Cpu {
    pub(super) regs: [u32; 16],
    pub(super) cpsr: u32,
    // bancos: [fiq r8-r14, irq r13-14, svc, abt, und] + spsr por modo
    pub undef_count: u64,
    pub last_undef_pc: u32,
    pub last_undef_op: u32,
    pub trace: TraceRing,
    pub undef_trace: Vec<(u32, u32, bool)>,
    pub undef_regs: [u32; 16],
    pub prev_pc: u32,
    pub prev_op: u32,
    pub branches: VecDeque<(u32, u32, u32)>,
    pub trace_enabled: bool,
    pub undef_branches: Vec<(u32, u32, u32)>,
    pub last_swi_num: u32,
    pub last_swi_pc: u32,
    pub swi_count: u64,
    #[cfg_attr(feature = "pc-hist", allow(dead_code))]
    pub(super) idle_cache: idle::IdleCache,
    pub(super) banked: [[u32; 7]; 6], // índice por modo: 0 usr/sys,1 fiq,2 irq,3 svc,4 abt,5 und (r8..r14)
    pub(super) spsr: [u32; 6],
}

pub(super) fn mode_index(mode: u32) -> usize {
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
    pub(super) fn new() -> Self {
        let mut cpu = Self {
            regs: [0; 16],
            cpsr: MODE_SVC | 0xC0, // IRQ+FIQ desabilitados no boot
            undef_count: 0,
            last_undef_pc: 0,
            last_undef_op: 0,
            trace: TraceRing::default(),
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
            idle_cache: idle::IdleCache::new(),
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

    pub(super) fn mode(&self) -> u32 {
        self.cpsr & 0x1F
    }
    pub(super) fn thumb(&self) -> bool {
        self.cpsr & 0x20 != 0
    }
    pub(super) fn flag(&self, bit: u32) -> bool {
        self.cpsr & (1 << bit) != 0
    }
    #[inline]
    pub(super) fn set_flag(&mut self, bit: u32, v: bool) {
        if v {
            self.cpsr |= 1 << bit;
        } else {
            self.cpsr &= !(1 << bit);
        }
    }
    #[inline]
    pub(super) fn set_nz(&mut self, r: u32) {
        self.cpsr = (self.cpsr & 0x3FFF_FFFF)
            | (r & 0x8000_0000)
            | if r == 0 { 0x4000_0000 } else { 0 };
    }

    pub(super) fn switch_mode(&mut self, new_mode: u32) {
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

    pub(super) fn undefined(&mut self, pc: u32, op: u32) {
        self.undef_count += 1;
        self.last_undef_pc = pc;
        self.last_undef_op = op;
        self.undef_trace = self.trace.iter().copied().collect();
        self.undef_regs = self.regs;
        self.undef_branches = self.branches.iter().copied().collect();
        let ret = pc.wrapping_add(if self.thumb() { 2 } else { 4 });
        self.enter_exception(MODE_UND, 0x04, ret);
    }

    pub(super) fn enter_exception(&mut self, mode: u32, vector: u32, return_addr: u32) {
        let old_cpsr = self.cpsr;
        self.switch_mode(mode);
        self.spsr[mode_index(mode)] = old_cpsr;
        self.regs[14] = return_addr;
        self.set_flag(7, true); // desabilita IRQ
        self.set_flag(5, false); // ARM state
        self.regs[15] = vector;
    }

    #[inline]
    pub(super) fn condition(&self, cond: u32) -> bool {
        // Cada máscara reúne os 16 resultados NZCV de uma condição.
        // ARM e Thumb extraem cond de quatro bits.
        const MASKS: [u16; 16] = [
            0xf0f0, 0x0f0f, 0xcccc, 0x3333, 0xff00, 0x00ff, 0xaaaa, 0x5555,
            0x0c0c, 0xf3f3, 0xaa55, 0x55aa, 0x0a05, 0xf5fa, 0xffff, 0,
        ];
        MASKS[cond as usize] & (1 << (self.cpsr >> 28)) != 0
    }

    #[inline]
    pub(super) fn reg(&self, r: usize, pc: u32) -> u32 {
        if r == 15 {
            pc.wrapping_add(8)
        } else {
            self.regs[r]
        }
    }

    pub(super) fn set_reg(&mut self, r: usize, v: u32) {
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

    #[cfg(test)]
    pub(super) fn step(&mut self, bus: &mut Bus) -> u32 {
        self.step_until(bus, u32::MAX)
    }

    pub(super) fn step_inner(&mut self, bus: &mut Bus, remaining: u32) -> u32 {
        bus.current_pc = self.regs[15];
        let pending = bus.irq_pending();
        if bus.halted {
            if pending || (bus.io16(0x200) & bus.io16(0x202)) != 0 {
                bus.halted = false;
            } else {
                // HALT: nada muda até IRQ/timer (task 45). O orçamento
                // `remaining` já vem limitado pelo run_frame à próxima
                // fronteira de evento (HBlank/fim de linha, bloco de
                // áudio de 512 ciclos, overflow de timer), então pular
                // o bloco inteiro não atrasa HBlank (Metroid Fusion),
                // IRQ nem DMA de FIFO além dessa fronteira — só evita
                // repetir este passo a cada 128 ciclos (FF6/Hobbit/
                // Lord passam 37–64% dos ciclos em HALT). O teto de
                // 512 e o limite do timer protegem chamadores sem
                // orçamento de evento (step() de teste). Com
                // dma_cycles pendente, mantém o bloco de 128: o total
                // do passo soma esse custo e a granularidade do
                // sync_timers muda o instante do refill de FIFO
                // (hash de Hobbit/Lord divergia sem esta guarda).
                if bus.dma_cycles != 0 {
                    return bus.idle_skip().min(remaining);
                }
                let timer_left = bus
                    .timer_deadline
                    .saturating_sub(bus.timer_pending)
                    .max(1);
                return remaining.min(512).min(timer_left);
            }
        }
        if pending && self.cpsr & 0x80 == 0 {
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
            // SUBS PC, LR, #4 deve retomar o PC pendente inclusive em Thumb.
            self.enter_exception(MODE_IRQ, 0x18, self.regs[15].wrapping_add(4));
            return 3;
        }
        if self.thumb() {
            self.step_thumb(bus, remaining)
        } else {
            self.step_arm(bus, remaining)
        }
    }

    // Usa a instrução já buscada: uma segunda leitura alteraria WAITCNT e prefetch.
    pub(super) fn record_op(&mut self, pc_now: u32, op_now: u32) {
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
        self.trace.push((pc_now, op_now, self.thumb()));
    }

    // shift com carry: retorna (valor, carry)
    pub(super) fn shift(&self, val: u32, kind: u32, amount: u32, immediate: bool) -> (u32, bool) {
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
    #[inline(always)]
    pub(super) fn step_arm(&mut self, bus: &mut Bus, _remaining: u32) -> u32 {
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
                #[cfg(not(feature = "pc-hist"))]
                if op == 0x0aff_fffc && _remaining >= 11
                    && self.regs[0] == 0 && self.cpsr >> 28 == 6
                {
                    let grouped = self.iwram_word_wait(bus, pc, _remaining, false);
                    if grouped > 0 {
                        return 3 + grouped;
                    }
                }
                #[cfg(not(feature = "pc-hist"))]
                if op & (1 << 24) == 0 && self.regs[15] < pc && _remaining >= 64 {
                    return 3 + self.idle_generic_skip(bus, pc, false, _remaining);
                }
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

    pub(super) fn write_psr(&mut self, op: u32, v: u32) {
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

    pub(super) fn operand2(&self, op: u32, pc: u32) -> (u32, bool) {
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

    pub(super) fn exec_arm_data_processing(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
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

    pub(super) fn exec_arm_special(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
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

    pub(super) fn exec_arm_halfword_transfer(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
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

    pub(super) fn exec_arm_single_transfer(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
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

    pub(super) fn exec_arm_block_transfer(&mut self, bus: &mut Bus, op: u32, pc: u32) -> u32 {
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

pub(super) fn add_with_flags(a: u32, b: u32, carry_in: u32) -> (u32, bool, bool) {
    let sum = a as u64 + b as u64 + carry_in as u64;
    let r = sum as u32;
    let overflow = ((a ^ r) & (b ^ r)) & 0x8000_0000 != 0;
    (r, sum > 0xFFFF_FFFF, overflow)
}

pub(super) fn sub_with_flags(a: u32, b: u32) -> (u32, bool, bool) {
    let r = a.wrapping_sub(b);
    let carry = a >= b;
    let overflow = ((a ^ b) & (a ^ r)) & 0x8000_0000 != 0;
    (r, carry, overflow)
}

impl Cpu {
    // LDR r0,[r1]; CMP r0,#0; BEQ ao LDR. A busca em IWRAM
    // limpa o prefetch e custa um ciclo nos dois modos. Não armazenar
    // a decodificação entre blocos: o DMA pode reescrever o programa.
    #[cfg(not(feature = "pc-hist"))]
    #[inline(never)]
    fn iwram_word_wait(&self, bus: &mut Bus, pc: u32, remaining: u32, thumb: bool) -> u32 {
        let start = self.regs[15];
        if !(0x0300_0000..0x0300_8000).contains(&start)
            || pc >= 0x0300_8000 || self.trace_enabled
            || bus.dma_cycles != 0 || self.regs[0] != 0 || self.cpsr >> 28 != 6
        {
            return 0;
        }
        let off = (start & 0x7fff) as usize;
        let code = &*bus.iwram;
        let read_u32_at = |mem: &[u8], i: usize| u32::from_le_bytes(mem[i..i + 4].try_into().unwrap());
        let valid = if thumb {
            off & 1 == 0 && off + 4 <= code.len() && read_u32_at(code, off) == 0x2800_6808
        } else {
            off & 3 == 0 && off + 8 <= code.len() && read_u32_at(code, off) == 0xe591_0000
                && read_u32_at(code, off + 4) == 0xe350_0000
        };
        let addr = self.regs[1];
        if !valid || addr & 3 != 0 { return 0; }
        let (value, cost) = match addr >> 24 {
            2 => (read_u32_at(&*bus.ewram, addr as usize & 0x3fffc), 6),
            3 => (read_u32_at(code, addr as usize & 0x7ffc), 1),
            _ => return 0,
        };
        if value != 0 { return 0; }
        // LDR 3 + acesso, CMP 1, BEQ 3. Descontar o BEQ corrente.
        let period = 7 + cost;
        let budget = remaining.min(bus.timer_deadline.saturating_sub(bus.timer_pending));
        let agrupado = budget.saturating_sub(3) / period * period;
        // Com LOG ligado o agrupamento continua (senão o LOG mede
        // outro emulador); os ciclos agrupados entram no polling.
        #[cfg(feature = "dev-tools")]
        if bus.profile.enabled && agrupado > 0 {
            bus.profile.poll_cycles[3] += agrupado as u64;
            bus.profile.poll_pc[3] = start;
            bus.profile.ram_addr = addr;
            bus.profile.instructions += (agrupado / period * 3) as u64;
        }
        agrupado
    }

    // Só agrupa voltas completas que reproduzem o estado atual de CPU e bus.
    // BEQ após CMP r0,#0. O código é ROM e a única leitura é RAM comum.
    #[cfg(not(feature = "pc-hist"))]
    #[inline(never)]
    fn repeat_ram_wait(&self, bus: &mut Bus, pc: u32, remaining: u32) -> u32 {
        let start = self.regs[15];
        if !(0x0800_0100..0x0900_0000).contains(&start) || pc >= 0x0900_0000
            || pc & 1 != 0 || self.trace_enabled
            || bus.dma_cycles != 0 || self.regs[0] != 0 || self.cpsr >> 28 != 6
        {
            return 0;
        }
        let Some(body) = bus.rom.get((start - 0x0800_0000) as usize..(pc - 0x0800_0000) as usize)
        else { return 0 };
        let (addr, byte, mask, keep_r1) = match body {
            // LDRB r0,[r1,#16]; CMP r0,#0
            [8, 0x7c, 0, 0x28] => (self.regs[1].wrapping_add(16), true, u32::MAX, false),
            // LDRH r0,[r2]; AND r0,r1; CMP r0,#0
            [0x10, 0x88, 8, 0x40, 0, 0x28] => (self.regs[2], false, self.regs[1], false),
            // LDRH r1,[r2,#imm]; ADD r0,r3,#0; AND r0,r1; CMP r0,#0
            [lo, hi @ 0x88..=0x8f, 0x18, 0x1c, 8, 0x40, 0, 0x28] if lo & 63 == 0x11 => {
                let offset = (u16::from_le_bytes([*lo, *hi]) >> 6) & 31;
                (self.regs[2].wrapping_add(2 * offset as u32), false, self.regs[3], true)
            }
            _ => return 0,
        };
        if !matches!(addr >> 24, 2 | 3) || (!byte && addr & 1 != 0) {
            return 0;
        }
        // Uma interrupção ou DMA pode ter mudado a RAM desde o LDR.
        let (ram, cost): (&[u8], u32) = if addr >> 24 == 2 {
            (&*bus.ewram, 3)
        } else {
            (&*bus.iwram, 1)
        };
        let off = addr as usize & (ram.len() - 1);
        let value = if byte { ram[off] as u32 } else { read_u16_at(ram, off) as u32 };
        if value & mask != 0 || (keep_r1 && value != self.regs[1]) {
            return 0;
        }
        // LDR e BEQ acrescentam dois ciclos cada. Sem prefetch, a leitura
        // de RAM também quebra a sequência antes da segunda instrução.
        let [n, s] = bus.rom_half_cost[0];
        let count = body.len() as u32 / 2 + 1;
        let fetch = if bus.prefetch_on {
            if bus.prefetch_start != pc + 2 || bus.prefetch_halfwords != 1 + cost.div_ceil(2) as u8
                || bus.access_cycles != 1 { return 0; }
            n + count - 1
        } else {
            if bus.access_cycles != s { return 0; }
            2 * n + (count - 2) * s
        };
        let period = fetch + cost + 4;
        let budget = remaining.min(bus.timer_deadline.saturating_sub(bus.timer_pending))
            .saturating_sub(2 + bus.access_cycles);
        let agrupado = budget / period * period;
        // Idem iwram_word_wait: LOG não desliga o agrupamento
        // (Emerald WaitForVBlank); ciclos agrupados vão pro polling.
        #[cfg(feature = "dev-tools")]
        if bus.profile.enabled && agrupado > 0 {
            bus.profile.poll_cycles[3] += agrupado as u64;
            bus.profile.poll_pc[3] = start;
            bus.profile.ram_addr = addr;
            bus.profile.instructions += (agrupado / period * count) as u64;
        }
        agrupado
    }

    #[inline(always)]
    pub(super) fn step_thumb(&mut self, bus: &mut Bus, _remaining: u32) -> u32 {
        let pc = self.regs[15];
        let (op16, class) = bus.fetch16_decoded(pc);
        let op = op16 as u32;
        if self.trace_enabled { self.record_op(pc, op); }
        self.regs[15] = pc.wrapping_add(2);
        // Desvios Thumb frequentes em loops: não passar pelo decoder da ALU.
        // Classe fina da LUT de 256 (bits 15-8), ver THUMB_LUT.
        let class = class as u32;
        if class == 12 || class == 13 {
            return match class {
                12 => {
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
                        #[cfg(not(feature = "pc-hist"))]
                        if op == 0xd0fc && pc >> 24 == 3 && _remaining >= 11
                            && self.regs[0] == 0 && self.cpsr >> 28 == 6
                        {
                            return 3 + self.iwram_word_wait(bus, pc, _remaining, true);
                        }
                        #[cfg(not(feature = "pc-hist"))]
                        if matches!(op, 0xd0fa..=0xd0fc) && _remaining >= 12
                            && self.regs[0] == 0 && self.cpsr >> 28 == 6
                        {
                            let grouped = self.repeat_ram_wait(bus, pc, _remaining);
                            if grouped > 0 {
                                return 3 + grouped;
                            }
                        }
                        #[cfg(not(feature = "pc-hist"))]
                        if self.regs[15] < pc && _remaining >= 64 {
                            return 3 + self.idle_generic_skip(bus, pc, true, _remaining);
                        }
                        3
                    } else {
                        1
                    }
                }
                _ => {
                    // B incondicional (E7FE = B pra si mesmo, task 45)
                    if op & 0x7FF == 0x7FE {
                        self.regs[15] = pc;
                        return bus.idle_skip();
                    }
                    let offset = ((op & 0x7FF) as i32) << 21 >> 20;
                    self.regs[15] = (pc as i32).wrapping_add(4).wrapping_add(offset) as u32;
                    #[cfg(not(feature = "pc-hist"))]
                    if self.regs[15] < pc && _remaining >= 64 {
                        return 3 + self.idle_generic_skip(bus, pc, true, _remaining);
                    }
                    3
                }
            };
        }
        match class {
            0 => {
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
            1 => {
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
            2 => {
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
            3 | 4 => {
                if class == 3 {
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
            5 => {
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
            6 => {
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
            7 => {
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
            8 => {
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
            9 => {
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
            10 => {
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
            11 => {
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
            12 | 13 => unreachable!(),
            14 => { self.undefined(pc, op); 3 }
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
    pub(super) fn handle_swi(&mut self, bus: &mut Bus, num: u32, pc: u32) {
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
                    bus.set_irq_mirror(v);
                } else if cur & (mask as u16) != 0 {
                    let v = cur & !(mask as u16);
                    bus.set_irq_mirror(v);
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
            0x1F => {
                // MidiKey2Freq: WaveData.freq, nota MIDI e fração de semitom.
                let base = bus.read32(self.regs[0].wrapping_add(4));
                let pitch = self.regs[1] as f64 + self.regs[2] as f64 / 256.0;
                self.regs[0] = (base as f64 * ((pitch - 180.0) / 12.0).exp2()) as u32;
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

pub(super) fn write_decompressed(bus: &mut Bus, dst: u32, out: &[u8], as16: bool) {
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

pub(super) fn lz77_decompress(bus: &mut Bus, src: u32) -> Vec<u8> {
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

pub(super) fn rle_decompress(bus: &mut Bus, src: u32) -> Vec<u8> {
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

pub(super) fn huffman_decompress(bus: &mut Bus, src: u32) -> Vec<u8> {
    let header = bus.read32(src);
    let size = (header >> 8) as usize;
    let bits = header & 0xf;
    if !matches!(bits, 4 | 8) || size == 0 {
        return Vec::new();
    }
    // O tamanho inclui o byte de tamanho. A raiz fica no índice 1
    // e os pares de filhos são relativos ao início da tabela.
    let tree = src.wrapping_add(4);
    let len = (u32::from(bus.read8(tree)) + 1) * 2;
    let mut pos = tree.wrapping_add(len);
    let mut word = 0u32;
    let mut left = 0;
    let mut out = Vec::with_capacity(size);
    for _ in 0..size {
        let mut byte = 0;
        for shift in (0..8).step_by(bits as usize) {
            let mut offset = 1u32;
            loop {
                if left == 0 {
                    word = bus.read32(pos);
                    pos = pos.wrapping_add(4);
                    left = 32;
                }
                let bit = word >> 31;
                word <<= 1;
                left -= 1;
                let node = bus.read8(tree.wrapping_add(offset));
                // Cada passo avança pelo menos um byte. Rejeitar um filho
                // fora da tabela impede leitura sem limite e saída parcial.
                offset = (offset & !1) + (u32::from(node & 0x3f) + 1) * 2 + bit;
                if offset >= len {
                    return Vec::new();
                }
                if node & (0x80 >> bit) != 0 {
                    let symbol = bus.read8(tree.wrapping_add(offset));
                    // Em 4 bits o primeiro símbolo ocupa a metade baixa.
                    byte |= (symbol & (0xff >> (8 - bits))) << shift;
                    break;
                }
            }
        }
        out.push(byte);
    }
    out
}

// ============================== PPU ==============================

impl Cpu {
    /// Um passo contabilizado: instrução (ou bloco HALT/idle agrupado)
    /// com waitstates, DMA e timers no mesmo ponto de sempre.
    /// `PROFILE` é escolhido uma vez por slice: desligado, nenhum ramo
    /// de profiler entra no laço quente.
    #[inline(always)]
    fn step_accounted<const PROFILE: bool>(&mut self, bus: &mut Bus, remaining: u32) -> u32 {
        bus.access_cycles = 0;
        let base = self.step_inner(bus, remaining);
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
        if PROFILE {
            bus.profile.total_cycles += total as u64;
            bus.profile.instructions += 1;
        }
        total
    }

    /// Passo único com teto de agrupamento (HALT/idle): semântica
    /// histórica dos testes e de chamadores sem orçamento de evento.
    /// Fora de teste/pc-hist quem chama é o slice.
    #[cfg_attr(not(any(test, feature = "pc-hist")), allow(dead_code))]
    #[inline]
    pub(super) fn step_until(&mut self, bus: &mut Bus, remaining: u32) -> u32 {
        if bus.profile.enabled {
            self.step_accounted::<true>(bus, remaining)
        } else {
            self.step_accounted::<false>(bus, remaining)
        }
    }

    /// Slice: executa instruções seguidas até gastar `budget` ciclos,
    /// sem voltar ao laço do quadro a cada instrução. O orçamento é
    /// descendente e cada passo recebe o restante, então HALT/idle
    /// agrupam até a mesma fronteira de antes; passo longo (DMA/SWI)
    /// pode passar do orçamento igual ao laço antigo, e quem chama
    /// processa as fronteiras cruzadas. IRQ continua testada antes de
    /// cada instrução dentro de `step_inner`.
    #[cfg_attr(feature = "pc-hist", allow(dead_code))]
    #[inline(always)]
    pub(super) fn run_slice(&mut self, bus: &mut Bus, budget: u32) -> u32 {
        // Caminho rápido/lento escolhido uma vez por slice, não por
        // instrução: profile ligado conta ciclos/instruções; trace
        // ligado mantém o registro por instrução de step_arm/thumb.
        // Trace é ferramenta de diagnóstico: o registro por instrução
        // continua dentro de step_arm/step_thumb, fora deste laço.
        if bus.profile.enabled {
            self.run_slice_inner::<true>(bus, budget)
        } else {
            self.run_slice_inner::<false>(bus, budget)
        }
    }

    #[inline(always)]
    fn run_slice_inner<const PROFILE: bool>(&mut self, bus: &mut Bus, budget: u32) -> u32 {
        let mut done = 0u32;
        while done < budget {
            // Prólogo rápido: sem HALT e sem IRQ a tomar, vai direto
            // ao executor do modo; o caminho lento é o step_inner de
            // sempre (HALT, entrada de IRQ), sem mudar a ordem dos
            // testes nem o ponto em que a IRQ é tomada.
            let total = if !bus.halted
                && !(bus.irq_pending_cached && self.cpsr & 0x80 == 0)
            {
                bus.access_cycles = 0;
                bus.current_pc = self.regs[15];
                // Amostragem CPU × bus (item A): só dev-tools com
                // profile ligado; fora da janela é countdown+bool.
                #[cfg(feature = "dev-tools")]
                let sample_t0 = if PROFILE {
                    bus.profile.sample_begin_instruction()
                } else {
                    None
                };
                let base = if self.thumb() {
                    self.step_thumb(bus, budget - done)
                } else {
                    self.step_arm(bus, budget - done)
                };
                #[cfg(feature = "dev-tools")]
                if let Some(t0) = sample_t0 {
                    bus.profile.sample_end_instruction(t0);
                }
                let total = (base
                    + bus.access_cycles.saturating_sub(1)
                    + std::mem::take(&mut bus.dma_cycles))
                .max(1);
                bus.advance_timers(total);
                if PROFILE {
                    bus.profile.total_cycles += total as u64;
                    bus.profile.instructions += 1;
                }
                total
            } else {
                std::hint::cold_path();
                self.step_accounted::<PROFILE>(bus, budget - done).max(1)
            };
            done += total;
        }
        done
    }

}
