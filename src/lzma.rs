//! Decoder LZMA1/LZMA2 puro, sem crates (task: abrir .7z no Android,
//! onde não existe o comando `7z` do sistema).
//!
//! Implementação a partir da especificação do formato LZMA
//! (range coder, probabilidades adaptativas, estados, reps).
//! Só decodifica até o tamanho esperado (conhecido pelo container
//! 7z): marcador de fim antes disso é erro, e qualquer leitura fora
//! do fluxo vira `Err` — nunca panic, mesmo com dados truncados ou
//! adulterados. O chamador valida o CRC do arquivo extraído.

/// Propriedades LZMA (lc/lp/pb + tamanho do dicionário).
#[derive(Clone, Copy, Debug)]
pub(crate) struct LzmaProps {
    pub lc: u32,
    pub lp: u32,
    pub pb: u32,
    /// Tamanho do dicionário declarado. Não é imposto como limite de
    /// distância: a história inteira já está em memória e o CRC do
    /// container valida o resultado (alguns arquivos declaram um
    /// dicionário menor do que as distâncias realmente usadas).
    #[allow(dead_code)]
    pub dict_size: u64,
}

impl LzmaProps {
    /// Byte de propriedades: `(pb * 5 + lp) * 9 + lc`.
    pub fn from_byte(byte: u8, dict_size: u64) -> Result<Self, String> {
        let byte = u32::from(byte);
        let lc = byte % 9;
        let rest = byte / 9;
        let lp = rest % 5;
        let pb = rest / 5;
        if lc > 4 || lp > 4 || pb > 4 || lc + lp > 4 {
            return Err(format!("propriedades LZMA inválidas (byte {byte:#04x})"));
        }
        Ok(Self { lc, lp, pb, dict_size })
    }
}

/// Tamanho do dicionário a partir do byte de propriedades do LZMA2.
pub(crate) fn lzma2_dict_size(prop: u8) -> Result<u64, String> {
    if prop > 40 {
        return Err(format!("propriedade de dicionário LZMA2 inválida ({prop})"));
    }
    if prop == 40 {
        return Ok(0xFFFF_FFFF);
    }
    Ok((2 + u64::from(prop & 1)) << (u32::from(prop) / 2 + 11))
}

// ---------- Range coder ----------

const PROB_INIT: u16 = 1024; // 0x400, metade de 2048
const PROB_BITS: u32 = 11;
const PROB_MOVE_BITS: u32 = 5;
const RANGE_TOP: u32 = 1 << 24;

struct RangeDecoder<'a> {
    data: &'a [u8],
    pos: usize,
    range: u32,
    code: u32,
}

impl<'a> RangeDecoder<'a> {
    fn new(data: &'a [u8]) -> Result<Self, String> {
        if data.len() < 5 {
            return Err("fluxo LZMA truncado (sem os 5 bytes iniciais)".into());
        }
        let code = u32::from_be_bytes([data[1], data[2], data[3], data[4]]);
        Ok(Self { data, pos: 5, range: u32::MAX, code })
    }

    #[inline]
    fn normalize(&mut self) -> Result<(), String> {
        if self.range < RANGE_TOP {
            let byte = *self
                .data
                .get(self.pos)
                .ok_or("fluxo LZMA truncado")?;
            self.pos += 1;
            self.range <<= 8;
            self.code = (self.code << 8) | u32::from(byte);
        }
        Ok(())
    }

    #[inline]
    fn bit(&mut self, prob: &mut u16) -> Result<u32, String> {
        let bound = (self.range >> PROB_BITS) * u32::from(*prob);
        let bit = if self.code < bound {
            self.range = bound;
            *prob += (2048 - *prob) >> PROB_MOVE_BITS;
            0
        } else {
            self.code -= bound;
            self.range -= bound;
            *prob -= *prob >> PROB_MOVE_BITS;
            1
        };
        self.normalize()?;
        Ok(bit)
    }

    fn direct_bits(&mut self, count: u32) -> Result<u32, String> {
        let mut value = 0u32;
        for _ in 0..count {
            self.range >>= 1;
            value <<= 1;
            if self.code >= self.range {
                self.code -= self.range;
                value |= 1;
            }
            self.normalize()?;
        }
        Ok(value)
    }

    /// Árvore de bits comum (MSB primeiro); `probs` tem 1<<bits
    /// entradas, índice 0 sem uso.
    fn bit_tree(&mut self, probs: &mut [u16], bits: u32) -> Result<u32, String> {
        let mut symbol = 1usize;
        for _ in 0..bits {
            symbol = (symbol << 1) | self.bit(&mut probs[symbol])? as usize;
        }
        Ok((symbol - (1usize << bits)) as u32)
    }

    /// Árvore de bits reversa (LSB primeiro), a partir de `offset`.
    fn reverse_bit_tree(
        &mut self,
        probs: &mut [u16],
        offset: usize,
        bits: u32,
    ) -> Result<u32, String> {
        let mut symbol = 1usize;
        let mut value = 0u32;
        for i in 0..bits {
            let bit = self.bit(&mut probs[offset + symbol])?;
            symbol = (symbol << 1) | bit as usize;
            value |= bit << i;
        }
        Ok(value)
    }
}

// ---------- Probabilidades ----------

const NUM_STATES: usize = 12;
const POS_STATES: usize = 16; // 1 << pb máximo (pb <= 4)
const END_POS_MODEL_INDEX: u32 = 14;
const NUM_ALIGN_BITS: u32 = 4;

struct LenProbs {
    choice: u16,
    choice2: u16,
    low: Vec<u16>,  // POS_STATES * 8
    mid: Vec<u16>,  // POS_STATES * 8
    high: Vec<u16>, // 256
}

