//! Histograma de PC para diagnosticar travas (feature `pc-hist`).
//!
//! Só existe no binário compilado com `--features pc-hist`; o build normal e
//! o `dev-tools` comum não têm nem o gancho no laço da CPU. Este módulo não
//! conhece `Cpu` nem `Bus`: recebe endereços e devolve texto.
use std::collections::{HashMap, VecDeque};
use std::fmt::Write;
use std::hash::{BuildHasherDefault, Hasher};

/// Hasher rápido (estilo FxHash) pras chaves inteiras do
/// histograma: o SipHash padrão custava caro por instrução
/// (FF6 passa de 57 mil instruções/quadro). Sem crate nova.
#[derive(Default)]
struct FastHasher(u64);
impl FastHasher {
    #[inline]
    fn mix(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}
impl Hasher for FastHasher {
    #[inline]
    fn finish(&self) -> u64 { self.0 }
    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes { self.mix(b as u64); }
    }
    #[inline]
    fn write_u32(&mut self, v: u32) { self.mix(v as u64); }
    #[inline]
    fn write_u64(&mut self, v: u64) { self.mix(v); }
    #[inline]
    fn write_usize(&mut self, v: usize) { self.mix(v as u64); }
}
type FastMap<K, V> = HashMap<K, V, BuildHasherDefault<FastHasher>>;

pub const RECENT_FRAMES: usize = 120;

#[derive(Default, Clone)]
struct FrameHist {
    pcs: FastMap<u32, u64>,
    swis: FastMap<(u32, u32), u64>,
    steps: u64,
    halted_steps: u64,
}

impl FrameHist {
    fn add(&mut self, other: &Self) {
        for (k, v) in &other.pcs { *self.pcs.entry(*k).or_insert(0) += *v; }
        for (k, v) in &other.swis { *self.swis.entry(*k).or_insert(0) += *v; }
        self.steps += other.steps;
        self.halted_steps += other.halted_steps;
    }
    fn sub(&mut self, other: &Self) {
        for (k, v) in &other.pcs {
            if let Some(cur) = self.pcs.get_mut(k) {
                *cur = cur.saturating_sub(*v);
                if *cur == 0 { self.pcs.remove(k); }
            }
        }
        for (k, v) in &other.swis {
            if let Some(cur) = self.swis.get_mut(k) {
                *cur = cur.saturating_sub(*v);
                if *cur == 0 { self.swis.remove(k); }
            }
        }
        self.steps = self.steps.saturating_sub(other.steps);
        self.halted_steps = self.halted_steps.saturating_sub(other.halted_steps);
    }
}

#[derive(Default, Clone)]
pub struct PcHist {
    /// Chave: endereço sem o bit 0, com o bit 0 = 1 quando for Thumb.
    pcs: FastMap<u32, u64>,
    /// (número da SWI, PC que chamou) -> vezes.
    swis: FastMap<(u32, u32), u64>,
    steps: u64,
    halted_steps: u64,
    /// Janela móvel dos últimos `RECENT_FRAMES` quadros fechados.
    /// Só existe sob `pc-hist` (ferramenta de diagnóstico); o
    /// relatório da sessão inteira continua nos campos acima.
    current: FrameHist,
    recent: FrameHist,
    buckets: VecDeque<FrameHist>,
}

fn regiao(pc: u32) -> &'static str {
    match pc >> 24 {
        0x00 => "BIOS",
        0x02 => "EWRAM",
        0x03 => "IWRAM",
        0x08..=0x0D => "ROM",
        _ => "outra",
    }
}

fn pct(parte: u64, total: u64) -> f64 {
    if total == 0 { 0.0 } else { parte as f64 * 100.0 / total as f64 }
}

// A GUI pede 16 itens mesmo quando a sessão já tem milhares de PCs.
// O topo do heap é o pior candidato: menor contagem, maior chave no empate.
fn most_frequent<K: Ord + Copy>(counts: &FastMap<K, u64>, n: usize) -> Vec<(K, u64)> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    if n == 0 {
        return Vec::new();
    }
    let mut best = BinaryHeap::with_capacity(n.min(counts.len()));
    for (&key, &count) in counts {
        let item = (Reverse(count), key);
        if best.len() < n {
            best.push(item);
        } else if item < *best.peek().unwrap() {
            *best.peek_mut().unwrap() = item;
        }
    }
    best.into_sorted_vec().into_iter()
        .map(|(Reverse(count), key)| (key, count))
        .collect()
}

