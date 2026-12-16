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
    /// Regiões 0..15 pelo byte alto, 16 para endereços fora do mapa.
    pub regions: [u64; 17],
    pub fetch_arm: u64,
    pub fetch_thumb: u64,
    pub cache_hits: u64,
    pub cache_misses: u64,
}

impl CoreProfile {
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
