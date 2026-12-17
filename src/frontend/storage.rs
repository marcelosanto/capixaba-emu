use super::*;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};

pub(super) fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(name);
    let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Resultado da tentativa de importar o save do RetroArch (.srm).
enum SrmImport {
    /// Sem .srm ao lado da ROM (ou importação não se aplica).
    None,
    /// Importado e conferido; bytes já gravados no .sav.
    Imported(Vec<u8>),
    /// Havia .srm, mas ele não foi importado (avisar o jogador).
    Refused(&'static str),
}

/// Importa o `.srm` do RetroArch como `.sav`, com proteção total:
/// - só roda se o `.sav` (e o `.sav.bak`) estiver ausente — nunca
///   sobrescreve save existente;
/// - o `.srm` original nunca é alterado nem apagado (conferido no fim);
/// - o tamanho precisa ser compatível com o tipo de save do cartucho
///   (aceita também o rodapé RTC de 48 bytes do mGBA/VBA, descartado,
///   e arquivo maior preenchido até um tamanho fixo — ex.: 128 KiB do
///   RetroArch num chip menor — somente se tudo além do tamanho do
///   chip for preenchimento uniforme 0xFF ou 0x00; dado real além do
///   esperado continua recusando);
/// - a cópia é atômica e sem sobrescrita: grava num temporário ao
///   lado, sincroniza e cria o `.sav` por hard link (falha se ele
///   surgir no meio do caminho), deixando ainda um `.sav.bak`;
/// - depois de copiar, relê o `.sav` e o `.srm` e confere byte a byte;
///   se algo divergir, desfaz a importação e avisa.
fn import_srm(rom: &Path, sav_path: &Path, sys: &dyn System) -> SrmImport {
    if sys.save_ram().is_empty() || sav_path.exists() {
        return SrmImport::None;
    }
    if sav_path.with_extension("sav.bak").exists() {
        return SrmImport::None; // há backup pra recuperar; não atropelar
    }
    // RetroArch: jogo.gba -> jogo.srm; jogo.gba.7z -> jogo.gba.srm.
    let mut candidates = vec![rom.with_extension("srm")];
    let mut full = rom.as_os_str().to_owned();
    full.push(".srm");
    let full = PathBuf::from(full);
    if full != candidates[0] {
        candidates.push(full);
    }
    let Some(srm_path) = candidates.into_iter().find(|p| p.is_file()) else {
        return SrmImport::None;
    };
    let original = match fs::read(&srm_path) {
        Ok(bytes) => bytes,
        Err(_) => return SrmImport::Refused("Não foi possível ler o save .srm"),
    };
    // Tamanho compatível com o cartucho: exato, com rodapé RTC de
    // 48 bytes, ou maior preenchido até tamanho fixo (128 KiB do
    // RetroArch, 139264 do contêiner VBA-M) com excedente uniforme.
    let expected = sys.save_ram().len();
    let data: &[u8] = if sys.accepts_save_size(original.len()) {
        &original
    } else if original.len() > expected
        && sys.accepts_save_size(expected)
        && original[expected..]
            .iter()
            .all(|&b| b == original[expected])
        && matches!(original[expected], 0x00 | 0xFF)
    {
        &original[..expected]
    } else if original.len() > 48 && sys.accepts_save_size(original.len() - 48) {
        &original[..original.len() - 48]
    } else {
        return SrmImport::Refused("Save .srm incompatível — não importado");
    };
    // Cópia atômica sem sobrescrita via temporário + hard link.
    let mut tmp_name = sav_path.as_os_str().to_owned();
    tmp_name.push(format!(".import.{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp_name);
    let bak_path = sav_path.with_extension("sav.bak");
    let copied = (|| -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        fs::hard_link(&tmp, sav_path)?; // falha se o .sav já existir
        let _ = fs::hard_link(&tmp, &bak_path); // backup, se ainda não houver
        fs::remove_file(&tmp)?;
        if let Some(dir) = sav_path.parent() {
            if let Ok(dir) = fs::File::open(dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    })();
    if copied.is_err() {
        let _ = fs::remove_file(&tmp);
        return SrmImport::Refused("Não foi possível importar o save .srm");
    }
    // Conferência: .sav idêntico ao esperado e .srm intacto.
    let sav_ok = fs::read(sav_path).map(|b| b == data).unwrap_or(false);
    let srm_ok = fs::read(&srm_path).map(|b| b == original).unwrap_or(false);
    if !sav_ok || !srm_ok {
        let _ = fs::remove_file(sav_path);
        let _ = fs::remove_file(&bak_path);
        return SrmImport::Refused("Save .srm não conferiu — não importado");
    }
    SrmImport::Imported(data.to_vec())
}

// Snapshot do arquivo lido pela sessão, inclusive se estiver danificado.
// Recusa substituir uma versão alterada por outro processo.
pub(super) struct Battery {
    path: PathBuf,
    disk: Option<Vec<u8>>,
    baseline: Vec<u8>,
    blocked: bool,
}

impl Battery {
    pub(super) fn open(rom: &Path, sys: &mut dyn System) -> io::Result<(Self, &'static str)> {
        let path = rom.with_extension("sav");
        let mut disk = read_optional(&path)?;
        let mut notice = "";
        let mut blocked = false;
        // Task 72 (parcial): sem .sav, importa o .srm do RetroArch
        // com proteção (nunca sobrescreve, nunca toca no original).
        if disk.is_none() {
            match import_srm(rom, &path, sys) {
                SrmImport::Imported(bytes) => {
                    sys.load_save_ram(&bytes);
                    disk = Some(bytes);
                    notice = "Save do RetroArch importado";
                }
                SrmImport::Refused(why) => notice = why,
                SrmImport::None => {}
            }
        }
        if let Some(bytes) = disk
            .as_ref()
            .filter(|bytes| sys.accepts_save_size(bytes.len()))
        {
            sys.load_save_ram(bytes);
        } else if !sys.save_ram().is_empty() {
            let backup = read_optional(&path.with_extension("sav.bak"))?;
            if let Some(bytes) = backup.filter(|bytes| sys.accepts_save_size(bytes.len())) {
                sys.load_save_ram(&bytes);
                notice = "Backup carregado";
            } else if disk.is_some() {
                blocked = true;
                notice = "Save inválido — gravação bloqueada";
            }
        }
        let baseline = sys.save_ram().to_vec();
        let mut result = Self {
            path,
            disk,
            baseline,
            blocked,
        };
        if notice == "Backup carregado" && !blocked {
            result.commit(sys, sys.save_ram())?;
        }
        Ok((result, notice))
    }

    fn commit(&mut self, sys: &dyn System, bytes: &[u8]) -> io::Result<()> {
        let old_ok = self.disk.as_ref().map(|old| sys.accepts_save_size(old.len()));
        self.commit_checked(bytes, old_ok)
    }

    fn commit_checked(&mut self, bytes: &[u8], old_ok: Option<bool>) -> io::Result<()> {
        if self.blocked || read_optional(&self.path)? != self.disk {
            return Err(io::Error::other(
                "save protegido ou alterado fora da sessão",
            ));
        }
        if let Some(old) = &self.disk {
            let ext = if old_ok.unwrap_or(false) {
                "sav.bak"
            } else {
                "sav.invalid"
            };
            write_atomic(&self.path.with_extension(ext), old)?;
        } else if !self.path.with_extension("sav.bak").try_exists()? {
            // Também há uma cópia recuperável após a primeira gravação.
            write_atomic(&self.path.with_extension("sav.bak"), bytes)?;
        }
        write_atomic(&self.path, bytes)?;
        self.disk = Some(bytes.to_vec());
        self.baseline = bytes.to_vec();
        Ok(())
    }

    pub(super) fn disk_len(&self) -> Option<usize> {
        self.disk.as_ref().map(|d| d.len())
    }

    pub(super) fn has_current_save(&self) -> bool {
        self.disk.is_some() && !self.blocked
    }

    pub(super) fn flush(&mut self, sys: &dyn System) -> io::Result<()> {
        let data = sys.save_ram().to_vec();
        let old_ok = self.disk.as_ref().map(|old| sys.accepts_save_size(old.len()));
        self.flush_bytes(&data, old_ok)
    }

    /// Grava um snapshot já copiado (save periódico em thread, sem
    /// travar o loop no sync_all do cartão SD). Mesma atomicidade e
    /// backup do caminho síncrono.
    pub(super) fn flush_bytes(&mut self, data: &[u8], old_ok: Option<bool>) -> io::Result<()> {
        if data.is_empty() || data == self.baseline {
            return Ok(());
        }
        self.commit_checked(data, old_ok)
    }

    pub(super) fn restore(&mut self, sys: &dyn System) -> io::Result<Vec<u8>> {
        let backup = fs::read(self.path.with_extension("sav.bak"))?;
        if !sys.accepts_save_size(backup.len()) || backup.is_empty() {
            return Err(io::Error::other("backup incompatível"));
        }
        self.commit(sys, &backup)?;
        Ok(backup)
    }
}
