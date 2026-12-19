use super::*;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};

/// Rename que substitui o destino. No Unix é o rename comum; no
/// Windows `fs::rename` falha se o destino existe, então usa
/// MoveFileExW com REPLACE_EXISTING (atômico no mesmo volume).
pub(super) fn rename_replace(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        extern "system" {
            fn MoveFileExW(existing: *const u16, new_name: *const u16, flags: u32) -> i32;
        }
        let wide = |p: &Path| -> Vec<u16> {
            p.as_os_str().encode_wide().chain(std::iter::once(0)).collect()
        };
        // MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH
        let ok = unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), 0x1 | 0x8) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        fs::rename(from, to)
    }
}

pub(super) fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(name);
    // Temporário velho do mesmo pid (queda de energia/sessão
    // anterior) não pode bloquear a gravação pra sempre.
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&tmp) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            fs::remove_file(&tmp)?;
            OpenOptions::new().write(true).create_new(true).open(&tmp)?
        }
        Err(e) => return Err(e),
    };
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        rename_replace(&tmp, path)?;
        // Sincroniza o diretório pra rename sobreviver a queda de
        // energia (exFAT do R36S); onde não der, é best-effort.
        if let Some(dir) = path.parent() {
            if let Ok(dir) = fs::File::open(dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Publica `tmp` como `dst` sem nunca sobrescrever um arquivo que já
/// exista (ou que surja no meio do caminho). Caminho normal: hard
/// link, que falha com AlreadyExists se `dst` existir. Em sistemas de
/// arquivos sem hard link — exFAT do cartão do R36S/Arch-R é o caso
/// real — cai para: reservar `dst` com create_new (falha se já
/// existir) e renomear o temporário por cima da reserva vazia, que é
/// nossa. O rename é atômico no mesmo diretório e o conteúdo já foi
/// sincronizado no temporário. Retorna true se `tmp` foi consumido
/// (fallback) e false se ele continua existindo (hard link).
fn publish_no_overwrite(
    tmp: &Path,
    dst: &Path,
    link: &dyn Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<bool> {
    match link(tmp, dst) {
        Ok(()) => Ok(false),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
        Err(_) => {
            // Sem hard link (exFAT/FAT): reserva exclusiva + rename.
            drop(OpenOptions::new().write(true).create_new(true).open(dst)?);
            match rename_replace(tmp, dst) {
                Ok(()) => Ok(true),
                Err(e) => {
                    let _ = fs::remove_file(dst); // desfaz a reserva vazia
                    Err(e)
                }
            }
        }
    }
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Resultado da tentativa de importar o save do RetroArch (.srm).
pub(super) enum SrmImport {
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
///   lado, sincroniza e publica o `.sav` por hard link (falha se ele
///   surgir no meio do caminho); sem hard link — exFAT do cartão do
///   R36S — reserva o nome com create_new e renomeia o temporário
///   por cima da reserva, deixando ainda um `.sav.bak`;
/// - depois de copiar, relê o `.sav` e o `.srm` e confere byte a byte;
///   se algo divergir, desfaz a importação e avisa.
fn import_srm(rom: &Path, sav_path: &Path, sys: &dyn System) -> SrmImport {
    import_srm_with(rom, sav_path, sys, &|a, b| fs::hard_link(a, b))
}

/// Igual a `import_srm`, com a criação de hard link injetável para
/// testar o fallback de filesystem sem hard link (exFAT).
pub(super) fn import_srm_with(
    rom: &Path,
    sav_path: &Path,
    sys: &dyn System,
    link: &dyn Fn(&Path, &Path) -> io::Result<()>,
) -> SrmImport {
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
    // Cópia atômica sem sobrescrita via temporário + publicação
    // exclusiva (hard link, ou reserva + rename em exFAT). O backup
    // é publicado antes: o .sav é o ponto de confirmação.
    let mut tmp_name = sav_path.as_os_str().to_owned();
    tmp_name.push(format!(".import.{}.tmp", std::process::id()));
    let tmp = PathBuf::from(tmp_name);
    let bak_path = sav_path.with_extension("sav.bak");
    let mut bak_created = false;
    let copied = (|| -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        // Backup primeiro, sem sobrescrever um .sav.bak existente.
        // Se o temporário for consumido pelo fallback, ele é
        // recriado a partir dos dados em memória para o .sav.
        match publish_no_overwrite(&tmp, &bak_path, link) {
            Ok(consumed) => {
                bak_created = true;
                if consumed {
                    let mut file =
                        OpenOptions::new().write(true).create_new(true).open(&tmp)?;
                    file.write_all(data)?;
                    file.sync_all()?;
                    drop(file);
                }
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => {} // backup é proteção extra; o .sav decide
        }
        let consumed = publish_no_overwrite(&tmp, sav_path, link)?;
        if !consumed {
            fs::remove_file(&tmp)?;
        }
        if let Some(dir) = sav_path.parent() {
            if let Ok(dir) = fs::File::open(dir) {
                let _ = dir.sync_all();
            }
        }
        Ok(())
    })();
    if copied.is_err() {
        let _ = fs::remove_file(&tmp);
        if bak_created && !sav_path.exists() {
            let _ = fs::remove_file(&bak_path); // não deixar importação pela metade
        }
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

/// Bytes aproveitáveis de um save em disco: tamanho exato do chip ou
/// arquivo maior preenchido até tamanho fixo (gpSP/VBA Next/RetroArch
/// preenchem EEPROM até 128 KiB) com excedente uniforme 0xFF/0x00 —
/// vale o prefixo, como na importação .srm. Sem isso um .sav de
/// 131072 de um EEPROM de 8 KiB era recusado e a gravação bloqueada.
/// O arquivo original não é tocado aqui; ao gravar, ele é preservado
/// em .sav.invalid pelo commit (old_ok=false).
fn usable_save_bytes(sys: &dyn System, bytes: &[u8]) -> Option<Vec<u8>> {
    if sys.accepts_save_size(bytes.len()) {
        return Some(bytes.to_vec());
    }
    let expected = sys.save_ram().len();
    if bytes.len() > expected
        && expected > 0
        && sys.accepts_save_size(expected)
        && bytes[expected..].iter().all(|&b| b == bytes[expected])
        && matches!(bytes[expected], 0x00 | 0xFF)
    {
        return Some(bytes[..expected].to_vec());
    }
    None
}

/// Pasta reserva de saves: CAPIXABA_SAVE_DIR, senão
/// $HOME/.local/share/capixaba-emu/saves (no R36S o HOME é
/// gravável mesmo se /roms exFAT montar somente-leitura).
fn fallback_save_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("CAPIXABA_SAVE_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".local/share/capixaba-emu/saves");
    }
    PathBuf::from("capixaba-emu-saves")
}

fn dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".capixaba-probe-{}", std::process::id()));
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(f) => {
            drop(f);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Escolhe onde o .sav vive (0.19.6, save Zelda no R36S):
/// ao lado da ROM por padrão; se já existe save na reserva
/// (sessão anterior caiu pra lá) continua lá; se a pasta da
/// ROM não aceita escrita (exFAT somente-leitura/permissão),
/// usa a reserva em vez de falhar calado. Devolve (caminho,
/// usou_reserva). Nunca move nem apaga save existente.
pub(super) fn choose_save_path(rom: &Path, fallback_dir: &Path) -> (PathBuf, bool) {
    let primary = rom.with_extension("sav");
    if primary.exists() {
        return (primary, false);
    }
    let name = primary.file_name().map(|n| n.to_owned())
        .unwrap_or_else(|| "jogo.sav".into());
    let fallback = fallback_dir.join(name);
    if fallback.exists() {
        return (fallback, true);
    }
    let parent = primary.parent().map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."));
    if dir_writable(&parent) {
        (primary, false)
    } else if fs::create_dir_all(fallback_dir).is_ok() && dir_writable(fallback_dir) {
        (fallback, true)
    } else {
        (primary, false) // erro aparece no flush, com caminho
    }
}

impl Battery {
    pub(super) fn open(rom: &Path, sys: &mut dyn System) -> io::Result<(Self, &'static str)> {
        Self::open_with_fallback(rom, sys, &fallback_save_dir())
    }

    pub(super) fn open_with_fallback(
        rom: &Path,
        sys: &mut dyn System,
        fallback_dir: &Path,
    ) -> io::Result<(Self, &'static str)> {
        let (path, used_fallback) = choose_save_path(rom, fallback_dir);
        let mut disk = read_optional(&path)?;
        let mut notice = if used_fallback {
            "Pasta da ROM sem escrita — save na pasta reserva"
        } else {
            ""
        };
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
        if let Some(bytes) = disk.as_ref().and_then(|b| usable_save_bytes(sys, b)) {
            sys.load_save_ram(&bytes);
        } else if !sys.save_ram().is_empty() {
            let backup = read_optional(&path.with_extension("sav.bak"))?;
            if let Some(bytes) = backup.and_then(|b| usable_save_bytes(sys, &b)) {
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
            return Err(io::Error::other(format!(
                "save protegido ou alterado fora da sessão: {}",
                self.path.display()
            )));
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
        // Sem .sav ainda, cria o arquivo mesmo se o jogo ainda
        // não escreveu (periódico de ~10 s): sair pelo botão do
        // aparelho/queda de energia não deixa o jogo "sem save"
        // e o arquivo passa a existir ao lado da ROM. Com .sav
        // existente e sem mudança, não toca em nada.
        if data.is_empty() || (data == self.baseline && self.disk.is_some()) {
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
