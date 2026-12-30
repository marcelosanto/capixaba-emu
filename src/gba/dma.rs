//! DMA (incl. FIFO do DirectSound) e timers.

use super::*;

impl Bus {
    pub(super) fn dma_timing_trigger(&mut self, timing: u16) {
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

    pub(super) fn run_dma(&mut self, ch: usize) {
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
        #[cfg(feature = "pc-hist")]
        {
            self.debug_dma_runs[ch] += 1;
            self.debug_dma_units[ch] += count as u64;
        }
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
        // Auto-detecção (0.19.6): tradução pode apagar a string
        // EEPROM_V e a detecção cair pra SRAM — aí toda escrita
        // em 0x0D era ignorada e o jogo nunca criava save. DMA3
        // halfword pra 0x0D com contagem de comando EEPROM
        // (9/17 leitura, 73/81 escrita) e comando válido é a
        // assinatura do chip; promove SRAM->EEPROM preservando
        // os bytes já carregados. Flash não é promovido.
        if ch == 3 && !word && self.save_kind == SaveKind::Sram
            && dst >> 24 == 0x0D && matches!(count, 9 | 17 | 73 | 81)
        {
            // Espia sem cobrar nem efeito colateral (fonte é RAM/ROM).
            let peek = |i: u32| {
                let a = src.wrapping_add(i * src_step as u32);
                let v = match a >> 24 {
                    0x02 => read_u16_at(&*self.ewram, (a as usize) & 0x3_FFFE),
                    0x03 => read_u16_at(&*self.iwram, (a as usize) & 0x7FFE),
                    0x08..=0x0C => {
                        let o = (a as usize) & 0x01FF_FFFE;
                        if o + 2 <= self.rom.len() { read_u16_at(&self.rom, o) } else { 0 }
                    }
                    _ => 0,
                };
                v & 1
            };
            let cmd = peek(0) * 2 + peek(1);
            if matches!((cmd, count), (2, 73 | 81) | (3, 9 | 17))
                && peek(count - 1) == 0
            {
                self.save_kind = SaveKind::Eeprom;
                self.eeprom_janela_total = true;
                if matches!(count, 17 | 81) {
                    self.save.resize(8192, 0xff);
                } else if self.save[512..].iter().all(|&b| b == 0xff) {
                    self.save.truncate(512);
                }
            }
        }
        let eeprom_dma = ch == 3 && !word && self.save_kind == SaveKind::Eeprom
            && self.is_eeprom_addr(dst) && matches!(count, 9 | 17 | 73 | 81);
        if eeprom_dma {
            self.eeprom_bits.clear();
            // Comando EEPROM tem no máximo 81 bits: reserva uma vez
            // em vez de crescer por dobras a cada save.
            if self.eeprom_bits.capacity() < 81 {
                self.eeprom_bits.reserve(81);
            }
        }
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
            // AZL, BZM e U3I enviam o bit de preenchimento alto em algumas
            // leituras. DMA3 já delimitou os 14 bits do endereço.
            // Conserve a validação estrita nas escritas e nos demais chips.
            if self.eeprom_fixo_8k && cmd == 3 && n == 17 {
                self.eeprom_bits[16] = 0;
            }
            if self.eeprom_bits[n - 1] == 0 && matches!((cmd,count), (2,73|81) | (3,9|17)) {
                if width == 14 {
                    self.save.resize(8192, 0xff);
                } else if !self.eeprom_fixo_8k
                    && self.save[512..].iter().all(|&byte| byte == 0xff)
                {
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

    pub(super) fn schedule_timers(&mut self) {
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
    pub(super) fn idle_skip(&self) -> u32 {
        if self.timer_deadline == u32::MAX {
            128
        } else {
            self.timer_deadline
                .saturating_sub(self.timer_pending)
                .clamp(1, 128)
        }
    }

    #[inline]
    pub(super) fn advance_timers(&mut self, cycles: u32) {
        if self.timer_deadline == u32::MAX { return; }
        self.timer_pending += cycles;
        if self.timer_pending >= self.timer_deadline { self.sync_timers(); }
    }

    // Sem consultar o relógio do host a cada instrução. O overflow continua
    // visível após a mesma instrução, antes da próxima verificação de IRQ.
    /// Ciclos até o próximo overflow de timer que alimenta FIFO
    /// audível, ou None se não há DirectSound ativo em taxa
    /// razoável. Período < 128 ciclos (>131 kHz) não fatia: o
    /// bloco inteiro é menor que uma amostra de saída.
    fn ds_next_overflow(&self) -> Option<u32> {
        let sndcnt_h = self.io16(0x082);
        let mut best: Option<u32> = None;
        for t in 0..2 {
            // Alguma FIFO audível usa este timer?
            let used = (0..2).any(|fifo_idx| {
                let timer_sel = if fifo_idx == 0 {
                    (sndcnt_h >> 10) & 1
                } else {
                    (sndcnt_h >> 14) & 1
                };
                let audible = if fifo_idx == 0 {
                    sndcnt_h & 0x0300 != 0
                } else {
                    sndcnt_h & 0x3000 != 0
                };
                timer_sel as usize == t && audible
            });
            if !used || self.timers[t].control & 0x80 == 0 {
                continue;
            }
            let until = if t == 1 && self.timers[1].control & 0x04 != 0 {
                // Cascade: timer1 conta overflows do timer0.
                if self.timers[0].control & 0x80 == 0 {
                    continue;
                }
                let shift0 = [0u32, 6, 8, 10][(self.timers[0].control & 3) as usize];
                let period0 = (65536 - self.timers[0].reload as u32) << shift0;
                if period0 * (65536 - self.timers[1].reload as u32) < 128 {
                    continue;
                }
                let until0 = ((65536 - self.timers[0].counter as u32) << shift0)
                    .saturating_sub(self.timers[0].prescale_acc)
                    .max(1);
                until0 + (65535 - self.timers[1].counter as u32) * period0
            } else {
                let shift = [0u32, 6, 8, 10][(self.timers[t].control & 3) as usize];
                if (65536 - self.timers[t].reload as u32) << shift < 128 {
                    continue;
                }
                ((65536 - self.timers[t].counter as u32) << shift)
                    .saturating_sub(self.timers[t].prescale_acc)
                    .max(1)
            };
            best = Some(best.map_or(until, |b: u32| b.min(until)));
        }
        best
    }

    pub(super) fn sync_timers(&mut self) {
        let pending = std::mem::take(&mut self.timer_pending);
        if pending == 0 { return; }
        let stamp = self.profile.begin();
        // Fatia a janela nos overflows do DirectSound: cada fatia
        // consome/refaz a FIFO (DMA de refill no ponto certo) e
        // registra a troca de amostra pro áudio sair no offset
        // certo. Antes era um bloco só: passo longo (DMA/SWI)
        // descartava amostras, esvaziava a FIFO e o som agarrava.
        let mut remaining = pending;
        while remaining > 0 {
            let (slice, boundary) = match self.ds_next_overflow() {
                Some(until) if until <= remaining => (until, true),
                _ => (remaining, false),
            };
            self.step_timers(slice);
            remaining -= slice;
            self.audio_window_cycles += slice;
            if boundary && self.ds_events.len() < 16384 {
                // Passo longo gera dezenas de eventos antes da
                // drenagem: capacidade inicial evita dobras no boot.
                if self.ds_events.capacity() < 64 {
                    self.ds_events.reserve(64 - self.ds_events.len());
                }
                let event = (self.audio_window_cycles, self.sound.ds_current);
                if self.ds_events.back().map(|e| e.0) == Some(event.0) {
                    *self.ds_events.back_mut().unwrap() = event;
                } else {
                    self.ds_events.push_back(event);
                }
            }
        }
        self.schedule_timers();
        self.profile.end(stamp, crate::TIMERS);
    }

    pub(super) fn step_timers(&mut self, cycles: u32) {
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
                #[cfg(feature = "pc-hist")]
                {
                    self.debug_timer_overflows[t] += overflows as u64;
                }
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
                        let count = overflows as usize;
                        if self.profile.enabled {
                            self.profile.fifo_reads[fifo_idx] += overflows as u64;
                            self.profile.fifo_empty[fifo_idx] += count.saturating_sub(self.fifo[fifo_idx].len()) as u64;
                        }
                        let ch = fifo_idx + 1;
                        let c = self.dma[ch].control;
                        let dma_fifo = c & 0x8000 != 0 && (c >> 12) & 3 == 3;
                        let fifo = &mut self.fifo[fifo_idx];
                        if fifo.is_empty() && self.sound.ds_current[fifo_idx] == 0 && !dma_fifo {
                            continue;
                        }
                        // Só a última amostra deste intervalo chega ao mixer.
                        // O DMA continua sendo solicitado após o consumo.
                        self.sound.ds_current[fifo_idx] = if count > fifo.len() {
                            fifo.clear();
                            0
                        } else if count == 1 {
                            fifo.pop_front().unwrap()
                        } else {
                            fifo.drain(..count).next_back().unwrap()
                        };
                        if self.fifo[fifo_idx].len() <= 16 && dma_fifo {
                            self.run_dma(ch);
                        }
                    }
                }
            }
        }
    }
}
