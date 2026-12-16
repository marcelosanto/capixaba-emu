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
        let disk = read_optional(&path)?;
        let mut notice = "";
        let mut blocked = false;
        if let Some(bytes) = disk
            .as_ref()
            .filter(|bytes| sys.accepts_save_size(bytes.len()))
        {
            sys.load_save_ram(bytes);
        } else if !sys.save_ram().is_empty() {
            let backup = read_optional(&path.with_extension("sav.bak"))?;
            if let Some(bytes) = backup.filter(|bytes| sys.accepts_save_size(bytes.len())) {
                sys.load_save_ram(&bytes);
                notice = "BACKUP CARREGADO";
            } else if disk.is_some() {
                blocked = true;
                notice = "SAVE INVALIDO - GRAVACAO BLOQUEADA";
            }
        }
        let baseline = sys.save_ram().to_vec();
        let mut result = Self {
            path,
            disk,
            baseline,
            blocked,
        };
        if !notice.is_empty() && !blocked {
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
