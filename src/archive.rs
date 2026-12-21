//! Abrir ROM dentro de .zip/.7z (0.15.0).
//!
//! A ROM é descompactada só em memória (0.16.0: nada de pasta
//! temporária, o arquivo extraído nunca era lido).
//! Saves, estados, cheats e backup continuam ao lado do arquivo
//! compactado, com o nome dele: `jogo.gba.zip` -> `jogo.gba.sav`,
//! `jogo.gba.state1`, `jogo.gba.cheats` (troca só a extensão final).
//!
//! ZIP e 7z são lidos por código próprio, sem crate (7z: Copy,
//! Delta, LZMA e LZMA2; o comando `7z` do sistema só entra como
//! fallback desktop pra coder não suportado, nunca no Android).

use std::path::Path;
use std::sync::Arc;

const MAX_ROM_BYTES: usize = 64 * 1024 * 1024;

/// ROM carregada em memória, compartilhável via `Arc` sem clonar.
pub struct LoadedRom {
    pub bytes: Arc<[u8]>,
}

fn is_rom_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    (lower.ends_with(".gb") || lower.ends_with(".gbc") || lower.ends_with(".gba"))
        && !lower.contains("__macosx/")
}

fn archive_ext(path: &Path) -> Option<String> {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .filter(|e| e == "zip" || e == "7z")
}

/// Carrega a ROM de um caminho comum ou compactado.
pub fn load(path: &Path) -> Result<LoadedRom, String> {
    let data = std::fs::read(path)
        .map_err(|e| format!("não consegui ler {}: {e}", path.display()))?;
    load_bytes(&data, path)
}

/// Carrega a ROM de bytes já lidos (ex.: SAF/ContentResolver no
/// Android, onde não existe caminho de arquivo). `path` só serve
/// pra extensão (.zip/.7z) e mensagens; nada é lido do disco,
/// exceto o fallback externo de 7z no desktop, que exige arquivo
/// real — sem ele, 7z com coder não suportado falha com erro.
pub fn load_bytes(data: &[u8], path: &Path) -> Result<LoadedRom, String> {
    let Some(ext) = archive_ext(path) else {
        return Ok(LoadedRom { bytes: data.to_vec().into() });
    };
    let (_name, bytes) = if ext == "zip" {
        extract_zip(data)?
    } else {
        extract_7z(data, path)?
    };
    if bytes.len() > MAX_ROM_BYTES {
        return Err(format!("ROM dentro do arquivo é grande demais ({} bytes)", bytes.len()));
    }
    Ok(LoadedRom { bytes: bytes.into() })
}

// ---------- ZIP (stored + deflate, código próprio) ----------

fn u16le(d: &[u8], o: usize) -> Option<u16> {
    Some(u16::from_le_bytes([*d.get(o)?, *d.get(o + 1)?]))
}
fn u32le(d: &[u8], o: usize) -> Option<u32> {
    Some(u32::from_le_bytes([*d.get(o)?, *d.get(o + 1)?, *d.get(o + 2)?, *d.get(o + 3)?]))
}

fn extract_zip(data: &[u8]) -> Result<(String, Vec<u8>), String> {
    // Acha o End Of Central Directory (assinatura PK\x05\x06).
    let scan = data.len().saturating_sub(65_557);
    let mut eocd = None;
    for i in (scan..data.len().saturating_sub(21)).rev() {
        if data[i..i + 4] == [0x50, 0x4B, 0x05, 0x06] {
            eocd = Some(i);
            break;
        }
    }
    let eocd = eocd.ok_or("arquivo .zip inválido (sem diretório central)")?;
    let count = u16le(data, eocd + 10).unwrap_or(0) as usize;
    let mut off = u32le(data, eocd + 16).unwrap_or(0) as usize;
    for _ in 0..count {
        if data.get(off..off + 4) != Some(&[0x50, 0x4B, 0x01, 0x02]) {
            break;
        }
        let method = u16le(data, off + 10).unwrap_or(0);
        let crc = u32le(data, off + 16).unwrap_or(0);
        let comp_size = u32le(data, off + 20).unwrap_or(0) as usize;
        let size = u32le(data, off + 24).unwrap_or(0) as usize;
        let name_len = u16le(data, off + 28).unwrap_or(0) as usize;
        let extra_len = u16le(data, off + 30).unwrap_or(0) as usize;
        let comment_len = u16le(data, off + 32).unwrap_or(0) as usize;
        let local_off = u32le(data, off + 42).unwrap_or(0) as usize;
        let name = String::from_utf8_lossy(
            data.get(off + 46..off + 46 + name_len).unwrap_or(&[]),
        )
        .into_owned();
        off += 46 + name_len + extra_len + comment_len;
        if !is_rom_name(&name) {
            continue;
        }
        if size > MAX_ROM_BYTES {
            return Err(format!("ROM {name} grande demais ({size} bytes)"));
        }
        // Cabeçalho local: pula nome/extra pra chegar nos dados.
        if data.get(local_off..local_off + 4) != Some(&[0x50, 0x4B, 0x03, 0x04]) {
            return Err("arquivo .zip inválido (cabeçalho local)".into());
        }
        let lname = u16le(data, local_off + 26).unwrap_or(0) as usize;
        let lextra = u16le(data, local_off + 28).unwrap_or(0) as usize;
        let start = local_off + 30 + lname + lextra;
        let comp = data
            .get(start..start + comp_size)
            .ok_or("arquivo .zip truncado")?;
        let bytes = match method {
            0 => comp.to_vec(),
            8 => inflate(comp, size).ok_or("falha ao descompactar a ROM do .zip")?,
            _ => return Err(format!("método de compressão {method} do .zip não suportado")),
        };
        if bytes.len() != size || crc32(&bytes) != crc {
            return Err("ROM do .zip corrompida (CRC não confere)".into());
        }
        return Ok((name, bytes));
    }
    Err("nenhuma ROM .gb/.gbc/.gba dentro do .zip".into())
}

