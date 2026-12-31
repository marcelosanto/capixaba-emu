//! Barramento, memória, saves de cartucho, GPIO/RTC e cache de instruções.

use super::*;
use std::collections::VecDeque;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum SaveKind {
    Sram,
    Flash64,
    Flash128,
    Eeprom,
}

/// Override por código de cartucho (header 0xAC): Zelda Minish Cap
/// (BZME/BZMP/BZMJ...) é EEPROM_V124 de 8 KiB. ROM traduzida pode vir
/// expandida/preenchida além dos 16 MiB originais ou sem a string da
/// biblioteca; sem o override a janela EEPROM some do endereço que a
/// biblioteca do jogo usa e ele lê lixo ("arquivo corrompido") e não
/// salva. O tamanho também é fixo: nunca cair pra 512 B.
pub(super) fn eeprom_fixo_8k(rom: &[u8]) -> bool {
    // BZM = Minish Cap; AZL = A Link to the Past & Four Swords;
    // U3I = Boktai. Todos EEPROM de 8 KiB; tradução pode apagar a
    // string EEPROM_V da ROM e expandir o tamanho, então o código
    // do cartucho decide tipo/tamanho/janela. U3I entrou
    // na 0.20.7 do GitHub: sem ele a leitura do save após reiniciar
    // caía na validação estrita do bit de preenchimento.
    matches!(
        rom.get(0xAC..0xAF),
        Some(b"BZM") | Some(b"AZL") | Some(b"U3I")
    )
}