impl LenProbs {
    fn new() -> Self {
        Self {
            choice: PROB_INIT,
            choice2: PROB_INIT,
            low: vec![PROB_INIT; POS_STATES * 8],
            mid: vec![PROB_INIT; POS_STATES * 8],
            high: vec![PROB_INIT; 256],
        }
    }
    fn reset(&mut self) {
        self.choice = PROB_INIT;
        self.choice2 = PROB_INIT;
        self.low.fill(PROB_INIT);
        self.mid.fill(PROB_INIT);
        self.high.fill(PROB_INIT);
    }
    /// Símbolo de comprimento 0..=271 (comprimento real = símbolo + 2).
    fn decode(&mut self, rd: &mut RangeDecoder, pos_state: usize) -> Result<u32, String> {
        if rd.bit(&mut self.choice)? == 0 {
            rd.bit_tree(&mut self.low[pos_state * 8..pos_state * 8 + 8], 3)
        } else if rd.bit(&mut self.choice2)? == 0 {
            Ok(8 + rd.bit_tree(&mut self.mid[pos_state * 8..pos_state * 8 + 8], 3)?)
        } else {
            Ok(16 + rd.bit_tree(&mut self.high, 8)?)
        }
    }
}

struct Probs {
    is_match: Vec<u16>,    // NUM_STATES * POS_STATES
    is_rep: [u16; NUM_STATES],
    is_rep_g0: [u16; NUM_STATES],
    is_rep_g1: [u16; NUM_STATES],
    is_rep_g2: [u16; NUM_STATES],
    is_rep_long: Vec<u16>, // NUM_STATES * POS_STATES
    pos_slot: Vec<u16>,    // 4 * 64
    spec_pos: Vec<u16>,    // 115 (índice 0 sem uso)
    pos_align: [u16; 16],
    len: LenProbs,
    rep_len: LenProbs,
    literal: Vec<u16>, // 0x300 << (lc + lp)
}

impl Probs {
    fn new(lc: u32, lp: u32) -> Self {
        Self {
            is_match: vec![PROB_INIT; NUM_STATES * POS_STATES],
            is_rep: [PROB_INIT; NUM_STATES],
            is_rep_g0: [PROB_INIT; NUM_STATES],
            is_rep_g1: [PROB_INIT; NUM_STATES],
            is_rep_g2: [PROB_INIT; NUM_STATES],
            is_rep_long: vec![PROB_INIT; NUM_STATES * POS_STATES],
            pos_slot: vec![PROB_INIT; 4 * 64],
            spec_pos: vec![PROB_INIT; 115],
            pos_align: [PROB_INIT; 16],
            len: LenProbs::new(),
            rep_len: LenProbs::new(),
            literal: vec![PROB_INIT; 0x300 << (lc + lp)],
        }
    }
    fn reset(&mut self) {
        self.is_match.fill(PROB_INIT);
        self.is_rep.fill(PROB_INIT);
        self.is_rep_g0.fill(PROB_INIT);
        self.is_rep_g1.fill(PROB_INIT);
        self.is_rep_g2.fill(PROB_INIT);
        self.is_rep_long.fill(PROB_INIT);
        self.pos_slot.fill(PROB_INIT);
        self.spec_pos.fill(PROB_INIT);
        self.pos_align.fill(PROB_INIT);
        self.len.reset();
        self.rep_len.reset();
        self.literal.fill(PROB_INIT);
    }
}

// ---------- Decoder LZMA1 ----------

struct Decoder {
    props: LzmaProps,
    probs: Probs,
    state: usize,
    reps: [u32; 4], // distâncias - 1
    /// Posição em `out` do último reset de dicionário: distâncias e
    /// pos_state são relativos a ela.
    dict_reset_pos: usize,
}

impl Decoder {
    fn new(props: LzmaProps, dict_reset_pos: usize) -> Self {
        Self {
            probs: Probs::new(props.lc, props.lp),
            props,
            state: 0,
            reps: [0; 4],
            dict_reset_pos,
        }
    }

    /// Reset de estado do LZMA2 (probabilidades, estado e reps);
    /// o dicionário continua valendo.
    fn reset_state(&mut self) {
        self.probs.reset();
        self.state = 0;
        self.reps = [0; 4];
    }

    fn set_props(&mut self, props: LzmaProps) {
        if props.lc != self.props.lc || props.lp != self.props.lp {
            self.probs.literal = vec![PROB_INIT; 0x300 << (props.lc + props.lp)];
        }
        self.props = props;
        self.reset_state();
    }

    fn copy_match(
        &self,
        out: &mut Vec<u8>,
        dist_minus1: u32,
        len: usize,
        end: usize,
    ) -> Result<(), String> {
        let dist = dist_minus1 as usize + 1;
        let available = out.len().saturating_sub(self.dict_reset_pos);
        if dist > available {
            return Err(format!(
                "distância LZMA inválida ({dist} com só {available} bytes decodificados)"
            ));
        }
        if len > end.saturating_sub(out.len()) {
            return Err("match LZMA passa do tamanho esperado".into());
        }
        if dist >= len {
            let start = out.len() - dist;
            out.extend_from_within(start..start + len);
        } else {
            // Cópia com sobreposição: o padrão de período `dist` se repete.
            let mut remaining = len;
            while remaining > 0 {
                let take = remaining.min(dist);
                let start = out.len() - dist;
                out.extend_from_within(start..start + take);
                remaining -= take;
            }
        }
        Ok(())
    }

    fn literal(&mut self, rd: &mut RangeDecoder, out: &mut Vec<u8>) -> Result<(), String> {
        let pos = out.len() - self.dict_reset_pos;
        let prev_byte = if pos == 0 { 0 } else { out[out.len() - 1] };
        let lit_index = (((pos & ((1usize << self.props.lp) - 1)) << self.props.lc)
            + (usize::from(prev_byte) >> (8 - self.props.lc)))
            * 0x300;
        let segment = &mut self.probs.literal[lit_index..lit_index + 0x300];
        let byte = if self.state >= 7 {
            // Literal casado: bit a bit contra o byte da distância rep0.
            let dist = self.reps[0] as usize + 1;
            if dist > pos {
                return Err("literal casado LZMA sem byte de referência".into());
            }
            let mut match_byte = out[out.len() - dist];
            let mut symbol = 1usize;
            loop {
                let match_bit = usize::from(match_byte >> 7);
                match_byte <<= 1;
                let bit = rd.bit(&mut segment[0x100 + (match_bit << 8) + symbol])? as usize;
                symbol = (symbol << 1) | bit;
                if match_bit != bit || symbol >= 0x100 {
                    break;
                }
            }
            while symbol < 0x100 {
                let bit = rd.bit(&mut segment[symbol])? as usize;
                symbol = (symbol << 1) | bit;
            }
            symbol as u8
        } else {
            (0x100 + rd.bit_tree(&mut segment[..0x100], 8)?) as u8
        };
        out.push(byte);
        self.state = if self.state < 4 {
            0
        } else if self.state < 10 {
            self.state - 3
        } else {
            self.state - 6
        };
        Ok(())
    }