// Tabela de 256 entradas gerada em tempo de compilação (o CRC bit
// a bit custava ~310 ms numa ROM de 32 MB).
const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = i as u32;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc = CRC_TABLE[((crc ^ b as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    !crc
}

// ---------- Inflate (RFC 1951) ----------

struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
    acc: u32,
    nbits: u32,
}

impl<'a> Bits<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0, acc: 0, nbits: 0 }
    }
    fn get(&mut self, n: u32) -> Option<u32> {
        while self.nbits < n {
            self.acc |= (*self.data.get(self.pos)? as u32) << self.nbits;
            self.pos += 1;
            self.nbits += 8;
        }
        let v = self.acc & ((1u32 << n) - 1);
        self.acc >>= n;
        self.nbits -= n;
        Some(v)
    }
    fn align_byte(&mut self) {
        let drop = self.nbits % 8;
        self.acc >>= drop;
        self.nbits -= drop;
    }
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u16; 16];
        for &l in lengths {
            if l > 15 {
                return None;
            }
            counts[l as usize] += 1;
        }
        counts[0] = 0;
        let mut offs = [0u16; 16];
        for i in 1..16 {
            offs[i] = offs[i - 1] + counts[i - 1];
        }
        let total: usize = counts.iter().map(|&c| c as usize).sum();
        let mut symbols = vec![0u16; total];
        for (sym, &l) in lengths.iter().enumerate() {
            if l != 0 {
                symbols[offs[l as usize] as usize] = sym as u16;
                offs[l as usize] += 1;
            }
        }
        Some(Self { counts, symbols })
    }
    fn decode(&self, bits: &mut Bits) -> Option<u16> {
        let (mut code, mut first, mut index) = (0i32, 0i32, 0i32);
        for len in 1..16 {
            code |= bits.get(1)? as i32;
            let count = self.counts[len] as i32;
            if code - first < count {
                return self.symbols.get((index + (code - first)) as usize).copied();
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
    131, 163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Inflate de um fluxo zlib (cabeçalho de 2 bytes + deflate +
/// Adler-32), reusado pelo decodificador PNG das skins/capas
/// (task 92). `expected` é o tamanho exato esperado.
#[cfg(feature = "frontend")]
pub(crate) fn inflate_zlib(data: &[u8], expected: usize) -> Option<Vec<u8>> {
    if data.len() < 6 {
        return None;
    }
    let header = (u16::from(data[0]) << 8) | u16::from(data[1]);
    // CM=8 (deflate), FCHECK válido, sem dicionário prévio.
    if data[0] & 0x0F != 8 || header % 31 != 0 || data[1] & 0x20 != 0 {
        return None;
    }
    let out = inflate(&data[2..], expected)?;
    (out.len() == expected).then_some(out)
}

fn inflate(data: &[u8], expected: usize) -> Option<Vec<u8>> {
    let mut bits = Bits::new(data);
    let mut out: Vec<u8> = Vec::with_capacity(expected.min(MAX_ROM_BYTES));
    loop {
        let last = bits.get(1)? == 1;
        match bits.get(2)? {
            0 => {
                bits.align_byte();
                // Bloco stored: LEN/NLEN alinhados em byte. Os bytes
                // já lidos pro acumulador voltam via pos/nbits.
                let start = bits.pos - (bits.nbits / 8) as usize;
                let len = u16le(data, start)? as usize;
                let nlen = u16le(data, start + 2)? as usize;
                if len != (!nlen & 0xFFFF) {
                    return None;
                }
                out.extend_from_slice(data.get(start + 4..start + 4 + len)?);
                bits.pos = start + 4 + len;
                bits.acc = 0;
                bits.nbits = 0;
            }
            kind @ (1 | 2) => {
                let (lit, dist) = if kind == 1 {
                    let mut lit_len = [8u8; 288];
                    lit_len[144..256].fill(9);
                    lit_len[256..280].fill(7);
                    (Huffman::new(&lit_len)?, Huffman::new(&[5u8; 30])?)
                } else {
                    let hlit = bits.get(5)? as usize + 257;
                    let hdist = bits.get(5)? as usize + 1;
                    let hclen = bits.get(4)? as usize + 4;
                    const ORDER: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut code_len = [0u8; 19];
                    for &i in ORDER.iter().take(hclen) {
                        code_len[i] = bits.get(3)? as u8;
                    }
                    let code_huff = Huffman::new(&code_len)?;
                    let mut lengths = vec![0u8; hlit + hdist];
                    let mut i = 0;
                    while i < lengths.len() {
                        match code_huff.decode(&mut bits)? {
                            sym @ 0..=15 => {
                                lengths[i] = sym as u8;
                                i += 1;
                            }
                            16 => {
                                let prev = *lengths.get(i.checked_sub(1)?)?;
                                let rep = 3 + bits.get(2)? as usize;
                                for _ in 0..rep {
                                    *lengths.get_mut(i)? = prev;
                                    i += 1;
                                }
                            }
                            17 => {
                                let rep = 3 + bits.get(3)? as usize;
                                i += rep;
                                if i > lengths.len() {
                                    return None;
                                }
                            }
                            18 => {
                                let rep = 11 + bits.get(7)? as usize;
                                i += rep;
                                if i > lengths.len() {
                                    return None;
                                }
                            }
                            _ => return None,
                        }
                    }
                    (
                        Huffman::new(&lengths[..hlit])?,
                        Huffman::new(&lengths[hlit..])?,
                    )
                };
                loop {
                    let sym = lit.decode(&mut bits)?;
                    match sym {
                        0..=255 => out.push(sym as u8),
                        256 => break,
                        257..=285 => {
                            let li = (sym - 257) as usize;
                            let len = LENGTH_BASE[li] as usize
                                + bits.get(LENGTH_EXTRA[li])? as usize;
                            let dsym = dist.decode(&mut bits)? as usize;
                            if dsym >= 30 {
                                return None;
                            }
                            let distance = DIST_BASE[dsym] as usize
                                + bits.get(DIST_EXTRA[dsym])? as usize;
                            if distance > out.len() {
                                return None;
                            }
                            let start = out.len() - distance;
                            for j in 0..len {
                                let b = out[start + j];
                                out.push(b);
                            }
                        }
                        _ => return None,
                    }
                    if out.len() > MAX_ROM_BYTES {
                        return None;
                    }
                }
            }
            _ => return None,
        }
        if last {
            break;
        }
    }
    Some(out)
}

// ---------- 7z (container + coders, código próprio) ----------
//
// Parser do container 7z (cabeçalho plain e encoded, StreamsInfo,
// FilesInfo com nomes UTF-16, arquivos vazios/diretórios, bloco
// sólido fatiando só até o fim da ROM alvo) com coders Copy, Delta,
// LZMA e LZMA2 (decoder em `crate::lzma`). Coder não suportado
// (BCJ, PPMd, AES...) é erro próprio: só nesse caso, e só fora do
// Android, cai pro comando `7z` do sistema se ele existir.

/// Teto do prefixo decodificado de um bloco sólido (a ROM alvo tem
/// seu próprio teto, `MAX_ROM_BYTES`; o prefixo inclui os arquivos
/// anteriores no mesmo bloco, que o dicionário pode referenciar).
const MAX_FOLDER_PREFIX_BYTES: usize = 256 * 1024 * 1024;
const MAX_HEADER_BYTES: usize = 64 * 1024 * 1024;
const MAX_FILES_7Z: u64 = 1_000_000;
const MAX_FOLDERS_7Z: u64 = 100_000;

#[derive(Debug)]
enum SzError {
    /// Coder/recurso não suportado pelo decoder puro: pode tentar o
    /// comando `7z` do sistema (desktop).
    Unsupported(String),
    /// Arquivo inválido/corrompido ou grande demais: sem fallback.
    Invalid(String),
}

impl SzError {
    fn invalid(msg: impl Into<String>) -> Self {
        SzError::Invalid(msg.into())
    }
    fn unsupported(msg: impl Into<String>) -> Self {
        SzError::Unsupported(msg.into())
    }
}

type SzResult<T> = Result<T, SzError>;

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
    fn byte(&mut self) -> SzResult<u8> {
        let byte = *self
            .data
            .get(self.pos)
            .ok_or_else(|| SzError::invalid("cabeçalho 7z truncado"))?;
        self.pos += 1;
        Ok(byte)
    }
    fn peek(&self) -> SzResult<u8> {
        self.data
            .get(self.pos)
            .copied()
            .ok_or_else(|| SzError::invalid("cabeçalho 7z truncado"))
    }
    fn bytes(&mut self, n: usize) -> SzResult<&'a [u8]> {
        let slice = self
            .data
            .get(self.pos..self.pos + n)
            .ok_or_else(|| SzError::invalid("cabeçalho 7z truncado"))?;
        self.pos += n;
        Ok(slice)
    }
    /// Sub-leitor limitado a `size` bytes (propriedade do FilesInfo).
    fn sub_reader(&mut self, size: u64) -> SzResult<Reader<'a>> {
        let size = usize::try_from(size)
            .map_err(|_| SzError::invalid("tamanho de propriedade 7z grande demais"))?;
        Ok(Reader::new(self.bytes(size)?))
    }
    /// Inteiro de tamanho variável do 7z (REAL_UINT64).
    fn varint(&mut self) -> SzResult<u64> {
        let first = self.byte()?;
        let mut mask = 0x80u8;
        let mut value = 0u64;
        for i in 0..8 {
            if first & mask == 0 {
                value |= u64::from(first & (mask - 1)) << (8 * i);
                return Ok(value);
            }
            value |= u64::from(self.byte()?) << (8 * i);
            mask >>= 1;
        }
        Ok(value)
    }
    fn count(&mut self, max: u64, what: &str) -> SzResult<usize> {
        let value = self.varint()?;
        if value > max {
            return Err(SzError::invalid(format!(
                "{what} demais no .7z ({value})"
            )));
        }
        Ok(value as usize)
    }
    fn bit_vector(&mut self, n: usize) -> SzResult<Vec<bool>> {
        let bytes = self.bytes(n.div_ceil(8))?;
        Ok((0..n)
            .map(|i| bytes[i / 8] >> (7 - (i % 8)) & 1 == 1)
            .collect())
    }
    /// Vetor de CRCs: byte "todos definidos" ou bitvector + CRCs.
    fn crc_vector(&mut self, n: usize) -> SzResult<Vec<Option<u32>>> {
        let all_defined = self.byte()? != 0;
        let defined = if all_defined {
            vec![true; n]
        } else {
            self.bit_vector(n)?
        };
        let mut crcs = Vec::with_capacity(n);
        for is_defined in defined {
            if is_defined {
                let b = self.bytes(4)?;
                crcs.push(Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]])));
            } else {
                crcs.push(None);
            }
        }
        Ok(crcs)
    }
}

#[derive(Clone)]
struct Coder7z {
    id: Vec<u8>,
    props: Vec<u8>,
    num_in: u64,
    num_out: u64,
}

#[derive(Clone)]
struct Folder7z {
    coders: Vec<Coder7z>,
    bind_pairs: Vec<(u64, u64)>, // (índice de entrada, índice de saída)
    packed_indices: Vec<u64>,     // entradas ligadas ao fluxo compactado
    unpack_sizes: Vec<u64>,       // por fluxo de saída, na ordem dos coders
    crc: Option<u32>,
}

impl Folder7z {
    fn total_out(&self) -> u64 {
        self.coders.iter().map(|c| c.num_out).sum()
    }
    /// Tamanho descompactado do bloco (saída não ligada a outro coder).
    fn unpack_size(&self) -> SzResult<u64> {
        let bound: Vec<u64> = self.bind_pairs.iter().map(|&(_, out)| out).collect();
        let unbound = (0..self.total_out())
            .find(|out| !bound.contains(out))
            .ok_or_else(|| SzError::invalid("bloco 7z sem saída final"))?;
        self.unpack_sizes
            .get(unbound as usize)
            .copied()
            .ok_or_else(|| SzError::invalid("bloco 7z sem tamanho de saída"))
    }
    /// Ordem de decodificação dos coders (do fluxo compactado até a
    /// saída). Só cadeias simples (1 entrada/1 saída por coder);
    /// BCJ2 e afins caem em não suportado.
    fn decode_chain(&self) -> SzResult<Vec<usize>> {
        for coder in &self.coders {
            if coder.num_in != 1 || coder.num_out != 1 {
                return Err(SzError::unsupported(format!(
                    "coder 7z não suportado: {} (vários fluxos)",
                    coder_name(&coder.id)
                )));
            }
        }
        if self.packed_indices.len() != 1 {
            return Err(SzError::unsupported(
                "bloco 7z com vários fluxos compactados não suportado",
            ));
        }
        // Com 1 entrada/1 saída por coder, índice global = índice do coder.
        let mut chain = Vec::with_capacity(self.coders.len());
        let mut current = self.packed_indices[0] as usize;
        loop {
            if current >= self.coders.len() || chain.contains(&current) {
                return Err(SzError::invalid("cadeia de coders 7z inválida"));
            }
            chain.push(current);
            match self.bind_pairs.iter().find(|&&(_, out)| out as usize == current) {
                Some(&(input, _)) => current = input as usize,
                None => break,
            }
        }
        if chain.len() != self.coders.len() {
            return Err(SzError::invalid("cadeia de coders 7z incompleta"));
        }
        Ok(chain)
    }
}

fn coder_name(id: &[u8]) -> &'static str {
    match id {
        [0x00] => "Copy",
        [0x03] => "Delta",
        [0x21] => "LZMA2",
        [0x03, 0x01, 0x01] => "LZMA",
        [0x03, 0x03, 0x01, 0x03] => "BCJ (x86)",
        [0x03, 0x03, 0x01, 0x1B] => "BCJ2",
        [0x03, 0x04, 0x01] => "PPMd",
        [0x04, 0x01, 0x08] => "Deflate",
        [0x04, 0x02, 0x02] => "BZip2",
        [0x06, 0xF1, 0x07, 0x01] => "AES-256 (arquivo com senha)",
        [0x04, 0xF7, 0x11, 0x01] => "Zstandard",
        _ => "desconhecido",
    }
}

