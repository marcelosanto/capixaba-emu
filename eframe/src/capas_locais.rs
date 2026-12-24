//! Capas da mesma pasta da ROM. Não copiar para o cache por título:
//! duas pastas podem conter jogos homônimos com artes diferentes.
use super::{decodificar_imagem, egui, saf};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::PathBuf,
    thread::JoinHandle,
};

const MAX: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, Hash, Eq, PartialEq)]
pub enum Fonte {
    Arquivo(PathBuf),
    Documento(String, String),
}

impl Fonte {
    fn carregar(&self) -> Option<egui::ColorImage> {
        let bytes = match self {
            Self::Arquivo(path) => {
                let mut buf = Vec::new();
                std::fs::File::open(path)
                    .ok()?
                    .take(MAX as u64 + 1)
                    .read_to_end(&mut buf)
                    .ok()?;
                buf
            }
            Self::Documento(tree, id) => {
                let uri = saf::uri_documento(tree, id).ok()?;
                saf::ler_limitado(&uri, MAX as i32).ok()?
            }
        };
        if bytes.len() > MAX || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return None;
        }
        let img = decodificar_imagem(&bytes)?;
        let [w, h] = img.size;
        let lado = w.max(h);
        if lado <= 512 {
            return Some(img);
        }
        let (nw, nh) = ((w * 512 / lado).max(1), (h * 512 / lado).max(1));
        let pixels = (0..nw * nh)
            .map(|p| img.pixels[(p / nw * h / nh) * w + p % nw * w / nw])
            .collect();
        Some(egui::ColorImage::new([nw, nh], pixels))
    }
}

#[derive(Default)]
pub struct Indice(HashMap<String, Fonte>);
impl Indice {
    pub fn incluir(&mut self, nome: &str, fonte: Fonte) {
        if nome.to_ascii_lowercase().ends_with(".png") {
            let base = &nome[..nome.len() - 4];
            if nome.ends_with(".png") {
                self.0.insert(base.to_owned(), fonte);
            } else {
                self.0.entry(base.to_owned()).or_insert(fonte);
            }
        }
    }
    pub fn buscar(&self, nome: &str) -> Option<Fonte> {
        let (base, ext) = nome.rsplit_once('.')?;
        let buscar = |s: &str| self.0.get(s);
        buscar(base)
            .or_else(|| {
                if !matches!(ext.to_ascii_lowercase().as_str(), "zip" | "7z") {
                    return None;
                }
                let (curto, sistema) = base.rsplit_once('.')?;
                matches!(sistema.to_ascii_lowercase().as_str(), "gb" | "gbc" | "gba")
                    .then(|| buscar(curto))
                    .flatten()
            })
            .cloned()
    }
}

pub fn indexar_saf(tree: &str, itens: &[saf::ItemSaf]) -> HashMap<String, Indice> {
    let mut pastas = HashMap::new();
    for item in itens {
        if !item.eh_pasta()
            && item.tamanho <= MAX as i64
            && item.nome.to_ascii_lowercase().ends_with(".png")
        {
            pastas
                .entry(item.parent_doc_id.clone())
                .or_insert_with(Indice::default)
                .incluir(
                    &item.nome,
                    Fonte::Documento(tree.into(), item.doc_id.clone()),
                );
        }
    }
    pastas
}

