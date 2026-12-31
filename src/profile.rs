//! Medição opcional por blocos.
//! Desligado: `begin` é só um teste de bool e `end` um teste de Option —
//! nenhum relógio do host é consultado fora do --perf-log.
//! Ligado: um Instant por chamada de subsistema (PPU por scanline,
//! som a cada 512 ciclos, timers/DMA por evento), nunca por instrução.
//! CPU/barramento/IRQ são separados por contadores de ciclos:
//! o frontend reparte o resíduo do core proporcionalmente aos ciclos
//! de barramento e de entrada de IRQ registrados aqui.
//!
//! Amostragem real CPU × bus, só com dev-tools. Janelas de 64 instruções a cada 4096 (caminho
//! rápido do slice) são cronometradas com o relógio do host
//! (cntvct no AArch64, rdtsc no x86_64): dentro da janela, fetch,
//! leitura e escrita de dados acumulam tempo próprio nos wrappers
//! do bus e o restante do passo é dispatch/decode/execução. Fora da
//! janela só resta um teste de bool por acesso, e sem dev-tools o
//! código inteiro sai da build. O custo das leituras de relógio é
//! calibrado e descontado em `sample_ms`.
use std::time::Instant;

/// Baldes da amostragem CPU × bus.
#[allow(dead_code)]
pub(crate) const SAMPLE_FETCH: usize = 0;
#[allow(dead_code)]
pub(crate) const SAMPLE_READ: usize = 1;
#[allow(dead_code)]
pub(crate) const SAMPLE_WRITE: usize = 2;
#[allow(dead_code)]
pub(crate) const SAMPLE_STEP: usize = 3;
/// Janela amostrada: 64 instruções a cada 4096 do caminho rápido
/// (~1,6% das instruções; no FF6 castelo, ~21 janelas/quadro).
#[cfg(feature = "dev-tools")]
const SAMPLE_WINDOW: u32 = 64;
#[cfg(feature = "dev-tools")]
const SAMPLE_PERIOD: u32 = 4096;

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
    /// somava o array inteiro em cada begin/end.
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
    /// Idle genérico (dev-tools): acertos, ciclos agrupados e
    /// rejeições por motivo (idle::IdleReject).
    #[cfg(feature = "dev-tools")]
    pub idle_hits: u64,
    #[cfg(feature = "dev-tools")]
    pub idle_grouped_cycles: u64,
    #[cfg(feature = "dev-tools")]
    pub idle_rejects: [u64; 6],
    /// Amostragem CPU × bus: ticks acumulados por balde
    /// (fetch/leitura/escrita/passo inteiro) nas janelas amostradas.
    #[cfg(feature = "dev-tools")]
    pub sample_ticks: [u64; 4],
    /// Instruções dentro das janelas e instruções elegíveis (caminho
    /// rápido do slice) no período: a razão escala a amostra.
    #[cfg(feature = "dev-tools")]
    pub sample_instr: u64,
    #[cfg(feature = "dev-tools")]
    pub sample_eligible: u64,
    #[cfg(feature = "dev-tools")]
    pub sample_segments: [u64; 3],
    #[cfg(feature = "dev-tools")]
    pub sample_windows: u64,
    #[cfg(feature = "dev-tools")]
    pub sample_clock_reads: u64,
    /// Frequência do relógio de amostragem e custo calibrado de uma
    /// leitura (milli-ticks), preservados entre resets.
    #[cfg(feature = "dev-tools")]
    pub sample_freq_hz: u64,
    #[cfg(feature = "dev-tools")]
    sample_overhead_milli: u64,
    #[cfg(feature = "dev-tools")]
    sample_countdown: u32,
    #[cfg(feature = "dev-tools")]
    sample_left: u32,
    #[cfg(feature = "dev-tools")]
    sample_active: bool,
    #[cfg(feature = "dev-tools")]
    sample_depth: u8,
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
        // A fase da amostragem (countdown) e a calibração sobrevivem
        // ao reset por quadro: sem isso a janela cairia sempre no
        // mesmo ponto do quadro e enviesaria a cena.
        #[cfg(feature = "dev-tools")]
        let keep = (
            self.sample_countdown,
            self.sample_freq_hz,
            self.sample_overhead_milli,
        );
        *self = Self { enabled: self.enabled, ..Self::default() };
        #[cfg(feature = "dev-tools")]
        {
            self.sample_countdown = keep.0;
            self.sample_freq_hz = keep.1;
            self.sample_overhead_milli = keep.2;
        }
    }

    /// Início de instrução do caminho rápido: devolve o tick inicial
    /// se ela cai numa janela amostrada. Chamado só com profile
    /// ligado (build LOG/bench perfil).
    #[cfg(feature = "dev-tools")]
    pub(crate) fn sample_begin_instruction(&mut self) -> Option<u64> {
        self.sample_eligible += 1;
        if self.sample_left > 0 {
            self.sample_left -= 1;
        } else if self.sample_countdown == 0 {
            if self.sample_freq_hz == 0 {
                self.sample_calibrate();
            }
            self.sample_windows += 1;
            self.sample_left = SAMPLE_WINDOW - 1;
            self.sample_countdown = SAMPLE_PERIOD - SAMPLE_WINDOW;
        } else {
            self.sample_countdown -= 1;
            return None;
        }
        self.sample_active = true;
        self.sample_instr += 1;
        self.sample_clock_reads += 1;
        Some(sample_now())
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn sample_end_instruction(&mut self, start: u64) {
        self.sample_active = false;
        self.sample_depth = 0;
        self.sample_clock_reads += 1;
        self.sample_ticks[SAMPLE_STEP] += sample_now().saturating_sub(start);
    }

    /// Segmento de bus dentro da janela (fetch/leitura/escrita).
    /// Aninhado (DMA disparado por escrita de IO) conta no balde de
    /// fora, sem dupla contagem.
    #[cfg(feature = "dev-tools")]
    #[inline]
    pub(crate) fn sample_segment_begin(&mut self) -> Option<u64> {
        if !self.sample_active {
            return None;
        }
        self.sample_depth += 1;
        if self.sample_depth > 1 {
            return None;
        }
        self.sample_clock_reads += 1;
        Some(sample_now())
    }

    #[cfg(feature = "dev-tools")]
    #[inline]
    pub(crate) fn sample_segment_end(&mut self, bucket: usize, start: Option<u64>) {
        if !self.sample_active {
            return;
        }
        self.sample_depth = self.sample_depth.saturating_sub(1);
        if let Some(start) = start {
            self.sample_clock_reads += 1;
            self.sample_segments[bucket] += 1;
            self.sample_ticks[bucket] += sample_now().saturating_sub(start);
        }
    }

    #[cfg(feature = "dev-tools")]
    fn sample_calibrate(&mut self) {
        self.sample_freq_hz = sample_freq_hz();
        // Custo de um par de leituras seguidas, em milli-ticks por
        // leitura: no cntvct de ~24 MHz a leitura custa fração de
        // tick, então a média fracionária importa.
        let mut total = 0u64;
        for _ in 0..256 {
            let a = sample_now();
            let b = sample_now();
            total += b.saturating_sub(a);
        }
        self.sample_overhead_milli = total * 1000 / 512;
    }

    /// Repartição amostrada escalada pro período desde o reset
    /// (um quadro no LOG/bench): [fetch, leitura, escrita,
    /// execução, passo] em ms, já descontado o custo calibrado das
    /// leituras de relógio. Execução = passo − fetch − leitura −
    /// escrita (dispatch/decode/execução e agrupamento idle).
    #[cfg(feature = "dev-tools")]
    pub fn sample_ms(&self) -> [f64; 5] {
        if self.sample_instr == 0 || self.sample_freq_hz == 0 {
            return [0.0; 5];
        }
        // Modelo de overhead (A35 in-order): cada intervalo contém
        // a latência da sua leitura inicial; o intervalo do passo
        // contém ainda as leituras dos segmentos. Desconta-se uma
        // leitura calibrada por segmento em cada balde e todas as
        // leituras no passo. É aproximação declarada: a margem vai
        // no overhead_pct e na comparação passo × core_ms.
        let per_read = self.sample_overhead_milli as f64 / 1000.0;
        let scale = self.sample_eligible as f64 / self.sample_instr as f64;
        let to_ms = |ticks: f64| ticks.max(0.0) / self.sample_freq_hz as f64 * 1000.0 * scale;
        let mut out = [0.0; 5];
        for i in 0..3 {
            out[i] = to_ms(
                self.sample_ticks[i] as f64 - self.sample_segments[i] as f64 * per_read,
            );
        }
        out[4] = to_ms(
            self.sample_ticks[SAMPLE_STEP] as f64
                - self.sample_clock_reads as f64 * per_read,
        );
        out[3] = (out[4] - out[0] - out[1] - out[2]).max(0.0);
        out
    }

    /// Custo estimado da instrumentação como % do tempo amostrado
    /// do passo (leituras de relógio calibradas; o teste de bool
    /// por acesso fora da janela não entra).
    #[cfg(feature = "dev-tools")]
    pub fn sample_overhead_pct(&self) -> f64 {
        let step = self.sample_ticks[SAMPLE_STEP] as f64;
        if step <= 0.0 {
            return 0.0;
        }
        self.sample_clock_reads as f64 * self.sample_overhead_milli as f64 / 1000.0
            / step
            * 100.0
    }
}