fn coder_supported(id: &[u8]) -> bool {
    matches!(id, [0x00] | [0x03] | [0x21] | [0x03, 0x01, 0x01])
}

fn unsupported_coder(id: &[u8]) -> SzError {
    let hex: Vec<String> = id.iter().map(|b| format!("{b:02x}")).collect();
    SzError::unsupported(format!(
        "coder 7z não suportado: {} (id {}); extraia a ROM ou recomprima com LZMA/LZMA2",
        coder_name(id),
        hex.join("")
    ))
}

#[derive(Default)]
struct StreamsInfo7z {
    pack_pos: u64,
    pack_sizes: Vec<u64>,
    pack_crcs: Vec<Option<u32>>,
    folders: Vec<Folder7z>,
    sub_sizes: Vec<Vec<u64>>,        // por bloco, por subfluxo (arquivo)
    sub_crcs: Vec<Vec<Option<u32>>>, // idem
}

fn parse_coder(reader: &mut Reader) -> SzResult<Coder7z> {
    let desc = reader.byte()?;
    if desc & 0x80 != 0 {
        return Err(SzError::invalid("descritor de coder 7z inválido"));
    }
    let id_size = usize::from(desc & 0x0F);
    if id_size == 0 {
        return Err(SzError::invalid("coder 7z sem id"));
    }
    let id = reader.bytes(id_size)?.to_vec();
    let (num_in, num_out) = if desc & 0x40 != 0 {
        let num_in = reader.varint()?;
        let num_out = reader.varint()?;
        if num_in > 64 || num_out > 64 {
            return Err(SzError::invalid("coder 7z com fluxos demais"));
        }
        (num_in, num_out)
    } else {
        (1, 1)
    };
    let props = if desc & 0x20 != 0 {
        let size = reader.count(1 << 20, "propriedades de coder")?;
        reader.bytes(size)?.to_vec()
    } else {
        Vec::new()
    };
    Ok(Coder7z { id, props, num_in, num_out })
}

fn parse_folder(reader: &mut Reader) -> SzResult<Folder7z> {
    let num_coders = reader.count(64, "coders por bloco")?;
    if num_coders == 0 {
        return Err(SzError::invalid("bloco 7z sem coders"));
    }
    let mut coders = Vec::with_capacity(num_coders);
    for _ in 0..num_coders {
        coders.push(parse_coder(reader)?);
    }
    let total_in: u64 = coders.iter().map(|c| c.num_in).sum();
    let total_out: u64 = coders.iter().map(|c| c.num_out).sum();
    if total_in == 0 || total_out == 0 || total_in > 1024 || total_out > 1024 {
        return Err(SzError::invalid("bloco 7z com fluxos demais"));
    }
    let mut bound_in = vec![false; total_in as usize];
    let mut bound_out = vec![false; total_out as usize];
    let mut bind_pairs = Vec::new();
    for _ in 0..total_out - 1 {
        let input = reader.varint()?;
        let output = reader.varint()?;
        if input >= total_in || output >= total_out {
            return Err(SzError::invalid("ligação de coders 7z fora do bloco"));
        }
        if bound_in[input as usize] || bound_out[output as usize] {
            return Err(SzError::invalid("ligação de coders 7z duplicada"));
        }
        bound_in[input as usize] = true;
        bound_out[output as usize] = true;
        bind_pairs.push((input, output));
    }
    let num_packed = total_in - (total_out - 1);
    if num_packed == 0 {
        return Err(SzError::invalid("bloco 7z sem fluxo compactado"));
    }
    let packed_indices = if num_packed == 1 {
        // Com um só fluxo compactado o índice é implícito.
        let index = bound_in
            .iter()
            .position(|&bound| !bound)
            .ok_or_else(|| SzError::invalid("bloco 7z sem entrada livre"))?;
        vec![index as u64]
    } else {
        let mut indices = Vec::with_capacity(num_packed as usize);
        for _ in 0..num_packed {
            let index = reader.varint()?;
            if index >= total_in || bound_in[index as usize] {
                return Err(SzError::invalid("índice de fluxo compactado 7z inválido"));
            }
            bound_in[index as usize] = true;
            indices.push(index);
        }
        indices
    };
    Ok(Folder7z {
        coders,
        bind_pairs,
        packed_indices,
        unpack_sizes: Vec::new(),
        crc: None,
    })
}

fn parse_streams_info(reader: &mut Reader) -> SzResult<StreamsInfo7z> {
    let mut info = StreamsInfo7z::default();
    let mut have_pack = false;
    let mut have_unpack = false;
    let mut sub_num: Vec<u64> = Vec::new();
    let mut sub_sizes_raw: Option<Vec<Vec<u64>>> = None;
    let mut sub_crcs_raw: Option<Vec<Option<u32>>> = None;
    loop {
        match reader.byte()? {
            0x00 => break,
            0x06 => {
                // PackInfo
                info.pack_pos = reader.varint()?;
                let num_pack = reader.count(MAX_FOLDERS_7Z, "fluxos compactados")?;
                info.pack_crcs = vec![None; num_pack];
                let mut have_sizes = false;
                loop {
                    match reader.byte()? {
                        0x00 => break,
                        0x09 => {
                            info.pack_sizes = Vec::with_capacity(num_pack);
                            for _ in 0..num_pack {
                                info.pack_sizes.push(reader.varint()?);
                            }
                            have_sizes = true;
                        }
                        0x0A => info.pack_crcs = reader.crc_vector(num_pack)?,
                        other => {
                            return Err(SzError::invalid(format!(
                                "propriedade PackInfo 7z desconhecida ({other:#04x})"
                            )))
                        }
                    }
                }
                if num_pack > 0 && !have_sizes {
                    return Err(SzError::invalid("PackInfo 7z sem tamanhos"));
                }
                have_pack = true;
            }
            0x07 => {
                // UnpackInfo
                if reader.byte()? != 0x0B {
                    return Err(SzError::invalid("UnpackInfo 7z sem Folder"));
                }
                let num_folders = reader.count(MAX_FOLDERS_7Z, "blocos")?;
                if reader.byte()? != 0 {
                    return Err(SzError::unsupported(
                        "blocos 7z externos não suportados",
                    ));
                }
                let mut folders = Vec::with_capacity(num_folders);
                for _ in 0..num_folders {
                    folders.push(parse_folder(reader)?);
                }
                if reader.byte()? != 0x0C {
                    return Err(SzError::invalid("UnpackInfo 7z sem tamanhos de saída"));
                }
                for folder in &mut folders {
                    let total_out = folder.total_out() as usize;
                    folder.unpack_sizes = Vec::with_capacity(total_out);
                    for _ in 0..total_out {
                        folder.unpack_sizes.push(reader.varint()?);
                    }
                }
                match reader.byte()? {
                    0x0A => {
                        let crcs = reader.crc_vector(num_folders)?;
                        for (folder, crc) in folders.iter_mut().zip(crcs) {
                            folder.crc = crc;
                        }
                        if reader.byte()? != 0x00 {
                            return Err(SzError::invalid("UnpackInfo 7z mal terminado"));
                        }
                    }
                    0x00 => {}
                    _ => return Err(SzError::invalid("UnpackInfo 7z mal terminado")),
                }
                info.folders = folders;
                sub_num = vec![1; num_folders];
                have_unpack = true;
            }
            0x08 => {
                // SubStreamsInfo
                if !have_unpack {
                    return Err(SzError::invalid("SubStreamsInfo 7z antes dos blocos"));
                }
                loop {
                    match reader.byte()? {
                        0x00 => break,
                        0x0D => {
                            let mut total = 0u64;
                            for slot in &mut sub_num {
                                *slot = reader.varint()?;
                                if *slot == 0 {
                                    return Err(SzError::invalid(
                                        "bloco 7z com zero subfluxos",
                                    ));
                                }
                                total = total.saturating_add(*slot);
                                if total > MAX_FILES_7Z {
                                    return Err(SzError::invalid(
                                        "subfluxos demais no .7z",
                                    ));
                                }
                            }
                        }
                        0x09 => {
                            let mut all = Vec::with_capacity(sub_num.len());
                            for &num in &sub_num {
                                let mut sizes = Vec::with_capacity((num - 1) as usize);
                                for _ in 1..num {
                                    sizes.push(reader.varint()?);
                                }
                                all.push(sizes);
                            }
                            sub_sizes_raw = Some(all);
                        }
                        0x0A => {
                            // CRCs só dos blocos com vários subfluxos ou
                            // sem CRC do bloco (senão vale o do bloco).
                            let num_digests: u64 = info
                                .folders
                                .iter()
                                .zip(&sub_num)
                                .map(|(folder, &num)| {
                                    if num != 1 || folder.crc.is_none() {
                                        num
                                    } else {
                                        0
                                    }
                                })
                                .sum();
                            sub_crcs_raw =
                                Some(reader.crc_vector(num_digests as usize)?);
                        }
                        other => {
                            return Err(SzError::invalid(format!(
                                "propriedade SubStreamsInfo 7z desconhecida ({other:#04x})"
                            )))
                        }
                    }
                }
            }
            other => {
                return Err(SzError::invalid(format!(
                    "StreamsInfo 7z desconhecido ({other:#04x})"
                )))
            }
        }
    }
    if !info.folders.is_empty() && !have_pack {
        return Err(SzError::invalid("StreamsInfo 7z sem PackInfo"));
    }
    let total_packed: usize = info.folders.iter().map(|f| f.packed_indices.len()).sum();
    if total_packed != info.pack_sizes.len() {
        return Err(SzError::invalid(
            "número de fluxos compactados 7z não confere",
        ));
    }
    // Tamanhos e CRCs por subfluxo (arquivo com fluxo, na ordem).
    let mut crc_iter = sub_crcs_raw.map(|crcs| crcs.into_iter());
    for (index, folder) in info.folders.iter().enumerate() {
        let num = sub_num[index] as usize;
        let folder_unpack = folder.unpack_size()?;
        let sizes = if num == 1 {
            vec![folder_unpack]
        } else {
            let raw = sub_sizes_raw
                .as_ref()
                .and_then(|all| all.get(index))
                .ok_or_else(|| {
                    SzError::invalid("bloco sólido 7z sem tamanhos dos arquivos")
                })?;
            let sum: u64 = raw.iter().try_fold(0u64, |acc, &size| acc.checked_add(size))
                .ok_or_else(|| SzError::invalid("tamanhos 7z estouram"))?;
            if sum > folder_unpack {
                return Err(SzError::invalid(
                    "arquivos do bloco sólido 7z passam do bloco",
                ));
            }
            let mut sizes = raw.clone();
            sizes.push(folder_unpack - sum);
            sizes
        };
        info.sub_sizes.push(sizes);
        let crcs = match crc_iter.as_mut() {
            Some(iter) if num != 1 || folder.crc.is_none() => {
                (0..num).map(|_| iter.next().flatten()).collect()
            }
            _ if num == 1 => vec![folder.crc],
            _ => vec![None; num],
        };
        info.sub_crcs.push(crcs);
    }
    Ok(info)
}