pub(super) fn detect_save_kind(rom: &[u8]) -> SaveKind {
    let has = |needle: &[u8]| rom.windows(needle.len()).any(|w| w == needle);
    if eeprom_fixo_8k(rom) {
        SaveKind::Eeprom
    } else if has(b"FLASH1M_V") {
        SaveKind::Flash128
    } else if has(b"FLASH512_V") || has(b"FLASH_V") {
        SaveKind::Flash64
    } else if has(b"EEPROM_V") {
        SaveKind::Eeprom
    } else {
        SaveKind::Sram
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Dma {
    pub(super) src: u32,
    pub(super) dst: u32,
    pub(super) count: u16,
    pub(super) control: u16,
    pub(super) internal_src: u32,
    pub(super) internal_dst: u32,
    pub(super) internal_count: u32,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Timer {
    pub(super) reload: u16,
    pub(super) counter: u16,
    pub(super) control: u16,
    pub(super) prescale_acc: u32,
}


/// GPIO do cartucho: RTC Seiko S-3511A e sensor solar do Boktai,
/// dividindo os mesmos pinos. Registradores em 0x080000C4 (dados),
/// C6 (direção), C8 (controle).
/// RTC: bit0 SCK, bit1 SIO, bit2 CS. Protocolo serial LSB-first:
/// comando 0110 + registrador(3 bits) + R/W, depois bytes em BCD.
/// Só existe se a ROM traz a string "SIIRTC_V".
/// Solar (GBATEK): bit0 CLK, bit1 RST, bit3 FLG (entrada). Com CS
/// baixo, RST alto zera o contador interno e amostra o limiar do
/// nível de luz; cada borda de subida do CLK incrementa o contador
/// e FLG sobe quando ele alcança o limiar — quanto mais luz, menor
/// o limiar e mais cedo FLG sobe. Detectado pelo código do
/// cartucho (família Boktai), pois não há string na ROM.
/// Sem nenhum dos dois, os endereços leem como ROM comum e
/// escritas são ignoradas.
#[derive(Clone)]
pub(super) struct Rtc {
    pub(super) present: bool,
    pub(super) data: u16,
    pub(super) direction: u16,
    pub(super) control: u16,
    // relógio: ano(0-99), mês, dia, dia da semana, hora, min, seg
    pub(super) datetime: [u8; 7],
    pub(super) status: u8,
    pub(super) alarm: [u8; 2], // hora, minuto (BCD)
    pub(super) cycle_acc: u32,
    // estado serial
    pub(super) cs: bool,
    pub(super) sck: bool,
    pub(super) bits: u32,
    pub(super) bit_count: u8,
    pub(super) command: Option<u8>,
    pub(super) out_bytes: Vec<u8>,
    pub(super) in_bytes: Vec<u8>,
    pub(super) sio_out: bool,
    // sensor solar (Boktai)
    pub(super) solar_present: bool,
    /// Nível de luz escolhido no menu (0 = escuro, 10 = sol forte).
    pub(super) solar_level: u8,
    pub(super) solar_counter: u8,
    pub(super) solar_sample: u8,
    pub(super) solar_clk: bool,
}

/// Códigos de cartucho com sensor solar (Boktai 1/2/3 + sample).
const SOLAR_GAME_CODES: [&[u8; 4]; 8] = [
    b"U3IJ", b"U3IE", b"U3IP", b"U32J", b"U32E", b"U32P", b"U33J", b"A3IJ",
];
/// Limiar por nível: amostra = 0xFF - (0x16 + lux). No escuro o
/// jogo mede ~0xE9 pulsos; no nível 10, ~0x32 (medidor cheio
/// passa de 0x50). Mesma calibração dos emuladores de referência.
const SOLAR_LUX: [u8; 11] = [0, 5, 11, 18, 27, 42, 62, 84, 109, 139, 183];
/// Padrão jogável sem passar pelo menu (meio do medidor).
pub(super) const SOLAR_LEVEL_DEFAULT: u8 = 5;

pub(super) fn bcd(v: u8) -> u8 {
    ((v / 10) << 4) | (v % 10)
}
pub(super) fn unbcd(v: u8) -> u8 {
    ((v >> 4) * 10) + (v & 0xF)
}

impl Rtc {
    pub(super) fn new(rom: &[u8]) -> Self {
        let present = rom.windows(8).any(|w| w == b"SIIRTC_V");
        let solar_present = rom
            .get(0xAC..0xB0)
            .is_some_and(|code| SOLAR_GAME_CODES.iter().any(|c| *c == code));
        // Relógio inicial no fuso local do sistema.
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0)
            + crate::local_offset_secs();
        let days = secs.div_euclid(86400);
        let tod = secs.rem_euclid(86400);
        // civil-from-days (Howard Hinnant)
        let z = days + 719468;
        let era = z.div_euclid(146097);
        let doe = z.rem_euclid(146097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = if m <= 2 { y + 1 } else { y };
        let dow = (days + 4).rem_euclid(7); // 1970-01-01 = quinta (4)
        Self {
            present,
            data: 0,
            direction: 0,
            control: 0,
            datetime: [
                (year.rem_euclid(100)) as u8,
                m as u8,
                d as u8,
                dow as u8,
                (tod / 3600) as u8,
                ((tod / 60) % 60) as u8,
                (tod % 60) as u8,
            ],
            status: 0x02, // 24h
            alarm: [0, 0],
            cycle_acc: 0,
            cs: false,
            sck: false,
            bits: 0,
            bit_count: 0,
            command: None,
            out_bytes: Vec::new(),
            in_bytes: Vec::new(),
            sio_out: false,
            solar_present,
            solar_level: SOLAR_LEVEL_DEFAULT,
            solar_counter: 0,
            solar_sample: Self::solar_threshold(SOLAR_LEVEL_DEFAULT),
            solar_clk: false,
        }
    }

    fn solar_threshold(level: u8) -> u8 {
        0xFF - (0x16 + SOLAR_LUX[level.min(10) as usize])
    }

    /// Há algum dispositivo GPIO no cartucho (RTC ou solar)?
    pub(super) fn gpio_present(&self) -> bool {
        self.present || self.solar_present
    }

    pub(super) fn set_solar_level(&mut self, level: u8) {
        self.solar_level = level.min(10);
    }

    fn solar_flag(&self) -> bool {
        self.solar_present && self.solar_counter >= self.solar_sample
    }

    pub(super) fn tick(&mut self, cycles: u32) -> bool {
        if !self.present {
            return false;
        }
        self.cycle_acc += cycles;
        let mut irq = false;
        while self.cycle_acc >= CPU_HZ as u32 {
            self.cycle_acc -= CPU_HZ as u32;
            irq |= self.advance_second();
        }
        irq
    }

    pub(super) fn advance_second(&mut self) -> bool {
        let dt = &mut self.datetime;
        dt[6] += 1;
        if dt[6] >= 60 {
            dt[6] = 0;
            dt[5] += 1;
            if dt[5] >= 60 {
                dt[5] = 0;
                dt[4] += 1;
                if dt[4] >= 24 {
                    dt[4] = 0;
                    dt[3] = (dt[3] + 1) % 7;
                    dt[2] += 1;
                    let leap = dt[0] % 4 == 0;
                    let dim = match dt[1] {
                        2 => if leap { 29 } else { 28 },
                        4 | 6 | 9 | 11 => 30,
                        _ => 31,
                    };
                    if dt[2] > dim {
                        dt[2] = 1;
                        dt[1] += 1;
                        if dt[1] > 12 {
                            dt[1] = 1;
                            dt[0] = (dt[0] + 1) % 100;
                        }
                    }
                }
            }
        }
        // alarme: status bit2 = IRQ enable; dispara no minuto certo, seg 0
        self.status & 0x04 != 0
            && self.datetime[6] == 0
            && bcd(self.datetime[4]) == self.alarm[0]
            && bcd(self.datetime[5]) == self.alarm[1]
    }

    pub(super) fn read_reg(&self, addr: u32) -> Option<u16> {
        if !self.gpio_present() || self.control & 1 == 0 {
            return None; // sem GPIO ou leitura desabilitada: lê como ROM
        }
        Some(match addr & 0xFF {
            0xC4 => {
                // Latch ecoa, menos SIO (bit1, do RTC) e FLG
                // (bit3, do solar quando presente): entradas do
                // dispositivo, não do que o jogo escreveu.
                let mut v = self.data & !0x2;
                if self.sio_out {
                    v |= 0x2;
                }
                if self.solar_present {
                    v &= !0x8;
                    if self.solar_flag() {
                        v |= 0x8;
                    }
                }
                v & 0xF
            }
            0xC6 => self.direction & 0xF,
            0xC8 => self.control & 1,
            _ => return None,
        })
    }

    pub(super) fn write_reg(&mut self, addr: u32, val: u16) {
        if !self.gpio_present() {
            return;
        }
        match addr & 0xFF {
            0xC4 => self.write_data(val & 0xF),
            0xC6 => self.direction = val & 0xF,
            0xC8 => self.control = val & 1,
            _ => {}
        }
    }

    // Cada comando válido tem tamanho fixo. Reset e comandos desconhecidos
    // não recebem dados, mesmo se o jogo continuar pulsando SCK.
    pub(super) fn payload_len(cmd: u8) -> usize {
        match cmd {
            0x62 | 0x63 => 1,
            0x64 | 0x65 => 7,
            0x66 | 0x67 => 3,
            0x68 | 0x69 => 2,
            _ => 0,
        }
    }

    pub(super) fn write_data(&mut self, val: u16) {
        let sck = val & 1 != 0;
        let sio = val & 2 != 0;
        let cs = val & 4 != 0;
        self.data = val;
        if self.solar_present && !cs {
            // Sensor solar: CLK=bit0, RST=bit1 (o SIO do RTC).
            // CS alto é conversa com o RTC — o sensor não conta.
            if sio {
                self.solar_counter = 0;
                self.solar_sample = Self::solar_threshold(self.solar_level);
            }
            if sck && !self.solar_clk {
                self.solar_counter = self.solar_counter.saturating_add(1);
            }
            self.solar_clk = sck;
        }
        if cs != self.cs {
            // Encerrar ou iniciar uma transferência libera a linha SIO.
            self.sio_out = false;
            self.bits = 0;
            self.bit_count = 0;
            self.command = None;
            self.out_bytes.clear();
            self.in_bytes.clear();
        }
        if cs && sck && !self.sck {
            // borda de subida do SCK com CS ativo: um bit
            if self.command.is_none() {
                if sio {
                    self.bits |= 1 << self.bit_count;
                }
                self.bit_count += 1;
                if self.bit_count == 8 {
                    self.start_command(self.bits as u8);
                }
            } else if !self.out_bytes.is_empty() {
                // leitura: apresenta o próximo bit no SIO
                let total = self.bit_count as usize;
                if let Some(byte) = self.out_bytes.get(total / 8) {
                    self.sio_out = (byte >> (total % 8)) & 1 != 0;
                    self.bit_count += 1;
                } else {
                    // Resposta esgotada: ignorar pulsos até CS reiniciar.
                    self.sio_out = false;
                }
            } else if self.command.is_some_and(|cmd| self.in_bytes.len() < Self::payload_len(cmd)) {
                // escrita: acumula bits LSB-first
                if sio {
                    self.bits |= 1 << (self.bit_count % 8);
                }
                self.bit_count += 1;
                if self.bit_count % 8 == 0 {
                    self.in_bytes.push(self.bits as u8);
                    self.bits = 0;
                    self.apply_write();
                }
            }
        }
        self.cs = cs;
        self.sck = sck;
    }

    pub(super) fn start_command(&mut self, cmd: u8) {
        self.command = Some(cmd);
        self.bits = 0;
        self.bit_count = 0;
        // comando: 0110 no nibble alto (LSB-first chega como 0x6x),
        // registrador nos bits 3..1, bit0 = leitura
        let reg = (cmd >> 1) & 7;
        let read = cmd & 1 != 0;
        if cmd & 0xF0 != 0x60 {
            return;
        }
        match (reg, read) {
            (0, _) => {
                // reset: status volta a 24h, alarme limpo
                self.status = 0x02;
                self.alarm = [0, 0];
            }
            (1, true) => self.out_bytes = vec![self.status],
            (2, true) => {
                self.out_bytes = self.datetime.iter().map(|&v| bcd(v)).collect();
            }
            (3, true) => {
                self.out_bytes = self.datetime[4..].iter().map(|&v| bcd(v)).collect();
            }
            (4, true) => self.out_bytes = self.alarm.to_vec(),
            _ => {}
        }
    }

    pub(super) fn apply_write(&mut self) {
        let Some(cmd) = self.command else { return };
        if cmd & 0xF0 != 0x60 || cmd & 1 != 0 {
            return;
        }
        let reg = (cmd >> 1) & 7;
        match reg {
            1 if !self.in_bytes.is_empty() => {
                self.status = self.in_bytes[0] & 0x0E | 0x02; // força 24h
            }
            2 if self.in_bytes.len() >= 7 => {
                for i in 0..7 {
                    self.datetime[i] = unbcd(self.in_bytes[i]);
                }
                self.datetime[3] %= 7;
            }
            3 if self.in_bytes.len() >= 3 => {
                for i in 0..3 {
                    self.datetime[4 + i] = unbcd(self.in_bytes[i]);
                }
            }
            4 if self.in_bytes.len() >= 2 => {
                self.alarm = [self.in_bytes[0], self.in_bytes[1]];
            }
            _ => {}
        }
    }
}

// Variante B: custos e prazos juntos antes dos contadores e da tabela.
// A serialização de estados é campo a campo, independente deste layout.
#[cfg_attr(feature = "bus-agrupado", repr(C, align(64)))]
pub struct Bus {
    // Ciclos desde a última sincronização e prazo absoluto relativo a ela.
    pub(super) timer_pending: u32,
    pub(super) timer_deadline: u32,
    /// Ciclos de barramento (waitstates) acumulados no passo atual.
    pub(super) access_cycles: u32,
    /// Ciclos gastos por DMA: a CPU fica parada (contenção básica).
    pub(super) dma_cycles: u32,
    /// Último endereço acessado, pra distinguir acesso sequencial (S)
    /// de não-sequencial (N) nos waitstates de ROM.
    pub(super) last_access: u32,
    /// Prefetch do WAITCNT (bit 14, task 38): buffer de até 8 halfwords
    /// a partir de prefetch_start, enchido durante ciclos livres.
    pub(super) prefetch_start: u32,
    pub(super) audio_window_cycles: u32,
    pub(super) current_pc: u32,
    pub(super) sram_cost: u32,
    pub(super) prefetch_halfwords: u8,
    pub(super) halted: bool,
    pub(super) prefetch_on: bool,
    /// IRQ pendente cacheado: IE & IF & IME sem reler o IO
    /// a cada instrução. Atualizado em escrita 0x200/0x202/0x208 e
    /// em request_irq; recalculado ao restaurar estado.
    pub(super) irq_pending_cached: bool,
    /// WAITCNT decodificado: custo de halfword ROM por região
    /// [WS0/WS1/WS2][não-sequencial/sequencial], SRAM e prefetch ligado.
    /// Recalculado só na escrita em 0x204, não a cada acesso.
    pub(super) rom_half_cost: [[u32; 2]; 3],
    pub(super) profile: crate::CoreProfile,
    /// Page table de leitura: por região (addr>>24),
    /// ponteiro base + máscara + custo — leitura de dados sem
    /// match de região nem bounds check. Ponteiros são das
    /// alocações Box/Arc do próprio Bus (estáveis ao mover o
    /// Bus); trocar a ROM exige refresh_read_pages().
    pub(super) read_pages: [ReadPage; 16],

    pub(super) rom: Arc<[u8]>,
    pub(super) rom_fingerprint: u64,
    pub(super) bios: Box<[u8; 0x4000]>,
    pub(super) ewram: Box<[u8; 0x4_0000]>,
    pub(super) iwram: Box<[u8; 0x8000]>,
    pub(super) io: Box<[u8; 0x400]>,
    pub(super) palette: Box<[u8; 0x400]>,
    pub(super) vram: Box<[u8; 0x1_8000]>,
    pub(super) oam: Box<[u8; 0x400]>,
    pub(super) save_kind: SaveKind,
    pub(super) save: Vec<u8>,
    /// EEPROM de 8 KiB conhecida pelo código do cartucho (Minish Cap):
    /// largura de endereço sempre 14 bits e janela em todo 0x0D.
    pub(super) eeprom_fixo_8k: bool,
    /// Janela EEPROM em todo 0x0D (ROM efetiva <= 16 MiB, contando só
    /// preenchimento uniforme além disso como não-efetivo).
    pub(super) eeprom_janela_total: bool,
    pub(super) flash_state: u8,
    pub(super) flash_bank: usize,
    pub(super) eeprom_bits: Vec<u8>,
    pub(super) eeprom_read: VecDeque<u8>,
    pub(super) dma: [Dma; 4],
    pub(super) timers: [Timer; 4],
    pub(super) fifo: [VecDeque<i8>; 2],
    /// Linha do tempo do DirectSound na janela de áudio corrente:
    /// (offset em ciclos, ds_current após o overflow). Sem isto, um
    /// passo longo (DMA/SWI) sincronizava os timers em bloco: as
    /// amostras intermediárias eram descartadas, a FIFO esvaziava
    /// sem refill intermediário e o som repetia/agarrava com chiado
    /// (Senhor dos Anéis). A geração de áudio consome os eventos nos
    /// offsets certos, mantendo o agrupamento de 512 ciclos.
    pub(super) ds_events: VecDeque<(u32, [i8; 2])>,
    pub(super) ds_audio_start: [i8; 2],
    pub(super) last_bios_word: u32,
    pub(super) key_state: u16,
    pub(super) bg_ref: [[i32; 2]; 2],
    pub(super) sound: Sound,
    /// Cache de paleta já convertida pra RGB888.
    pub(super) palette_cache: Box<[u32; 512]>,
    pub(super) rtc: Rtc,
    /// Lista de OBJ ativos parseada uma vez por mudança de OAM.
    pub(super) obj_list: Vec<ObjEntry>,
    pub(super) obj_list_dirty: bool,
    /// Algum OBJ semitransparente (mode 1) na lista: decide se o
    /// compositor precisa da segunda camada mesmo sem janela.
    pub(super) obj_has_semi: bool,
    /// Algum OBJ de janela (mode 2): só então o compositor de janela
    /// precisa do caminho completo N=6.
    pub(super) obj_has_window: bool,
    /// Índices de OBJ por scanline (Hobbit com PPU
    /// de 7,7 ms/quadro): sem isto cada uma das 160 linhas varria os
    /// 128 OBJ pra achar os da linha. OBJ com mosaico fica em lista
    /// à parte (a linha amostrada depende do mosaico vigente) e é
    /// mesclado por índice de OAM, preservando orçamento/empate.
    pub(super) obj_lines: Vec<Vec<u16>>,
    pub(super) obj_mosaic_idx: Vec<u16>,
    /// Contadores de diagnóstico (feature `pc-hist`, rom-tester):
    /// pedidos de IRQ por bit, execuções/unidades de DMA, overflows
    /// de timer e leituras de KEYINPUT. Release sem a feature não
    /// tem nem os campos.
    #[cfg(feature = "pc-hist")]
    pub(super) debug_irq_requests: [u64; 14],
    #[cfg(feature = "pc-hist")]
    pub(super) debug_dma_runs: [u64; 4],
    #[cfg(feature = "pc-hist")]
    pub(super) debug_dma_units: [u64; 4],
    #[cfg(feature = "pc-hist")]
    pub(super) debug_timer_overflows: [u64; 4],
    #[cfg(feature = "pc-hist")]
    pub(super) debug_keyinput_reads: u64,
}

/// Página de leitura: kind 0=lento/geral, 1=direto (ptr+máscara),
/// 2=VRAM (offset não-linear), 3=ROM (custo WAITCNT + limite).
///
/// SAFETY (derefs da page table em read8/16/32): ptr é base de
/// alocação Box/Arc do próprio Bus, montada em refresh_read_pages
/// e estável enquanto o Bus vive (trocar a ROM chama refresh);
/// kind 1 mascara o offset pro tamanho exato da região, kind 2
/// usa vram_offset (< 96K) e kind 3 confere off+largura <=
/// rom.len() antes de ler. Nenhum outro lugar monta ReadPage.
#[derive(Clone, Copy)]
pub(super) struct ReadPage {
    pub(super) ptr: usize,
    pub(super) mask: u32,
    pub(super) cost: u8,
    pub(super) cost32: u8,
    pub(super) kind: u8,
}
pub(super) const READ_PAGE_SLOW: ReadPage =
    ReadPage { ptr: 0, mask: 0, cost: 1, cost32: 1, kind: 0 };

/// Classes Thumb por bits 15-8: 0 shift/add-sub, 1 imediato8,
/// 2 ALU reg, 3 hi-reg/BX, 4 LDR literal, 5 load/store reg,
/// 6 load/store imediato, 7 halfword imediato, 8 SP relativo,
/// 9 ADD PC/SP, 10 misc (ADD SP/PUSH/POP), 11 LDM/STM,
/// 12 branch condicional/SWI, 13 B, 14 indefinido, 15 BL.
pub(super) const THUMB_LUT: [u8; 256] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1,
    2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 4, 4, 4, 4,
    5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5, 5,
    6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6,
    6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6, 6,
    7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7, 7,
    8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8, 8,
    9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9,
    10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10,
    11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11, 11,
    12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12, 12,
    13, 13, 13, 13, 13, 13, 13, 13, 14, 14, 14, 14, 14, 14, 14, 14,
    15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15, 15,
];

/// OBJ já parseado pra scanline: evita reler/redecodificar os
/// 128 atributos a cada uma das 160 linhas quando a OAM não mudou.
#[derive(Clone, Copy)]
pub(super) struct ObjEntry {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) bw: usize,
    pub(super) bh: usize,
    pub(super) affine: bool,
    pub(super) mosaic: bool,
    pub(super) color256: bool,
    pub(super) mode: u16,
    pub(super) priority: u8,
    pub(super) palette: usize,
    pub(super) tile_base: usize,
    pub(super) flip_x: bool,
    pub(super) flip_y: bool,
    pub(super) group: usize,
}

impl Bus {
    pub(super) fn new(rom: Arc<[u8]>) -> Self {
        let rom_fingerprint = crate::fingerprint(&rom);
        let save_kind = detect_save_kind(&rom);
        let eeprom_fixo_8k = eeprom_fixo_8k(&rom);
        // Janela em todo 0x0D pra qualquer EEPROM: tradução
        // expandida além de 16 MiB fazia a janela sumir do
        // 0x0D000000 que a biblioteca do jogo usa (Minish/Zelda
        // não criavam save). Jogo genuíno de 32 MiB usa o topo
        // 0x0DFFFF00, que continua dentro da janela.
        let eeprom_janela_total = save_kind == SaveKind::Eeprom;
        let save_size = match save_kind {
            SaveKind::Sram => 0x8000,
            SaveKind::Flash64 => 0x1_0000,
            SaveKind::Flash128 => 0x2_0000,
            SaveKind::Eeprom => 0x2000,
        };
        let mut bus = Self {
            rom,
            rom_fingerprint,
            bios: Box::new([0; 0x4000]),
            ewram: Box::new([0; 0x4_0000]),
            iwram: Box::new([0; 0x8000]),
            io: Box::new([0; 0x400]),
            palette: Box::new([0; 0x400]),
            vram: Box::new([0; 0x1_8000]),
            oam: Box::new([0; 0x400]),
            save_kind,
            save: vec![0xFF; save_size],
            eeprom_fixo_8k,
            eeprom_janela_total,
            flash_state: 0,
            flash_bank: 0,
            eeprom_bits: Vec::new(),
            eeprom_read: VecDeque::new(),
            dma: [Dma::default(); 4],
            timers: [Timer::default(); 4],
            timer_pending: 0,
            timer_deadline: u32::MAX,
            profile: crate::CoreProfile::default(),
            fifo: [VecDeque::new(), VecDeque::new()],
            ds_events: VecDeque::new(),
            ds_audio_start: [0; 2],
            audio_window_cycles: 0,
            halted: false,
            last_bios_word: 0xE129_F000,
            current_pc: 0x0800_0000,
            key_state: 0x03FF,
            bg_ref: [[0; 2]; 2],
            sound: Sound::new(),
            access_cycles: 0,
            dma_cycles: 0,
            last_access: 0,
            prefetch_start: 0,
            prefetch_halfwords: 0,
            palette_cache: Box::new([0; 512]),
            rtc: Rtc::new(&[]),
            rom_half_cost: [[4, 2], [4, 4], [4, 8]],
            sram_cost: 4,
            prefetch_on: false,
            irq_pending_cached: false,
            obj_list: Vec::new(),
            obj_list_dirty: true,
            obj_has_semi: false,
            obj_has_window: false,
            obj_lines: (0..160).map(|_| Vec::new()).collect(),
            obj_mosaic_idx: Vec::new(),
            read_pages: [READ_PAGE_SLOW; 16],
            #[cfg(feature = "pc-hist")]
            debug_irq_requests: [0; 14],
            #[cfg(feature = "pc-hist")]
            debug_dma_runs: [0; 4],
            #[cfg(feature = "pc-hist")]
            debug_dma_units: [0; 4],
            #[cfg(feature = "pc-hist")]
            debug_timer_overflows: [0; 4],
            #[cfg(feature = "pc-hist")]
            debug_keyinput_reads: 0,
        };
        bus.refresh_read_pages();
        bus.rtc = Rtc::new(&bus.rom);
        bus.init_hle_bios();
        bus.reset_io();
        bus
    }

    pub(super) fn init_hle_bios(&mut self) {
        let put = |bios: &mut [u8; 0x4000], addr: usize, word: u32| {
            bios[addr..addr + 4].copy_from_slice(&word.to_le_bytes());
        };
        put(&mut self.bios, 0x00, 0xEA00_001E);
        put(&mut self.bios, 0x18, 0xEA00_0042);
        put(&mut self.bios, 0x128, 0xE92D_500F);
        put(&mut self.bios, 0x12C, 0xE3A0_0301);
        put(&mut self.bios, 0x130, 0xE28F_E000);
        put(&mut self.bios, 0x134, 0xE510_F004);
        put(&mut self.bios, 0x138, 0xE8BD_500F);
        put(&mut self.bios, 0x13C, 0xE25E_F004);
        put(&mut self.bios, 0x140, 0xEF02_0000);
        put(&mut self.bios, 0x144, 0xE3A0_1301);
        put(&mut self.bios, 0x148, 0xE151_20B8);
        put(&mut self.bios, 0x14C, 0xE112_0000);
        put(&mut self.bios, 0x150, 0x0AFF_FFFA);
        put(&mut self.bios, 0x154, 0xE1C2_2000);
        put(&mut self.bios, 0x158, 0xE141_20B8);
        put(&mut self.bios, 0x15C, 0xE1B0_F00E);
    }

    pub(super) fn reset_io(&mut self) {
        let set16 = |io: &mut [u8; 0x400], off: usize, v: u16| {
            io[off..off + 2].copy_from_slice(&v.to_le_bytes());
        };
        set16(&mut self.io, 0x020, 0x0100);
        set16(&mut self.io, 0x026, 0x0100);
        set16(&mut self.io, 0x030, 0x0100);
        set16(&mut self.io, 0x036, 0x0100);
        set16(&mut self.io, 0x088, 0x0200);
        set16(&mut self.io, 0x130, 0x03FF);
        set16(&mut self.io, 0x134, 0x8000);
        set16(&mut self.io, 0x300, 0x0001);
        self.refresh_waitcnt();
        self.refresh_irq_pending();
    }

    /// Decodifica o WAITCNT uma vez por escrita.
    pub(super) fn refresh_waitcnt(&mut self) {
        let w = self.io16(0x204) as u32;
        let first = [4u32, 3, 2, 8];
        let seq_tables = [[2u32, 1], [4, 1], [8, 1]];
        let f_bits = [(w >> 2) & 3, (w >> 5) & 3, (w >> 8) & 3];
        let s_bits = [(w >> 4) & 1, (w >> 7) & 1, (w >> 10) & 1];
        for r in 0..3 {
            self.rom_half_cost[r] = [
                first[f_bits[r] as usize],
                seq_tables[r][s_bits[r] as usize],
            ];
        }
        self.sram_cost = first[(w & 3) as usize];
        self.prefetch_on = w & (1 << 14) != 0;
    }

    #[inline]
    pub(super) fn refresh_irq_pending(&mut self) {
        self.irq_pending_cached =
            self.io16(0x208) & 1 != 0 && (self.io16(0x200) & self.io16(0x202)) != 0;
    }

    #[inline]
    pub(super) fn io16(&self, off: usize) -> u16 {
        u16::from_le_bytes([self.io[off], self.io[off + 1]])
    }
    #[inline]
    pub(super) fn set_io16(&mut self, off: usize, v: u16) {
        self.io[off..off + 2].copy_from_slice(&v.to_le_bytes());
    }

    pub(super) fn set_irq_mirror(&mut self, value: u16) {
        let bytes = value.to_le_bytes();
        if self.iwram[0x7FF8..0x7FFA] != bytes {
            self.iwram[0x7FF8..0x7FFA].copy_from_slice(&bytes);
        }
    }

    pub(super) fn request_irq(&mut self, mask: u16) {
        #[cfg(feature = "pc-hist")]
        for bit in 0..14 {
            if mask & (1 << bit) != 0 {
                self.debug_irq_requests[bit] += 1;
            }
        }
        let f = self.io16(0x202) | mask;
        self.set_io16(0x202, f);
        let cur = u16::from_le_bytes([self.iwram[0x7FF8], self.iwram[0x7FF9]]) | mask;
        self.set_irq_mirror(cur);
        if mask != 0 {
            self.halted = false;
        }
        self.refresh_irq_pending();
    }

    #[inline]
    pub(super) fn irq_pending(&self) -> bool {
        self.irq_pending_cached
    }

    /// Custo em ciclos de um acesso ao barramento.
    /// Regiões internas: IWRAM/IO/OAM 1 ciclo; EWRAM 3 (16 bits) ou 6
    /// (32 bits, barramento de 16); palette/VRAM 1, ou 2 em 32 bits.
    /// ROM/SRAM usam a tabela do WAITCNT já decodificada em
    /// refresh_waitcnt, com sequencial mais barato que não-sequencial.
    #[inline]
    pub(super) fn access_cost(&self, addr: u32, width: u32) -> u32 {
        match addr >> 24 {
            0x02 => if width == 4 { 6 } else { 3 },
            0x05 | 0x06 => if width == 4 { 2 } else { 1 },
            0x08..=0x0D => {
                let region = (((addr >> 24) - 0x08) >> 1) as usize;
                let costs = self.rom_half_cost[region];
                let seq = addr == self.last_access.wrapping_add(width);
                let half = costs[seq as usize];
                // ROM é barramento de 16 bits: 32 bits = dois acessos
                if width == 4 { half + costs[1] } else { half }
            }
            0x0E | 0x0F => self.sram_cost,
            _ => 1,
        }
    }

    pub(super) fn clear_prefetch(&mut self) {
        self.prefetch_start = 0;
        self.prefetch_halfwords = 0;
    }

    #[inline]
    pub(super) fn charge(&mut self, addr: u32, width: u32) {
        let cost = self.access_cost(addr, width);
        self.account(addr, cost, (0x08..=0x0D).contains(&(addr >> 24)));
    }

    /// Contabiliza um acesso já decodificado: os caminhos
    /// quentes de leitura/escrita fundem cobrança + acesso num único
    /// match de região, sem repetir a decodificação em access_cost,
    /// note_write e *_inner. Custo, last_access, profiler e prefetch
    /// ficam idênticos aos de charge().
    #[inline(always)]
    pub(super) fn account(&mut self, addr: u32, cost: u32, in_rom: bool) {
        self.access_cycles += cost;
        self.last_access = addr;
        if self.profile.enabled {
            // LOG desligado é o regime normal: caminho frio fora do
            // corpo quente (custo por acesso IWRAM/ROM).
            std::hint::cold_path();
            self.profile.count_region(addr, 1);
            self.profile.bus_accesses += 1;
            self.profile.bus_cycles += cost as u64;
        }
        if in_rom {
            if self.prefetch_halfwords != 0 { self.clear_prefetch(); }
        } else if self.prefetch_on
            && self.prefetch_halfwords > 0
            && self.prefetch_halfwords < 8
        {
            // Buffer saturado (8) é o regime comum em laço: sem
            // aritmética nem escrita quando já está cheio.
            let fill = ((cost + 1) / 2) as u8;
            self.prefetch_halfwords = (self.prefetch_halfwords + fill).min(8);
        }
    }

    /// Custo de halfword em ROM pela tabela WAITCNT, com
    /// sequencial detectado pelo último acesso — mesmo cálculo de
    /// access_cost, sem o match de região.
    #[inline]
    pub(super) fn rom_cost(&self, addr: u32, width: u32) -> u32 {
        let region = (((addr >> 24) - 0x08) >> 1) as usize;
        let costs = self.rom_half_cost[region];
        let seq = addr == self.last_access.wrapping_add(width);
        let half = costs[seq as usize];
        if width == 4 { half + costs[1] } else { half }
    }

    #[inline]
    fn account_fetch(&mut self, addr: u32, width: u32, cost: u32) {
        self.clear_prefetch();
        self.access_cycles += cost;
        self.last_access = addr;
        if self.profile.enabled {
            std::hint::cold_path();
            if width == 2 { self.profile.fetch_thumb += 1; } else { self.profile.fetch_arm += 1; }
            self.profile.count_region(addr, 1);
            self.profile.bus_accesses += 1;
            self.profile.bus_cycles += cost as u64;
        }
    }

    /// Busca de opcode com prefetch do WAITCNT (bit 14, task 38).
    /// Buffer de até 8 halfwords: opcode já bufferizado custa 1 ciclo;
    /// a cada busca o buffer avança e repõe 1 halfword (busca sequencial
    /// durante a execução). Branch fora do buffer e dado em ROM/DMA
    /// invalidam. Bit 14 = 0: custo cheio, como antes.
    #[inline(always)]
    #[cfg(test)]
    pub(super) fn charge_fetch(&mut self, addr: u32, width: u32) {
        // 0.18.4: fetch de RAM interna (dominante nos CSVs: IWRAM) sem
        // passar pelo match geral de access_cost/prefetch de ROM.
        match addr >> 24 {
            0x03 => return self.account_fetch(addr, width, 1),
            0x02 => return self.account_fetch(addr, width, if width == 4 { 6 } else { 3 }),
            _ => {}
        }
        self.charge_external_fetch(addr, width);
    }

    #[inline(always)]
    fn charge_external_fetch(&mut self, addr: u32, width: u32) {
        // 0.19.5: fetch sequencial em ROM é o dominante
        // (Thumb 64-78 mil/quadro). Buffer de prefetch começando
        // exatamente aqui: custo 1, avança sem divisão/fim de buffer.
        // Sem prefetch e sequencial: custo S direto da região.
        // Semântica (ciclos, buffer, last_access, perfil) idêntica.
        if (0x08..=0x0C).contains(&(addr >> 24)) {
            let fast_cost = if self.prefetch_on
                && self.prefetch_halfwords > 0
                && self.prefetch_start == addr
            {
                self.prefetch_start = addr.wrapping_add(width);
                self.prefetch_halfwords = (self.prefetch_halfwords
                    .saturating_sub((width / 2) as u8) + 1).min(8);
                Some(1)
            } else if !self.prefetch_on
                && addr == self.last_access.wrapping_add(width)
            {
                if self.prefetch_halfwords != 0 { self.clear_prefetch(); }
                let region = (((addr >> 24) - 0x08) >> 1) as usize;
                let seq = self.rom_half_cost[region][1];
                Some(if width == 4 { seq * 2 } else { seq })
            } else {
                None
            };
            if let Some(cost) = fast_cost {
                self.access_cycles += cost;
                self.last_access = addr;
                if self.profile.enabled {
                    std::hint::cold_path();
                    if width == 2 { self.profile.fetch_thumb += 1; } else { self.profile.fetch_arm += 1; }
                    self.profile.count_region(addr, 1);
                    self.profile.bus_accesses += 1;
                    self.profile.bus_cycles += cost as u64;
                }
                return;
            }
        }
        let in_rom = (0x08..=0x0D).contains(&(addr >> 24));
        let cost = if self.prefetch_on && in_rom {
            let end = self.prefetch_start.wrapping_add(self.prefetch_halfwords as u32 * 2);
            if self.prefetch_halfwords > 0 && addr >= self.prefetch_start && addr < end {
                let consumed = ((addr - self.prefetch_start) / 2) as u8 + (width / 2) as u8;
                self.prefetch_halfwords = self.prefetch_halfwords.saturating_sub(consumed);
                self.prefetch_start = addr.wrapping_add(width);
                self.prefetch_halfwords = (self.prefetch_halfwords + 1).min(8);
                1
            } else {
                let c = self.rom_cost(addr, width);
                self.prefetch_start = addr.wrapping_add(width);
                self.prefetch_halfwords = 1;
                c
            }
        } else {
            let c = self.access_cost(addr, width);
            self.clear_prefetch();
            c
        };
        self.access_cycles += cost;
        self.last_access = addr;
        if self.profile.enabled {
            if width == 2 { self.profile.fetch_thumb += 1; } else { self.profile.fetch_arm += 1; }
            self.profile.count_region(addr, 1);
            self.profile.bus_accesses += 1;
            self.profile.bus_cycles += cost as u64;
        }
    }

    // ARM e Thumb buscam diretamente na RAM. Somente a lista de
    // sprites depende da invalidação após uma escrita.
    #[inline]
    pub(super) fn note_write(&mut self, addr: u32) {
        if addr >> 24 == 7 { self.obj_list_dirty = true; }
    }

    /// Amostragem CPU × bus (só dev-tools): cronometra o
    /// acesso quando ele cai numa janela amostrada; fora dela é um
    /// teste de bool, e sem dev-tools o wrapper some no inline.
    #[inline(always)]
    fn timed<T>(&mut self, _bucket: usize, f: impl FnOnce(&mut Self) -> T) -> T {
        #[cfg(feature = "dev-tools")]
        {
            let start = self.profile.sample_segment_begin();
            let value = f(self);
            self.profile.sample_segment_end(_bucket, start);
            value
        }
        #[cfg(not(feature = "dev-tools"))]
        {
            f(self)
        }
    }

    pub(super) fn refresh_read_pages(&mut self) {
        let direct = |ptr: *const u8, mask: u32, cost: u8, cost32: u8| ReadPage {
            ptr: ptr as usize, mask, cost, cost32, kind: 1,
        };
        let mut pages = [READ_PAGE_SLOW; 16];
        pages[0x02] = direct(self.ewram.as_ptr(), 0x3_FFFF, 3, 6);
        pages[0x03] = direct(self.iwram.as_ptr(), 0x7FFF, 1, 1);
        pages[0x05] = direct(self.palette.as_ptr(), 0x3FF, 1, 2);
        pages[0x06] = ReadPage {
            ptr: self.vram.as_ptr() as usize, mask: 0x1_FFFF,
            cost: 1, cost32: 2, kind: 2,
        };
        pages[0x07] = direct(self.oam.as_ptr(), 0x3FF, 1, 2);
        for r in 0x08..=0x0C {
            pages[r] = ReadPage {
                ptr: self.rom.as_ptr() as usize, mask: 0x01FF_FFFF,
                cost: 0, cost32: 0, kind: 3,
            };
        }
        self.read_pages = pages;
    }

    /// Busca Thumb direta: o índice da LUT já é o byte alto da instrução.
    #[inline(always)]
    pub fn fetch16_decoded(&mut self, addr: u32) -> (u16, u8) {
        self.timed(crate::profile::SAMPLE_FETCH, |b| b.fetch16_decoded_impl(addr))
    }

    #[inline(always)]
    fn fetch16_decoded_impl(&mut self, addr: u32) -> (u16, u8) {
        let addr = addr & !1;
        if addr >> 24 == 0x03 {
            self.account_fetch(addr, 2, 1);
            let op = read_u16_at(&*self.iwram, addr as usize & 0x7ffe);
            return (op, THUMB_LUT[(op >> 8) as usize]);
        }
        if addr >> 24 == 0x02 {
            self.account_fetch(addr, 2, 3);
            let op = read_u16_at(&*self.ewram, addr as usize & 0x3_fffe);
            return (op, THUMB_LUT[(op >> 8) as usize]);
        }
        self.charge_external_fetch(addr, 2);
        // Evita consultar e preencher o cache de 48 KiB para obter
        // apenas dois bytes. A cobrança de WAITCNT continua acima.
        let op = match addr >> 24 {
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C8).contains(&addr) => {
                let off = addr as usize & 0x01ff_fffe;
                if off + 2 <= self.rom.len() {
                    read_u16_at(&self.rom, off)
                } else {
                    0xffff
                }
            }
            _ => self.read16_inner(addr),
        };
        (op, THUMB_LUT[(op >> 8) as usize])
    }

    /// Busca ARM: (opcode, cond<<3 | grupo pré-decodificado).
    #[inline(always)]
    pub fn fetch32_decoded(&mut self, addr: u32) -> (u32, u8) {
        self.timed(crate::profile::SAMPLE_FETCH, |b| b.fetch32_decoded_impl(addr))
    }

    #[inline(always)]
    fn fetch32_decoded_impl(&mut self, addr: u32) -> (u32, u8) {
        let addr = addr & !3;
        if addr >> 24 == 0x03 {
            self.account_fetch(addr, 4, 1);
            let op = read_u32_at(&*self.iwram, addr as usize & 0x7ffc);
            return (op, (((op >> 28) << 3) | ((op >> 25) & 7)) as u8);
        }
        if addr >> 24 == 0x02 {
            self.account_fetch(addr, 4, 6);
            let op = read_u32_at(&*self.ewram, addr as usize & 0x3_fffc);
            return (op, (((op >> 28) << 3) | ((op >> 25) & 7)) as u8);
        }
        self.charge_external_fetch(addr, 4);
        // Direto nas regiões quentes (logs 21/12: FF6 executa ARM em
        // IWRAM, HP/Lodis em gamepak): sem hash/consulta ao icache de
        // 48 KiB por instrução, igual ao fetch Thumb. A cobrança de
        // WAITCNT/prefetch continua em charge_fetch, e código
        // reescrito em RAM vale na hora (sem invalidação).
        let op = match addr >> 24 {
            0x08..=0x0C if addr != 0x0800_00C4 => {
                let off = addr as usize & 0x01ff_fffc;
                if off + 4 <= self.rom.len() {
                    read_u32_at(&self.rom, off)
                } else {
                    0xffff_ffff
                }
            }
            _ => self.read32_inner(addr),
        };
        (op, (((op >> 28) << 3) | ((op >> 25) & 7)) as u8)
    }

    pub(super) fn refresh_palette_entry(&mut self, off: usize) {
        let idx = (off & 0x3FE) / 2;
        let v = u16::from_le_bytes([self.palette[idx * 2], self.palette[idx * 2 + 1]]) as u32;
        let r = (v & 0x1F) * 255 / 31;
        let g = ((v >> 5) & 0x1F) * 255 / 31;
        let b = ((v >> 10) & 0x1F) * 255 / 31;
        self.palette_cache[idx] = (r << 16) | (g << 8) | b;
    }

    pub(super) fn refresh_palette_cache(&mut self) {
        for i in 0..512 {
            self.refresh_palette_entry(i * 2);
        }
    }

    #[inline(always)]
    pub fn read8(&mut self, addr: u32) -> u8 {
        self.timed(crate::profile::SAMPLE_READ, |b| b.read8_impl(addr))
    }

    #[inline(always)]
    fn read8_impl(&mut self, addr: u32) -> u8 {
        #[cfg(feature = "dev-tools")]
        if self.profile.enabled {
            self.profile.observe_read(self.current_pc, addr, 1);
        }
        // Page table: região -> ponteiro+máscara+custo.
        if addr >> 24 < 16 {
            let page = self.read_pages[(addr >> 24) as usize];
            if page.kind == 1 {
                    self.account(addr, page.cost as u32, false);
                    return unsafe { *((page.ptr + (addr & page.mask) as usize) as *const u8) };
            } else if page.kind == 2 {
                    self.account(addr, 1, false);
                    return unsafe { *((page.ptr + vram_offset(addr)) as *const u8) };
            } else if page.kind == 3 && !(0x0800_00C4..=0x0800_00C9).contains(&addr) {
                    let cost = self.rom_cost(addr, 1);
                    self.account(addr, cost, true);
                    let off = (addr & page.mask) as usize;
                    return if off < self.rom.len() {
                        unsafe { *((page.ptr + off) as *const u8) }
                    } else { 0xFF };
            }
        }
        self.charge(addr, 1);
        self.read8_inner(addr)
    }

    pub(super) fn read8_inner(&mut self, addr: u32) -> u8 {
        match addr >> 24 {
            0x00 => {
                if addr < 0x4000 && self.current_pc < 0x4000 {
                    self.bios[addr as usize]
                } else {
                    (self.last_bios_word >> ((addr & 3) * 8)) as u8
                }
            }
            0x02 => self.ewram[(addr as usize) & 0x3_FFFF],
            0x03 => self.iwram[(addr as usize) & 0x7FFF],
            0x04 => self.read_io8((addr as usize) & 0x3FF),
            0x05 => self.palette[(addr as usize) & 0x3FF],
            0x06 => self.vram[vram_offset(addr)],
            0x07 => self.oam[(addr as usize) & 0x3FF],
            0x08..=0x0D => {
                if (0x0800_00C4..=0x0800_00C9).contains(&addr) {
                    if let Some(v) = self.rtc.read_reg(addr & !1) {
                        return (v >> ((addr & 1) * 8)) as u8;
                    }
                }
                if self.save_kind == SaveKind::Eeprom && self.is_eeprom_addr(addr) {
                    self.eeprom_read.pop_front().unwrap_or(1)
                } else {
                    let off = (addr as usize) & 0x01FF_FFFF;
                    self.rom.get(off).copied().unwrap_or(0xFF)
                }
            }
            0x0E | 0x0F => self.read_backup((addr as usize) & 0xFFFF),
            _ => 0,
        }
    }

    #[inline(always)]
    pub fn read16(&mut self, addr: u32) -> u16 {
        self.timed(crate::profile::SAMPLE_READ, |b| b.read16_impl(addr))
    }

    #[inline(always)]
    fn read16_impl(&mut self, addr: u32) -> u16 {
        let addr = addr & !1;
        #[cfg(feature = "dev-tools")]
        if self.profile.enabled {
            self.profile.observe_read(self.current_pc, addr, 2);
        }
        // Regiões quentes diretas (21/12): IWRAM/EWRAM/gamepak sem
        // carregar a página nem desviar por kind. Custo idêntico.
        match addr >> 24 {
            0x03 => {
                self.account(addr, 1, false);
                return read_u16_at(&*self.iwram, addr as usize & 0x7ffe);
            }
            0x02 => {
                self.account(addr, 3, false);
                return read_u16_at(&*self.ewram, addr as usize & 0x3_fffe);
            }
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C8).contains(&addr) => {
                let cost = self.rom_cost(addr, 2);
                self.account(addr, cost, true);
                let off = addr as usize & 0x01ff_fffe;
                return if off + 2 <= self.rom.len() {
                    read_u16_at(&self.rom, off)
                } else { 0xFFFF };
            }
            _ => {}
        }
        if addr >> 24 < 16 {
            let page = self.read_pages[(addr >> 24) as usize];
            if page.kind == 1 {
                    self.account(addr, page.cost as u32, false);
                    let p = (page.ptr + (addr & page.mask & !1) as usize) as *const u16;
                    return unsafe { p.read_unaligned() }.to_le();
            } else if page.kind == 2 {
                    self.account(addr, 1, false);
                    let p = (page.ptr + (vram_offset(addr) & !1)) as *const u16;
                    return unsafe { p.read_unaligned() }.to_le();
            } else if page.kind == 3 && !(0x0800_00C4..=0x0800_00C8).contains(&addr) {
                    let cost = self.rom_cost(addr, 2);
                    self.account(addr, cost, true);
                    let off = (addr & page.mask & !1) as usize;
                    return if off + 2 <= self.rom.len() {
                        unsafe { ((page.ptr + off) as *const u16).read_unaligned() }.to_le()
                    } else { 0xFFFF };
            }
        }
        self.charge(addr, 2);
        self.read16_inner(addr)
    }

    pub(super) fn read16_inner(&mut self, addr: u32) -> u16 {
        // Caminho rápido direto nas fatias, sem 2x read8.
        match addr >> 24 {
            0x02 => return read_u16_at(&*self.ewram, (addr as usize) & 0x3_FFFE),
            0x03 => return read_u16_at(&*self.iwram, (addr as usize) & 0x7FFE),
            0x05 => return read_u16_at(&*self.palette, (addr as usize) & 0x3FE),
            0x06 => return read_u16_at(&*self.vram, vram_offset(addr) & !1),
            0x07 => return read_u16_at(&*self.oam, (addr as usize) & 0x3FE),
            0x08..=0x0C => {
                if (0x0800_00C4..=0x0800_00C8).contains(&addr) {
                    if let Some(v) = self.rtc.read_reg(addr) {
                        return v;
                    }
                }
                let o = (addr as usize) & 0x01FF_FFFE;
                return if o + 2 <= self.rom.len() {
                    read_u16_at(&self.rom, o)
                } else {
                    0xFFFF
                };
            }
            _ => {}
        }
        if (0x0D00_0000..0x0E00_0000).contains(&addr)
            && self.save_kind == SaveKind::Eeprom
            && self.is_eeprom_addr(addr)
        {
            return self.eeprom_read.pop_front().unwrap_or(1) as u16;
        }
        if addr >> 24 == 0x0E || addr >> 24 == 0x0F {
            let b = self.read8_inner(addr) as u16;
            return b | (b << 8);
        }
        u16::from_le_bytes([self.read8_inner(addr), self.read8_inner(addr + 1)])
    }

    #[inline(always)]
    pub fn read32(&mut self, addr: u32) -> u32 {
        self.timed(crate::profile::SAMPLE_READ, |b| b.read32_impl(addr))
    }

    #[inline(always)]
    fn read32_impl(&mut self, addr: u32) -> u32 {
        let addr = addr & !3;
        #[cfg(feature = "dev-tools")]
        if self.profile.enabled {
            self.profile.observe_read(self.current_pc, addr, 4);
        }
        match addr >> 24 {
            0x03 => {
                self.account(addr, 1, false);
                return read_u32_at(&*self.iwram, addr as usize & 0x7ffc);
            }
            0x02 => {
                self.account(addr, 6, false);
                return read_u32_at(&*self.ewram, addr as usize & 0x3_fffc);
            }
            0x08..=0x0C if addr != 0x0800_00C4 => {
                let cost = self.rom_cost(addr, 4);
                self.account(addr, cost, true);
                let off = addr as usize & 0x01ff_fffc;
                return if off + 4 <= self.rom.len() {
                    read_u32_at(&self.rom, off)
                } else { 0xFFFF_FFFF };
            }
            _ => {}
        }
        if addr >> 24 < 16 {
            let page = self.read_pages[(addr >> 24) as usize];
            if page.kind == 1 {
                    self.account(addr, page.cost32 as u32, false);
                    let p = (page.ptr + (addr & page.mask & !3) as usize) as *const u32;
                    return unsafe { p.read_unaligned() }.to_le();
            } else if page.kind == 2 {
                    self.account(addr, 2, false);
                    let p = (page.ptr + (vram_offset(addr) & !3)) as *const u32;
                    return unsafe { p.read_unaligned() }.to_le();
            } else if page.kind == 3 && addr != 0x0800_00C4 {
                    let cost = self.rom_cost(addr, 4);
                    self.account(addr, cost, true);
                    let off = (addr & page.mask & !3) as usize;
                    return if off + 4 <= self.rom.len() {
                        unsafe { ((page.ptr + off) as *const u32).read_unaligned() }.to_le()
                    } else { 0xFFFF_FFFF };
            }
        }
        self.charge(addr, 4);
        self.read32_inner(addr)
    }

    pub(super) fn read32_inner(&mut self, addr: u32) -> u32 {
        match addr >> 24 {
            0x02 => return read_u32_at(&*self.ewram, (addr as usize) & 0x3_FFFC),
            0x03 => return read_u32_at(&*self.iwram, (addr as usize) & 0x7FFC),
            0x05 => return read_u32_at(&*self.palette, (addr as usize) & 0x3FC),
            0x06 => return read_u32_at(&*self.vram, vram_offset(addr) & !3),
            0x07 => return read_u32_at(&*self.oam, (addr as usize) & 0x3FC),
            0x08..=0x0D => {
                if addr == 0x0800_00C4 {
                    if let Some(v) = self.rtc.read_reg(addr) {
                        let hi = self.rtc.read_reg(addr + 2).unwrap_or(0);
                        return v as u32 | ((hi as u32) << 16);
                    }
                }
                if self.save_kind == SaveKind::Eeprom && self.is_eeprom_addr(addr) {
                    return self.eeprom_read.pop_front().unwrap_or(1) as u32;
                }
                let o = (addr as usize) & 0x01FF_FFFC;
                if o + 4 <= self.rom.len() {
                    return read_u32_at(&self.rom, o);
                }
                return 0xFFFF_FFFF;
            }
            0x0E | 0x0F => {
                let b = self.read8_inner(addr) as u32;
                return b * 0x0101_0101;
            }
            _ => {}
        }
        u32::from_le_bytes([
            self.read8_inner(addr),
            self.read8_inner(addr + 1),
            self.read8_inner(addr + 2),
            self.read8_inner(addr + 3),
        ])
    }

    pub(super) fn read_io8(&mut self, off: usize) -> u8 {
        if (0x100..0x110).contains(&off) { self.sync_timers(); }
        #[cfg(feature = "pc-hist")]
        if off == 0x130 {
            self.debug_keyinput_reads += 1;
        }
        match off {
            0x130 => self.key_state as u8,
            0x131 => (self.key_state >> 8) as u8,
            0x060..=0x0A7 => self.sound.read(off, &self.io),
            _ => self.io[off],
        }
    }

    pub(super) fn is_eeprom_addr(&self, addr: u32) -> bool {
        addr >> 24 == 0x0D && (self.eeprom_janela_total || addr >= 0x0DFF_FF00)
    }

    pub(super) fn read_backup(&mut self, off: usize) -> u8 {
        match self.save_kind {
            SaveKind::Flash64 | SaveKind::Flash128 => {
                if self.flash_state == 3 {
                    // ID do chip tem que casar com o tamanho: a biblioteca
                    // FLASH512 do jogo rejeita ID de chip de 1Mbit (Sanyo
                    // 0x62/0x13) e trata o save como inexistente — foi o
                    // caso do Sword of Mana (só "novo jogo" com save válido).
                    // Flash64: Panasonic MN63F805MNP; Flash128: Sanyo.
                    let (manufacturer, device) = match self.save_kind {
                        SaveKind::Flash64 => (0x32, 0x1B),
                        _ => (0x62, 0x13),
                    };
                    return match off {
                        0 => manufacturer,
                        1 => device,
                        _ => 0xFF,
                    };
                }
                let base = self.flash_bank * 0x1_0000;
                self.save.get(base + off).copied().unwrap_or(0xFF)
            }
            SaveKind::Eeprom => 0xFF,
            SaveKind::Sram => self.save.get(off & 0x7FFF).copied().unwrap_or(0xFF),
        }
    }

    #[inline(always)]
    pub fn write8(&mut self, addr: u32, val: u8) {
        self.timed(crate::profile::SAMPLE_WRITE, |b| b.write8_impl(addr, val))
    }

    #[inline(always)]
    fn write8_impl(&mut self, addr: u32, val: u8) {
        #[cfg(feature = "dev-tools")]
        if self.profile.enabled { self.profile.break_poll(); }
        match addr >> 24 {
            0x02 => {
                self.account(addr, 3, false);
                self.ewram[(addr as usize) & 0x3_FFFF] = val;
            }
            0x03 => {
                self.account(addr, 1, false);
                self.iwram[(addr as usize) & 0x7FFF] = val;
            }
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C9).contains(&addr) => {
                // Escrita em ROM comum é ignorada (GPIO/EEPROM caem no geral).
                let cost = self.rom_cost(addr, 1);
                self.account(addr, cost, true);
            }
            _ => { self.charge(addr, 1); self.note_write(addr); self.write8_inner(addr, val); }
        }
    }

    pub(super) fn write8_inner(&mut self, addr: u32, val: u8) {
        match addr >> 24 {
            0x02 => self.ewram[(addr as usize) & 0x3_FFFF] = val,
            0x03 => self.iwram[(addr as usize) & 0x7FFF] = val,
            0x04 => self.write_io8((addr as usize) & 0x3FF, val),
            0x05 => {
                let off = (addr as usize) & 0x3FE;
                self.palette[off] = val;
                self.palette[off + 1] = val;
                self.refresh_palette_entry(off);
            }
            0x06 => {
                let off = vram_offset(addr);
                let mode = self.io16(0x000) & 7;
                let obj_base = if mode >= 3 { 0x1_4000 } else { 0x1_0000 };
                if off < obj_base {
                    let off = off & !1;
                    self.vram[off] = val;
                    self.vram[off + 1] = val;
                }
            }
            0x07 => {}
            0x08..=0x0D => {
                if (0x0800_00C4..=0x0800_00C9).contains(&addr) && addr & 1 == 0 {
                    self.rtc.write_reg(addr, val as u16);
                } else if self.save_kind == SaveKind::Eeprom && self.is_eeprom_addr(addr) {
                    self.eeprom_write_bit(val & 1);
                }
            }
            0x0E | 0x0F => self.write_backup((addr as usize) & 0xFFFF, val),
            _ => {}
        }
    }

    #[inline(always)]
    pub fn write16(&mut self, addr: u32, val: u16) {
        self.timed(crate::profile::SAMPLE_WRITE, |b| b.write16_impl(addr, val))
    }

    #[inline(always)]
    fn write16_impl(&mut self, addr: u32, val: u16) {
        #[cfg(feature = "dev-tools")]
        if self.profile.enabled { self.profile.break_poll(); }
        let a = addr & !1;
        match a >> 24 {
            0x02 => {
                self.account(a, 3, false);
                write_u16_at(&mut *self.ewram, (a as usize) & 0x3_FFFE, val);
            }
            0x03 => {
                self.account(a, 1, false);
                write_u16_at(&mut *self.iwram, (a as usize) & 0x7FFE, val);
            }
            0x05 => {
                self.account(a, 1, false);
                let off = (a as usize) & 0x3FE;
                write_u16_at(&mut *self.palette, off, val);
                self.refresh_palette_entry(off);
            }
            0x06 => {
                self.account(a, 1, false);
                write_u16_at(&mut *self.vram, vram_offset(a) & !1, val);
            }
            0x07 => {
                self.account(a, 1, false);
                self.obj_list_dirty = true;
                write_u16_at(&mut *self.oam, (a as usize) & 0x3FE, val);
            }
            0x08..=0x0C if !(0x0800_00C4..=0x0800_00C8).contains(&a) => {
                let cost = self.rom_cost(a, 2);
                self.account(a, cost, true);
            }
            _ => { self.charge(a, 2); self.note_write(addr); self.write16_inner(addr, val); }
        }
    }

    pub(super) fn write16_inner(&mut self, addr: u32, val: u16) {
        if addr >> 24 == 0x0E || addr >> 24 == 0x0F {
            // SRAM/Flash: só um byte é escrito, o da posição do endereço
            self.write_backup((addr as usize) & 0xFFFF, (val >> ((addr & 1) * 8)) as u8);
            return;
        }
        let addr = addr & !1;
        if (0x0D00_0000..0x0E00_0000).contains(&addr)
            && self.save_kind == SaveKind::Eeprom
            && self.is_eeprom_addr(addr)
        {
            self.eeprom_write_bit((val & 1) as u8);
            return;
        }
        if (0x0800_00C4..=0x0800_00C8).contains(&addr) {
            self.rtc.write_reg(addr, val);
            return;
        }
        match addr >> 24 {
            0x02 => write_u16_at(&mut *self.ewram, (addr as usize) & 0x3_FFFE, val),
            0x03 => write_u16_at(&mut *self.iwram, (addr as usize) & 0x7FFE, val),
            0x04 => self.write_io16((addr as usize) & 0x3FE, val),
            0x05 => {
                let off = (addr as usize) & 0x3FE;
                self.palette[off..off + 2].copy_from_slice(&val.to_le_bytes());
                self.refresh_palette_entry(off);
            }
            0x06 => {
                let off = vram_offset(addr) & !1;
                self.vram[off..off + 2].copy_from_slice(&val.to_le_bytes());
            }
            0x07 => {
                let off = (addr as usize) & 0x3FE;
                self.oam[off..off + 2].copy_from_slice(&val.to_le_bytes());
            }
            0x0E | 0x0F => self.write_backup((addr as usize) & 0xFFFF, (val >> ((addr & 1) * 8)) as u8),
            _ => {
                self.write8_inner(addr, val as u8);
                self.write8_inner(addr + 1, (val >> 8) as u8);
            }
        }
    }

    #[inline(always)]
    pub fn write32(&mut self, addr: u32, val: u32) {
        self.timed(crate::profile::SAMPLE_WRITE, |b| b.write32_impl(addr, val))
    }

    #[inline(always)]
    fn write32_impl(&mut self, addr: u32, val: u32) {
        #[cfg(feature = "dev-tools")]
        if self.profile.enabled { self.profile.break_poll(); }
        // Caminho quente fundido pra RAM/ROM.
        let a = addr & !3;
        match a >> 24 {
            0x02 => {
                self.account(a, 6, false);
                write_u32_at(&mut *self.ewram, (a as usize) & 0x3_FFFC, val);
                return;
            }
            0x03 => {
                self.account(a, 1, false);
                write_u32_at(&mut *self.iwram, (a as usize) & 0x7FFC, val);
                return;
            }
            0x08..=0x0C if a != 0x0800_00C4 => {
                let cost = self.rom_cost(a, 4);
                self.account(a, cost, true);
                return;
            }
            _ => {}
        }
        self.charge(addr & !3, 4);
        self.note_write(addr);
        if addr >> 24 == 0x0E || addr >> 24 == 0x0F {
            self.write_backup((addr as usize) & 0xFFFF, (val >> ((addr & 3) * 8)) as u8);
            return;
        }
        let addr = addr & !3;
        match addr >> 24 {
            0x02 => write_u32_at(&mut *self.ewram, (addr as usize) & 0x3_FFFC, val),
            0x03 => write_u32_at(&mut *self.iwram, (addr as usize) & 0x7FFC, val),
            0x04 => {
                self.write_io16((addr as usize) & 0x3FE, val as u16);
                self.write_io16(((addr as usize) & 0x3FE) + 2, (val >> 16) as u16);
            }
            0x0E | 0x0F => self.write_backup((addr as usize) & 0xFFFF, (val >> ((addr & 3) * 8)) as u8),
            0x05..=0x07 => {
                self.write16_inner(addr, val as u16);
                self.write16_inner(addr + 2, (val >> 16) as u16);
            }
            _ => {
                for (i, b) in val.to_le_bytes().iter().enumerate() {
                    self.write8_inner(addr + i as u32, *b);
                }
            }
        }
    }

    pub(super) fn write_backup(&mut self, off: usize, val: u8) {
        match self.save_kind {
            SaveKind::Sram => self.save[off & 0x7FFF] = val,
            SaveKind::Eeprom => {}
            SaveKind::Flash64 | SaveKind::Flash128 => match self.flash_state {
                0 => {
                    if off == 0x5555 && val == 0xAA {
                        self.flash_state = 1;
                    }
                }
                1 => self.flash_state = if off == 0x2AAA && val == 0x55 { 2 } else { 0 },
                2 => {
                    self.flash_state = match val {
                        0x90 => 3,
                        0x80 => 4,
                        0xA0 => 5,
                        0xB0 if self.save_kind == SaveKind::Flash128 => 6,
                        _ => 0,
                    };
                }
                3 => {
                    if val == 0xF0 {
                        self.flash_state = 0;
                    } else if off == 0x5555 && val == 0xAA {
                        self.flash_state = 1;
                    }
                }
                4 => self.flash_state = if off == 0x5555 && val == 0xAA { 7 } else { 0 },
                7 => self.flash_state = if off == 0x2AAA && val == 0x55 { 8 } else { 0 },
                8 => {
                    self.flash_state = 0;
                    let base = self.flash_bank * 0x1_0000;
                    if val == 0x10 {
                        for b in &mut self.save[base..base + 0x1_0000] {
                            *b = 0xFF;
                        }
                    } else if val == 0x30 {
                        let sector = base + (off & 0xF000);
                        for b in &mut self.save[sector..sector + 0x1000] {
                            *b = 0xFF;
                        }
                    }
                }
                5 => {
                    let base = self.flash_bank * 0x1_0000;
                    if let Some(slot) = self.save.get_mut(base + off) {
                        *slot &= val;
                    }
                    self.flash_state = 0;
                }
                6 => {
                    if off == 0 {
                        self.flash_bank = (val & 1) as usize;
                    }
                    self.flash_state = 0;
                }
                _ => self.flash_state = 0,
            },
        }
    }

    /// Cópia em bloco pro CpuSet/CpuFastSet: mesmo resultado
    /// e mesma cobrança de ciclos da sequência read/write, sem passar
    /// pelo match de região a cada elemento. Só regiões sem efeito
    /// colateral: fonte ROM/EWRAM/IWRAM, destino EWRAM/IWRAM/VRAM/
    /// palette/OAM, sem wrap, sem overlap, sem cruzar espelho.
    /// Fora disso retorna false e o chamador faz o laço clássico.
    pub(super) fn copy_block(&mut self, src: u32, dst: u32, count: u32, width: u32, fixed: bool) -> bool {
        if count == 0 {
            return true;
        }
        // Mesmo alinhamento de read16/read32 e write16/write32 no caminho
        // escalar. Um ponteiro Thumb pode trazer o bit 0 ligado (FF6).
        let src = src & !(width - 1);
        let dst = dst & !(width - 1);
        let bytes = count as usize * width as usize;
        let src_region = src >> 24;
        let dst_region = dst >> 24;
        // Origem: (offset, limite) dentro da região física.
        let (src_off, src_ok) = match src_region {
            0x02 => ((src as usize) & 0x3_FFFF, ((src as usize) & 0x3_FFFF) + bytes <= 0x4_0000),
            0x03 => ((src as usize) & 0x7FFF, ((src as usize) & 0x7FFF) + bytes <= 0x8000),
            0x08..=0x0C => {
                let off = (src as usize) & 0x01FF_FFFF;
                (off, off + bytes <= self.rom.len()
                    && !(0x0800_00C4..=0x0800_00C9).contains(&src))
            }
            _ => return false,
        };
        if !src_ok && !fixed {
            return false;
        }
        if fixed && src_region >= 0x08 && src_off + width as usize > self.rom.len() {
            return false;
        }
        let (dst_off, dst_ok) = match dst_region {
            0x02 => ((dst as usize) & 0x3_FFFF, ((dst as usize) & 0x3_FFFF) + bytes <= 0x4_0000),
            0x03 => ((dst as usize) & 0x7FFF, ((dst as usize) & 0x7FFF) + bytes <= 0x8000),
            0x05 => ((dst as usize) & 0x3FF, ((dst as usize) & 0x3FF) + bytes <= 0x400),
            0x06 => {
                let raw = (dst as usize) & 0x1_FFFF;
                (vram_offset(dst), raw + bytes <= 0x1_8000)
            }
            0x07 => ((dst as usize) & 0x3FF, ((dst as usize) & 0x3FF) + bytes <= 0x400),
            _ => return false,
        };
        if !dst_ok {
            return false;
        }
        // Overlap na mesma região física: laço clássico (semântica
        // elemento a elemento difere de copy_from_slice).
        if src_region == dst_region && !fixed {
            let (a, b) = (src_off, dst_off);
            if a < b + bytes && b < a + bytes {
                return false;
            }
        }
        // O destino validado é interno. Só a primeira leitura de ROM pode
        // ser sequencial, pois as demais vêm após uma escrita interna.
        // Não atravessar um par WAITCNT nem os registradores GPIO.
        let last_src = if fixed { src } else { src + (count - 1) * width };
        if src_region >= 8 && (src >> 25 != last_src >> 25
            || (src <= 0x0800_00c9 && last_src >= 0x0800_00c4)) {
            return false;
        }
        let rc = self.access_cost(src, width);
        let wc = self.access_cost(dst, width);
        self.last_access = dst;
        let rest = if src_region >= 8 {
            self.clear_prefetch();
            self.rom_cost(last_src, width)
        } else {
            if self.prefetch_halfwords > 0 && self.prefetch_on {
                let fill = ((rc + 1) / 2 + (wc + 1) / 2) * count;
                self.prefetch_halfwords = (self.prefetch_halfwords as u32 + fill).min(8) as u8;
            }
            rc
        };
        let total_cost = rc + (count - 1) * rest + count * wc;
        self.last_access = dst + (count - 1) * width;
        self.access_cycles += total_cost;
        if self.profile.enabled {
            self.profile.count_region(src, count as u64);
            self.profile.count_region(dst, count as u64);
            self.profile.bus_accesses += count as u64 * 2;
            self.profile.bus_cycles += total_cost as u64;
        }
        self.note_write(dst);
        #[cfg(feature = "dev-tools")]
        if self.profile.enabled { self.profile.break_poll(); }
        // Cópia propriamente dita, campo a campo pra satisfazer o borrow.
        macro_rules! do_copy {
            ($src_mem:expr, $dst_mem:expr) => {{
                if fixed {
                    let w = width as usize;
                    let mut pat = [0u8; 4];
                    pat[..w].copy_from_slice(&$src_mem[src_off..src_off + w]);
                    for chunk in $dst_mem[dst_off..dst_off + bytes].chunks_mut(w) {
                        chunk.copy_from_slice(&pat[..chunk.len()]);
                    }
                } else {
                    $dst_mem[dst_off..dst_off + bytes]
                        .copy_from_slice(&$src_mem[src_off..src_off + bytes]);
                }
            }};
        }
        match (src_region, dst_region) {
            (0x02, 0x02) => {
                // sem overlap (checado acima): copy_within resolve
                if fixed {
                    let w = width as usize;
                    let mut pat = [0u8; 4];
                    pat[..w].copy_from_slice(&self.ewram[src_off..src_off + w]);
                    for chunk in self.ewram[dst_off..dst_off + bytes].chunks_mut(w) {
                        chunk.copy_from_slice(&pat[..chunk.len()]);
                    }
                } else {
                    self.ewram.copy_within(src_off..src_off + bytes, dst_off);
                }
            }
            (0x03, 0x03) => {
                if fixed {
                    let w = width as usize;
                    let mut pat = [0u8; 4];
                    pat[..w].copy_from_slice(&self.iwram[src_off..src_off + w]);
                    for chunk in self.iwram[dst_off..dst_off + bytes].chunks_mut(w) {
                        chunk.copy_from_slice(&pat[..chunk.len()]);
                    }
                } else {
                    self.iwram.copy_within(src_off..src_off + bytes, dst_off);
                }
            }
            (0x02, 0x03) => do_copy!(self.ewram, self.iwram),
            (0x02, 0x05) => do_copy!(self.ewram, self.palette),
            (0x02, 0x06) => do_copy!(self.ewram, self.vram),
            (0x02, 0x07) => do_copy!(self.ewram, self.oam),
            (0x03, 0x02) => do_copy!(self.iwram, self.ewram),
            (0x03, 0x05) => do_copy!(self.iwram, self.palette),
            (0x03, 0x06) => do_copy!(self.iwram, self.vram),
            (0x03, 0x07) => do_copy!(self.iwram, self.oam),
            (0x08..=0x0C, 0x02) => do_copy!(self.rom, self.ewram),
            (0x08..=0x0C, 0x03) => do_copy!(self.rom, self.iwram),
            (0x08..=0x0C, 0x05) => do_copy!(self.rom, self.palette),
            (0x08..=0x0C, 0x06) => do_copy!(self.rom, self.vram),
            (0x08..=0x0C, 0x07) => do_copy!(self.rom, self.oam),
            _ => return false,
        }
        if dst_region == 0x05 {
            for off in (dst_off..dst_off + bytes).step_by(2) {
                self.refresh_palette_entry(off);
            }
        }
        true
    }

    pub(super) fn eeprom_write_bit(&mut self, bit: u8) {
        self.eeprom_bits.push(bit);
        let n = self.eeprom_bits.len();
        if n < 2 {
            return;
        }
        let cmd = (self.eeprom_bits[0] << 1) | self.eeprom_bits[1];
        // O tamanho do DMA já distingue comandos curtos e longos.
        // Nunca consumir os 9 primeiros bits de um comando de 17 bits.
        let width = if self.eeprom_fixo_8k || self.save.len() != 512 { 14 } else { 6 };
        self.finish_eeprom(cmd, n, width);
    }

    pub(super) fn finish_eeprom(&mut self, cmd: u8, n: usize, width: usize) {
        let expected = match cmd {
            2 => width + 67,
            3 => width + 3,
            _ => { self.eeprom_bits.clear(); return; }
        };
        if n < expected { return; }
        if n == expected && self.eeprom_bits[n - 1] == 0 {
            let addr = self.eeprom_bits[2..2 + width].iter()
                .fold(0usize, |a, &bit| (a << 1) | bit as usize);
            let base = (addr * 8) % self.save.len();
            let block = &mut self.save[base..base + 8];
            self.eeprom_read.clear();
            if cmd == 3 {
                self.eeprom_read.extend([0; 4]);
                for &byte in block.iter() {
                    self.eeprom_read.extend((0..8).rev().map(|i| (byte >> i) & 1));
                }
            } else {
                for (byte,bits) in block.iter_mut().zip(self.eeprom_bits[2 + width..].chunks_exact(8)) {
                    *byte = bits.iter().fold(0, |v, &bit| (v << 1) | bit);
                }
            }
        }
        self.eeprom_bits.clear();
    }
}

