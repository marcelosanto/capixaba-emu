//! Medição opcional por blocos (tasks 39, 51, 52).
//! Desligado: `begin` é só um teste de bool e `end` um teste de Option —
//! nenhum relógio do host é consultado fora do --perf-log.
//! Ligado: um Instant por chamada de subsistema (PPU por scanline,
//! som a cada 512 ciclos, timers/DMA por evento), nunca por instrução.
//! CPU/barramento/IRQ são separados por contadores de ciclos (51):
//! o frontend reparte o resíduo do core proporcionalmente aos ciclos
//! de barramento e de entrada de IRQ registrados aqui.
use std::time::Instant;

pub(crate) const PPU: usize = 0;
pub(crate) const TIMERS: usize = 1;
pub(crate) const DMA: usize = 2;
pub(crate) const SOUND: usize = 3;

#[derive(Default, Clone, Copy)]
#[cfg_attr(feature = "bus-agrupado", repr(C))]
pub struct CoreProfile {
    pub enabled: bool,
    pub ns: [u64; 4],
    pub fifo_reads: [u64; 2],
    pub fifo_empty: [u64; 2],
    pub bg_ns: u64,
    pub obj_ns: u64,
    /// Tempo aninhado já contabilizado (ex.: DMA de FIFO dentro do
    /// timer), pra o nível externo não contar duas vezes. Antes isso
    /// somava o array inteiro em cada begin/end (task 52).
    nested_ns: u64,
    /// Contadores da task 51 (só avançam com o profiler ligado).
    pub total_cycles: u64,
    pub bus_cycles: u64,
    pub bus_accesses: u64,
    pub irq_entries: u64,
    pub instructions: u64,
    /// Regiões 0..15 pelo byte alto, 16 para endereços fora do mapa.
    pub regions: [u64; 17],
    pub fetch_arm: u64,
    pub fetch_thumb: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
    /// Estimativa de ciclos entre leituras repetidas: DISPSTAT, VCOUNT, IF, RAM.
    #[cfg(feature = "dev-tools")]
    pub poll_cycles: [u64; 4],
    /// Último PC de leitura recorrente de cada registrador.
    #[cfg(feature = "dev-tools")]
    pub poll_pc: [u32; 4],
    #[cfg(feature = "dev-tools")]
    pub ram_addr: u32,
    #[cfg(feature = "dev-tools")]
    poll: Option<(u32, u32, u64, u64)>,
}

impl CoreProfile {
    // Só observa. Nunca adianta o relógio nem omite a leitura ou IRQ.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn break_poll(&mut self) { self.poll = None; }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn observe_read(&mut self, pc: u32, addr: u32, width: u32) {
        let index = match (addr & !1, width) {
            (0x02000000..=0x03ffffff, _) => 3,
            (0x04000004, _) => 0,
            (0x04000006, _) => 1,
            (0x04000202, _) | (0x04000200, 4) => 2,
            _ => return self.break_poll(),
        };
        let next = (pc, addr, self.total_cycles, self.instructions);
        if let Some((last_pc, last_addr, cycles, ins)) = self.poll.replace(next) {
            if pc == last_pc && addr == last_addr && (1..=16).contains(&(self.instructions - ins)) {
                self.poll_pc[index] = pc;
                if index == 3 { self.ram_addr = addr; }
                self.poll_cycles[index] += self.total_cycles - cycles;
            }
        }
    }

    /// CPU e barramento são estimativas. PPU, timers, DMA e som usam relógio.
    pub fn cpu_bus_irq_ms(&self, core_ms: f64) -> [f64; 3] {
        let rest = (core_ms - self.ns.iter().sum::<u64>() as f64 / 1e6).max(0.0);
        let denom = (self.bus_accesses + self.instructions).max(1) as f64;
        let bus = rest * (self.bus_accesses as f64 / denom).min(0.95);
        let irq = rest * (self.irq_entries as f64 * 3.0 / self.total_cycles.max(1) as f64).min(0.5);
        [(rest - bus - irq).max(0.0), bus, irq]
    }

    pub fn sound_ms(&self) -> f64 { self.ns[SOUND] as f64 / 1e6 }
    pub fn ppu_ms(&self) -> f64 { self.ns[PPU] as f64 / 1e6 }

    #[inline]
    pub(crate) fn count_region(&mut self, addr: u32, count: u64) {
        self.regions[((addr >> 24) as usize).min(16)] += count;
    }

    #[inline]
    pub(crate) fn begin(&self) -> Option<(Instant, u64)> {
        self.enabled.then(|| (Instant::now(), self.nested_ns))
    }

    #[inline]
    pub(crate) fn end(&mut self, start: Option<(Instant, u64)>, index: usize) {
        if let Some((clock, prior_nested)) = start {
            let elapsed = clock.elapsed().as_nanos() as u64;
            let inner = self.nested_ns - prior_nested;
            self.ns[index] += elapsed.saturating_sub(inner);
            self.nested_ns += elapsed;
        }
    }

    pub fn reset(&mut self) {
        *self = Self { enabled: self.enabled, ..Self::default() };
    }
}