struct RawFile7z {
    name: String,
    has_stream: bool,
}

fn parse_files_info(reader: &mut Reader) -> SzResult<Vec<RawFile7z>> {
    let num_files = reader.count(MAX_FILES_7Z, "arquivos")?;
    let mut empty_stream = vec![false; num_files];
    let mut names: Option<Vec<String>> = None;
    loop {
        let prop = reader.byte()?;
        if prop == 0x00 {
            break;
        }
        let size = reader.varint()?;
        let mut sub = reader.sub_reader(size)?;
        match prop {
            0x0E => {
                // EmptyStream: diretórios e arquivos vazios.
                empty_stream = sub.bit_vector(num_files)?;
            }
            0x11 => {
                // Name: UTF-16LE terminado em zero, um por arquivo.
                if sub.byte()? != 0 {
                    return Err(SzError::unsupported(
                        "nomes de arquivos externos no .7z não suportados",
                    ));
                }
                let mut parsed = Vec::with_capacity(num_files);
                for _ in 0..num_files {
                    let mut units = Vec::new();
                    loop {
                        let b = sub.bytes(2).map_err(|_| {
                            SzError::invalid("nome de arquivo 7z truncado")
                        })?;
                        let unit = u16::from_le_bytes([b[0], b[1]]);
                        if unit == 0 {
                            break;
                        }
                        units.push(unit);
                        if units.len() > 32768 {
                            return Err(SzError::invalid("nome de arquivo 7z longo demais"));
                        }
                    }
                    let name = String::from_utf16_lossy(&units).replace('\\', "/");
                    parsed.push(name);
                }
                names = Some(parsed);
            }
            // EmptyFile, Anti, tempos, atributos, Dummy etc.: não
            // precisamos; pula pelo tamanho da propriedade.
            _ => {}
        }
    }
    let names = names.ok_or_else(|| SzError::invalid("FilesInfo 7z sem nomes"))?;
    Ok(names
        .into_iter()
        .zip(empty_stream)
        .map(|(name, empty)| RawFile7z { name, has_stream: !empty })
        .collect())
}

enum Header7z {
    Plain(StreamsInfo7z, Vec<RawFile7z>),
    Encoded(StreamsInfo7z),
}

fn parse_header_body(header: &[u8]) -> SzResult<Header7z> {
    let mut reader = Reader::new(header);
    // EncodedHeader (0x17) é uma alternativa ao Header (0x01).
    if reader.peek()? == 0x17 {
        reader.byte()?;
        return Ok(Header7z::Encoded(parse_streams_info(&mut reader)?));
    }
    if reader.byte()? != 0x01 {
        return Err(SzError::invalid("cabeçalho 7z inválido"));
    }
    if reader.peek()? == 0x17 {
        reader.byte()?;
        return Ok(Header7z::Encoded(parse_streams_info(&mut reader)?));
    }
    let mut streams = StreamsInfo7z::default();
    let mut files: Option<Vec<RawFile7z>> = None;
    loop {
        match reader.byte()? {
            0x00 => break,
            0x02 => {
                // ArchiveProperties: propriedades com tamanho, pula.
                loop {
                    let prop = reader.byte()?;
                    if prop == 0x00 {
                        break;
                    }
                    let size = reader.varint()?;
                    reader.sub_reader(size)?;
                }
            }
            0x03 => {
                // AdditionalStreamsInfo: não usamos, só avança.
                parse_streams_info(&mut reader)?;
            }
            0x04 => streams = parse_streams_info(&mut reader)?,
            0x05 => files = Some(parse_files_info(&mut reader)?),
            other => {
                return Err(SzError::invalid(format!(
                    "cabeçalho 7z desconhecido ({other:#04x})"
                )))
            }
        }
    }
    let files = files.ok_or_else(|| SzError::invalid("cabeçalho 7z sem FilesInfo"))?;
    Ok(Header7z::Plain(streams, files))
}

/// Decodifica o prefixo de `needed` bytes de um bloco (pasta sólida).
/// `limit` é o teto de memória aceito pra esse prefixo.
fn decode_folder(
    data: &[u8],
    streams: &StreamsInfo7z,
    folder_idx: usize,
    needed: usize,
    limit: usize,
) -> SzResult<Vec<u8>> {
    let folder = streams
        .folders
        .get(folder_idx)
        .ok_or_else(|| SzError::invalid("bloco 7z inexistente"))?;
    let folder_unpack = folder.unpack_size()?;
    if needed as u64 > folder_unpack {
        return Err(SzError::invalid("prefixo 7z maior que o bloco"));
    }
    if needed > limit {
        return Err(SzError::invalid(format!(
            "bloco sólido do .7z grande demais ({needed} bytes até o fim da ROM)"
        )));
    }
    let chain = folder.decode_chain()?;
    for &coder_idx in &chain {
        let id = &folder.coders[coder_idx].id;
        if !coder_supported(id) {
            return Err(unsupported_coder(id));
        }
    }
    // Fluxo compactado do bloco: PackPos + tamanhos dos blocos anteriores.
    let pack_index: usize = streams.folders[..folder_idx]
        .iter()
        .map(|f| f.packed_indices.len())
        .sum();
    let pack_size = *streams
        .pack_sizes
        .get(pack_index)
        .ok_or_else(|| SzError::invalid("fluxo compactado 7z inexistente"))?;
    let pack_offset: u64 = streams.pack_sizes[..pack_index]
        .iter()
        .try_fold(32u64 + streams.pack_pos, |acc, &size| acc.checked_add(size))
        .ok_or_else(|| SzError::invalid("posições 7z estouram"))?;
    let start = usize::try_from(pack_offset)
        .map_err(|_| SzError::invalid("posição do fluxo 7z grande demais"))?;
    let size = usize::try_from(pack_size)
        .map_err(|_| SzError::invalid("fluxo compactado 7z grande demais"))?;
    let packed = data
        .get(start..start + size)
        .ok_or_else(|| SzError::invalid("arquivo .7z truncado (fluxo compactado)"))?;
    if let Some(Some(expected_crc)) = streams.pack_crcs.get(pack_index) {
        if crc32(packed) != *expected_crc {
            return Err(SzError::invalid("fluxo compactado do .7z corrompido (CRC)"));
        }
    }

    let mut input: std::borrow::Cow<'_, [u8]> = std::borrow::Cow::Borrowed(packed);
    for (stage, &coder_idx) in chain.iter().enumerate() {
        let coder = &folder.coders[coder_idx];
        // 1 saída por coder (cadeia simples): tamanho na posição do coder.
        let coder_unpack = folder.unpack_sizes[coder_idx];
        // Prefixo só atravessa coders sequenciais byte a byte
        // (Copy/Delta); antes de um LZMA é preciso o fluxo inteiro.
        let suffix_prefix_closed = chain[stage + 1..]
            .iter()
            .all(|&next| matches!(folder.coders[next].id.as_slice(), [0x00] | [0x03]));
        let stage_needed = if suffix_prefix_closed {
            (needed as u64).min(coder_unpack)
        } else {
            coder_unpack
        };
        if stage_needed > limit as u64 {
            return Err(SzError::invalid(format!(
                "bloco sólido do .7z grande demais ({stage_needed} bytes)"
            )));
        }
        let stage_needed = stage_needed as usize;
        let output = match coder.id.as_slice() {
            [0x00] | [0x03] => {
                if stage == 0 && input.len() as u64 != coder_unpack {
                    return Err(SzError::invalid(
                        "tamanho do fluxo compactado 7z não confere",
                    ));
                }
                if input.len() < stage_needed {
                    return Err(SzError::invalid("fluxo 7z truncado"));
                }
                let mut out = input[..stage_needed].to_vec();
                if coder.id == [0x03] {
                    // Delta: byte += byte de `delta` posições atrás.
                    let delta = usize::from(
                        *coder
                            .props
                            .first()
                            .ok_or_else(|| SzError::invalid("Delta 7z sem propriedades"))?,
                    ) + 1;
                    for i in delta..out.len() {
                        out[i] = out[i].wrapping_add(out[i - delta]);
                    }
                }
                out
            }
            [0x03, 0x01, 0x01] => {
                if coder.props.len() != 5 {
                    return Err(SzError::invalid("propriedades LZMA 7z inválidas"));
                }
                let dict_size = u64::from(u32::from_le_bytes([
                    coder.props[1],
                    coder.props[2],
                    coder.props[3],
                    coder.props[4],
                ]));
                let props = crate::lzma::LzmaProps::from_byte(coder.props[0], dict_size)
                    .map_err(SzError::invalid)?;
                let mut out = Vec::new();
                out.try_reserve_exact(stage_needed)
                    .map_err(|_| SzError::invalid("sem memória pra descompactar o .7z"))?;
                crate::lzma::decode_lzma1_prefix(&input, props, &mut out, stage_needed, coder_unpack)
                    .map_err(SzError::invalid)?;
                out
            }
            [0x21] => {
                if coder.props.len() != 1 {
                    return Err(SzError::invalid("propriedades LZMA2 7z inválidas"));
                }
                let dict_size =
                    crate::lzma::lzma2_dict_size(coder.props[0]).map_err(SzError::invalid)?;
                let mut out = Vec::new();
                out.try_reserve_exact(stage_needed)
                    .map_err(|_| SzError::invalid("sem memória pra descompactar o .7z"))?;
                crate::lzma::decode_lzma2_prefix(&input, dict_size, &mut out, stage_needed, coder_unpack)
                    .map_err(SzError::invalid)?;
                out
            }
            _ => return Err(unsupported_coder(&coder.id)),
        };
        input = std::borrow::Cow::Owned(output);
    }
    let out = input.into_owned();
    if out.len() != needed {
        return Err(SzError::invalid("tamanho descompactado do .7z não confere"));
    }
    Ok(out)
}