/// Relógio de amostragem: cntvct no AArch64 (R36S), rdtsc no x86_64
/// (só pra testar a lógica na VM; número de VM não vale pro
/// aparelho), nanos de Instant no resto.
///
/// SAFETY: leitura de registrador de contador (cntvct/cntfrq/rdtsc),
/// sem memória nem efeito colateral; só existe com dev-tools, fora
/// da build de release. Instant custaria mais por leitura e
/// poluiria a medição que isto existe pra fazer.
#[cfg(all(feature = "dev-tools", target_arch = "aarch64"))]
#[inline]
fn sample_now() -> u64 {
    let v: u64;
    unsafe {
        std::arch::asm!("mrs {v}, cntvct_el0", v = out(reg) v, options(nomem, nostack));
    }
    v
}

#[cfg(all(feature = "dev-tools", target_arch = "aarch64"))]
fn sample_freq_hz() -> u64 {
    let v: u64;
    unsafe {
        std::arch::asm!("mrs {v}, cntfrq_el0", v = out(reg) v, options(nomem, nostack));
    }
    v
}

#[cfg(all(feature = "dev-tools", target_arch = "x86_64"))]
#[inline]
fn sample_now() -> u64 {
    unsafe { core::arch::x86_64::_rdtsc() }
}

#[cfg(all(feature = "dev-tools", target_arch = "x86_64"))]
fn sample_freq_hz() -> u64 {
    // Calibra rdtsc contra Instant por ~2 ms, uma vez por sessão.
    let start = Instant::now();
    let t0 = sample_now();
    while start.elapsed().as_micros() < 2000 {
        std::hint::spin_loop();
    }
    let ticks = sample_now().saturating_sub(t0) as f64;
    (ticks / start.elapsed().as_secs_f64()) as u64
}