    fn new_match(
        &mut self,
        rd: &mut RangeDecoder,
        out: &mut Vec<u8>,
        end: usize,
        pos_state: usize,
    ) -> Result<(), String> {
        let len_symbol = self.probs.len.decode(rd, pos_state)?;
        self.state = if self.state < 7 { 7 } else { 10 };
        let len_to_pos_state = (len_symbol.min(3)) as usize;
        let pos_slot = rd.bit_tree(
            &mut self.probs.pos_slot[len_to_pos_state * 64..len_to_pos_state * 64 + 64],
            6,
        )?;
        let dist_minus1 = if pos_slot < 4 {
            pos_slot
        } else {
            let direct_bits = (pos_slot >> 1) - 1;
            let mut dist = (2 | (pos_slot & 1)) << direct_bits;
            if pos_slot < END_POS_MODEL_INDEX {
                let offset = (dist - pos_slot) as usize;
                dist += rd.reverse_bit_tree(&mut self.probs.spec_pos, offset, direct_bits)?;
            } else {
                dist += rd.direct_bits(direct_bits - NUM_ALIGN_BITS)? << NUM_ALIGN_BITS;
                dist += rd.reverse_bit_tree(&mut self.probs.pos_align, 0, NUM_ALIGN_BITS)?;
                if dist == u32::MAX {
                    return Err(
                        "marcador de fim LZMA antes do tamanho esperado (arquivo truncado?)"
                            .into(),
                    );
                }
            }
            dist
        };
        self.reps = [dist_minus1, self.reps[0], self.reps[1], self.reps[2]];
        self.copy_match(out, dist_minus1, len_symbol as usize + 2, end)
    }

    fn rep_match(
        &mut self,
        rd: &mut RangeDecoder,
        out: &mut Vec<u8>,
        end: usize,
        pos_state: usize,
    ) -> Result<(), String> {
        let state = self.state;
        if rd.bit(&mut self.probs.is_rep_g0[state])? == 0 {
            if rd.bit(&mut self.probs.is_rep_long[state * POS_STATES + pos_state])? == 0 {
                // Rep curto: 1 byte na distância rep0 (estado 9/11,
                // diferente do rep longo, que é 8/11).
                self.state = if state < 7 { 9 } else { 11 };
                let dist = self.reps[0];
                return self.copy_match(out, dist, 1, end);
            }
            // Rep longo na distância rep0.
        } else {
            let dist = if rd.bit(&mut self.probs.is_rep_g1[state])? == 0 {
                self.reps[1]
            } else if rd.bit(&mut self.probs.is_rep_g2[state])? == 0 {
                let dist = self.reps[2];
                self.reps[2] = self.reps[1];
                dist
            } else {
                let dist = self.reps[3];
                self.reps[3] = self.reps[2];
                self.reps[2] = self.reps[1];
                dist
            };
            self.reps[1] = self.reps[0];
            self.reps[0] = dist;
        }
        let len_symbol = self.probs.rep_len.decode(rd, pos_state)?;
        self.state = if state < 7 { 8 } else { 11 };
        let dist = self.reps[0];
        self.copy_match(out, dist, len_symbol as usize + 2, end)
    }

    /// Decodifica símbolos até `out` atingir `end` bytes.
    fn decode(&mut self, rd: &mut RangeDecoder, out: &mut Vec<u8>, end: usize, prefix: usize) -> Result<(), String> {
        let pos_mask = (1usize << self.props.pb) - 1;
        while out.len() < prefix {
            let pos_state = (out.len() - self.dict_reset_pos) & pos_mask;
            let is_match = rd.bit(
                &mut self.probs.is_match[self.state * POS_STATES + pos_state],
            )?;
            if is_match == 0 {
                self.literal(rd, out)?;
            } else if rd.bit(&mut self.probs.is_rep[self.state])? == 1 {
                self.rep_match(rd, out, end, pos_state)?;
            } else {
                self.new_match(rd, out, end, pos_state)?;
            }
        }
        // O último match pode atravessar a fronteira entre duas ROMs.
        // O limite de validade é o fim do chunk, não o do arquivo interno.
        out.truncate(prefix);
        Ok(())
    }
}

/// Decodifica um fluxo LZMA1 cru acrescentando a `out` até ele ter
/// `expected_total` bytes. `out` deve começar vazio (ou só com o que
/// não faz parte do fluxo: o dicionário começa na posição atual).
#[cfg(test)]
pub(crate) fn decode_lzma1(
    input: &[u8],
    props: LzmaProps,
    out: &mut Vec<u8>,
    expected_total: usize,
) -> Result<(), String> {
    decode_lzma1_prefix(input, props, out, expected_total, expected_total as u64)
}

pub(crate) fn decode_lzma1_prefix(
    input: &[u8],
    props: LzmaProps,
    out: &mut Vec<u8>,
    expected_total: usize,
    declared: u64,
) -> Result<(), String> {
    if expected_total < out.len() {
        return Err("tamanho esperado LZMA menor que a saída atual".into());
    }
    if expected_total == out.len() {
        return Ok(());
    }
    let mut decoder = Decoder::new(props, out.len());
    let mut rd = RangeDecoder::new(input)?;
    decoder.decode(&mut rd, out, usize::try_from(declared).unwrap_or(usize::MAX), expected_total)
}