fn top_pcs_from(pcs: &FastMap<u32, u64>, n: usize) -> Vec<(u32, bool, u64)> {
    most_frequent(pcs, n).into_iter().map(|(k, c)| (k & !1, k & 1 != 0, c)).collect()
}

fn swi_list_from(swis: &FastMap<(u32, u32), u64>, n: usize) -> Vec<((u32, u32), u64)> {
    most_frequent(swis, n)
}

impl PcHist {
    /// Chamado antes de cada instrução. `halted`: CPU parada em HALT.
    pub fn hit(&mut self, pc: u32, thumb: bool, halted: bool) {
        self.steps += 1;
        self.current.steps += 1;
        if halted {
            self.halted_steps += 1;
            self.current.halted_steps += 1;
            return;
        }
        let key = (pc & !1) | thumb as u32;
        // Um mapa só por instrução: o total da sessão funde o
        // balde no frame_end (distintos/quadro << instruções).
        *self.current.pcs.entry(key).or_insert(0) += 1;
    }

    /// Chamado quando uma SWI acabou de ser executada.
    pub fn swi(&mut self, num: u32, pc: u32) {
        *self.current.swis.entry((num, pc)).or_insert(0) += 1;
    }

    /// Fecha o quadro corrente na janela móvel. A ferramenta chama
    /// uma vez por quadro emulado; sem isto a janela recente fica
    /// vazia (o total da sessão não depende disto).
    pub fn frame_end(&mut self) {
        let bucket = std::mem::take(&mut self.current);
        // Sessão = baldes fechados; o quadro parcial entra nas
        // consultas (top_pcs/swi_list/report) somando `current`.
        for (k, v) in &bucket.pcs { *self.pcs.entry(*k).or_insert(0) += *v; }
        for (k, v) in &bucket.swis { *self.swis.entry(*k).or_insert(0) += *v; }
        self.recent.add(&bucket);
        self.buckets.push_back(bucket);
        while self.buckets.len() > RECENT_FRAMES {
            if let Some(mut old) = self.buckets.pop_front() {
                self.recent.sub(&old);
                // Recicla os mapas do balde expirado como próximo
                // `current`: sem realocar/crescer mapa por quadro.
                old.pcs.clear();
                old.swis.clear();
                old.steps = 0;
                old.halted_steps = 0;
                if old.pcs.capacity() > self.current.pcs.capacity() {
                    self.current = old;
                }
            }
        }
        if self.current.pcs.capacity() < 1024 {
            self.current.pcs.reserve(1024);
        }
    }

    /// Mapa da sessão incluindo o quadro parcial ainda aberto.
    fn session_pcs(&self) -> FastMap<u32, u64> {
        let mut m = self.pcs.clone();
        for (k, v) in &self.current.pcs { *m.entry(*k).or_insert(0) += *v; }
        m
    }
    fn session_swis(&self) -> FastMap<(u32, u32), u64> {
        let mut m = self.swis.clone();
        for (k, v) in &self.current.swis { *m.entry(*k).or_insert(0) += *v; }
        m
    }

    pub fn recent_frames(&self) -> usize { self.buckets.len() }
    pub fn recent_steps(&self) -> u64 { self.recent.steps }
    pub fn recent_halted_steps(&self) -> u64 { self.recent.halted_steps }
    pub fn recent_top_pcs(&self, n: usize) -> Vec<(u32, bool, u64)> {
        top_pcs_from(&self.recent.pcs, n)
    }
    pub fn recent_swi_list(&self, n: usize) -> Vec<((u32, u32), u64)> {
        swi_list_from(&self.recent.swis, n)
    }
    /// Histograma só da janela recente, no mesmo formato do total.
    pub fn recent_report(
        &self,
        peek: &mut dyn FnMut(u32, bool) -> u32,
        extra: &[String],
    ) -> String {
        let janela = PcHist {
            pcs: self.recent.pcs.clone(),
            swis: self.recent.swis.clone(),
            steps: self.recent.steps,
            halted_steps: self.recent.halted_steps,
            ..Default::default()
        };
        janela.report(self.recent_frames(), peek, extra)
    }

