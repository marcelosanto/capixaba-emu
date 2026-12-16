//! Abrir ROM dentro de .zip/.7z (0.15.0).
//!
//! A ROM é extraída para uma pasta temporária e apagada ao sair.
//! Saves, estados, cheats e backup continuam ao lado do arquivo
//! compactado, com o nome dele: `jogo.gba.zip` -> `jogo.gba.sav`,
//! `jogo.gba.state1`, `jogo.gba.cheats` (troca só a extensão final).
//!
//! ZIP é lido por código próprio (stored + deflate, sem crate).
//! 7z usa o comando `7z` do sistema, com erro claro se não existir.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

const MAX_ROM_BYTES: usize = 64 * 1024 * 1024;

/// ROM carregada; se veio de arquivo compactado, guarda a pasta
/// temporária e a apaga no Drop.
pub struct LoadedRom {
    pub bytes: Vec<u8>,
    temp_dir: Option<PathBuf>,
}

impl Drop for LoadedRom {
    fn drop(&mut self) {
        if let Some(dir) = &self.temp_dir {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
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
    let Some(ext) = archive_ext(path) else {
        let bytes = std::fs::read(path)
            .map_err(|e| format!("não consegui ler {}: {e}", path.display()))?;
        return Ok(LoadedRom { bytes, temp_dir: None });
    };
    let data = std::fs::read(path)
        .map_err(|e| format!("não consegui ler {}: {e}", path.display()))?;
    let (name, bytes) = if ext == "zip" {
        extract_zip(&data)?
    } else {
        extract_7z(path)?
    };
    if bytes.len() > MAX_ROM_BYTES {
        return Err(format!("ROM dentro do arquivo é grande demais ({} bytes)", bytes.len()));
    }
    // Extrai pra temp (RAM no R36S) e limpa ao sair.
    static ID: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "capixaba-emu-{}-{}",
        std::process::id(),
        ID.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).map_err(|e| format!("pasta temporária: {e}"))?;
    let base = Path::new(&name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "jogo.gba".into());
    let tmp_file = dir.join(base);
    if let Err(e) = std::fs::write(&tmp_file, &bytes) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("extrair ROM: {e}"));
    }
    Ok(LoadedRom { bytes, temp_dir: Some(dir) })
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

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (0u32.wrapping_sub(crc & 1)));
        }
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

// ---------- 7z via comando do sistema ----------

fn extract_7z(path: &Path) -> Result<(String, Vec<u8>), String> {
    let list = std::process::Command::new("7z")
        .args(["l", "-slt", "--"])
        .arg(path)
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "comando 7z não encontrado: instale o p7zip/7zip para abrir .7z".to_string()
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
    fn load_zip_temp_e_nome_do_save() {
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
        assert_eq!(loaded.bytes, rom);
        let temp = loaded.temp_dir.clone().unwrap();
        assert!(temp.join("Jogo.gba").exists());
        drop(loaded);
        assert!(!temp.exists(), "temp apagada ao sair");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn zip_sem_rom_e_7z_sem_comando() {
        let zip = make_zip(&[("a.txt", 0, b"x", b"x")]);
        assert!(extract_zip(&zip).unwrap_err().contains("nenhuma ROM"));
        // Sem 7z no PATH o erro é claro (se houver 7z, ele falha no arquivo).
        let err = extract_7z(Path::new("/tmp/nao-existe-capixaba.7z")).unwrap_err();
        assert!(err.contains("7z"), "{err}");
    }
}