#[cfg(all(
    feature = "dev-tools",
    not(any(target_arch = "aarch64", target_arch = "x86_64"))
))]
#[inline]
fn sample_now() -> u64 {
    use std::sync::OnceLock;
    static BASE: OnceLock<Instant> = OnceLock::new();
    BASE.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

#[cfg(all(
    feature = "dev-tools",
    not(any(target_arch = "aarch64", target_arch = "x86_64"))
))]
fn sample_freq_hz() -> u64 {
    1_000_000_000
}

#[cfg(all(test, feature = "dev-tools"))]
mod sample_tests {
    use super::*;

    #[test]
    fn janela_a_cada_periodo() {
        let mut p = CoreProfile { enabled: true, ..Default::default() };
        let mut sampled = 0;
        for _ in 0..10_000 {
            if let Some(t) = p.sample_begin_instruction() {
                sampled += 1;
                p.sample_end_instruction(t);
            }
        }
        // Janelas em 0, 4096 e 8192: 3 × 64.
        assert_eq!(sampled, 192);
        assert_eq!(p.sample_instr, 192);
        assert_eq!(p.sample_eligible, 10_000);
        assert_eq!(p.sample_windows, 3);
        assert!(p.sample_freq_hz > 0);
        assert!(!p.sample_active);
    }

    #[test]
    fn segmento_aninhado_conta_no_de_fora() {
        let mut p = CoreProfile { enabled: true, ..Default::default() };
        let t = p.sample_begin_instruction().unwrap();
        let outer = p.sample_segment_begin();
        assert!(outer.is_some());
        let inner = p.sample_segment_begin();
        assert!(inner.is_none());
        p.sample_segment_end(SAMPLE_READ, inner);
        p.sample_segment_end(SAMPLE_WRITE, outer);
        assert_eq!(p.sample_depth, 0);
        p.sample_end_instruction(t);
        // 2 do passo + 2 do segmento externo; aninhado não lê relógio.
        assert_eq!(p.sample_clock_reads, 4);
    }

    #[test]
    fn reset_preserva_fase_e_calibracao() {
        let mut p = CoreProfile { enabled: true, ..Default::default() };
        for _ in 0..100 {
            if let Some(t) = p.sample_begin_instruction() {
                p.sample_end_instruction(t);
            }
        }
        let countdown = p.sample_countdown;
        let freq = p.sample_freq_hz;
        p.reset();
        assert_eq!(p.sample_countdown, countdown);
        assert_eq!(p.sample_freq_hz, freq);
        assert_eq!(p.sample_instr, 0);
        assert!(!p.sample_active);
    }

    #[test]
    fn sample_ms_escala_e_desconta_overhead() {
        let mut p = CoreProfile { enabled: true, ..Default::default() };
        p.sample_freq_hz = 1_000_000; // 1 tick = 1 µs
        p.sample_instr = 64;
        p.sample_eligible = 4096;
        p.sample_ticks = [1000, 500, 250, 4000];
        p.sample_clock_reads = 320;
        p.sample_overhead_milli = 0;
        let ms = p.sample_ms();
        // Escala 64×: passo 4000 µs amostrados → 256 ms no período.
        assert!((ms[4] - 256.0).abs() < 1e-9);
        assert!((ms[0] - 64.0).abs() < 1e-9);
        assert!((ms[3] - (256.0 - 64.0 - 32.0 - 16.0)).abs() < 1e-9);
        assert_eq!(p.sample_overhead_pct(), 0.0);
    }
}
