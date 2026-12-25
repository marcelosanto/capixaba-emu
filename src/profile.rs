//! Medição opcional por blocos (tasks 39, 51, 52).
//! Desligado: `begin` é só um teste de bool e `end` um teste de Option —
//! nenhum relógio do host é consultado fora do --perf-log.
//! Ligado: um Instant por chamada de subsistema (PPU por scanline,
//! som a cada 512 ciclos, timers/DMA por evento), nunca por instrução.
//! CPU/barramento/IRQ são separados por contadores de ciclos (51):
//! o frontend reparte o resíduo do core proporcionalmente aos ciclos
//! de barramento e de entrada de IRQ registrados aqui.
#[cfg(any(r36s_sdl, test))]
use std::path::Path;
use std::time::Instant;

/// Recursos do aparelho pro LOG (pedido do Marcelo, 19/12/2026):
/// bateria %, temperatura e frequência da CPU, lidos do sysfs do
/// Linux (R36S/Arch-R) 1x por bloco de 60 quadros — nunca por
/// quadro. Sem sysfs (PC sem bateria, Android, Windows) os campos
/// ficam None e as colunas do CSV saem vazias.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
#[cfg(any(r36s_sdl, test))]
pub struct SysInfo {
    pub bateria_pct: Option<u8>,
    pub temperatura_c: Option<f32>,
    pub cpu_mhz: Option<u32>,
}

#[cfg(any(r36s_sdl, test))]
fn read_trim(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

/// Política do cluster do R36S. Somente leitura, uma amostra por bloco de LOG.
#[cfg(any(r36s_sdl, test))]
pub fn cpu_policy_csv(root: &Path) -> String {
    let cpu = root.join("sys/devices/system/cpu");
    let field = |key: &str| {
        read_trim(&cpu.join("cpu0/cpufreq").join(key))
            .or_else(|| read_trim(&cpu.join("cpufreq/policy0").join(key)))
    };
    let mhz = |key| field(key).and_then(|s| s.parse::<u32>().ok())
        .map(|khz| (khz / 1000).to_string()).unwrap_or_default();
    let governor = field("scaling_governor")
        .filter(|g| g.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
        .unwrap_or_default();
    format!("{governor},{},{},{}", mhz("scaling_min_freq"), mhz("scaling_max_freq"), mhz("cpuinfo_max_freq"))
}

/// Lê de `root` ("/" no aparelho; diretório falso nos testes).
#[cfg(any(r36s_sdl, test))]
pub fn read_sysinfo(root: &Path) -> SysInfo {
    SysInfo {
        bateria_pct: read_battery(root),
        temperatura_c: read_temperature(root),
        cpu_mhz: read_cpu_mhz(root),
    }
}

#[cfg(any(r36s_sdl, test))]
fn read_battery(root: &Path) -> Option<u8> {
    // /sys/class/power_supply/<nome>/{type,capacity}: prefere
    // type=Battery; aceita qualquer capacity válido como reserva
    // (nomes variam: battery, rk817-battery, axp20x-battery...).
    let dir = root.join("sys/class/power_supply");
    let mut fallback = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        let Some(cap) = read_trim(&path.join("capacity"))
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|v| (0..=100).contains(v))
        else {
            continue;
        };
        if read_trim(&path.join("type")).as_deref() == Some("Battery") {
            return Some(cap as u8);
        }
        fallback.get_or_insert(cap as u8);
    }
    fallback
}

#[cfg(any(r36s_sdl, test))]
fn read_temperature(root: &Path) -> Option<f32> {
    // /sys/class/thermal/thermal_zone*/temp em miligraus. Prefere
    // zona de CPU/SoC pelo type; senão a maior leitura plausível
    // (é a que importa pra throttle).
    let dir = root.join("sys/class/thermal");
    let mut best: Option<f32> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if !entry.file_name().to_string_lossy().starts_with("thermal_zone") {
            continue;
        }
        let Some(milli) = read_trim(&path.join("temp"))
            .and_then(|s| s.parse::<i32>().ok())
            .filter(|v| (-20_000..=150_000).contains(v))
        else {
            continue;
        };
        let celsius = milli as f32 / 1000.0;
        let kind = read_trim(&path.join("type")).unwrap_or_default().to_lowercase();
        if kind.contains("cpu") || kind.contains("soc") {
            return Some(celsius);
        }
        best = Some(best.map_or(celsius, |b: f32| b.max(celsius)));
    }
    best
}

#[cfg(any(r36s_sdl, test))]
fn read_cpu_mhz(root: &Path) -> Option<u32> {
    // scaling_cur_freq em kHz, por CPU; vale a maior (cluster
    // ativo). Sem cpufreq (VM, Android restrito) fica vazio.
    let dir = root.join("sys/devices/system/cpu");
    let mut best: Option<u32> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        // Só cpu0, cpu1... (fora cpufreq/cpuidle, que são pastas
        // de política, não núcleos).
        if !name.strip_prefix("cpu").is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())) {
            continue;
        }
        if let Some(khz) = read_trim(&entry.path().join("cpufreq/scaling_cur_freq"))
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|v| *v > 0)
        {
            best = Some(best.map_or(khz, |b: u32| b.max(khz)));
        }
    }
    best.map(|khz| khz / 1000)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysinfo_le_sysfs_e_tolera_ausencia() {
        // Raiz falsa imitando o R36S/Arch-R.
        let root = std::env::temp_dir().join(format!("capixaba-sysinfo-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mk = |rel: &str, content: &str| {
            let path = root.join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, content).unwrap();
        };
        mk("sys/class/power_supply/ac/type", "Mains\n");
        mk("sys/class/power_supply/ac/capacity", "100\n");
        mk("sys/class/power_supply/rk817-battery/type", "Battery\n");
        mk("sys/class/power_supply/rk817-battery/capacity", "73\n");
        mk("sys/class/thermal/thermal_zone0/type", "cpu-thermal\n");
        mk("sys/class/thermal/thermal_zone0/temp", "58181\n");
        mk("sys/class/thermal/thermal_zone1/type", "gpu-thermal\n");
        mk("sys/class/thermal/thermal_zone1/temp", "61000\n");
        mk("sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq", "1416000\n");
        mk("sys/devices/system/cpu/cpu1/cpufreq/scaling_cur_freq", "600000\n");
        mk("sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq", "9999000\n");

        assert_eq!(cpu_policy_csv(&root), ",,,");
        mk("sys/devices/system/cpu/cpufreq/policy0/scaling_governor", "schedutil\n");
        mk("sys/devices/system/cpu/cpu0/cpufreq/scaling_min_freq", "600000");
        mk("sys/devices/system/cpu/cpu0/cpufreq/scaling_max_freq", "600000");
        mk("sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq", "1416000");
        assert_eq!(cpu_policy_csv(&root), "schedutil,600,600,1416");
        let info = read_sysinfo(&root);
        assert_eq!(info.bateria_pct, Some(73));
        assert_eq!(info.temperatura_c, Some(58.181));
        assert_eq!(info.cpu_mhz, Some(1416));

        // Sem sysfs: tudo vazio, sem erro (PC/Android/Windows).
        let vazio = read_sysinfo(&root.join("nao-existe"));
        assert_eq!(vazio, SysInfo::default());
        let _ = std::fs::remove_dir_all(&root);
    }
}
