//! Navegador de ROMs (task 68): lógica compartilhada entre
//! plataformas, com a fonte de arquivos atrás de um trait.
//! Linux/R36S/Windows usam `LocalSource` (pastas de verdade,
//! discos no Windows); o port Android (task 89) entra depois com
//! uma fonte SAF listando a pasta concedida, sem reescrever a tela.
//!
//! Recentes, favoritos, pastas configuráveis e última pasta ficam
//! em `capixaba-biblioteca.txt` ao lado do config global, no mesmo
//! formato texto `chave=valor` editável à mão do config (task 56).

use std::path::{Path, PathBuf};

/// Um item da lista: pasta ou ROM (`.gb/.gbc/.gba/.zip/.7z`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
}

impl Entry {
    /// Rótulo do sistema pela extensão (zip/7z não diz o sistema).
    pub fn system_label(&self) -> &'static str {
        if self.is_dir {
            return "Pasta";
        }
        match extension_lower(&self.path).as_str() {
            "gb" => "GB",
            "gbc" => "GBC",
            "gba" => "GBA",
            "zip" => "ZIP",
            "7z" => "7z",
            _ => "",
        }
    }
}

fn extension_lower(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
}

/// True se o nome parece ROM suportada (inclui compactada).
pub fn is_rom_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [".gb", ".gbc", ".gba", ".zip", ".7z"]
        .iter()
        .any(|ext| lower.ends_with(ext))
}

/// Minúsculas sem acento, pra busca e ordenação ignorarem os dois.
pub fn fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ã' | 'ä' | 'Á' | 'À' | 'Â' | 'Ã' | 'Ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'Í' | 'Ì' | 'Î' | 'Ï' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'ö' | 'Ó' | 'Ò' | 'Ô' | 'Õ' | 'Ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' | 'Ú' | 'Ù' | 'Û' | 'Ü' => 'u',
            'ç' | 'Ç' => 'c',
            'ñ' | 'Ñ' => 'n',
            other => other.to_ascii_lowercase(),
        })
        .collect()
}

/// Fonte de arquivos do navegador. A tela só conhece este trait;
/// cada plataforma entrega listagem e raízes do seu jeito.
pub trait RomSource {
    /// Pastas e ROMs de um diretório, pastas primeiro.
    fn list(&self, dir: &Path) -> std::io::Result<Vec<Entry>>;
    /// Raízes oferecidas na tela inicial (discos no Windows,
    /// `/roms`, home etc. no Linux/R36S).
    fn roots(&self) -> Vec<PathBuf>;
}

/// Fonte local: filesystem comum (Linux, R36S exFAT, Windows NTFS).
pub struct LocalSource;

impl RomSource for LocalSource {
    fn list(&self, dir: &Path) -> std::io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        for item in std::fs::read_dir(dir)? {
            let Ok(item) = item else { continue };
            let name = item.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue; // ocultos (.config, .Trash) só poluem
            }
            let is_dir = item.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir || is_rom_name(&name) {
                entries.push(Entry { path: item.path(), name, is_dir });
            }
        }
        sort_entries(&mut entries);
        Ok(entries)
    }

    fn roots(&self) -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        #[cfg(windows)]
        for letter in b'C'..=b'Z' {
            let drive = PathBuf::from(format!("{}:\\", letter as char));
            if drive.is_dir() {
                roots.push(drive);
            }
        }
        #[cfg(not(windows))]
        for candidate in ["/roms", "/storage/roms", "/storage"] {
            let path = PathBuf::from(candidate);
            if path.is_dir() {
                roots.push(path);
            }
        }
        if let Some(home) = home_dir() {
            roots.push(home);
        }
        if let Ok(cwd) = std::env::current_dir() {
            roots.push(cwd);
        }
        roots.dedup();
        roots
    }
}

pub fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE").map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME").map(PathBuf::from)
    }
}

fn sort_entries(entries: &mut [Entry]) {
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| fold(&a.name).cmp(&fold(&b.name)))
    });
}