    pub fn steps(&self) -> u64 { self.steps }
    pub fn halted_steps(&self) -> u64 { self.halted_steps }
    /// (pc, thumb, vezes) mais executados, desempate por endereço.
    pub fn top_pcs(&self, n: usize) -> Vec<(u32, bool, u64)> {
        if self.current.pcs.is_empty() {
            top_pcs_from(&self.pcs, n)
        } else {
            top_pcs_from(&self.session_pcs(), n)
        }
    }
    /// ((número, pc chamador), vezes) mais chamadas.
    pub fn swi_list(&self, n: usize) -> Vec<((u32, u32), u64)> {
        if self.current.swis.is_empty() {
            swi_list_from(&self.swis, n)
        } else {
            swi_list_from(&self.session_swis(), n)
        }
    }

    /// `peek(pc, thumb)` devolve o opcode (16 bits em Thumb, 32 em ARM).
    /// `extra`: linhas do estado final (registradores, IRQ, DMA, timers).
    pub fn report(
        &self,
        frames: usize,
        peek: &mut dyn FnMut(u32, bool) -> u32,
        extra: &[String],
    ) -> String {
        let mut o = String::new();
        let session_pcs = self.session_pcs();
        let session_swis = self.session_swis();
        let ativos = self.steps - self.halted_steps;
        let _ = writeln!(o, "== Histograma de PC ({frames} quadros) ==");
        let _ = writeln!(
            o,
            "instruções observadas: {} | em HALT: {} ({:.1}%) | executando: {} | PCs distintos: {}",
            self.steps,
            self.halted_steps,
            pct(self.halted_steps, self.steps),
            ativos,
            session_pcs.len()
        );
        if ativos > 0 {
            let _ = writeln!(o, "por quadro: {} instruções executando", ativos / frames.max(1) as u64);
        }

        let mut top: Vec<(u32, u64)> = session_pcs.iter().map(|(k, v)| (*k, *v)).collect();
        // Desempate por endereço: saída estável entre execuções.
        top.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));

        let _ = writeln!(o, "\n-- 16 PCs mais executados --");
        let mut acumulado = 0u64;
        for (key, n) in top.iter().take(16) {
            let thumb = key & 1 != 0;
            let pc = key & !1;
            let op = peek(pc, thumb);
            acumulado += n;
            let largura = if thumb { 4 } else { 8 };
            let _ = writeln!(
                o,
                "{pc:08X} {} {:<5} {n:>10} {:5.1}%  opcode {op:0largura$X}",
                if thumb { "T" } else { "A" },
                regiao(pc),
                pct(*n, ativos),
            );
        }
        let _ = writeln!(
            o,
            "os 16 PCs somam {:.1}% das instruções executando{}",
            pct(acumulado, ativos),
            if pct(acumulado, ativos) > 60.0 {
                " -> laço curto dominando (espera ocupada provável)"
            } else {
                ""
            }
        );

        // Blocos de 64 bytes: um laço que passa por várias instruções
        // aparece aqui como um bloco só.
        let mut blocos: FastMap<u32, u64> = FastMap::default();
        for (key, n) in &session_pcs {
            *blocos.entry((key & !1) >> 6).or_insert(0) += n;
        }
        let mut blocos: Vec<(u32, u64)> = blocos.into_iter().collect();
        blocos.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let _ = writeln!(o, "\n-- 8 blocos de 64 bytes mais executados --");
        for (b, n) in blocos.iter().take(8) {
            let base = b << 6;
            let _ = writeln!(o, "{base:08X}..{:08X} {:<5} {n:>10} {:5.1}%", base + 63, regiao(base), pct(*n, ativos));
        }

        let _ = writeln!(o, "\n-- SWIs executadas --");
        if session_swis.is_empty() {
            let _ = writeln!(o, "nenhuma");
        } else {
            let mut swis: Vec<((u32, u32), u64)> = session_swis.iter().map(|(k, v)| (*k, *v)).collect();
            swis.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            for ((num, pc), n) in swis.iter().take(16) {
                let aviso = if *num > 0x19 && !matches!(*num, 0x1F | 0x27) { "  <- NÃO implementada (ignorada)" } else { "" };
                let _ = writeln!(o, "SWI 0x{num:02X} chamada de {pc:08X}: {n} vezes{aviso}");
            }
        }

        if !extra.is_empty() {
            let _ = writeln!(o, "\n-- Estado final --");
            for linha in extra {
                let _ = writeln!(o, "{linha}");
            }
        }
        o
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranking_matches_full_sort_with_ties_and_limits() {
        let mut counts = FastMap::default();
        for i in 0..2048u32 {
            counts.insert(i, u64::from(i % 37));
        }
        let mut expected: Vec<_> = counts.iter().map(|(&k, &v)| (k, v)).collect();
        expected.sort_by_key(|&(k, v)| (std::cmp::Reverse(v), k));
        for n in [0, 1, 16, 75, 2048, usize::MAX] {
            assert_eq!(most_frequent(&counts, n), expected[..n.min(expected.len())]);
        }
    }

    #[test]
    fn laco_curto_domina_e_halt_fica_de_fora() {
        let mut h = PcHist::default();
        for _ in 0..900 {
            h.hit(0x0300_1000, false, false);
            h.hit(0x0300_1004, false, false);
        }
        for _ in 0..100 {
            h.hit(0x0800_0200, true, false);
        }
        for _ in 0..50 {
            h.hit(0x0800_0200, true, true); // HALT não entra no histograma
        }
        h.swi(0x05, 0x0800_0300);
        h.swi(0x1A, 0x0800_0310);
        let mut peek = |pc: u32, thumb: bool| if thumb { 0x4770 } else { pc ^ 0xE1A0_0000 };
        let txt = h.report(10, &mut peek, &["pc-hist.patchR0=00000001".to_owned()]);
        assert!(txt.contains("em HALT: 50 (2.6%)"), "{txt}");
        assert!(txt.contains("PCs distintos: 3"), "{txt}");
        let linhas: Vec<&str> = txt.lines().collect();
        let i = linhas.iter().position(|l| l.starts_with("03001000")).unwrap();
        let j = linhas.iter().position(|l| l.starts_with("03001004")).unwrap();
        assert!(i < j, "empate resolvido por endereço"); // 900 contra 900
        assert!(txt.contains("03001000 A IWRAM"), "{txt}");
        assert!(txt.contains("08000200 T ROM"), "{txt}");
        assert!(txt.contains("opcode 4770"), "{txt}");
        assert!(txt.contains("laço curto dominando"), "{txt}");
        assert!(txt.contains("SWI 0x1A chamada de 08000310: 1 vezes  <- NÃO implementada"), "{txt}");
        assert!(txt.contains("SWI 0x05 chamada de 08000300: 1 vezes\n"), "{txt}");
        assert!(txt.contains("R0=00000001"));
        // 1900 instruções executando / 10 quadros
        assert!(txt.contains("por quadro: 190"), "{txt}");
    }

    #[test]
    fn janela_recente_expira_quadros_antigos() {
        let mut h = PcHist::default();
        // Quadro 0: laço antigo. Depois 120 quadros do laço novo:
        // o antigo tem que sair da janela, mas ficar no total.
        for _ in 0..50 { h.hit(0x0300_1000, false, false); }
        h.swi(0x02, 0x0800_0100);
        h.frame_end();
        for _ in 0..RECENT_FRAMES {
            for _ in 0..10 { h.hit(0x0300_2000, true, false); }
            h.hit(0x0800_0200, true, true);
            h.frame_end();
        }
        assert_eq!(h.recent_frames(), RECENT_FRAMES);
        assert_eq!(h.recent_steps(), (RECENT_FRAMES * 11) as u64);
        assert_eq!(h.recent_halted_steps(), RECENT_FRAMES as u64);
        assert_eq!(h.recent_top_pcs(1), vec![(0x0300_2000, true, 1200)]);
        assert!(h.recent_swi_list(4).is_empty());
        assert_eq!(h.top_pcs(2)[0], (0x0300_2000, true, 1200));
        assert!(h.steps() > h.recent_steps());
        let txt = h.recent_report(&mut |_, _| 0x4770, &[]);
        assert!(txt.contains("Histograma de PC (120 quadros)"), "{txt}");
        assert!(!txt.contains("03001000"), "{txt}");
    }

    #[test]
    fn vazio_nao_divide_por_zero() {
        let h = PcHist::default();
        let txt = h.report(0, &mut |_, _| 0, &[]);
        assert!(txt.contains("instruções observadas: 0"));
        assert!(txt.contains("nenhuma"));
    }
}
