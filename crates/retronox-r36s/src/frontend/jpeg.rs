//! Decodificador JPEG baseline (SOF0/SOF1) sem crate, pra capa
//! `.jpg` local. Huffman + IDCT float, amostragens 4:4:4,
//! 4:2:2, 4:2:0 e tons de cinza; progressivo/aritmético/CMYK
//! retornam None (capa some, navegador segue).

use super::browser::Cover;

#[derive(Clone, Default)]
struct Huff {
    counts: [u8; 16],
    symbols: Vec<u8>,
}

impl Huff {
    fn decode(&self, bits: &mut Bits) -> Option<u8> {
        let mut code = 0i32;
        let mut first = 0i32;
        let mut index = 0usize;
        for len in 0..16 {
            code = (code << 1) | bits.next_bit()? as i32;
            let count = self.counts[len] as i32;
            if code - first < count {
                return self.symbols.get(index + (code - first) as usize).copied();
            }
            index += count as usize;
            first = (first + count) << 1;
        }
        None
    }
}

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    nbits: u32,
    marker: Option<u8>,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self { data, pos, acc: 0, nbits: 0, marker: None }
    }
    fn fill(&mut self) {
        while self.nbits <= 24 {
            let Some(&b) = self.data.get(self.pos) else {
                self.acc = (self.acc << 8) | 0xFF;
                self.nbits += 8;
                continue;
            };
            if b == 0xFF {
                match self.data.get(self.pos + 1) {
                    Some(0x00) => {
                        self.pos += 2;
                        self.acc = (self.acc << 8) | 0xFF;
                        self.nbits += 8;
                    }
                    Some(&m) => {
                        // Marcador (RSTn/EOI): para de alimentar;
                        // bits restantes viram 1 (padding JPEG).
                        self.marker = Some(m);
                        self.acc = (self.acc << 8) | 0xFF;
                        self.nbits += 8;
                    }
                    None => {
                        self.pos += 1;
                        self.acc = (self.acc << 8) | 0xFF;
                        self.nbits += 8;
                    }
                }
            } else {
                self.pos += 1;
                self.acc = (self.acc << 8) | b as u32;
                self.nbits += 8;
            }
        }
    }
    fn next_bit(&mut self) -> Option<u32> {
        if self.nbits == 0 {
            self.fill();
        }
        self.nbits -= 1;
        Some((self.acc >> self.nbits) & 1)
    }
    fn receive(&mut self, n: u32) -> Option<i32> {
        let mut v = 0i32;
        for _ in 0..n {
            v = (v << 1) | self.next_bit()? as i32;
        }
        Some(v)
    }
    fn extend(&mut self, n: u32) -> Option<i32> {
        if n == 0 {
            return Some(0);
        }
        let v = self.receive(n)?;
        if v < (1 << (n - 1)) {
            Some(v - ((1 << n) - 1))
        } else {
            Some(v)
        }
    }
    /// Alinha pro próximo marcador RSTn e consome.
    fn restart(&mut self) {
        self.nbits = 0;
        self.acc = 0;
        // Procura FF D0..D7 a partir da posição atual (o fill já
        // pode ter parado nele).
        while self.pos + 1 < self.data.len() {
            if self.data[self.pos] == 0xFF
                && (0xD0..=0xD7).contains(&self.data[self.pos + 1])
            {
                self.pos += 2;
                self.marker = None;
                return;
            }
            self.pos += 1;
        }
    }
}

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33,
    40, 48, 41, 34, 27, 20, 13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50,
    43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59, 52, 45, 38, 31, 39, 46,
    53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Copy, Default)]
struct Comp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    dc_table: usize,
    ac_table: usize,
    dc_pred: i32,
}