/// Recentes/favoritos/pastas persistidos (`capixaba-biblioteca.txt`).
#[derive(Clone, Debug, Default)]
pub struct Library {
    pub recents: Vec<PathBuf>,
    pub favorites: Vec<PathBuf>,
    /// Pastas configuráveis (linha `pasta=` editável à mão; também
    /// ganham entrada quando o usuário favorita uma pasta).
    pub folders: Vec<PathBuf>,
    pub last_dir: Option<PathBuf>,
    path: PathBuf,
}

const MAX_RECENTS: usize = 30;

impl Library {
    pub fn load(path: PathBuf) -> Self {
        let mut library = Self { path, ..Self::default() };
        if let Ok(text) = std::fs::read_to_string(&library.path) {
            library.apply_text(&text);
        }
        library
    }

    pub fn apply_text(&mut self, text: &str) {
        for line in text.lines() {
            let line = line.trim();
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            if value.is_empty() {
                continue;
            }
            match key.trim() {
                "recente" => self.recents.push(PathBuf::from(value)),
                "favorito" => self.favorites.push(PathBuf::from(value)),
                "pasta" => self.folders.push(PathBuf::from(value)),
                "ultima_pasta" => self.last_dir = Some(PathBuf::from(value)),
                _ => {}
            }
        }
        self.recents.truncate(MAX_RECENTS);
    }

    pub fn to_text(&self) -> String {
        let mut out = String::from(
            "# Capixaba Emu — biblioteca do navegador de ROMs\n\
             # Edite à mão se quiser: pasta=<caminho> fixa uma pasta na tela inicial.\n",
        );
        for folder in &self.folders {
            out.push_str(&format!("pasta={}\n", folder.display()));
        }
        for favorite in &self.favorites {
            out.push_str(&format!("favorito={}\n", favorite.display()));
        }
        for recent in &self.recents {
            out.push_str(&format!("recente={}\n", recent.display()));
        }
        if let Some(dir) = &self.last_dir {
            out.push_str(&format!("ultima_pasta={}\n", dir.display()));
        }
        out
    }

    pub fn save(&self) -> std::io::Result<()> {
        if let Some(dir) = self.path.parent() {
            if !dir.as_os_str().is_empty() {
                std::fs::create_dir_all(dir)?;
            }
        }
        super::storage::write_atomic(&self.path, self.to_text().as_bytes())
    }

    /// Jogo aberto vai pro topo dos recentes (sem duplicar).
    pub fn touch_recent(&mut self, rom: &Path) {
        self.recents.retain(|p| p != rom);
        self.recents.insert(0, rom.to_path_buf());
        self.recents.truncate(MAX_RECENTS);
        if let Some(dir) = rom.parent() {
            self.last_dir = Some(dir.to_path_buf());
        }
    }

    pub fn is_favorite(&self, path: &Path) -> bool {
        self.favorites.iter().any(|p| p == path)
    }

    /// Alterna favorito; devolve o estado novo. Favoritar uma
    /// pasta também a fixa na tela inicial (`pasta=`).
    pub fn toggle_favorite(&mut self, path: &Path, is_dir: bool) -> bool {
        if self.is_favorite(path) {
            self.favorites.retain(|p| p != path);
            false
        } else {
            self.favorites.push(path.to_path_buf());
            if is_dir && !self.folders.iter().any(|p| p == path) {
                self.folders.push(path.to_path_buf());
            }
            true
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Pastas,
    Recentes,
    Favoritos,
}

impl Mode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pastas => "Pastas",
            Self::Recentes => "Recentes",
            Self::Favoritos => "Favoritos",
        }
    }
    pub fn cycle(self, dir: i32) -> Self {
        let all = [Self::Pastas, Self::Recentes, Self::Favoritos];
        let i = all.iter().position(|&m| m == self).unwrap_or(0) as i32;
        all[(i + dir).rem_euclid(3) as usize]
    }
}