/// Decodifica um fluxo LZMA2 (chunks não comprimidos e LZMA com
/// resets de estado/propriedades/dicionário) até `expected_total`.
#[cfg(test)]
pub(crate) fn decode_lzma2(
    input: &[u8],
    dict_size: u64,
    out: &mut Vec<u8>,
    expected_total: usize,
) -> Result<(), String> {
    decode_lzma2_prefix(input, dict_size, out, expected_total, expected_total as u64)
}

pub(crate) fn decode_lzma2_prefix(
    input: &[u8],
    dict_size: u64,
    out: &mut Vec<u8>,
    expected_total: usize,
    declared: u64,
) -> Result<(), String> {
    if expected_total < out.len() {
        return Err("tamanho esperado LZMA2 menor que a saída atual".into());
    }
    let mut pos = 0usize;
    let mut decoder: Option<Decoder> = None;
    let mut dict_reset_pos = out.len();
    let mut need_dict_reset = true;
    fn take<'a>(input: &'a [u8], pos: &mut usize, n: usize) -> Result<&'a [u8], String> {
        let slice = input
            .get(*pos..*pos + n)
            .ok_or("fluxo LZMA2 truncado")?;
        *pos += n;
        Ok(slice)
    }
    while out.len() < expected_total {
        let control = *input.get(pos).ok_or("fluxo LZMA2 truncado")?;
        pos += 1;
        match control {
            0x00 => {
                return Err(
                    "fim do fluxo LZMA2 antes do tamanho esperado (arquivo truncado?)".into(),
                )
            }
            0x01 | 0x02 => {
                // Chunk não comprimido; 0x01 reseta o dicionário.
                if need_dict_reset && control == 0x02 {
                    return Err("primeiro chunk LZMA2 sem reset de dicionário".into());
                }
                let size_bytes = take(input, &mut pos, 2)?;
                let size = usize::from(u16::from_be_bytes([size_bytes[0], size_bytes[1]])) + 1;
                if out.len() as u64 + size as u64 > declared {
                    return Err("chunk LZMA2 passa do tamanho esperado".into());
                }
                let bytes = take(input, &mut pos, size)?;
                if control == 0x01 {
                    dict_reset_pos = out.len();
                    need_dict_reset = false;
                    if let Some(dec) = decoder.as_mut() {
                        dec.dict_reset_pos = dict_reset_pos;
                    }
                }
                out.extend_from_slice(&bytes[..size.min(expected_total - out.len())]);
            }
            0x80..=0xFF => {
                let reset = (control >> 5) & 0x03;
                let header = take(input, &mut pos, 4)?;
                let chunk_unpack = ((usize::from(control) & 0x1F) << 16)
                    + usize::from(u16::from_be_bytes([header[0], header[1]]))
                    + 1;
                let chunk_pack =
                    usize::from(u16::from_be_bytes([header[2], header[3]])) + 1;
                let props_byte = if reset >= 2 {
                    Some(*input.get(pos).ok_or("fluxo LZMA2 truncado")?)
                } else {
                    None
                };
                if props_byte.is_some() {
                    pos += 1;
                }
                if need_dict_reset && reset != 3 {
                    return Err("primeiro chunk LZMA2 sem reset de dicionário".into());
                }
                if out.len() as u64 + chunk_unpack as u64 > declared {
                    return Err("chunk LZMA2 passa do tamanho esperado".into());
                }
                let chunk_input = take(input, &mut pos, chunk_pack)?;
                match reset {
                    0 => {
                        if decoder.is_none() {
                            return Err("chunk LZMA2 sem estado/propriedades definidos".into());
                        }
                    }
                    1 => {
                        let dec = decoder
                            .as_mut()
                            .ok_or("chunk LZMA2 sem propriedades definidas")?;
                        dec.reset_state();
                    }
                    2 | 3 => {
                        let props =
                            LzmaProps::from_byte(props_byte.unwrap_or(0), dict_size)?;
                        if reset == 3 {
                            dict_reset_pos = out.len();
                            need_dict_reset = false;
                        }
                        match decoder.as_mut() {
                            Some(dec) => {
                                dec.set_props(props);
                                dec.dict_reset_pos = dict_reset_pos;
                            }
                            None => {
                                decoder = Some(Decoder::new(props, dict_reset_pos));
                            }
                        }
                    }
                    _ => unreachable!(),
                }
                let dec = decoder.as_mut().expect("decoder definido acima");
                dec.dict_reset_pos = dict_reset_pos;
                let chunk_end = out.len() + chunk_unpack;
                let mut rd = RangeDecoder::new(chunk_input)?;
                dec.decode(&mut rd, out, chunk_end, chunk_end.min(expected_total))?;
            }
            _ => return Err(format!("byte de controle LZMA2 inválido ({control:#04x})")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unhex(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Mesmos dados usados pra gerar os vetores offline (Python
    /// `lzma`, FORMAT_RAW): literais, matches curtos/longos, reps e
    /// distâncias acima de 128 (align) e de 4096.
    fn dados_teste() -> Vec<u8> {
        let mut d = Vec::new();
        for _ in 0..40 {
            d.extend_from_slice(b"Capixaba Emu ROM de teste! ");
        }
        for _ in 0..8 {
            d.extend(0u8..=255);
        }
        d.extend(std::iter::repeat_n(0u8, 5000));
        d.extend((0..3000).map(|i| ((i * 7 + 3) % 256) as u8));
        let prefixo = d[..2000].to_vec();
        d.extend_from_slice(&prefixo);
        for _ in 0..100 {
            d.extend_from_slice(b"fim fim fim fim");
        }
        d
    }

    #[test]
    fn lzma1_varias_propriedades() {
        let dados = dados_teste();
        // (lc, lp, pb, hex) gerados offline com dict de 256 KiB.
        let casos: [(u32, u32, u32, &str); 5] = [
            (3, 0, 2, "0021984a06abcf8d3330450f0ad6cc17bc8703a482bc1f3c0d393c74e8315ff429653aa47ca3159989013fc62e814501e14fea45b69875f2c5b7e1af948777429f32e397044fb2409d8f9b3f16c578ec8301ca95ccd5388d9eebe923a707daed5f4ce495a676735ffc9aa5f506aad72d35a29b8c322053f63451b0acf2f34fb2b465460063ddae0801d86ce6390c9eb39667981c98c6c04853d31c956e19184b907ac732fc5ece0fcd67e51591fa4c2825e661bcf267101dfc6ef44bdfdb5ba601bf0228b1bbc8285149ec3f63e8baf8a160f921906898d283cbf4ccd7eb792e7078b62d1f11e51f8fc4964a505cd017bfdee10d626f43e386e82b9b5bb3fde3fcb1f890d273ba02b9e65971d34ab1e00fa613c42dc9564539cef192f9b62cbdd61ff004e17f5cc8d827cb922fd3e05581c8c309276572a927b4b6e15cf7790f14a2e4417a4c14a18c460b38c87023ebc1491a92f318f2fe65f4fd6ed89bd78c0429331dab89be23b2f9a327f34f5b633be0f2e9404b22bdc3c8f9684bf81565fd0c5d4b6e605960b13ccfee42fb7ca1ad467027f80190eeaca85579a663dae99b8aa32ab3bd63c4b2196c5fd1b9b4fb9c5c4a8fe201ff2081bb49fdceabfb962432403e2eca8e46230cdd5201102b85223df2809c5acad9843e2ceb463b61fe39fb66ec53e3712de06ce579342467331da38cb34c5704992964bda1853af4bc374987f8356bc565abdb6369499296221dfb2511e8453dffff8ff836f4"),
            (4, 0, 0, "0021990d5b3f170d476e434a5299e2c55ab7227c76598a9984151af138c01393f890907fb027fd310babc0e643d7b263b329ed2c392ea6ffcc8b1a0f79149ca23f14d0f8a19deb1f18308202ff56aa61eba2fc9588b4debe19d568250bc307e51a979afc745019ebcb4c0c76f23550d0bb70d3c5a96c70fba5d3e5b2f6a6ad426581e2605fbceef78e4df7a70412d1869053c2bd691b677667541d46ed5df1d92411144673ecd09ad8ba84639b02283c44c702c39524cdd3080cd81b9726e747c9db5d6d78596a4c7e8d11b20aa329969793f43793a41d174d4388c19312eb9e8e35e71d277abc50625630e8695753b70b7b995c4652cadbbeb0ec7619f35c1cefe08b171c88faf7ce7df7d9a9eb886e00fee8fc7bb265b81747e6807175a3cd2cdf59b36fc03871ce5a58233a5aaf243099a39c4cd3a8eb8bd521b0393fdd0237be02d866260e9ef564de0b9e3535bbb82a602e43e765b401b6dfcd0cc2da96cb7391849d065cf5fd87c454b94d7f620460775be7c3d7eb1c84ca8eca522e4e6df105063370baea37bf422b949564e5db9e0848ddeead7e7fdac601c51049ef583b978b2128fb7ac873b295b8555fbd30688495a522d853dac18d9afa60f71475fbf6bf9e025f25dca2ebdbde1997d34e5b9d88d355202d5b4873bbd0301e8d0defb6e24d3a8a4a435a3ede38f73481b664aa40377cc1ed4946f26d01f6f3592bec71f85bef79f8978c2b8cf1247853c10276bb45f2bc7c1fe5fff4d8f8f0"),
            (0, 2, 4, "0021984a0693dfa4576d56ce2c68347d08edc4a260a6f50230a53f1bbe1ab57ad0eaa4b98db52de59afb29fd9953a9928dae4b0594c4b184fcf42c16ce7400cf0e1e82f44773e0e2eaa9cb9f86bdb8a316e34c91092b4cfd3451cd22b5e070dc45dfb9eb2139d0dbd1953e623dd817c6294fd59ad58feec756498b9fa21f17d94ac080bccb63cab2284f9db3f1e96320f95533573db2a1ef73a8c27dd21468310a47045939670cbe9c679ab097afa2db48e6915a4356e693b294be0643b3bae6809f4f413480f7c0110c30d157a74a8a6f0b05d7aa7b915fddbc8f06597400ea43426194c1e97297578473fea3027d3c74ff6db922bda0af55f2a1bffb342d84bd7321d3f96007ab175da6a0d9a5a4887fcf671442261e85f81faf9355a24db1b26ea4b8f6a22345b874c0e052b7be09dbc8f3ff174922efc25c7ef3b59bacb80a3012831cbdc7e72d7a43800fbf1a9d0cf91a334c6664a8ecb40d9cc21c057eaba2b0800d3496fae8c244327c636836911b948e29aaa07e05fc4f1df1ec7050ed70472c2150f0b7e27f209502d79a8b6482ab7a6e90622e249ae6f16c69fccbec32f678730da530c47057d63e0a31540379f5cf1502cca824dd450c7b8e3c7f2e06ed7ddc5af6a5ecbece095e15ba4be183b3e9c65f7d1f2ab1c59073ecd80cdd37945f5d8435c2ce42ea8f62ed2293b5b09fc0a5eaef816314f3681677a6bb58f84d989fed88870a4992f8fb262a06ca111613ad46811ae010d9a42b7ec68a20d6fa03f1cf0efb9ec84430a62499f367469fb38ee5cc9968992214ceac8bfd5631d88286f96d75754f6472da3cb1e18601263a7223bba6c6c8e8774d8a00c167d6b9d9d581ed5d877ea32764903f7a1285dffd009e5a4d5887537ac45d02f68831a85c9af84ba82e6e9edc262319a77e1d324915ffff6d63f600"),
            (2, 2, 3, "0021984a0693c1896b4612c26c2175cb7092e4a7360f2565f2329013514221cbbdbfd949e0dbaecb94ed4d6aba98567bde8c4cfd167cd05d9e6d862f4faa71e1e45a1036d5d4f334154b54509a9f92d82b7a94c6f0fc8354f73f160ec96e83e2161c5befdd730b3bf1b2f1794e7f8b1f7233d6284f74f99ce627e3115fbd1261dce2e3cea95b7fb1e8c00c50f223c887b25d27bffb2785b2687d6356f4b67fb669fcd05aaa39644249cfdda9a006ef9250c8ef4e6beb3c0653c27ad42d4541cb367d146ac16b55e54b74bb64de875d08e9bea2ab52e48920dac0cb65462ed1b01cebda89d0419eab8107d49766c904b39474a465f7008456ea27ba40307abe43a1fa624b5cd54cc9f98b11918cd0c0d79d3686d0b9fe98e2b78e4a61d8d7cfaec973bfff6ee4467184079ae5ba919a35f4d5a284008faf28e418355e099f490e2cd2ad41bc3306b5d349cf02a73d7e84359ad4b4e85cd514bb4de3060fbd981082c356160ddb6a863884e3d2332bf3df7755f80b44ab29d1082e9057e0dd4526d03edf5602315d74a60dbcb942e7e32135abbc64bee03fea44d9be12591d9ea8c4a173ad46e90fcf35e143f0ceb0a1f217ca7b250e46be612fadabfbb32524c92813101400932168794285c0843fdb3a5af4bd5a6ad16bb8e72f747fd3910893c76ff323414813799c6a481ca057c1671e34e1da53c613e565c6985b9e47875ab5dd09c667553e18b333c1d889bd2184458831fbf55676eb73d5a5125e3ee17f2029deb6d973e144b5e0c8ac4232f7339fe08e9de266c56ef0b7cd791c3fb233eeb0da03c87d8a37649a34a762e237e4b3e165f4142244ec357fffebb96805"),
            (0, 0, 2, "0021990f44a1eb7dbf830417c66995b7face10dac8bf1e412c90804527c53dd841bdc68e2054b7f3d697697e6c974a07bc0cf4418712519a74834e396044ad3763a9265609cefa478d071a0608e754f2de05714f9791f385dbb1c2ef83f4d4e804aeb7ba0476b58dd7599de346a03a16f7ce2e22abe63bcabda0832095f5acbf20c5b2bd287f34605473f465c344886c12d40514132222db227acaaa573d637b240ec371798833907634ecb8c3055acfdabf5a0795dbcd01aee1bf620a284ce414ac4babf01f804760eec76183b59d2325bcd4ef55b182b1f1b8f35e445528673e73ad82df07a0903c846b8484abb517f4b3a9a4582f1f7f981a0ab83544beb308fdfe668088a597eff60f77257b86b6af6a0be5f6bd5286daf6d0ed951b1b2fb65563892abd0a6167e0b6e353e06144d8be9724bc00599e4fd8cb38654928214e761dbbdbf7762593e9e28d75d0c3f9cb9f5a461cbee0f43705df3bf383985530325f2918f199f66c2c831e3cb98ddccafa1ed874aeeed9a6f2ee854f57cd8e0649ef23c365bb780777f10505a440be057d63fda16d5b84321ccd0edf01335d39cc4b60825dfb3b48948da3d85a958dcd489d80c894b404060522ca4fa626ce2c68872bc2d1ce84ad840e3410a96d1d1c51429fd644fc5b4013929a61ff0a71d426b310c42ac401810ccb88f3e5ada910cab2f5f04fbb4cbff3b4b0b77354fafa4fdf684584d0ba32e2870027f480892d6e065ba83513bf7c23ba8f262f16155283aa35ea15fd4332c47bb0d75222a819676b0bbede2e018cf46d362b91737fba523f9b681b3f07495a49af6e381edf677630ff96f31c8a8d64e002b15a2018c127fffeeda766"),
        ];
        for (lc, lp, pb, hex) in casos {
            let props_byte = ((pb * 5 + lp) * 9 + lc) as u8;
            let props = LzmaProps::from_byte(props_byte, 1 << 18).unwrap();
            assert_eq!((props.lc, props.lp, props.pb), (lc, lp, pb));
            let comp = unhex(hex);
            let mut out = Vec::new();
            decode_lzma1(&comp, props, &mut out, dados.len()).unwrap();
            assert_eq!(out, dados, "lc={lc} lp={lp} pb={pb}");
            // Truncado no meio: erro, nunca panic.
            let mut out = Vec::new();
            assert!(decode_lzma1(&comp[..comp.len() / 2], props, &mut out, dados.len()).is_err());
            // Tamanho esperado maior que o fluxo: marcador de fim/erro.
            let mut out = Vec::new();
            assert!(decode_lzma1(&comp, props, &mut out, dados.len() + 1000).is_err());
        }
    }

    #[test]
    fn lzma1_rep_curto() {
        // Regressão: rep curto leva o estado a 9/11 (não 8/11, que é
        // do rep longo). Os vetores acima não emitiam rep curto e o
        // arquivo real do usuário quebrava a ~200 bytes. Este padrão
        // emite um rep curto (conferido offline).
        let mut dados = Vec::new();
        for i in 0..800usize {
            dados.extend_from_slice(b"ROM");
            dados.push((i % 64) as u8);
            dados.push(b'!');
        }
        let comp = unhex("002913c5cc6478c726537931b0da86c6123ad5b0f46ee6f349e915142f63f5290c47c4d45bf894d673dff5a257f08cee7e13050a612d384cf288b8a3649d952ed5b1b88da40fae0ec9f2cc7fd8cc691de293ded5d073fd44c0add141b670207e9234f6a7f7d6f2e6e195bab7b3a9704c58c2e04d1b09c4390905f566e14141faffffe4a73640");
        let props = LzmaProps::from_byte(0x5D, 1 << 18).unwrap();
        let mut out = Vec::new();
        decode_lzma1(&comp, props, &mut out, dados.len()).unwrap();
        assert_eq!(out, dados);
    }

    #[test]
    fn lzma1_propriedades_invalidas() {
        assert!(LzmaProps::from_byte(0xFF, 0).is_err());
        assert!(LzmaProps::from_byte(224, 0).is_err());
        // lc=4, lp=4: soma passa de 4.
        assert!(LzmaProps::from_byte((4 * 9 + 4) as u8, 0).is_err()); // pb=0, lp=4, lc=4
        assert!(lzma2_dict_size(41).is_err());
        assert_eq!(lzma2_dict_size(0).unwrap(), 4096);
        assert_eq!(lzma2_dict_size(26).unwrap(), 32 * 1024 * 1024);
        assert_eq!(lzma2_dict_size(40).unwrap(), 0xFFFF_FFFF);
    }

    #[test]
    fn lzma2_multichunk_sem_reset() {
        // 2,6 MB gerados por fórmula; o fluxo (offline, dict 1 MiB)
        // tem 2 chunks LZMA, o segundo sem reset (estado e
        // dicionário continuam, matches cruzam o chunk).
        let esperado: Vec<u8> = (0..2_600_000usize)
            .map(|i| (((i / 251) ^ (i % 251)) & 0xFF) as u8)
            .collect();
        let comp = unhex("fffff007895d00000052500a84f99bb28021a969d627e03e065a5f048d53d404ba39570509c15524de9db871593160a19ff96f4973f2c8ea8cba1a8b29692180fe338366af466dec9e898a0b83f03c0e898e3fed5fe79e90d91cff32f4b2e03951b2d21415b4c571badb06e3799a9fbb38c1b000ac930baa0619031208155b9bc848f0322efe2da087c8f0a4e0d251eb8d675692b24d84c5f18631df6a625bc2792dd9f73c73ba747407d83ca9562224a166f85a845f3067d2f64b492e7f20ebdbf8100e947877c73f6befb4cd95e26ff6446e06cf0b821acbdb7af0578d98ff90c03ee6c1124175edfe5b6671c6803de9d5dd7ec2e748c36b3f9a5a6e908ffcbdc4628624d82720a3006436ffefc2cdc1248d44f9b5e3d798e7f857bbdd7e611603e333abd4cb79f7ff62b31f0ce6e3f862c2d560fdb24358616a1153d52b573a74863060a78b33dcc4a0474ac2790434ede6e55e74163b975286d019e299df3b058fe06d5cb6dfe43ec9c5dc3d5ce498224338d4d328fa7d2d4643a6b40ffca00b7405708f10bbba9a2258441e30ba8359cd0cca0072212f4ca74deedf7d76121d29ee03c86bcaf4de5284f0e9e21676971039a64909718ca5fc99efef0dbd55538cfe38ed348e4da16b8171c2c18a16b6d4f44dea64a8bb444817d98124a04c04c461737b1f150f015005bd84319400237cde804bafe39a37f43d3cc617593158f4c9590287a3cbcb5c022c871b5e434067742c6bbef382a3abf1de6a18bebe0c5f1295af79e4aa3efb1ef4904c31f51db9ebfd70d0b024ed21254d5b78f571ac4cbd6697ecbca7384022b9cd8be5aa20767ef2958983186a0efa8662b5613e816a3155257897c17ab3d324e0c192ddee6111faf5a69aed73adc5f7181b03d9a25833eade80a31f2e1c59a8c1d3667bceff56ae3428447124f853fdfd790571484acdde5e7d84e91ebbe1e9f03e29c60d46274c074d2764f2831335570903a155ea83dd01cddc1473cb4a60f71384b569c2d723065839e19866ded7a9c6a966d8a29252d30db583f69b82d26cc56c06764020aab0dbde9c7cdb7b84a2440ea0969b6f0dda3c50fd54577b7440d079f6ececb65c9f2cf90d647e6cc25413f9d9898f9e91a4493a5a2bf05bf9400eb7b8dc8f6d64fb645d4de3846c0a1f59e3d9d612ca4813d3acc1ae937128ad9e4eaeb08d74775c978758a38433e11148243fdcceaa7dfcb2f48849736beb8f62ec7af12c52267e66333c9dc3b1b2d0ceb14542e388f04429a6de55234d202a10f3a1ba6df2493461cb12ab288360217b6b8939882839f233500b7111c0bd09f4d2399207ff8672e0445122964d912ea87562913aa9b57d3d226b3b59ee241bd018badec9137d9b05819ed2e174a5d348a28339afa7b586122a80e70ae9970dbfcc5f0d5b2653d6f6e9a54f13ed7218f33208cdd1d19c290775a5386786a774b194e4c4de46c3efcef6c8022840b00984372456cc2736387c9a3e1f9e912909075c32a384ad64b08463e169b3f6256daca73aed3d4dcf81c0c5b7aef52a6a05aefbc6ac6711306f96b4899a7ef9b9e8c7c38e8c317da5b7f24e8e1bd4bbb6e1eab5d3db7ef35a48e244ff7f69c2270e87d19c419605a1f15555a1d06bd1e26da7fe04b906e5d5838d9b34cdb2774550ac7686a187fb94b77200fbbd48b65f5f84bdfcf6b4aafc5ff454437dc6f34e1ce1469eb670c33161bd9ec03fda0b3126f59da36f22f4f36f1eb4148f65f670aafbe120f7a7865e5d0824a9a677a2d50923b53d846d1a409021caaaa37840cd03201405b6f960585c3d21e7716fb23e794f14bb3c8d6fccb7af4f52150ecf46642bfe96cf9be8559c2d05ef35ce74038b8f502f63bde0963dc3bbd74497acf6c7eb15b2db4f3a82641e0ce67a9eeed4192fa57a1529d3841fc0c5cb702ba1399932a0808c6c7d76c2f02c52f9421582384b86945cbe98261ff356280d5b57ecfe9be79ef978db8bdd5495224b56771506f36a49185bf45f1d9c0119e3af2cb7666fefd675d154d670217b84e0164062e71ede63e92f7f909e45de9f653bc6889a979f2d93a621dbf51d70cb824d7c534301b138d2e0d8b4ea16c83b80c4ad9abf6cdfb391d24c2e79d60582eaae0ec00590ae3e15bc64710558305b542b03f97894681dcbfae486eff9ca25c2a503ecaf6d1de9cb60abb910c2f4e813e1b31593090e5ece1ed43eb6319095ede2a64fdbc2133cb8c28cd179bdf2470e9e70360e4cbc88d779b87c1cf0a27c81e04e9bfd1d3ef1d1d9003e5521bef95a81b580108a0bbca7b7cf24cf7f2541269e5b31add1c030a23391b38af07d19fb087a998095c1884f22df3465c42553f8f591363105a5b0ee6fc1704d470cd19111aaad601dbaceb127185c5986e9665258bee976ac59e4e55b0508f9c7daadfcfb522b74cd1e5b2042f9dd533df82964093b80cb2a6cdfb53bf0c4bd2e5faa0f3e4b664290130eff1093f8717859f80bcdff9528460fa9fc7cdefb9a302e56c08f85f38381c065c42553f8f591363105a5b0ee6fc1704d470cd19111aaad601dbaceb127185c5986e9665258bee976ac59e4e55b0508f9c7daadfcfb522b74cd1e5b2042f9dd533df82964093b80cb2a6cdfb53bf0c4bd2e5faa0f3e4b664290130eff1093f8717859f80bcdff9528460fa9fc7cdefb9a302e56c08f85f38381c065c42553f8f591363105a5b0ee6fc1704d45536fb487ac4e004b00ec7353a7fdbeae7c311a9fb78d316e709ea7235fec28cb85d195988a7e2a91f22775f719c006984d98fdd8afd5900fc42553f8f591363105a5b0ee6fc1704d470cd19111aaad5ebeb2590000");
        let mut out = Vec::new();
        // Arquivo interno terminando no meio de um match do bloco sólido.
        decode_lzma2_prefix(&comp, 1 << 20, &mut out, 12345, esperado.len() as u64).unwrap();
        assert_eq!(out, &esperado[..12345]);
        out.clear();
        decode_lzma2(&comp, 1 << 20, &mut out, esperado.len()).unwrap();
        assert_eq!(out, esperado);
    }

    #[test]
    fn lzma2_chunk_nao_comprimido_e_lzma() {
        let dados = dados_teste();
        // Chunk não comprimido (reset de dicionário) com os 100
        // primeiros bytes + chunk LZMA (reset de estado e
        // propriedades, lc=0 pra não depender do byte anterior)
        // com o resto, gerado offline.
        let comp_resto = unhex("00101e0a08b5a23461bce20daf919b0bb2094c26bc80362365c5192cf124656d93449ca1516a1aaa1b30f8354d61f9b5fb6dbf38e4de97bc7d5e6923c5e7b03effee5a7690f3e5651a976fd072ebfca4fb79f5c4e75b6faa0e125e5c43bc36b1425bf20c965e5afcc8a9299aeabbdad8fca4dba016dc7f9aa0c06d14297eadd7b161b0dc1e9adfb082c5c3a7db1635d7b5b42923bb2a4c239043e8b872aeb86b4ad8b49cd7991bed02e29f3cb1062cec5b6359ca882481adc0f6a01a20229869ecb4426e19b44e565e5959075a9492cdccd9cc1c252449d2aab76232225c88bfe62f369938c9d35370939a343e50abb1da47978974badef8b4d6abbdaccd05ff470ed9313ff1ad51ae384bd80b48fba8f165dd03c7027a2cb588010dc29a1f956a3487d64269a988cd1ebc4791d94547d3b20287f38256fd342c92553352ea2844d65aa2969a7403066503d400c972c2e851c1ffa73a8b032eb537a0d733f83aed5b83555479ddc55325dc95263bc597bbf63168943861326bdd6e937c92e3edbcbbdca8f0238e7c5ccd8239f98becff34669c867b80b89fd73b41b9b250b241a66623e395b2fc7f2de2b35f44389a47caa09ec98f22a86d7a32dac5f2630febaba7b65b8bd0ca8e47c63d563c957c99f12b678d7562fdfd2fee14c432e7c23364830da050d2c3e48a48a156a0f3eade780010e7e29063054d8e2653506ce18470eb190db479c86947f77638599377749205e62df76d0acc6dc1bfbd20bd8cb81a448f4549f8066f67d8389befc307725b4f0557c172e1aa1ad2935b058085a959541646418bd768ec7f8e39adb5e53e826bc8651c2dc857d8c3faa4d46d9d05a8feffffe12386c8");
        let resto = dados.len() - 100;
        let mut fluxo = Vec::new();
        fluxo.push(0x01);
        fluxo.extend_from_slice(&((100 - 1) as u16).to_be_bytes());
        fluxo.extend_from_slice(&dados[..100]);
        // Controle: reset=2 (0xC0) + bits altos do tamanho - 1.
        let controle = 0xC0 | (((resto - 1) >> 16) as u8 & 0x1F);
        fluxo.push(controle);
        fluxo.extend_from_slice(&(((resto - 1) & 0xFFFF) as u16).to_be_bytes());
        fluxo.extend_from_slice(&(((comp_resto.len() - 1) & 0xFFFF) as u16).to_be_bytes());
        fluxo.push(0x5A); // lc=0, lp=0, pb=2
        fluxo.extend_from_slice(&comp_resto);
        fluxo.push(0x00);
        let mut out = Vec::new();
        decode_lzma2(&fluxo, 1 << 18, &mut out, dados.len()).unwrap();
        assert_eq!(out, dados);

        // Só chunk não comprimido.
        let mut fluxo = vec![0x01, 0x00, 0x04];
        fluxo.extend_from_slice(b"12345");
        fluxo.push(0x00);
        let mut out = Vec::new();
        decode_lzma2_prefix(&fluxo, 4096, &mut out, 3, 5).unwrap();
        assert_eq!(out, b"123");
        out.clear();
        assert!(decode_lzma2(&fluxo, 4096, &mut out, 3).is_err());
        decode_lzma2(&fluxo, 4096, &mut out, 5).unwrap();
        assert_eq!(out, b"12345");

        // Erros: controle inválido, fim cedo, primeiro chunk sem
        // reset de dicionário, truncado.
        let mut out = Vec::new();
        assert!(decode_lzma2(&[0x03, 0, 0], 4096, &mut out, 10).is_err());
        assert!(decode_lzma2(&[0x00], 4096, &mut out, 10).is_err());
        assert!(decode_lzma2(&[0x02, 0x00, 0x00, b'x'], 4096, &mut out, 1).is_err());
        assert!(decode_lzma2(&[0x01, 0x00], 4096, &mut out, 10).is_err());
        assert!(decode_lzma2(&[], 4096, &mut out, 10).is_err());
    }
}
