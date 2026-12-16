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
pub struct CoreProfile {
    pub enabled: bool,
    pub ns: [u64; 4],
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
}

impl CoreProfile {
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
        self.ns = [0; 4];
        self.nested_ns = 0;
        self.total_cycles = 0;
        self.bus_cycles = 0;
        self.bus_accesses = 0;
        self.irq_entries = 0;
        self.instructions = 0;
    }
}