/// Estado do navegador: lista atual, seleção, busca e biblioteca.
/// Não desenha nada — quem desenha é o frontend (Canvas).
pub struct Browser {
    source: Box<dyn RomSource>,
    pub library: Library,
    pub mode: Mode,
    /// None = tela inicial (pastas fixadas + raízes).
    pub dir: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub selected: usize,
    pub query: String,
    pub message: String,
}

impl Browser {
    pub fn new(library: Library, start_dir: Option<PathBuf>) -> Self {
        Self::with_source(Box::new(LocalSource), library, start_dir)
    }

    pub fn with_source(
        source: Box<dyn RomSource>,
        library: Library,
        start_dir: Option<PathBuf>,
    ) -> Self {
        let dir = start_dir
            .filter(|d| d.is_dir())
            .or_else(|| library.last_dir.clone().filter(|d| d.is_dir()))
            .or_else(|| default_start_dir(&library));
        let mut browser = Self {
            source,
            library,
            mode: Mode::Pastas,
            dir,
            entries: Vec::new(),
            selected: 0,
            query: String::new(),
            message: String::new(),
        };
        browser.refresh();
        browser
    }

    /// Recarrega a lista do modo/pasta/busca atuais.
    pub fn refresh(&mut self) {
        self.entries = match self.mode {
            Mode::Pastas => match &self.dir {
                None => {
                    let mut roots: Vec<Entry> = self
                        .library
                        .folders
                        .iter()
                        .chain(self.source.roots().iter())
                        .filter(|p| p.is_dir())
                        .map(|p| Entry {
                            name: p.display().to_string(),
                            path: p.clone(),
                            is_dir: true,
                        })
                        .collect();
                    roots.dedup_by(|a, b| a.path == b.path);
                    roots
                }
                Some(dir) => {
                    if self.query.trim().is_empty() {
                        self.source.list(dir).unwrap_or_default()
                    } else {
                        self.search_recursive(dir)
                    }
                }
            },
            Mode::Recentes => entries_from_paths(&self.library.recents),
            Mode::Favoritos => entries_from_paths(&self.library.favorites),
        };
        if !self.query.trim().is_empty() && self.mode != Mode::Pastas {
            let needle = fold(self.query.trim());
            self.entries.retain(|e| fold(&e.name).contains(&needle));
        }
        if self.selected >= self.entries.len() {
            self.selected = self.entries.len().saturating_sub(1);
        }
    }

    /// Busca recursiva a partir da pasta atual (teto de itens e
    /// profundidade pra não varrer o cartão inteiro no R36S).
    fn search_recursive(&self, dir: &Path) -> Vec<Entry> {
        let needle = fold(self.query.trim());
        let mut found = Vec::new();
        let mut stack = vec![(dir.to_path_buf(), 0usize)];
        while let Some((current, depth)) = stack.pop() {
            if found.len() >= 2000 {
                break;
            }
            let Ok(entries) = self.source.list(&current) else { continue };
            for entry in entries {
                if entry.is_dir {
                    if depth < 6 {
                        stack.push((entry.path, depth + 1));
                    }
                } else if fold(&entry.name).contains(&needle) {
                    found.push(entry);
                }
            }
        }
        sort_entries(&mut found);
        found
    }

    pub fn move_selection(&mut self, delta: i32) {
        if self.entries.is_empty() {
            self.selected = 0;
            return;
        }
        let last = self.entries.len() as i32 - 1;
        self.selected = (self.selected as i32 + delta).clamp(0, last) as usize;
    }

    pub fn selected_entry(&self) -> Option<&Entry> {
        self.entries.get(self.selected)
    }

    /// A/Enter: pasta entra; ROM devolve o caminho escolhido.
    pub fn activate(&mut self) -> Option<PathBuf> {
        let entry = self.selected_entry()?.clone();
        if entry.is_dir {
            self.dir = Some(entry.path);
            self.mode = Mode::Pastas;
            self.query.clear();
            self.selected = 0;
            self.refresh();
            None
        } else {
            Some(entry.path)
        }
    }