// Limite de duas leituras simultâneas, inclusive para provedores de nuvem.
#[derive(Default)]
pub struct Locais {
    lendo: HashMap<Fonte, JoinHandle<Option<egui::ColorImage>>>,
    prontas: HashMap<Fonte, egui::TextureHandle>,
    invalidas: HashSet<Fonte>,
}
impl Locais {
    pub fn preferir(&self, fonte: Option<&Fonte>) -> bool {
        fonte.is_some_and(|f| !self.invalidas.contains(f))
    }
    pub fn atualizar(&mut self, ctx: &egui::Context) {
        let feitas: Vec<_> = self
            .lendo
            .iter()
            .filter(|(_, h)| h.is_finished())
            .map(|(f, _)| f.clone())
            .collect();
        for f in feitas {
            let h = self.lendo.remove(&f).unwrap();
            if let Ok(Some(img)) = h.join() {
                self.prontas.insert(
                    f,
                    ctx.load_texture("capa local", img, egui::TextureOptions::LINEAR),
                );
            } else {
                self.invalidas.insert(f);
            }
        }
        if !self.lendo.is_empty() {
            ctx.request_repaint_after(std::time::Duration::from_millis(40));
        }
    }
    pub fn textura(&mut self, ctx: &egui::Context, f: &Fonte) -> Option<egui::TextureHandle> {
        if let Some(t) = self.prontas.get(f) {
            return Some(t.clone());
        }
        if self.lendo.len() < 2 && !self.lendo.contains_key(f) {
            let origem = f.clone();
            match std::thread::Builder::new().spawn(move || origem.carregar()) {
                Ok(h) => {
                    self.lendo.insert(f.clone(), h);
                }
                Err(_) => {
                    self.invalidas.insert(f.clone());
                }
            }
            ctx.request_repaint();
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indice_separa_pastas_e_prioriza_nome_composto() {
        let doc = |nome: &str, pai: &str, id: &str| saf::ItemSaf {
            doc_id: id.into(),
            nome: nome.into(),
            mime: "image/png".into(),
            tamanho: -1,
            parent_doc_id: pai.into(),
        };
        let itens = [
            doc("Ação 1.PNG", "a", "1"),
            doc("Ação 1.PnG", "b", "2"),
            doc("Ação 1.gba.png", "a", "3"),
        ];
        let capas = indexar_saf("tree", &itens);
        let fonte = |id: &str| Some(Fonte::Documento("tree".into(), id.into()));
        for ext in ["gb", "gbc", "gba", "zip", "7z", "gb.zip"] {
            assert_eq!(capas["a"].buscar(&format!("Ação 1.{ext}")), fonte("1"));
        }
        assert_eq!(capas["a"].buscar("Ação 1.gba.7z"), fonte("3"));
        assert_eq!(capas["b"].buscar("Ação 1.gba.7z"), fonte("2"));
        assert_eq!(capas["a"].buscar("Ação 10.gba"), None);
    }

    #[test]
    fn capa_valida_ganha_do_cache_e_falha_libera_busca() {
        let base = std::env::temp_dir().join(format!("nox-capas-{}", std::process::id()));
        let pasta = base.join("roms");
        let outra = pasta.join("sub");
        std::fs::create_dir_all(&outra).unwrap();
        for dir in [&pasta, &outra] {
            std::fs::write(dir.join("teste.gba"), []).unwrap();
        }
        let arquivo = outra.join("teste.png");
        std::fs::write(&arquivo, crate::ECLIPSE_PNG).unwrap();
        let cache = base.join("cache");
        std::fs::create_dir_all(cache.join("capas/gba")).unwrap();
        std::fs::write(cache.join("capas/gba/teste.png"), b"invalida").unwrap();
        let mut app = crate::App::novo(pasta.clone(), cache);
        assert_eq!(app.roms.len(), 2);
        assert!(app
            .roms
            .iter()
            .find(|r| r.path == pasta.join("teste.gba"))
            .unwrap()
            .capa
            .is_none());
        let rom = app.roms.iter().find(|r| r.capa.is_some()).unwrap().clone();
        let f = rom.capa.as_ref().unwrap();
        let ctx = egui::Context::default();
        for valido in [true, false] {
            assert!(app.locais.preferir(Some(f)));
            assert!(app.textura_capa(&ctx, &rom).is_none());
            for _ in 0..500 {
                app.locais.atualizar(&ctx);
                if app.locais.lendo.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert!(app.locais.lendo.is_empty());
            assert_eq!(app.locais.preferir(Some(f)), valido);
            if valido {
                assert!(app.textura_capa(&ctx, &rom).is_some());
                assert!(app.capas_pedidas.is_empty() && app.capas_falhas.is_empty());
                std::fs::write(&arquivo, b"\x89PNG\r\n\x1a\ntruncado").unwrap();
                app.recarregar();
            }
        }
        std::fs::remove_file(arquivo).unwrap();
        app.recarregar();
        assert!(app.roms.iter().all(|r| r.capa.is_none()));
        std::fs::remove_dir_all(base).unwrap();
    }
}
