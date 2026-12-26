//! Bateria/temperatura/frequencia do aparelho (sysfs do R36S/Arch-R)
//! para o LOG de desempenho. Fora do core: e leitura do aparelho,
//! nao emulacao.
use std::path::Path;

/// Recursos do aparelho pro LOG (pedido do Marcelo, 19/12/2026):
/// bateria %, temperatura e frequência da CPU, lidos do sysfs do
/// Linux (R36S/Arch-R) 1x por bloco de 60 quadros — nunca por
/// quadro. Sem sysfs (PC sem bateria, Android, Windows) os campos
/// ficam None e as colunas do CSV saem vazias.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct SysInfo {
    pub bateria_pct: Option<u8>,
    pub temperatura_c: Option<f32>,
    pub cpu_mhz: Option<u32>,
}

fn read_trim(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_owned())
}

/// Política do cluster do R36S. Somente leitura, uma amostra por bloco de LOG.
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
pub fn read_sysinfo(root: &Path) -> SysInfo {
    SysInfo {
        bateria_pct: read_battery(root),
        temperatura_c: read_temperature(root),
        cpu_mhz: read_cpu_mhz(root),
    }
}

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