    /// B/Esc: limpa a busca, sobe um nível ou volta pra tela
    /// inicial. False = já está no topo (sair do navegador).
    pub fn back(&mut self) -> bool {
        if !self.query.is_empty() {
            self.query.clear();
            self.selected = 0;
            self.refresh();
            return true;
        }
        if self.mode != Mode::Pastas {
            self.mode = Mode::Pastas;
            self.selected = 0;
            self.refresh();
            return true;
        }
        match &self.dir {
            Some(dir) => {
                self.dir = dir.parent().map(Path::to_path_buf);
                self.selected = 0;
                self.refresh();
                true
            }
            None => false,
        }
    }

    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.selected = 0;
        self.refresh();
    }

    pub fn type_query(&mut self, ch: char) {
        if self.query.chars().count() < 40 {
            self.query.push(ch);
            self.selected = 0;
            self.refresh();
        }
    }

    pub fn erase_query(&mut self) {
        self.query.pop();
        self.selected = 0;
        self.refresh();
    }

    /// X/F2: favorita/desfavorita o item selecionado e persiste.
    pub fn toggle_favorite_selected(&mut self) {
        let Some(entry) = self.selected_entry().cloned() else { return };
        let on = self.library.toggle_favorite(&entry.path, entry.is_dir);
        self.message = if on {
            format!("Favoritado: {}", entry.name)
        } else {
            format!("Removido dos favoritos: {}", entry.name)
        };
        if let Err(e) = self.library.save() {
            eprintln!("Biblioteca: {e}");
        }
        if self.mode == Mode::Favoritos {
            self.refresh();
        }
    }

    /// Linha de contexto acima da lista (pasta atual ou modo).
    pub fn context_label(&self) -> String {
        match self.mode {
            Mode::Pastas => match &self.dir {
                Some(dir) => dir.display().to_string(),
                None => "Pastas fixadas e discos".into(),
            },
            Mode::Recentes => "Jogos abertos recentemente".into(),
            Mode::Favoritos => "Jogos e pastas favoritos".into(),
        }
    }
}

fn entries_from_paths(paths: &[PathBuf]) -> Vec<Entry> {
    paths
        .iter()
        .filter(|p| p.exists())
        .map(|p| Entry {
            name: p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string()),
            is_dir: p.is_dir(),
            path: p.clone(),
        })
        .collect()
}

/// Primeira pasta sensata pra abrir: fixada, `/roms/gba`, `~/roms`,
/// pasta atual, home — a primeira que existir.
pub fn default_start_dir(library: &Library) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = library.folders.clone();
    candidates.push(PathBuf::from("/roms/gba"));
    candidates.push(PathBuf::from("/roms"));
    if let Some(home) = home_dir() {
        candidates.push(home.join("roms"));
        candidates.push(home.join("ROMs"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd);
    }
    if let Some(home) = home_dir() {
        candidates.push(home);
    }
    candidates.into_iter().find(|p| p.is_dir())
}

// ---------- Capas locais ----------