/// Leitura/escrita direta de região fixa com máscara: o offset já
/// vem mascarado pro tamanho da região, então dispensa bounds check e
/// montagem byte a byte.
///
/// SAFETY: todo chamador garante `off + largura <= len` pela máscara
/// da região (EWRAM 256K, IWRAM 32K, palette/OAM 1K, VRAM via
/// vram_offset alinhado; ROM confere o limite antes). Trocar por
/// from_le_bytes poria bounds check no fetch/leitura quente.
#[inline]
pub(super) fn read_u16_at(mem: &[u8], off: usize) -> u16 {
    debug_assert!(off + 2 <= mem.len());
    unsafe { (mem.as_ptr().add(off) as *const u16).read_unaligned() }.to_le()
}

#[inline]
pub(super) fn read_u32_at(mem: &[u8], off: usize) -> u32 {
    debug_assert!(off + 4 <= mem.len());
    unsafe { (mem.as_ptr().add(off) as *const u32).read_unaligned() }.to_le()
}

#[inline]
pub(super) fn write_u16_at(mem: &mut [u8], off: usize, val: u16) {
    debug_assert!(off + 2 <= mem.len());
    unsafe { (mem.as_mut_ptr().add(off) as *mut u16).write_unaligned(val.to_le()) }
}

#[inline]
pub(super) fn write_u32_at(mem: &mut [u8], off: usize, val: u32) {
    debug_assert!(off + 4 <= mem.len());
    unsafe { (mem.as_mut_ptr().add(off) as *mut u32).write_unaligned(val.to_le()) }
}