struct File7z {
    name: String,
    size: u64,
    crc: Option<u32>,
    folder_idx: usize,
    offset_in_folder: u64,
}

/// Extrai a primeira ROM do .7z só com código próprio.
fn index_7z(data: &[u8]) -> SzResult<(StreamsInfo7z, Vec<File7z>)> {
    if data.len() < 32 {
        return Err(SzError::invalid("arquivo .7z truncado (assinatura)"));
    }
    if data[..6] != [0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C] {
        return Err(SzError::invalid("não é um arquivo .7z válido (assinatura)"));
    }
    if data[6] != 0 {
        return Err(SzError::unsupported(format!(
            "versão maior do formato 7z não suportada ({}.{})",
            data[6], data[7]
        )));
    }
    let start_crc = u32le(data, 8).unwrap_or(0);
    if crc32(&data[12..32]) != start_crc {
        return Err(SzError::invalid("arquivo .7z corrompido (CRC da assinatura)"));
    }
    let next_offset = u64::from_le_bytes(data[12..20].try_into().unwrap());
    let next_size = u64::from_le_bytes(data[20..28].try_into().unwrap());
    let next_crc = u32le(data, 28).unwrap_or(0);
    let header_start = 32u64
        .checked_add(next_offset)
        .and_then(|start| usize::try_from(start).ok())
        .ok_or_else(|| SzError::invalid("cabeçalho 7z fora do arquivo"))?;
    let header_size = usize::try_from(next_size)
        .map_err(|_| SzError::invalid("cabeçalho 7z grande demais"))?;
    let header = data
        .get(header_start..).and_then(|rest| rest.get(..header_size))
        .ok_or_else(|| SzError::invalid("arquivo .7z truncado (cabeçalho)"))?;
    if crc32(header) != next_crc {
        return Err(SzError::invalid("arquivo .7z corrompido (CRC do cabeçalho)"));
    }

    // Cabeçalho plain, ou encoded (comprimido num bloco próprio).
    let mut header_bytes: std::borrow::Cow<'_, [u8]> = std::borrow::Cow::Borrowed(header);
    let (streams, raw_files) = {
        let mut found = None;
        for _ in 0..4 {
            match parse_header_body(&header_bytes)? {
                Header7z::Plain(streams, files) => {
                    found = Some((streams, files));
                    break;
                }
                Header7z::Encoded(encoded) => {
                    if encoded.folders.len() != 1 {
                        return Err(SzError::invalid(
                            "cabeçalho 7z codificado com vários blocos",
                        ));
                    }
                    let header_unpack = encoded.folders[0].unpack_size()?;
                    let needed = usize::try_from(header_unpack)
                        .map_err(|_| SzError::invalid("cabeçalho 7z grande demais"))?;
                    let decoded =
                        decode_folder(data, &encoded, 0, needed, MAX_HEADER_BYTES)?;
                    if let Some(expected_crc) = encoded.folders[0].crc {
                        if crc32(&decoded) != expected_crc {
                            return Err(SzError::invalid(
                                "cabeçalho 7z corrompido (CRC)",
                            ));
                        }
                    }
                    header_bytes = std::borrow::Cow::Owned(decoded);
                }
            }
        }
        found.ok_or_else(|| SzError::invalid("cabeçalho 7z codificado em níveis demais"))?
    };

    // Arquivos com fluxo consomem os subfluxos na ordem.
    let mut files: Vec<File7z> = Vec::new();
    let mut folder_idx = 0usize;
    let mut sub_idx = 0usize;
    let mut offset_in_folder = 0u64;
    for raw in &raw_files {
        if !raw.has_stream {
            continue;
        }
        while folder_idx < streams.folders.len()
            && sub_idx >= streams.sub_sizes[folder_idx].len()
        {
            folder_idx += 1;
            sub_idx = 0;
            offset_in_folder = 0;
        }
        if folder_idx >= streams.folders.len() {
            return Err(SzError::invalid(
                "arquivos com fluxo demais pro conteúdo do .7z",
            ));
        }
        let size = streams.sub_sizes[folder_idx][sub_idx];
        let crc = streams.sub_crcs[folder_idx][sub_idx];
        files.push(File7z {
            name: raw.name.clone(),
            size,
            crc,
            folder_idx,
            offset_in_folder,
        });
        offset_in_folder += size;
        sub_idx += 1;
    }
    let total_substreams: usize = streams.sub_sizes.iter().map(|sizes| sizes.len()).sum();
    if files.len() != total_substreams {
        return Err(SzError::invalid(
            "arquivos do .7z não conferem com os blocos",
        ));
    }

    files.retain(|file| file.size > 0 && is_rom_name(&file.name));
    Ok((streams, files))
}

fn sz_message(error: SzError) -> String {
    match error { SzError::Invalid(msg) | SzError::Unsupported(msg) => msg }
}

/// ROMs na ordem do arquivo, sem descompactar os blocos de jogos.
pub fn list_7z(data: &[u8]) -> Result<Vec<String>, String> {
    let (_, files) = index_7z(data).map_err(sz_message)?;
    Ok(files.into_iter().map(|f| f.name).collect())
}

/// Índice baseado em zero. O nome interno nunca é usado como caminho de saída.
pub fn read_7z_entry(data: &[u8], index: usize) -> Result<(String, Vec<u8>), String> {
    extract_7z_at(data, index).map_err(sz_message)
}

fn extract_7z_pure(data: &[u8]) -> SzResult<(String, Vec<u8>)> {
    extract_7z_at(data, 0)
}

fn extract_7z_at(data: &[u8], index: usize) -> SzResult<(String, Vec<u8>)> {
    let (streams, files) = index_7z(data)?;
    let target = files.get(index)
        .ok_or_else(|| SzError::invalid("nenhuma ROM .gb/.gbc/.gba dentro do .7z"))?;
    if target.size > MAX_ROM_BYTES as u64 {
        return Err(SzError::invalid(format!(
            "ROM {} grande demais ({} bytes)",
            target.name, target.size
        )));
    }
    // Decodifica o bloco sólido só até o fim da ROM alvo.
    let needed = usize::try_from(target.offset_in_folder + target.size)
        .map_err(|_| SzError::invalid("bloco sólido do .7z grande demais"))?;
    let folder_bytes = decode_folder(
        data,
        &streams,
        target.folder_idx,
        needed,
        MAX_FOLDER_PREFIX_BYTES,
    )?;
    if needed as u64 == streams.folders[target.folder_idx].unpack_size()? {
        if let Some(expected_crc) = streams.folders[target.folder_idx].crc {
            if crc32(&folder_bytes) != expected_crc {
                return Err(SzError::invalid("bloco do .7z corrompido (CRC)"));
            }
        }
    }
    let start = target.offset_in_folder as usize;
    let bytes = folder_bytes[start..start + target.size as usize].to_vec();
    if let Some(expected_crc) = target.crc {
        if crc32(&bytes) != expected_crc {
            return Err(SzError::invalid("ROM do .7z corrompida (CRC não confere)"));
        }
    }
    Ok((target.name.clone(), bytes))
}

/// Extrai a ROM do .7z: decoder puro primeiro; comando `7z` do
/// sistema só como fallback de coder não suportado, e nunca no
/// Android (lá o comando não existe).
fn extract_7z(data: &[u8], path: &Path) -> Result<(String, Vec<u8>), String> {
    match extract_7z_pure(data) {
        Ok(found) => Ok(found),
        Err(SzError::Invalid(msg)) => Err(msg),
        Err(SzError::Unsupported(msg)) => {
            #[cfg(not(target_os = "android"))]
            {
                extract_7z_external(path).map_err(|external| {
                    format!("{msg}; pelo comando 7z também não deu: {external}")
                })
            }
            #[cfg(target_os = "android")]
            {
                let _ = path;
                Err(msg)
            }
        }
    }
}