/// Capa ao lado da ROM: mesmo nome com `.bmp`/`.ppm`/`.png`
/// (decodifica sem crate; PNG veio com as skins, task 92).
/// Também aceita `cover.bmp/.ppm/.png`.
pub fn cover_path(rom: &Path) -> Option<PathBuf> {
    let mut candidates = vec![
        rom.with_extension("bmp"),
        rom.with_extension("ppm"),
        rom.with_extension("png"),
        rom.with_extension("jpg"),
        rom.with_extension("jpeg"),
    ];
    if let Some(dir) = rom.parent() {
        candidates.push(dir.join("cover.bmp"));
        candidates.push(dir.join("cover.ppm"));
        candidates.push(dir.join("cover.png"));
        candidates.push(dir.join("cover.jpg"));
        candidates.push(dir.join("cover.jpeg"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Decodifica capa BMP (24/32 bpp), PPM (P6) ou PNG.
/// Devolve (largura, altura, pixels RGB888). Teto de tamanho pra
/// capa gigante não travar o navegador do R36S.
/// Capa decodificada: (largura, altura, pixels RGB888).
pub type Cover = (usize, usize, Vec<u32>);

pub fn decode_cover(path: &Path) -> Option<Cover> {
    let data = std::fs::read(path).ok()?;
    decode_cover_bytes(&data)
}

/// Decodifica pelos bytes (formato farejado): PNG, JPEG, BMP, PPM.
pub fn decode_cover_bytes(data: &[u8]) -> Option<Cover> {
    if data.len() > 16 * 1024 * 1024 {
        return None;
    }
    if data.starts_with(&[0x89, b'P', b'N', b'G']) {
        return super::skin::decode_png(data)
            .map(|img| (img.w, img.h, img.px.iter().map(|px| px & 0x00FF_FFFF).collect()));
    }
    if data.starts_with(&[0xFF, 0xD8]) {
        return super::jpeg::decode_jpeg(data);
    }
    if data.starts_with(b"BM") {
        return decode_bmp(data);
    }
    if data.starts_with(b"P6") {
        return decode_ppm(data);
    }
    None
}

fn decode_ppm(data: &[u8]) -> Option<Cover> {
    // Cabeçalho P6: tokens separados por espaço, comentários com #.
    let mut tokens: Vec<&[u8]> = Vec::new();
    let mut i = 0;
    while tokens.len() < 4 {
        while i < data.len() && data[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < data.len() && data[i] == b'#' {
            while i < data.len() && data[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        let start = i;
        while i < data.len() && !data[i].is_ascii_whitespace() {
            i += 1;
        }
        if start == i {
            return None;
        }
        tokens.push(&data[start..i]);
    }
    if tokens[0] != b"P6" {
        return None;
    }
    let parse = |t: &[u8]| std::str::from_utf8(t).ok()?.parse::<usize>().ok();
    let (w, h, max) = (parse(tokens[1])?, parse(tokens[2])?, parse(tokens[3])?);
    if w == 0 || h == 0 || w > 2048 || h > 2048 || max != 255 {
        return None;
    }
    i += 1; // um espaço depois do maxval
    let pixels = data.get(i..i + w * h * 3)?;
    let out = pixels
        .chunks_exact(3)
        .map(|p| (u32::from(p[0]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[2]))
        .collect();
    Some((w, h, out))
}

fn decode_bmp(data: &[u8]) -> Option<Cover> {
    if data.len() < 54 || &data[0..2] != b"BM" {
        return None;
    }
    let u32le = |o: usize| -> Option<u32> {
        Some(u32::from_le_bytes(data.get(o..o + 4)?.try_into().ok()?))
    };
    let offset = u32le(10)? as usize;
    let width = u32le(18)? as i32;
    let height = u32le(22)? as i32;
    let bpp = u16::from_le_bytes(data.get(28..30)?.try_into().ok()?);
    let compression = u32le(30)?;
    if compression != 0 || !(bpp == 24 || bpp == 32) {
        return None;
    }
    let (w, h) = (width.unsigned_abs() as usize, height.unsigned_abs() as usize);
    if w == 0 || h == 0 || w > 2048 || h > 2048 {
        return None;
    }
    let bytes_pp = (bpp / 8) as usize;
    let stride = (w * bytes_pp + 3) & !3; // linhas alinhadas a 4
    let mut out = vec![0u32; w * h];
    for row in 0..h {
        // Altura positiva = imagem de baixo pra cima.
        let src_row = if height > 0 { h - 1 - row } else { row };
        let base = offset + src_row * stride;
        for col in 0..w {
            let p = data.get(base + col * bytes_pp..base + col * bytes_pp + 3)?;
            out[row * w + col] =
                (u32::from(p[2]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[0]);
        }
    }
    Some((w, h, out))
}