pub(super) fn vram_offset(addr: u32) -> usize {
    let off = (addr as usize) & 0x1_FFFF;
    if off >= 0x1_8000 {
        off - 0x8000
    } else {
        off
    }
}

impl Bus {
    pub(super) fn write_io8(&mut self, off: usize, val: u8) {
        if (0x100..0x110).contains(&off) { self.sync_timers(); }
        if off == 0x301 {
            // HALTCNT: bit7=0 halt, bit7=1 stop
            self.halted = true;
            return;
        }
        let cur = self.io16(off & !1);
        let v = if off & 1 == 0 {
            (cur & 0xFF00) | val as u16
        } else {
            (cur & 0x00FF) | ((val as u16) << 8)
        };
        self.write_io16(off & !1, v);
    }

    pub(super) fn write_io16(&mut self, off: usize, val: u16) {
        match off {
            // DISPSTAT: só bits de IRQ enable + VCOUNT compare são graváveis
            0x004 => {
                let cur = self.io16(off);
                self.set_io16(off, (cur & 0x0007) | (val & 0xFFF8));
            }
            0x006 => {} // VCOUNT read-only
            // Referências afim: escrita recarrega o registrador interno
            0x028 | 0x02A => {
                self.set_io16(off, val);
                self.bg_ref[0][0] = sign_extend28(self.io16(0x028) as i32 | ((self.io16(0x02A) as i32) << 16));
            }
            0x02C | 0x02E => {
                self.set_io16(off, val);
                self.bg_ref[0][1] = sign_extend28(self.io16(0x02C) as i32 | ((self.io16(0x02E) as i32) << 16));
            }
            0x038 | 0x03A => {
                self.set_io16(off, val);
                self.bg_ref[1][0] = sign_extend28(self.io16(0x038) as i32 | ((self.io16(0x03A) as i32) << 16));
            }
            0x03C | 0x03E => {
                self.set_io16(off, val);
                self.bg_ref[1][1] = sign_extend28(self.io16(0x03C) as i32 | ((self.io16(0x03E) as i32) << 16));
            }
            // Som PSG + controle
            0x060..=0x0A7 => {
                self.set_io16(off, val);
                self.sound.write(off, val, &mut self.fifo);
            }
            // DMA
            0x0B0..=0x0DE => {
                let ch = (off - 0x0B0) / 12;
                let reg = (off - 0x0B0) % 12;
                self.set_io16(off, val);
                match reg {
                    0 => self.dma[ch].src = (self.dma[ch].src & 0xFFFF_0000) | val as u32,
                    2 => self.dma[ch].src = (self.dma[ch].src & 0xFFFF) | ((val as u32) << 16),
                    4 => self.dma[ch].dst = (self.dma[ch].dst & 0xFFFF_0000) | val as u32,
                    6 => self.dma[ch].dst = (self.dma[ch].dst & 0xFFFF) | ((val as u32) << 16),
                    8 => self.dma[ch].count = val,
                    10 => {
                        let was_enabled = self.dma[ch].control & 0x8000 != 0;
                        self.dma[ch].control = val;
                        if val & 0x8000 != 0 && !was_enabled {
                            self.dma[ch].internal_src = self.dma[ch].src;
                            self.dma[ch].internal_dst = self.dma[ch].dst;
                            self.dma[ch].internal_count = if self.dma[ch].count == 0 {
                                if ch == 3 { 0x1_0000 } else { 0x4000 }
                            } else {
                                self.dma[ch].count as u32
                            };
                            let timing = (val >> 12) & 3;
                            if timing == 0 {
                                self.run_dma(ch);
                            }
                        }
                    }
                    _ => {}
                }
            }
            // Timers
            0x100..=0x10E => {
                self.sync_timers();
                let t = (off - 0x100) / 4;
                let reg = (off - 0x100) % 4;
                if reg == 0 {
                    self.timers[t].reload = val;
                    self.set_io16(off, val);
                } else {
                    let was = self.timers[t].control;
                    self.timers[t].control = val;
                    self.set_io16(off, val);
                    if val & 0x80 != 0 && was & 0x80 == 0 {
                        self.timers[t].counter = self.timers[t].reload;
                        self.timers[t].prescale_acc = 0;
                    }
                }
                self.schedule_timers();
            }
            0x130 | 0x132 => {} // KEYINPUT/KEYCNT: KEYCNT é gravável abaixo
            0x200 | 0x208 => {
                // IE / IME
                self.set_io16(off, val);
                self.refresh_irq_pending();
            }
            0x202 => {
                // IF: escrita limpa bits
                let cur = self.io16(off);
                self.set_io16(off, cur & !val);
                self.refresh_irq_pending();
            }
            0x204 => {
                // WAITCNT: decodifica uma vez
                self.set_io16(off, val);
                self.refresh_waitcnt();
            }
            0x301 => {
                // HALTCNT (byte alto de 0x300)
                self.set_io16(0x300, (self.io16(0x300) & 0xFF) | (val & 0xFF00));
                if val & 0x8000 == 0 {
                    self.halted = true;
                }
            }
            0x300 => {
                // POSTFLG + HALTCNT juntos numa escrita de 16 bits
                self.set_io16(off, val);
                if val & 0x8000 == 0 && val & 0xFF00 != 0 {
                    // escrita típica de HALT: 0x0000 no byte alto via STRH em 0x301;
                    // aqui só halta se o byte alto veio zerado explicitamente
                }
            }
            _ => self.set_io16(off, val),
        }
        // KEYCNT gravável
        if off == 0x132 {
            self.set_io16(off, val);
        }
    }
}
