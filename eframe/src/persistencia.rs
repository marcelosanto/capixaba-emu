//! Carga manual, automática e rewind compartilham a proteção da bateria.
use capixaba_emu::System;

pub(crate) fn restaurar(sys: &mut dyn System, estado: &[u8]) -> bool {
    let bateria = sys.save_ram().to_vec();
    if !sys.load_state(estado) {
        return false;
    }
    if !bateria.is_empty() {
        sys.load_save_ram(&bateria);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use capixaba_emu::{make_system, Kind};

    #[test]
    fn estado_antigo_preserva_save_novo_e_recusa_truncamento() {
        for kind in [Kind::Gb, Kind::Gbc, Kind::Gba] {
            let mut rom = vec![0; 32768];
            rom[0x147] = 3;
            rom[0x149] = 2;
            if matches!(kind, Kind::Gbc) {
                rom[0x143] = 128;
            }
            rom[512..520].copy_from_slice(b"SRAM_V11");
            let mut anterior = make_system(rom.clone(), kind);
            let n = anterior.save_ram().len();
            assert!(n > 0);
            anterior.load_save_ram(&vec![5; n]);
            anterior.run_frame();
            let estado = anterior.save_state();
            let mut atual = make_system(rom, kind);
            let recente = vec![9; n];
            atual.load_save_ram(&recente);
            assert!(restaurar(atual.as_mut(), &estado));
            assert_eq!(atual.save_ram(), recente);
            let antes = atual.save_state();
            assert!(!restaurar(atual.as_mut(), &estado[..estado.len() / 2]));
            assert_eq!(atual.save_state(), antes);
        }
    }
}