fn idct(block: &mut [f32; 64]) {
    let mut tmp = [0f32; 64];
    for y in 0..8 {
        for x in 0..8 {
            let mut sum = 0f32;
            for u in 0..8 {
                let cu = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                sum += cu
                    * block[y * 8 + u]
                    * ((2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0)
                        .cos();
            }
            tmp[y * 8 + x] = sum / 2.0;
        }
    }
    for x in 0..8 {
        for y in 0..8 {
            let mut sum = 0f32;
            for v in 0..8 {
                let cv = if v == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                sum += cv
                    * tmp[v * 8 + x]
                    * ((2 * y + 1) as f32 * v as f32 * std::f32::consts::PI / 16.0)
                        .cos();
            }
            block[y * 8 + x] = sum / 2.0 + 128.0;
        }
    }
}

pub fn decode_jpeg(data: &[u8]) -> Option<Cover> {
    if data.len() < 4 || data[0] != 0xFF || data[1] != 0xD8 {
        return None;
    }
    let mut quant = [[0u16; 64]; 4];
    let mut dc_tables: [Option<Huff>; 4] = Default::default();
    let mut ac_tables: [Option<Huff>; 4] = Default::default();
    let mut comps: Vec<Comp> = Vec::new();
    let (mut width, mut height) = (0usize, 0usize);
    let mut restart_interval = 0usize;
    let mut pos = 2usize;
    loop {
        // Próximo marcador.
        while data.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let marker = *data.get(pos)?;
        pos += 1;
        match marker {
            0xD9 => return None, // EOI sem scan
            0x01 | 0xD0..=0xD8 => continue,
            _ => {}
        }
        let len = u16::from_be_bytes([*data.get(pos)?, *data.get(pos + 1)?]) as usize;
        if len < 2 || pos + len > data.len() {
            return None;
        }
        let seg = &data[pos + 2..pos + len];
        match marker {
            0xDB => {
                // DQT (8 ou 16 bits)
                let mut i = 0;
                while i < seg.len() {
                    let (prec, id) = (seg[i] >> 4, (seg[i] & 15) as usize);
                    i += 1;
                    if id >= 4 {
                        return None;
                    }
                    for k in 0..64 {
                        quant[id][ZIGZAG[k]] = if prec == 0 {
                            let v = *seg.get(i)? as u16;
                            i += 1;
                            v
                        } else {
                            let v = u16::from_be_bytes([*seg.get(i)?, *seg.get(i + 1)?]);
                            i += 2;
                            v
                        };
                    }
                }
            }
            0xC4 => {
                let mut i = 0;
                while i < seg.len() {
                    let (class, id) = (seg[i] >> 4, (seg[i] & 15) as usize);
                    i += 1;
                    if id >= 4 || i + 16 > seg.len() {
                        return None;
                    }
                    let mut huff = Huff::default();
                    huff.counts.copy_from_slice(&seg[i..i + 16]);
                    i += 16;
                    let total: usize =
                        huff.counts.iter().map(|&c| c as usize).sum();
                    huff.symbols = seg.get(i..i + total)?.to_vec();
                    i += total;
                    if class == 0 {
                        dc_tables[id] = Some(huff);
                    } else {
                        ac_tables[id] = Some(huff);
                    }
                }
            }
            0xC0 | 0xC1 => {
                if seg[0] != 8 {
                    return None;
                }
                height = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                width = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                if width == 0 || height == 0 || width > 2048 || height > 2048 {
                    return None;
                }
                let n = seg[5] as usize;
                if n != 1 && n != 3 {
                    return None;
                }
                comps.clear();
                for i in 0..n {
                    let (id, hv, tq) = (seg[6 + i * 3], seg[7 + i * 3], seg[8 + i * 3]);
                    comps.push(Comp {
                        id,
                        h: (hv >> 4) as usize,
                        v: (hv & 15) as usize,
                        tq: tq as usize,
                        ..Default::default()
                    });
                }
            }
            0xDD => {
                restart_interval =
                    u16::from_be_bytes([seg[0], seg[1]]) as usize;
            }
            0xDA => {
                // SOS: scan baseline completo.
                let n = seg[0] as usize;
                if n != comps.len() {
                    return None;
                }
                for i in 0..n {
                    let (id, tt) = (seg[1 + i * 2], seg[2 + i * 2]);
                    let comp = comps.iter_mut().find(|c| c.id == id)?;
                    comp.dc_table = (tt >> 4) as usize;
                    comp.ac_table = (tt & 15) as usize;
                }
                return decode_scan(
                    data,
                    pos + len,
                    width,
                    height,
                    &mut comps,
                    &quant,
                    &dc_tables,
                    &ac_tables,
                    restart_interval,
                );
            }
            0xC2 | 0xC3 | 0xC5..=0xCF => return None, // progressivo etc.
            _ => {}
        }
        pos += len;
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_scan(
    data: &[u8],
    start: usize,
    width: usize,
    height: usize,
    comps: &mut [Comp],
    quant: &[[u16; 64]; 4],
    dc_tables: &[Option<Huff>; 4],
    ac_tables: &[Option<Huff>; 4],
    restart_interval: usize,
) -> Option<Cover> {
    let h_max = comps.iter().map(|c| c.h).max()?;
    let v_max = comps.iter().map(|c| c.v).max()?;
    if h_max == 0 || v_max == 0 || h_max > 4 || v_max > 4 {
        return None;
    }
    let mcus_x = width.div_ceil(8 * h_max);
    let mcus_y = height.div_ceil(8 * v_max);
    // Planos por componente na resolução amostrada.
    let mut planes: Vec<Vec<u8>> = comps
        .iter()
        .map(|c| vec![0u8; mcus_x * c.h * 8 * mcus_y * c.v * 8])
        .collect();
    let plane_w: Vec<usize> = comps.iter().map(|c| mcus_x * c.h * 8).collect();
    let mut bits = Bits::new(data, start);
    let mut mcu_count = 0usize;
    for my in 0..mcus_y {
        for mx in 0..mcus_x {
            if restart_interval > 0
                && mcu_count > 0
                && mcu_count % restart_interval == 0
            {
                bits.restart();
                for c in comps.iter_mut() {
                    c.dc_pred = 0;
                }
            }
            mcu_count += 1;
            for (ci, comp) in comps.iter_mut().enumerate() {
                for by in 0..comp.v {
                    for bx in 0..comp.h {
                        let mut block = [0f32; 64];
                        let dc = dc_tables[comp.dc_table].as_ref()?;
                        let ac = ac_tables[comp.ac_table].as_ref()?;
                        let cat = dc.decode(&mut bits)? as u32;
                        comp.dc_pred += bits.extend(cat)?;
                        block[0] = (comp.dc_pred * quant[comp.tq][0] as i32) as f32;
                        let mut k = 1usize;
                        while k < 64 {
                            let rs = ac.decode(&mut bits)?;
                            let (run, size) = ((rs >> 4) as usize, (rs & 15) as u32);
                            if size == 0 {
                                if run != 15 {
                                    break;
                                }
                                k += 16;
                            } else {
                                k += run;
                                if k >= 64 {
                                    return None;
                                }
                                let v = bits.extend(size)?;
                                block[ZIGZAG[k]] =
                                    (v * quant[comp.tq][ZIGZAG[k]] as i32) as f32;
                                k += 1;
                            }
                        }
                        idct(&mut block);
                        let (ox, oy) = ((mx * comp.h + bx) * 8, (my * comp.v + by) * 8);
                        for y in 0..8 {
                            for x in 0..8 {
                                planes[ci][(oy + y) * plane_w[ci] + ox + x] =
                                    block[y * 8 + x].clamp(0.0, 255.0) as u8;
                            }
                        }
                    }
                }
            }
        }
    }
    // Upsample nearest + YCbCr -> RGB.
    let sample = |ci: usize, x: usize, y: usize| -> f32 {
        let c = &comps[ci];
        let sx = x * c.h / h_max;
        let sy = y * c.v / v_max;
        planes[ci][sy.min(planes[ci].len() / plane_w[ci] - 1) * plane_w[ci]
            + sx.min(plane_w[ci] - 1)] as f32
    };
    let mut out = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let px = if comps.len() == 1 {
                let g = sample(0, x, y) as u32;
                (g << 16) | (g << 8) | g
            } else {
                let (yy, cb, cr) = (sample(0, x, y), sample(1, x, y) - 128.0, sample(2, x, y) - 128.0);
                let r = (yy + 1.402 * cr).clamp(0.0, 255.0) as u32;
                let g = (yy - 0.34414 * cb - 0.71414 * cr).clamp(0.0, 255.0) as u32;
                let b = (yy + 1.772 * cb).clamp(0.0, 255.0) as u32;
                (r << 16) | (g << 8) | b
            };
            out.push(px);
        }
    }
    Some((width, height, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// JPEG 16x16 gradiente 4:2:0 gerado com Pillow (fixture).
    const FIXTURE: &[u8] = &[
        255,216,255,224,0,16,74,70,73,70,0,1,1,0,0,1,0,1,0,0,255,219,0,67,0,3,2,2,3,2,2,3,3,3,3,4,3,3,4,5,8,5,5,4,4,5,10,7,7,6,8,12,10,12,12,11,10,11,11,13,14,18,16,13,14,17,14,11,11,16,22,16,17,19,20,21,21,21,12,15,23,24,22,20,24,18,20,21,20,255,219,0,67,1,3,4,4,5,4,5,9,5,5,9,20,13,11,13,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,20,255,192,0,17,8,0,16,0,16,3,1,34,0,2,17,1,3,17,1,255,196,0,31,0,0,1,5,1,1,1,1,1,1,0,0,0,0,0,0,0,0,1,2,3,4,5,6,7,8,9,10,11,255,196,0,181,16,0,2,1,3,3,2,4,3,5,5,4,4,0,0,1,125,1,2,3,0,4,17,5,18,33,49,65,6,19,81,97,7,34,113,20,50,129,145,161,8,35,66,177,193,21,82,209,240,36,51,98,114,130,9,10,22,23,24,25,26,37,38,39,40,41,42,52,53,54,55,56,57,58,67,68,69,70,71,72,73,74,83,84,85,86,87,88,89,90,99,100,101,102,103,104,105,106,115,116,117,118,119,120,121,122,131,132,133,134,135,136,137,138,146,147,148,149,150,151,152,153,154,162,163,164,165,166,167,168,169,170,178,179,180,181,182,183,184,185,186,194,195,196,197,198,199,200,201,202,210,211,212,213,214,215,216,217,218,225,226,227,228,229,230,231,232,233,234,241,242,243,244,245,246,247,248,249,250,255,196,0,31,1,0,3,1,1,1,1,1,1,1,1,1,0,0,0,0,0,0,1,2,3,4,5,6,7,8,9,10,11,255,196,0,181,17,0,2,1,2,4,4,3,4,7,5,4,4,0,1,2,119,0,1,2,3,17,4,5,33,49,6,18,65,81,7,97,113,19,34,50,129,8,20,66,145,161,177,193,9,35,51,82,240,21,98,114,209,10,22,36,52,225,37,241,23,24,25,26,38,39,40,41,42,53,54,55,56,57,58,67,68,69,70,71,72,73,74,83,84,85,86,87,88,89,90,99,100,101,102,103,104,105,106,115,116,117,118,119,120,121,122,130,131,132,133,134,135,136,137,138,146,147,148,149,150,151,152,153,154,162,163,164,165,166,167,168,169,170,178,179,180,181,182,183,184,185,186,194,195,196,197,198,199,200,201,202,210,211,212,213,214,215,216,217,218,226,227,228,229,230,231,232,233,234,242,243,244,245,246,247,248,249,250,255,218,0,12,3,1,0,2,17,3,17,0,63,0,249,87,194,159,10,126,231,238,127,74,246,111,9,252,41,251,159,185,253,43,216,188,39,240,167,238,126,231,244,175,102,240,167,194,159,185,251,159,210,186,243,158,48,223,222,39,195,110,61,248,61,254,199,255,217,
    ];

    #[test]
    fn jpeg_baseline_gradiente() {
        let (w, h, px) = decode_jpeg(FIXTURE).expect("decodifica");
        assert_eq!((w, h), (16, 16));
        // Canto superior esquerdo ~ (0,0,128), inferior direito
        // ~ (240,240,128), com tolerância de compressão.
        let (r0, g0, b0) = (px[0] >> 16, (px[0] >> 8) & 255, px[0] & 255);
        assert!(r0 < 40 && g0 < 40 && (b0 as i32 - 128).abs() < 40, "{r0} {g0} {b0}");
        let last = px[15 * 16 + 15];
        let (r1, g1) = (last >> 16, (last >> 8) & 255);
        assert!(r1 > 200 && g1 > 200, "{r1} {g1}");
        assert!(decode_jpeg(b"nao e jpeg").is_none());
        assert!(decode_jpeg(&FIXTURE[..100]).is_none());
    }
}