/// Fallback desktop: comando `7z` do sistema (coder não suportado).
#[cfg(not(target_os = "android"))]
fn extract_7z_external(path: &Path) -> Result<(String, Vec<u8>), String> {
    let list = std::process::Command::new("7z")
        .args(["l", "-slt", "--"])
        .arg(path)
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "comando 7z não encontrado: instale o p7zip/7zip para abrir este .7z"
                    .to_string()
            } else {
                format!("executar 7z: {e}")
            }
        })?;
    if !list.status.success() {
        return Err("7z não conseguiu listar o arquivo .7z".into());
    }
    let text = String::from_utf8_lossy(&list.stdout);
    let mut entry = None;
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("Path = ") {
            let name = name.trim();
            if is_rom_name(name) {
                entry = Some(name.to_string());
                break;
            }
        }
    }
    let entry = entry.ok_or("nenhuma ROM .gb/.gbc/.gba dentro do .7z")?;
    let out = std::process::Command::new("7z")
        .args(["x", "-so", "--"])
        .arg(path)
        .arg(&entry)
        .output()
        .map_err(|e| format!("executar 7z: {e}"))?;
    if !out.status.success() || out.stdout.is_empty() {
        return Err("7z não conseguiu extrair a ROM do .7z".into());
    }
    Ok((entry, out.stdout))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_zip(entries: &[(&str, u16, &[u8], &[u8])]) -> Vec<u8> {
        // (nome, método, dados crus, dados comprimidos)
        let mut zip = Vec::new();
        let mut central = Vec::new();
        for (name, method, raw, comp) in entries {
            let local_off = zip.len() as u32;
            let crc = crc32(raw);
            zip.extend_from_slice(&[0x50, 0x4B, 0x03, 0x04]);
            zip.extend_from_slice(&20u16.to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(&method.to_le_bytes());
            zip.extend_from_slice(&[0; 4]);
            zip.extend_from_slice(&crc.to_le_bytes());
            zip.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            zip.extend_from_slice(&(name.len() as u16).to_le_bytes());
            zip.extend_from_slice(&0u16.to_le_bytes());
            zip.extend_from_slice(name.as_bytes());
            zip.extend_from_slice(comp);

            central.extend_from_slice(&[0x50, 0x4B, 0x01, 0x02]);
            central.extend_from_slice(&[0; 6]);
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0; 4]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(comp.len() as u32).to_le_bytes());
            central.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&local_off.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let central_off = zip.len() as u32;
        zip.extend_from_slice(&central);
        zip.extend_from_slice(&[0x50, 0x4B, 0x05, 0x06]);
        zip.extend_from_slice(&[0; 4]);
        zip.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        zip.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        zip.extend_from_slice(&(central.len() as u32).to_le_bytes());
        zip.extend_from_slice(&central_off.to_le_bytes());
        zip.extend_from_slice(&0u16.to_le_bytes());
        zip
    }

    #[test]
    fn zip_stored_escolhe_primeira_rom() {
        let rom = vec![0xABu8; 1000];
        let zip = make_zip(&[
            ("leia-me.txt", 0, b"oi", b"oi"),
            ("pasta/Jogo.GBA", 0, &rom, &rom),
        ]);
        let (name, bytes) = extract_zip(&zip).unwrap();
        assert_eq!(name, "pasta/Jogo.GBA");
        assert_eq!(bytes, rom);
    }

    #[test]
    fn zip_deflate_e_crc() {
        // Deflate cru (zlib -15) de bytes [i % 251 for i in 0..5000].
        let hex = "6360646266616563e7e0e4e2e6e1e5e3171014121611151397909492969195935750545256515553d7d0d4d2d6d1d5d33730343236313533b7b0b4b2b6b1b5b37770747276717573f7f0f4f2f6f1f5f30f080c0a0e090d0b8f888c8a8e898d8b4f484c4a4e494d4bcfc8cccacec9cdcb2f282c2a2e292d2bafa8acaaaea9adab6f686c6a6e696d6befe8eceaeee9edeb9f3071d2e42953a74d9f3173d6ec3973e7cd5fb070d1e2254b972d5fb172d5ea356bd7addfb071d3e62d5bb76ddfb173d7ee3d7bf7ed3f70f0d0e123478f1d3f71f2d4e93367cf9dbf70f1d2e52b57af5dbf71f3d6ed3b77efdd7ff0f0d1e3274f9f3d7ff1f2d5eb376fdfbdfff0f1d3e72f5fbf7dfff1f317c3a8d747bd3eeaf551af8f7a7dd4eba35e1ff5faa8d747bd3eeaf551af8f7a7dd4eba35e1ff5faa8d747bd4e2faf0300";
        let comp: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let rom: Vec<u8> = (0..5000).map(|i| (i % 251) as u8).collect();
        let zip = make_zip(&[("jogo.gbc", 8, &rom, &comp)]);
        let (_, bytes) = extract_zip(&zip).unwrap();
        assert_eq!(bytes, rom);
        // CRC errado é rejeitado.
        let mut bad = zip.clone();
        let pos = bad.windows(4).position(|w| w == [0x50, 0x4B, 0x01, 0x02]).unwrap();
        bad[pos + 16] ^= 0xFF;
        assert!(extract_zip(&bad).is_err());
    }

    #[test]
    fn load_zip_em_memoria_e_nome_do_save() {
        let rom = vec![7u8; 2048];
        let zip = make_zip(&[("Jogo.gba", 0, &rom, &rom)]);
        let dir = std::env::temp_dir().join(format!("capixaba-zip-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Jogo.gba.zip");
        std::fs::write(&path, &zip).unwrap();
        // Save/estado ao lado do compactado, nome dele.
        assert_eq!(path.with_extension("sav"), dir.join("Jogo.gba.sav"));
        assert_eq!(path.with_extension("state1"), dir.join("Jogo.gba.state1"));
        let loaded = load(&path).unwrap();
        assert_eq!(&*loaded.bytes, &rom[..]);
        // Nada extraído pra disco: só o .zip na pasta.
        let files: Vec<_> = std::fs::read_dir(&dir).unwrap()
            .map(|e| e.unwrap().file_name()).collect();
        assert_eq!(files.len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn crc32_vetor_conhecido() {
        // Vetor clássico CRC-32/ISO-HDLC de "123456789".
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        assert_eq!(crc32(b""), 0);
    }

    // ---------- 7z sintético (container montado no teste) ----------

    fn unhex(hex: &str) -> Vec<u8> {
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }

    /// Mesmos dados dos vetores offline de `crate::lzma`.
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

    fn varint_teste(v: u64) -> Vec<u8> {
        for extra in 0..8usize {
            if v < (1u64 << (7 * (extra + 1))) {
                let marker = if extra == 0 { 0 } else { 0xFFu8 << (8 - extra) };
                let mut out = vec![marker | (v >> (8 * extra)) as u8];
                for i in 0..extra {
                    out.push((v >> (8 * i)) as u8);
                }
                return out;
            }
        }
        let mut out = vec![0xFF];
        out.extend_from_slice(&v.to_le_bytes());
        out
    }

    /// StreamsInfo de um bloco só. `sub` = (tamanhos, CRCs) dos
    /// arquivos com fluxo; CRC de subfluxo só é escrito quando a
    /// especificação manda (vários subfluxos ou bloco sem CRC).
    #[allow(clippy::too_many_arguments)]
    fn streams_info_teste(
        pack_pos: u64,
        packed_len: usize,
        coders: &[(&[u8], Option<&[u8]>)],
        folder_unpack: u64,
        folder_crc: Option<u32>,
        sub: Option<(&[u64], &[u32])>,
        bind: Option<(u64, u64)>,
    ) -> Vec<u8> {
        let mut out = Vec::new();
        // PackInfo
        out.push(0x06);
        out.extend(varint_teste(pack_pos));
        out.extend(varint_teste(1));
        out.push(0x09);
        out.extend(varint_teste(packed_len as u64));
        out.push(0x00);
        // UnpackInfo
        out.push(0x07);
        out.push(0x0B);
        out.extend(varint_teste(1));
        out.push(0x00); // não externo
        out.extend(varint_teste(coders.len() as u64));
        for (id, props) in coders {
            let mut desc = id.len() as u8;
            if props.is_some() {
                desc |= 0x20;
            }
            out.push(desc);
            out.extend_from_slice(id);
            if let Some(props) = props {
                out.extend(varint_teste(props.len() as u64));
                out.extend_from_slice(props);
            }
        }
        if coders.len() > 1 {
            let (input, output) = bind.expect("cadeia com ligação");
            out.extend(varint_teste(input));
            out.extend(varint_teste(output));
        }
        out.push(0x0C);
        for _ in coders {
            out.extend(varint_teste(folder_unpack));
        }
        if let Some(crc) = folder_crc {
            out.push(0x0A);
            out.push(0x01);
            out.extend_from_slice(&crc.to_le_bytes());
        }
        out.push(0x00);
        // SubStreamsInfo
        if let Some((sizes, crcs)) = sub {
            out.push(0x08);
            if sizes.len() > 1 {
                out.push(0x0D);
                out.extend(varint_teste(sizes.len() as u64));
                out.push(0x09);
                for &size in &sizes[..sizes.len() - 1] {
                    out.extend(varint_teste(size));
                }
            }
            if sizes.len() > 1 || folder_crc.is_none() {
                out.push(0x0A);
                out.push(0x01);
                for &crc in crcs {
                    out.extend_from_slice(&crc.to_le_bytes());
                }
            }
            out.push(0x00);
        }
        out.push(0x00); // fim do StreamsInfo
        out
    }

    /// FilesInfo: (nome, tem fluxo). Sem fluxo = diretório/vazio.
    fn files_info_teste(arquivos: &[(&str, bool)]) -> Vec<u8> {
        let mut out = vec![0x05];
        out.extend(varint_teste(arquivos.len() as u64));
        if arquivos.iter().any(|&(_, com_fluxo)| !com_fluxo) {
            out.push(0x0E);
            out.extend(varint_teste(arquivos.len().div_ceil(8) as u64));
            for chunk in arquivos.chunks(8) {
                let mut byte = 0u8;
                for (i, &(_, com_fluxo)) in chunk.iter().enumerate() {
                    if !com_fluxo {
                        byte |= 1 << (7 - i);
                    }
                }
                out.push(byte);
            }
        }
        // Name (UTF-16LE)
        let mut names = vec![0x00];
        for (name, _) in arquivos {
            for unit in name.encode_utf16() {
                names.extend_from_slice(&unit.to_le_bytes());
            }
            names.extend_from_slice(&[0, 0]);
        }
        out.push(0x11);
        out.extend(varint_teste(names.len() as u64));
        out.extend_from_slice(&names);
        out.push(0x00);
        out
    }

    fn assinatura_teste(packed_len: usize, header: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&[0x37, 0x7A, 0xBC, 0xAF, 0x27, 0x1C, 0x00, 0x04]);
        let mut start = Vec::new();
        start.extend_from_slice(&(packed_len as u64).to_le_bytes());
        start.extend_from_slice(&(header.len() as u64).to_le_bytes());
        start.extend_from_slice(&crc32(header).to_le_bytes());
        out.extend_from_slice(&crc32(&start).to_le_bytes());
        out.extend_from_slice(&start);
        out
    }

    fn montar_7z_teste(packed: &[u8], streams: &[u8], files: &[u8]) -> Vec<u8> {
        let mut header = vec![0x01, 0x04];
        header.extend_from_slice(streams);
        header.extend_from_slice(files);
        header.push(0x00);
        let mut archive = assinatura_teste(packed.len(), &header);
        archive.extend_from_slice(packed);
        archive.extend_from_slice(&header);
        archive
    }

    #[test]
    fn sete_z_varint() {
        for value in [0u64, 1, 127, 128, 14628, 33_554_432, u64::MAX - 1] {
            let encoded = varint_teste(value);
            let mut reader = Reader::new(&encoded);
            assert_eq!(reader.varint().unwrap(), value);
            assert_eq!(reader.pos, encoded.len());
        }
        // Formas reais vistas em arquivos: 0xe2 00 00 00 = 32 MiB.
        let mut reader = Reader::new(&[0xE2, 0x00, 0x00, 0x00]);
        assert_eq!(reader.varint().unwrap(), 32 * 1024 * 1024);
        let mut reader = Reader::new(&[0xE0, 0xC6, 0xF6, 0x60]);
        assert_eq!(reader.varint().unwrap(), 6_354_630);
    }

    #[test]
    fn sete_z_multiple_roms_keep_order_and_check_each_crc() {
        let packed = b"abcd12345";
        let streams = streams_info_teste(
            0, packed.len(), &[(&[0], None)], 9, None,
            Some((&[4, 5], &[crc32(b"abcd"), crc32(b"12345")])), None,
        );
        let files = files_info_teste(&[("a.gba", true), ("p/b.gbc", true)]);
        let mut data = montar_7z_teste(packed, &streams, &files);
        assert_eq!(list_7z(&data).unwrap(), ["a.gba", "p/b.gbc"]);
        assert_eq!(extract_7z_pure(&data).unwrap().1, b"abcd");
        assert_eq!(read_7z_entry(&data, 1).unwrap().1, b"12345");
        assert!(read_7z_entry(&data, 2).is_err());
        data[36] ^= 1;
        assert!(read_7z_entry(&data, 1).is_err());
        assert!(read_7z_entry(&data, 0).is_ok());
    }

    #[test]
    fn sete_z_copy_solido_com_vazios() {
        // Bloco sólido Copy: leia-me + ROM, com diretório e ROM
        // vazia antes (a vazia é pulada, vale a de verdade).
        let rom = dados_teste();
        let txt = b"leia-me do jogo".to_vec();
        let mut packed = txt.clone();
        packed.extend_from_slice(&rom);
        let streams = streams_info_teste(
            0,
            packed.len(),
            &[(&[0x00], None)],
            packed.len() as u64,
            None,
            Some((
                &[txt.len() as u64, rom.len() as u64],
                &[crc32(&txt), crc32(&rom)],
            )),
            None,
        );
        let files = files_info_teste(&[
            ("pasta", false),
            ("vazio.gba", false),
            ("leia-me.txt", true),
            ("pasta/Jogo.GBA", true),
        ]);
        let archive = montar_7z_teste(&packed, &streams, &files);
        let (name, bytes) = extract_7z_pure(&archive).unwrap();
        assert_eq!(name, "pasta/Jogo.GBA");
        assert_eq!(bytes, rom);
    }

    #[test]
    fn sete_z_lzma1_e_lzma2() {
        let rom = dados_teste();
        // LZMA1: props 0x5d (lc=3, lp=0, pb=2) + dict 256 KiB.
        let comp = unhex("0021984a06abcf8d3330450f0ad6cc17bc8703a482bc1f3c0d393c74e8315ff429653aa47ca3159989013fc62e814501e14fea45b69875f2c5b7e1af948777429f32e397044fb2409d8f9b3f16c578ec8301ca95ccd5388d9eebe923a707daed5f4ce495a676735ffc9aa5f506aad72d35a29b8c322053f63451b0acf2f34fb2b465460063ddae0801d86ce6390c9eb39667981c98c6c04853d31c956e19184b907ac732fc5ece0fcd67e51591fa4c2825e661bcf267101dfc6ef44bdfdb5ba601bf0228b1bbc8285149ec3f63e8baf8a160f921906898d283cbf4ccd7eb792e7078b62d1f11e51f8fc4964a505cd017bfdee10d626f43e386e82b9b5bb3fde3fcb1f890d273ba02b9e65971d34ab1e00fa613c42dc9564539cef192f9b62cbdd61ff004e17f5cc8d827cb922fd3e05581c8c309276572a927b4b6e15cf7790f14a2e4417a4c14a18c460b38c87023ebc1491a92f318f2fe65f4fd6ed89bd78c0429331dab89be23b2f9a327f34f5b633be0f2e9404b22bdc3c8f9684bf81565fd0c5d4b6e605960b13ccfee42fb7ca1ad467027f80190eeaca85579a663dae99b8aa32ab3bd63c4b2196c5fd1b9b4fb9c5c4a8fe201ff2081bb49fdceabfb962432403e2eca8e46230cdd5201102b85223df2809c5acad9843e2ceb463b61fe39fb66ec53e3712de06ce579342467331da38cb34c5704992964bda1853af4bc374987f8356bc565abdb6369499296221dfb2511e8453dffff8ff836f4");
        let mut props = vec![0x5D];
        props.extend_from_slice(&(256u32 * 1024).to_le_bytes());
        let streams = streams_info_teste(
            0,
            comp.len(),
            &[(&[0x03, 0x01, 0x01], Some(&props))],
            rom.len() as u64,
            None,
            Some((&[rom.len() as u64], &[crc32(&rom)])),
            None,
        );
        let files = files_info_teste(&[("Jogo Ação.gba", true)]);
        let archive = montar_7z_teste(&comp, &streams, &files);
        let (name, bytes) = extract_7z_pure(&archive).unwrap();
        assert_eq!(name, "Jogo Ação.gba");
        assert_eq!(bytes, rom);

        // LZMA2: chunk não comprimido (100 bytes) + chunk LZMA com
        // o resto (vetor offline, lc=0), dict prop 12 = 256 KiB.
        let comp_resto = unhex("00101e0a08b5a23461bce20daf919b0bb2094c26bc80362365c5192cf124656d93449ca1516a1aaa1b30f8354d61f9b5fb6dbf38e4de97bc7d5e6923c5e7b03effee5a7690f3e5651a976fd072ebfca4fb79f5c4e75b6faa0e125e5c43bc36b1425bf20c965e5afcc8a9299aeabbdad8fca4dba016dc7f9aa0c06d14297eadd7b161b0dc1e9adfb082c5c3a7db1635d7b5b42923bb2a4c239043e8b872aeb86b4ad8b49cd7991bed02e29f3cb1062cec5b6359ca882481adc0f6a01a20229869ecb4426e19b44e565e5959075a9492cdccd9cc1c252449d2aab76232225c88bfe62f369938c9d35370939a343e50abb1da47978974badef8b4d6abbdaccd05ff470ed9313ff1ad51ae384bd80b48fba8f165dd03c7027a2cb588010dc29a1f956a3487d64269a988cd1ebc4791d94547d3b20287f38256fd342c92553352ea2844d65aa2969a7403066503d400c972c2e851c1ffa73a8b032eb537a0d733f83aed5b83555479ddc55325dc95263bc597bbf63168943861326bdd6e937c92e3edbcbbdca8f0238e7c5ccd8239f98becff34669c867b80b89fd73b41b9b250b241a66623e395b2fc7f2de2b35f44389a47caa09ec98f22a86d7a32dac5f2630febaba7b65b8bd0ca8e47c63d563c957c99f12b678d7562fdfd2fee14c432e7c23364830da050d2c3e48a48a156a0f3eade780010e7e29063054d8e2653506ce18470eb190db479c86947f77638599377749205e62df76d0acc6dc1bfbd20bd8cb81a448f4549f8066f67d8389befc307725b4f0557c172e1aa1ad2935b058085a959541646418bd768ec7f8e39adb5e53e826bc8651c2dc857d8c3faa4d46d9d05a8feffffe12386c8");
        let resto = rom.len() - 100;
        let mut packed = vec![0x01];
        packed.extend_from_slice(&99u16.to_be_bytes());
        packed.extend_from_slice(&rom[..100]);
        packed.push(0xC0 | (((resto - 1) >> 16) as u8 & 0x1F));
        packed.extend_from_slice(&(((resto - 1) & 0xFFFF) as u16).to_be_bytes());
        packed.extend_from_slice(&(((comp_resto.len() - 1) & 0xFFFF) as u16).to_be_bytes());
        packed.push(0x5A);
        packed.extend_from_slice(&comp_resto);
        packed.push(0x00);
        let streams = streams_info_teste(
            0,
            packed.len(),
            &[(&[0x21], Some(&[12]))],
            rom.len() as u64,
            Some(crc32(&rom)),
            None,
            None,
        );
        let files = files_info_teste(&[("jogo.gba", true)]);
        let archive = montar_7z_teste(&packed, &streams, &files);
        let (_, bytes) = extract_7z_pure(&archive).unwrap();
        assert_eq!(bytes, rom);
    }

    #[test]
    fn sete_z_cabecalho_codificado_e_delta() {
        let rom = dados_teste();
        // Header encoded (bloco Copy) + ROM em LZMA2 comum.
        let comp = unhex("e0392302165d0021984a06abcf8d3330450f0ad6cc17bc8703a482bc1f3c0d393c74e8315ff429653aa47ca3159989013fc62e814501e14fea45b69875f2c5b7e1af948777429f32e397044fb2409d8f9b3f16c578ec8301ca95ccd5388d9eebe923a707daed5f4ce495a676735ffc9aa5f506aad72d35a29b8c322053f63451b0acf2f34fb2b465460063ddae0801d86ce6390c9eb39667981c98c6c04853d31c956e19184b907ac732fc5ece0fcd67e51591fa4c2825e661bcf267101dfc6ef44bdfdb5ba601bf0228b1bbc8285149ec3f63e8baf8a160f921906898d283cbf4ccd7eb792e7078b62d1f11e51f8fc4964a505cd017bfdee10d626f43e386e82b9b5bb3fde3fcb1f890d273ba02b9e65971d34ab1e00fa613c42dc9564539cef192f9b62cbdd61ff004e17f5cc8d827cb922fd3e05581c8c309276572a927b4b6e15cf7790f14a2e4417a4c14a18c460b38c87023ebc1491a92f318f2fe65f4fd6ed89bd78c0429331dab89be23b2f9a327f34f5b633be0f2e9404b22bdc3c8f9684bf81565fd0c5d4b6e605960b13ccfee42fb7ca1ad467027f80190eeaca85579a663dae99b8aa32ab3bd63c4b2196c5fd1b9b4fb9c5c4a8fe201ff2081bb49fdceabfb962432403e2eca8e46230cdd5201102b85223df2809c5acad9843e2ceb463b61fe39fb66ec53e3712de06ce579342467331da38cb34c5704992964bda1853af4bc374987f8356bc565abdb6369499296221dfb251019fda000");
        let streams = streams_info_teste(
            0,
            comp.len(),
            &[(&[0x21], Some(&[12]))],
            rom.len() as u64,
            None,
            Some((&[rom.len() as u64], &[crc32(&rom)])),
            None,
        );
        let files = files_info_teste(&[("jogo.gba", true)]);
        let mut plain_header = vec![0x01, 0x04];
        plain_header.extend_from_slice(&streams);
        plain_header.extend_from_slice(&files);
        plain_header.push(0x00);
        let encoded_streams = streams_info_teste(
            comp.len() as u64,
            plain_header.len(),
            &[(&[0x00], None)],
            plain_header.len() as u64,
            Some(crc32(&plain_header)),
            None,
            None,
        );
        let mut next_header = vec![0x17];
        next_header.extend_from_slice(&encoded_streams);
        let mut archive = assinatura_teste(comp.len() + plain_header.len(), &next_header);
        archive.extend_from_slice(&comp);
        archive.extend_from_slice(&plain_header);
        archive.extend_from_slice(&next_header);
        let (_, bytes) = extract_7z_pure(&archive).unwrap();
        assert_eq!(bytes, rom);

        // Cadeia Delta + LZMA2 (ligação saída do LZMA2 -> entrada
        // do Delta): vetor offline do delta=4 comprimido.
        let comp = unhex("e0392300885d0021984a06a946881bf5b505b2936a80673cc2adca856513a2d6ac8231a033bc04bf5de6d134216e555844c6dd70cde070e60db20be86521880934619c4d6a4cba2a4f6c100202ed9e276b8efbe10bc208436924bc919be8a2c9ba5a1b4a2139daa6c1789e4bcd66a94c912834d28e7a2a2ff4d9132bd566d0b6e87ce17ae651e80f13387b8a40bc0000");
        let streams = streams_info_teste(
            0,
            comp.len(),
            &[(&[0x03], Some(&[3])), (&[0x21], Some(&[12]))],
            rom.len() as u64,
            None,
            Some((&[rom.len() as u64], &[crc32(&rom)])),
            Some((0, 1)),
        );
        let files = files_info_teste(&[("jogo.gba", true)]);
        let archive = montar_7z_teste(&comp, &streams, &files);
        let (_, bytes) = extract_7z_pure(&archive).unwrap();
        assert_eq!(bytes, rom);

        // Delta sozinho.
        let mut packed = rom.clone();
        for i in (4..packed.len()).rev() {
            packed[i] = packed[i].wrapping_sub(rom[i - 4]);
        }
        let streams = streams_info_teste(
            0,
            packed.len(),
            &[(&[0x03], Some(&[3]))],
            rom.len() as u64,
            Some(crc32(&rom)),
            None,
            None,
        );
        let archive = montar_7z_teste(&packed, &streams, &files);
        let (_, bytes) = extract_7z_pure(&archive).unwrap();
        assert_eq!(bytes, rom);
    }

    #[test]
    fn sete_z_nao_suportado_e_corrompido() {
        let rom = dados_teste();
        // BCJ: erro de não suportado (único caso com fallback).
        let packed = vec![0u8; 64];
        let streams = streams_info_teste(
            0,
            packed.len(),
            &[(&[0x03, 0x03, 0x01, 0x03], None)],
            rom.len() as u64,
            None,
            Some((&[rom.len() as u64], &[crc32(&rom)])),
            None,
        );
        let files = files_info_teste(&[("jogo.gba", true)]);
        let archive = montar_7z_teste(&packed, &streams, &files);
        match extract_7z_pure(&archive) {
            Err(SzError::Unsupported(msg)) => assert!(msg.contains("BCJ"), "{msg}"),
            _ => panic!("BCJ tinha que ser não suportado"),
        }
        let err = extract_7z(&archive, Path::new("/tmp/nao-existe-capixaba.7z"))
            .unwrap_err();
        assert!(err.contains("não suportado"), "{err}");

        // Arquivo válido truncado/adulterado: Err, nunca panic.
        let comp = unhex("e0392302165d0021984a06abcf8d3330450f0ad6cc17bc8703a482bc1f3c0d393c74e8315ff429653aa47ca3159989013fc62e814501e14fea45b69875f2c5b7e1af948777429f32e397044fb2409d8f9b3f16c578ec8301ca95ccd5388d9eebe923a707daed5f4ce495a676735ffc9aa5f506aad72d35a29b8c322053f63451b0acf2f34fb2b465460063ddae0801d86ce6390c9eb39667981c98c6c04853d31c956e19184b907ac732fc5ece0fcd67e51591fa4c2825e661bcf267101dfc6ef44bdfdb5ba601bf0228b1bbc8285149ec3f63e8baf8a160f921906898d283cbf4ccd7eb792e7078b62d1f11e51f8fc4964a505cd017bfdee10d626f43e386e82b9b5bb3fde3fcb1f890d273ba02b9e65971d34ab1e00fa613c42dc9564539cef192f9b62cbdd61ff004e17f5cc8d827cb922fd3e05581c8c309276572a927b4b6e15cf7790f14a2e4417a4c14a18c460b38c87023ebc1491a92f318f2fe65f4fd6ed89bd78c0429331dab89be23b2f9a327f34f5b633be0f2e9404b22bdc3c8f9684bf81565fd0c5d4b6e605960b13ccfee42fb7ca1ad467027f80190eeaca85579a663dae99b8aa32ab3bd63c4b2196c5fd1b9b4fb9c5c4a8fe201ff2081bb49fdceabfb962432403e2eca8e46230cdd5201102b85223df2809c5acad9843e2ceb463b61fe39fb66ec53e3712de06ce579342467331da38cb34c5704992964bda1853af4bc374987f8356bc565abdb6369499296221dfb251019fda000");
        let streams = streams_info_teste(
            0,
            comp.len(),
            &[(&[0x21], Some(&[12]))],
            rom.len() as u64,
            None,
            Some((&[rom.len() as u64], &[crc32(&rom)])),
            None,
        );
        let archive = montar_7z_teste(&comp, &streams, &files);
        assert!(extract_7z_pure(&archive).is_ok());
        for cut in [0, 10, 31, 32, 40, archive.len() / 2, archive.len() - 1] {
            assert!(
                extract_7z_pure(&archive[..cut]).is_err(),
                "truncado em {cut} tinha que falhar"
            );
        }
        let mut adulterado = archive.clone();
        adulterado[40] ^= 0xFF; // dentro do fluxo LZMA2
        assert!(extract_7z_pure(&adulterado).is_err());
        let mut adulterado = archive.clone();
        let last = adulterado.len() - 1;
        adulterado[last] ^= 0xFF; // cabeçalho: CRC não confere
        assert!(extract_7z_pure(&adulterado).is_err());
        // Lixo qualquer e ROM grande demais declarada.
        assert!(extract_7z_pure(b"isto nao e um 7z de verdade......").is_err());
        assert!(extract_7z_pure(&[]).is_err());
    }

    #[test]
    fn zip_sem_rom_e_7z_invalido() {
        let zip = make_zip(&[("a.txt", 0, b"x", b"x")]);
        assert!(extract_zip(&zip).unwrap_err().contains("nenhuma ROM"));
        // .7z inválido é erro claro do decoder puro, sem fallback.
        let err = extract_7z(b"lixo", Path::new("/tmp/nao-existe-capixaba.7z"))
            .unwrap_err();
        assert!(err.contains("7z"), "{err}");
    }

    /// Validação manual com um .7z real (não redistribuir a ROM):
    /// `CAPIXABA_TEST_7Z=/caminho/jogo.gba.7z cargo test -- --ignored`
    #[test]
    #[ignore = "requer CAPIXABA_TEST_7Z apontando pra um .7z real"]
    fn sete_z_real_do_ambiente() {
        let path = std::env::var("CAPIXABA_TEST_7Z")
            .expect("defina CAPIXABA_TEST_7Z com o caminho do .7z real");
        let data = std::fs::read(&path).unwrap();
        let started = std::time::Instant::now();
        let (name, bytes) = extract_7z_pure(&data).unwrap();
        eprintln!(
            "{name}: {} bytes em {:?} (CRC do container conferido)",
            bytes.len(),
            started.elapsed()
        );
        assert!(is_rom_name(&name));
        assert!(!bytes.is_empty() && bytes.len() <= MAX_ROM_BYTES);
    }

}
