//! capixaba-emu em eframe/egui (Android primeiro, PC depois).
//!
//! Frontend novo e separado: core compartilhado do capixaba-emu
//! (crate por path, sem SDL), home concepção 2 (lavanda/menta, continuar jogando,
//! favoritos) com capas cache/download por
//! nome (módulo `covers` do core: catálogo No-Intro por CRC32/
//! título/header, espelho GitHub/libretro, só o título sai),
//! tela de jogo retrato Game Boy lavanda/menta + paisagem,
//! touch multitouch, áudio AAudio no Android e save .sav
//! protegido ao lado da ROM. Pasta de jogos no Android é pelo
//! seletor do sistema (SAF, ACTION_OPEN_DOCUMENT_TREE via
//! MainActivity Java + JNI, ver src/saf.rs); pasta do app é
//! fallback e o navegador caseiro ficou só como alternativa.

mod persistencia;
#[cfg(target_os = "android")]
mod banco_android;
use ajustes::{Ajustes, Escala, FiltroTextura, Frameskip, Moldura, SkinBotoes, Tema, TipoDirecional};
use capixaba_emu::cheats::CheatEntry;
use capixaba_emu::color::{apply_ghosting, filter_pixels, upscale2x, ColorLut};
use capixaba_emu::covers::{CoverCandidate, CoverManager};
use capixaba_emu::{archive, cheats, detect, make_system_arc, Input, Kind, System};
use std::collections::VecDeque;
use eframe::egui;
use egui::{Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{mpsc::Receiver, Arc};
use std::time::{Duration, Instant};

pub mod ajustes;
#[cfg(not(target_os = "android"))]
mod desktop;
mod saf;
mod capas_locais;

const TURQUESA: Color32 = Color32::from_rgb(45, 212, 191);
const TURQUESA_ESCURO: Color32 = Color32::from_rgb(13, 148, 136);
const ROSA_B: Color32 = Color32::from_rgb(244, 114, 182);
const FRAME: Duration = Duration::from_micros(16_743); // ~59,73 Hz

/// Paleta concepção 2 (lavanda/menta) em claro e escuro.
/// Trocada por frame conforme Ajustes > Aparência > Tema;
/// todas as telas desenham a partir daqui, sem cor fixa clara.
#[derive(Clone, Copy)]
struct Paleta {
    escuro: bool,
    fundo: Color32,
    fundo_topo: Color32,
    mancha_lavanda: Color32,
    mancha_menta: Color32,
    /// Títulos/ícones (roxo no claro, lavanda clara no escuro).
    titulo: Color32,
    /// Preenchimento roxo com texto branco por cima.
    roxo_fundo: Color32,
    roxo_medio: Color32,
    roxo_vivo: Color32,
    lavanda: Color32,
    /// Superfície lavanda clara (preenchimento/borda).
    lavanda_clara: Color32,
    /// Texto lavanda sobre painel roxo (sempre claro).
    lavanda_texto: Color32,
    menta: Color32,
    verde: Color32,
    verde_escuro: Color32,
    verde_claro: Color32,
    /// Verde como texto sobre fundo/card.
    verde_texto: Color32,
    texto: Color32,
    fraco: Color32,
    card: Color32,
    ouro: Color32,
    superficie: Color32,
    superficie_menta: Color32,
    superficie_clara: Color32,
    divisor: Color32,
    rosa_suave: Color32,
    desativado: Color32,
    texto_desativado: Color32,
    chip_fps: Color32,
    corpo_topo: Color32,
    corpo_base: Color32,
    cartucho_topo: Color32,
    cartucho_base: Color32,
    cartucho_borda: Color32,
    perigo: Color32,
}

const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

const PALETA_CLARA: Paleta = Paleta {
    escuro: false,
    fundo: rgb(244, 242, 251),
    fundo_topo: rgb(248, 247, 253),
    mancha_lavanda: rgb(233, 228, 250),
    mancha_menta: rgb(226, 246, 238),
    titulo: rgb(61, 43, 107),
    roxo_fundo: rgb(61, 43, 107),
    roxo_medio: rgb(84, 62, 160),
    roxo_vivo: rgb(139, 116, 230),
    lavanda: rgb(185, 168, 242),
    lavanda_clara: rgb(230, 224, 255),
    lavanda_texto: rgb(230, 224, 255),
    menta: rgb(143, 232, 200),
    verde: rgb(62, 207, 155),
    verde_escuro: rgb(23, 160, 110),
    verde_claro: rgb(94, 222, 172),
    verde_texto: rgb(23, 160, 110),
    texto: rgb(43, 34, 74),
    fraco: rgb(122, 114, 152),
    card: Color32::WHITE,
    ouro: rgb(245, 183, 49),
    superficie: rgb(238, 235, 250),
    superficie_menta: rgb(232, 248, 240),
    superficie_clara: rgb(248, 247, 252),
    divisor: rgb(243, 240, 252),
    rosa_suave: rgb(252, 231, 243),
    desativado: rgb(238, 236, 246),
    texto_desativado: rgb(190, 184, 214),
    chip_fps: rgb(214, 246, 231),
    corpo_topo: rgb(232, 226, 252),
    corpo_base: rgb(203, 240, 224),
    cartucho_topo: rgb(214, 204, 246),
    cartucho_base: rgb(178, 162, 228),
    cartucho_borda: rgb(150, 132, 210),
    perigo: rgb(190, 24, 93),
};

/// Versão escura coerente: fundo roxo-escuro, cards roxo
/// profundo, lavanda/menta como acentos claros.
const PALETA_ESCURA: Paleta = Paleta {
    escuro: true,
    fundo: rgb(24, 22, 38),
    fundo_topo: rgb(34, 30, 54),
    mancha_lavanda: rgb(50, 42, 82),
    mancha_menta: rgb(28, 56, 50),
    titulo: rgb(209, 196, 255),
    roxo_fundo: rgb(109, 84, 196),
    roxo_medio: rgb(96, 74, 180),
    roxo_vivo: rgb(167, 139, 250),
    lavanda: rgb(185, 168, 242),
    lavanda_clara: rgb(64, 56, 100),
    lavanda_texto: rgb(230, 224, 255),
    menta: rgb(143, 232, 200),
    verde: rgb(62, 207, 155),
    verde_escuro: rgb(23, 160, 110),
    verde_claro: rgb(94, 222, 172),
    verde_texto: rgb(94, 222, 172),
    texto: rgb(240, 238, 250),
    fraco: rgb(178, 170, 208),
    card: rgb(40, 36, 62),
    ouro: rgb(245, 183, 49),
    superficie: rgb(54, 48, 84),
    superficie_menta: rgb(30, 60, 52),
    superficie_clara: rgb(46, 42, 70),
    divisor: rgb(60, 54, 88),
    rosa_suave: rgb(80, 40, 62),
    desativado: rgb(56, 52, 80),
    texto_desativado: rgb(134, 126, 166),
    chip_fps: rgb(28, 66, 54),
    corpo_topo: rgb(62, 54, 98),
    corpo_base: rgb(38, 74, 66),
    cartucho_topo: rgb(92, 78, 150),
    cartucho_base: rgb(70, 58, 122),
    cartucho_borda: rgb(150, 132, 210),
    perigo: rgb(244, 114, 182),
};

thread_local! {
    static PALETA_ATUAL: std::cell::Cell<Paleta> =
        const { std::cell::Cell::new(PALETA_CLARA) };
}

fn pal() -> Paleta {
    PALETA_ATUAL.with(|c| c.get())
}

fn definir_paleta(escuro: bool) {
    PALETA_ATUAL.with(|c| c.set(if escuro { PALETA_ESCURA } else { PALETA_CLARA }));
}

/// Texto que cabe de verdade na largura (medido na fonte),
/// com elipse — nada de nome estourando o card.
fn texto_que_cabe(p: &egui::Painter, texto: &str, fonte: FontId, largura_max: f32) -> String {
    if largura_max <= 8.0 {
        return String::new();
    }
    if p.layout_no_wrap(texto.to_owned(), fonte.clone(), Color32::WHITE).size().x <= largura_max {
        return texto.to_owned();
    }
    let mut cortado: String = texto.trim_end().to_owned();
    while !cortado.is_empty() {
        cortado.pop();
        let candidato = format!("{}…", cortado.trim_end());
        if p.layout_no_wrap(candidato.clone(), fonte.clone(), Color32::WHITE).size().x
            <= largura_max
        {
            return candidato;
        }
    }
    "…".to_owned()
}

/// Largura medida de um texto na fonte dada.
fn largura_texto(p: &egui::Painter, texto: &str, fonte: FontId) -> f32 {
    p.layout_no_wrap(texto.to_owned(), fonte, Color32::WHITE).size().x
}

/// ROM dentro da pasta concedida pelo SAF: sem caminho de
/// arquivo, só URI de documento + onde ela mora na árvore
/// (pro .sav nascer ao lado dela).
#[derive(Clone)]
struct RomSaf {
    tree_uri: String,
    doc_id: String,
    parent_doc_id: String,
    arquivo: String,
}

#[derive(Clone)]
struct RomInfo {
    capa: Option<capas_locais::Fonte>,
    /// Arquivo local, ou caminho sintético `saf/<arquivo>` quando
    /// a ROM mora na pasta concedida (capas usam o nome daqui).
    path: PathBuf,
    nome: String,
    sistema: &'static str,
    saf: Option<RomSaf>,
}

struct Sessao {
    sys: Box<dyn System>,
    nome: String,
    sistema: &'static str,
    kind: Kind,
    /// Bytes da ROM (reiniciar/hardcore sem reler o arquivo).
    rom_bytes: Arc<[u8]>,
    /// Identidade estável (favoritos/config por jogo/estados SAF).
    chave: String,
    rom_path: PathBuf,
    saf: Option<RomSaf>,
    cheats: Vec<CheatEntry>,
    cheat_backup_done: bool,
    hardcore: bool,
    /// Anel de rewind em memória (só estados, nunca o .sav).
    rewind_ring: VecDeque<Vec<u8>>,
    rewind_bytes: usize,
    rewind_desde: u32,
    ghost_prev: Vec<u32>,
    fb_scratch: Vec<u32>,
    upscale_scratch: Vec<u32>,
    lut: Option<ColorLut>,
    lut_params: Option<capixaba_emu::color::ColorParams>,
    filtro_textura: Option<egui::TextureHandle>,
    filtro_chave: (usize, usize, u8, u8),
    frameskip_contador: u8,
    /// .sav já existente na pasta concedida (URI), se houver.
    sav_uri: Option<String>,
    textura: Option<egui::TextureHandle>,
    ultimo: Instant,
    acumulado: Duration,
    pausado: bool,
    save_baseline: Vec<u8>,
    ultimo_save: Instant,
    aviso: String,
    fps_contagem: u32,
    fps_desde: Instant,
    fps: f32,
    audio: Option<audio::Saida>,
    input_anterior: Input,
    ultima_vibracao: Instant,
}

/// Botões touch reorganizáveis no editor de layout.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Botao {
    Dpad,
    A,
    B,
    L,
    R,
    Start,
    Select,
}

impl Botao {
    const TODOS: [Botao; 7] = [
        Botao::A, Botao::B, Botao::L, Botao::R,
        Botao::Start, Botao::Select, Botao::Dpad,
    ];
    fn nome(self) -> &'static str {
        match self {
            Botao::Dpad => "D-pad",
            Botao::A => "Botão A",
            Botao::B => "Botão B",
            Botao::L => "Botão L",
            Botao::R => "Botão R",
            Botao::Start => "Start",
            Botao::Select => "Select",
        }
    }
    fn chave(self) -> &'static str {
        match self {
            Botao::Dpad => "dpad",
            Botao::A => "a",
            Botao::B => "b",
            Botao::L => "l",
            Botao::R => "r",
            Botao::Start => "start",
            Botao::Select => "select",
        }
    }
    fn de_chave(c: &str) -> Option<Self> {
        Botao::TODOS.iter().copied().find(|b| b.chave() == c)
    }
}

/// Posição normalizada (0..1 da tela) + escala do botão.
/// Só guardamos o que o usuário mexeu; o resto é o padrão
/// da concepção 1 recalculado pro tamanho da tela.
#[derive(Clone, Copy)]
struct PosBotao {
    x: f32,
    y: f32,
    escala: f32,
}

/// Perfil = overrides de um (orientação, sistema).
type Perfil = HashMap<Botao, PosBotao>;

fn carregar_layouts(cache_dir: &Path) -> HashMap<(bool, String), Perfil> {
    let mut mapa: HashMap<(bool, String), Perfil> = HashMap::new();
    let Ok(texto) = std::fs::read_to_string(cache_dir.join("layout-controles.txt")) else {
        return mapa;
    };
    for linha in texto.lines() {
        let c: Vec<&str> = linha.split_whitespace().collect();
        if c.len() != 6 {
            continue;
        }
        let paisagem = match c[0] {
            "paisagem" => true,
            "retrato" => false,
            _ => continue,
        };
        let (Some(botao), Ok(x), Ok(y), Ok(escala)) = (
            Botao::de_chave(c[2]),
            c[3].parse::<f32>(),
            c[4].parse::<f32>(),
            c[5].parse::<f32>(),
        ) else {
            continue;
        };
        mapa.entry((paisagem, c[1].to_string())).or_default().insert(
            botao,
            PosBotao {
                x: x.clamp(0.0, 1.0),
                y: y.clamp(0.0, 1.0),
                escala: escala.clamp(0.6, 1.8),
            },
        );
    }
    mapa
}

fn salvar_layouts(cache_dir: &Path, mapa: &HashMap<(bool, String), Perfil>) {
    let mut texto = String::from("# layout dos controles touch (orientacao sistema botao x y escala)\n");
    let mut chaves: Vec<_> = mapa.keys().collect();
    chaves.sort();
    for (paisagem, sistema) in chaves {
        let perfil = &mapa[&(*paisagem, sistema.clone())];
        for botao in Botao::TODOS {
            if let Some(pos) = perfil.get(&botao) {
                texto.push_str(&format!(
                    "{} {} {} {:.4} {:.4} {:.3}\n",
                    if *paisagem { "paisagem" } else { "retrato" },
                    sistema,
                    botao.chave(),
                    pos.x,
                    pos.y,
                    pos.escala
                ));
            }
        }
    }
    let _ = std::fs::create_dir_all(cache_dir);
    let tmp = cache_dir.join("layout-controles.txt.tmp");
    if std::fs::write(&tmp, texto).is_ok() {
        let _ = std::fs::rename(&tmp, cache_dir.join("layout-controles.txt"));
    }
}

struct ResultadoCapa {
    cand: CoverCandidate,
    bytes: Option<Vec<u8>>,
    textura: Option<egui::TextureHandle>,
}

/// Busca manual de capa (fluxo GBA Forge): automático não
/// achou, a pessoa digita o nome, vê resultados e escolhe.
struct BuscaCapa {
    rom: RomInfo,
    texto: String,
    resultados: Vec<ResultadoCapa>,
    buscando: bool,
    erro: String,
    rx: Option<Receiver<Result<Vec<(CoverCandidate, Option<Vec<u8>>)>, String>>>,
}

/// Painel aberto sobre o jogo (congela a emulação, igual ao
/// menu ☰ de antes; o rewind roda só enquanto segura o botão).
#[derive(Clone, Copy, PartialEq, Eq)]
enum PainelJogo {
    Menu,
    Estados,
    Cheats,
    Ajustes,
    Rewind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Confirmacao {
    SobrescreverSlot(u8),
    CarregarSlot(u8),
    ApagarSlot(u8),
    /// Ligar (true) ou desligar (false) o hardcore: reinicia.
    Hardcore(bool),
    Reiniciar,
    ApagarConfigJogo,
    RestaurarPadrao,
}

struct SlotInfo {
    slot: u8,
    existe: bool,
    tamanho: u64,
    modificado: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Aba {
    Inicio,
    Biblioteca,
    Ajustes,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filtro {
    Todos,
    Favoritos,
    Recentes,
}

/// O que o voltar do Android faz, conforme a tela. A
/// MainActivity intercepta o voltar (não fecha a Activity) e
/// avisa via voltar.txt; a decisão mora aqui, testável.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AcaoVoltar {
    /// Diálogo "Sair do jogo?" aberto: voltar = continuar.
    FecharDialogoSair,
    FecharPainel,
    SairEditor,
    /// Jogando: abre o diálogo (nunca sai direto).
    PedirSair,
    FecharBuscaCapa,
    FecharSeletorPasta,
    FecharBusca,
    VoltarInicio,
    /// Home (Início, nada aberto): aí sim fecha o app.
    FecharApp,
}

#[derive(Clone, Copy, Default)]
struct EstadoVoltar {
    jogando: bool,
    dialogo_sair: bool,
    painel_aberto: bool,
    editando: bool,
    busca_capa: bool,
    escolhendo_pasta: bool,
    busca_aberta: bool,
    aba_inicio: bool,
}

fn decidir_voltar(e: EstadoVoltar) -> AcaoVoltar {
    if e.jogando && e.dialogo_sair {
        AcaoVoltar::FecharDialogoSair
    } else if e.jogando && e.painel_aberto {
        AcaoVoltar::FecharPainel
    } else if e.editando {
        AcaoVoltar::SairEditor
    } else if e.jogando {
        AcaoVoltar::PedirSair
    } else if e.busca_capa {
        AcaoVoltar::FecharBuscaCapa
    } else if e.escolhendo_pasta {
        AcaoVoltar::FecharSeletorPasta
    } else if e.busca_aberta {
        AcaoVoltar::FecharBusca
    } else if !e.aba_inicio {
        AcaoVoltar::VoltarInicio
    } else {
        AcaoVoltar::FecharApp
    }
}

/// Identidade estável da ROM pra favoritos/recentes (SAF usa
/// o doc_id, arquivo local usa o caminho).
fn chave_rom(rom: &RomInfo) -> String {
    match &rom.saf {
        Some(saf) => format!("saf:{}", saf.doc_id),
        None => rom.path.display().to_string(),
    }
}

pub struct App {
    roms_dir: PathBuf,
    pasta_padrao: PathBuf,
    escolhendo_pasta: bool,
    pasta_atual: PathBuf,
    erro_pasta: String,
    /// Pasta concedida pelo seletor do Android (SAF): URI da
    /// árvore + nome amigável pra UI (nunca path cru).
    privacidade: bool,
    pasta_saf: Option<(String, String)>,
    #[cfg(target_os = "android")]
    aguardando_saf: bool,
    #[cfg(not(target_os = "android"))]
    seletor_desktop: Option<std::thread::JoinHandle<Option<PathBuf>>>,
    cache_dir: PathBuf,
    roms: Vec<RomInfo>,
    busca: String,
    /// Lupa do topo aberta (campinho de busca expandido).
    busca_aberta: bool,
    covers: Option<CoverManager>,
    locais: capas_locais::Locais,
    texturas_capa: HashMap<PathBuf, egui::TextureHandle>,
    capas_falhas: HashSet<PathBuf>,
    capas_sem: HashSet<PathBuf>,
    capas_pedidas: HashSet<PathBuf>,
    busca_capa: Option<BuscaCapa>,
    sessao: Option<Sessao>,
    toques: HashMap<u64, Pos2>,
    layouts: HashMap<(bool, String), Perfil>,
    editando: bool,
    painel_jogo: Option<PainelJogo>,
    /// Configurações globais + por jogo (sobrescreve o global).
    cfg_global: Ajustes,
    cfg_jogo: Option<Ajustes>,
    /// Editando o escopo "este jogo" na tela de ajustes.
    escopo_jogo: bool,
    confirmacao: Option<Confirmacao>,
    /// Diálogo "Sair do jogo?" (proteção contra voltar por descuido).
    dialogo_sair: bool,
    /// Quando o voltar do Android (voltar.txt) foi consumido:
    /// se o mesmo toque também virar BrowserBack/Esc no egui,
    /// ignora por ~500 ms (senão o diálogo abre e fecha).
    ultimo_voltar_android: Option<Instant>,
    previa_textura: Option<egui::TextureHandle>,
    previa_overlay: Option<egui::TextureHandle>,
    previa_chave: String,
    slots: Vec<SlotInfo>,
    slot_texturas: HashMap<u8, egui::TextureHandle>,
    novo_cheat_nome: String,
    novo_cheat_codigo: String,
    /// Aviso passageiro sobre o jogo (toast).
    toast: Option<(String, Instant)>,
    /// Input do quadro anterior, pra detectar a borda dos
    /// combos Select+... sem repetir enquanto segura.
    combo_anterior: Input,
    rewind_ultimo_pop: Instant,
    selecionado: Option<Botao>,
    arrasto: Option<(u64, Botao, Vec2)>,
    pontos_anteriores: HashSet<u64>,
    mensagem: String,
    frames: u32,
    aba: Aba,
    filtro: Filtro,
    favoritos: HashSet<String>,
    /// (timestamp unix, chave da ROM), mais recente primeiro.
    recentes: Vec<(u64, String)>,
    #[cfg(not(target_os = "android"))]
    controle: desktop::Controle,
    /// Teclas remapeadas [cima,baixo,esq,dir,A,B,L,R,Start,Select]
    teclas: [egui::Key; 10],
    remapeando: Option<usize>,
}

impl App {
    pub fn novo(roms_dir: PathBuf, cache_dir: PathBuf) -> Self {
        let _ = std::fs::create_dir_all(&roms_dir);
        let _ = std::fs::create_dir_all(&cache_dir);
        // Voltar de sessão anterior não pode disparar ao abrir.
        let _ = saf::consumir_voltar(&cache_dir);
        let layouts = carregar_layouts(&cache_dir);
        let favoritos: HashSet<String> =
            std::fs::read_to_string(cache_dir.join("favoritos.txt"))
                .map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
                .unwrap_or_default();
        let recentes: Vec<(u64, String)> =
            std::fs::read_to_string(cache_dir.join("recentes.txt"))
                .map(|t| {
                    t.lines()
                        .filter_map(|l| {
                            let (ts, chave) = l.split_once('|')?;
                            Some((ts.trim().parse().ok()?, chave.trim().to_string()))
                        })
                        .collect()
                })
                .unwrap_or_default();
        // Pasta de ROMs escolhida pelo usuário (persistida);
        // sem escolha, vale a pasta externa do app.
        let pasta_escolhida = std::fs::read_to_string(cache_dir.join("pasta-roms.txt"))
            .ok()
            .map(|t| PathBuf::from(t))
            .filter(|p| p.is_dir());
        let pasta_padrao = roms_dir.clone();
        let roms_dir = pasta_escolhida.unwrap_or(roms_dir);
        let pasta_atual = roms_dir.clone();
        // Pasta concedida pelo SAF numa sessão anterior (a
        // permissão persistida é do Android; aqui só a URI+nome).
        #[cfg(not(target_os = "android"))]
        let pasta_saf = None;
        #[cfg(target_os = "android")]
        let pasta_saf = std::fs::read_to_string(cache_dir.join("pasta-saf.txt"))
            .ok()
            .and_then(|t| {
                let mut linhas = t.lines();
                let uri = linhas.next()?.trim().to_string();
                let nome = linhas.next().unwrap_or("Pasta de jogos").trim().to_string();
                (!uri.is_empty()).then_some((uri, nome))
            });
        let cfg_global = Ajustes::carregar(&cache_dir.join("configuracoes.txt"))
            .unwrap_or_default();
        let teclas = carregar_teclas(&cache_dir);
        let mut app = Self {
            roms_dir,
            pasta_padrao,
            escolhendo_pasta: false,
            pasta_atual,
            erro_pasta: String::new(),
            privacidade: false,
            pasta_saf,
            #[cfg(target_os = "android")]
            aguardando_saf: false,
            #[cfg(not(target_os = "android"))]
            seletor_desktop: None,
            cache_dir,
            roms: Vec::new(),
            busca: String::new(),
            busca_aberta: false,
            covers: None,
            locais: Default::default(),
            texturas_capa: HashMap::new(),
            capas_falhas: HashSet::new(),
            capas_sem: HashSet::new(),
            capas_pedidas: HashSet::new(),
            busca_capa: None,
            sessao: None,
            toques: HashMap::new(),
            layouts,
            editando: false,
            painel_jogo: None,
            cfg_global,
            cfg_jogo: None,
            escopo_jogo: false,
            confirmacao: None,
            dialogo_sair: false,
            ultimo_voltar_android: None,
            previa_textura: None,
            previa_overlay: None,
            previa_chave: String::new(),
            slots: Vec::new(),
            slot_texturas: HashMap::new(),
            novo_cheat_nome: String::new(),
            novo_cheat_codigo: String::new(),
            toast: None,
            combo_anterior: Input::default(),
            rewind_ultimo_pop: Instant::now(),
            selecionado: None,
            arrasto: None,
            pontos_anteriores: HashSet::new(),
            mensagem: String::new(),
            frames: 0,
            aba: Aba::Inicio,
            filtro: Filtro::Todos,
            favoritos,
            recentes,
            #[cfg(not(target_os = "android"))]
            controle: desktop::Controle::novo(),
            teclas,
            remapeando: None,
        };
        app.recarregar();
        app
    }

    fn recarregar(&mut self) {
        self.locais = Default::default();
        if let Some((uri, nome)) = self.pasta_saf.clone() {
            match listar_roms_saf(&uri) {
                Ok(roms) => {
                    self.roms = roms;
                    return;
                }
                Err(e) => {
                    // Permissão revogada/pasta sumiu: avisa e cai
                    // pra pasta do app sem apagar a escolha.
                    self.mensagem = format!(
                        "Não consegui ler a pasta \"{nome}\" ({e}). Mostrando a pasta do app."
                    );
                }
            }
        }
        self.roms = listar_roms(&self.roms_dir);
    }

    /// Nome amigável da pasta atual pra UI (nunca path cru).
    fn nome_pasta_atual(&self) -> String {
        if let Some((_, nome)) = &self.pasta_saf {
            return nome.clone();
        }
        if self.roms_dir == self.pasta_padrao {
            "Pasta do app".to_string()
        } else {
            self.roms_dir
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Pasta de jogos".to_string())
        }
    }

    #[cfg(not(target_os = "android"))]
    fn selecionar_pasta(&mut self) {
        if self.seletor_desktop.is_some() {
            return;
        }
        let atual = self.roms_dir.clone();
        self.seletor_desktop = Some(std::thread::spawn(move || {
            let mut dialogo = rfd::FileDialog::new().set_title("Escolher pasta de jogos");
            if atual.is_dir() {
                dialogo = dialogo.set_directory(atual);
            }
            dialogo.pick_folder()
        }));
    }

    #[cfg(not(target_os = "android"))]
    fn verificar_pasta_desktop(&mut self) {
        if self.seletor_desktop.as_ref().is_some_and(|t| t.is_finished()) {
            match self.seletor_desktop.take().unwrap().join() {
                Ok(Some(pasta)) => {
                    if let Err(e) = self.usar_pasta_local(pasta) {
                        self.mensagem = e;
                    }
                }
                Ok(None) => {} // Cancelamento preserva a biblioteca.
                Err(_) => self.mensagem = "Falha ao abrir o seletor de pastas.".into(),
            }
        }
    }

    fn usar_pasta_local(&mut self, pasta: PathBuf) -> Result<(), String> {
        std::fs::read_dir(&pasta).map_err(|e| format!("Não consegui ler esta pasta ({e})."))?;
        let texto = pasta.to_str().ok_or("O caminho da pasta não é UTF-8.")?;
        capixaba_emu::write_atomic(&self.cache_dir.join("pasta-roms.txt"), texto.as_bytes())
            .map_err(|e| format!("Não consegui salvar a escolha da pasta ({e})."))?;
        self.pasta_saf = None;
        #[cfg(target_os = "android")]
        let _ = std::fs::remove_file(self.cache_dir.join("pasta-saf.txt"));
        self.pasta_atual = pasta.clone();
        self.roms_dir = pasta;
        self.texturas_capa.clear();
        self.capas_falhas.clear();
        self.capas_sem.clear();
        self.capas_pedidas.clear();
        self.busca.clear();
        self.escolhendo_pasta = false;
        self.mensagem.clear();
        self.recarregar();
        Ok(())
    }

    #[cfg(target_os = "android")]
    fn selecionar_pasta(&mut self) {
        match saf::abrir_seletor() {
            Ok(()) => {
                self.aguardando_saf = true;
                self.mensagem.clear();
            }
            Err(e) => {
                // Falha do JNI: alternativa é o navegador
                // interno de pastas locais.
                self.mensagem = e;
                self.abrir_seletor_pasta();
            }
        }
    }

    /// Resultado do seletor do Android, quando a pessoa volta.
    #[cfg(target_os = "android")]
    fn verificar_resultado_saf(&mut self) {
        if !self.aguardando_saf {
            return;
        }
        let Some(resultado) = saf::consumir_resultado(&self.cache_dir) else {
            return;
        };
        self.aguardando_saf = false;
        match resultado {
            Ok((uri, nome)) => {
                let _ = std::fs::write(
                    self.cache_dir.join("pasta-saf.txt"),
                    format!("{uri}\n{nome}"),
                );
                self.pasta_saf = Some((uri, nome));
                self.texturas_capa.clear();
                self.capas_falhas.clear();
                self.capas_sem.clear();
                self.capas_pedidas.clear();
                self.escolhendo_pasta = false;
                self.mensagem.clear();
                self.recarregar();
            }
            Err(e) => self.mensagem = e,
        }
    }

    fn gerenciador_capas(&mut self) -> &mut CoverManager {
        if self.covers.is_none() {
            // Fetcher próprio (ureq + rustls, TLS puro em Rust):
            // NativeActivity não tem Java pra HTTPS do sistema.
            let fetch: capixaba_emu::covers::Fetcher = Arc::new(|url: &str| {
                let mut cfg = ureq::Agent::config_builder()
                    .timeout_global(Some(Duration::from_secs(15)));
                if let Ok(proxy) = std::env::var("https_proxy")
                    .or_else(|_| std::env::var("HTTPS_PROXY"))
                {
                    if let Ok(p) = ureq::Proxy::new(&proxy) {
                        cfg = cfg.proxy(Some(p));
                    }
                }
                let agente: ureq::Agent = cfg.build().into();
                let mut resp = match agente.get(url).call() {
                    Ok(r) => r,
                    Err(e) => {
                        eprintln!("capa fetch {url}: {e}");
                        return None;
                    }
                };
                if resp.status().as_u16() != 200 {
                    return None;
                }
                resp.body_mut()
                    .with_config()
                    .limit(8 * 1024 * 1024)
                    .read_to_vec()
                    .ok()
            });
            self.covers = Some(CoverManager::with_fetcher(
                self.cache_dir.join("capas"),
                fetch,
            ));
        }
        self.covers.as_mut().unwrap()
    }

    fn caminho_cfg_global(&self) -> PathBuf {
        self.cache_dir.join("configuracoes.txt")
    }

    fn caminho_cfg_jogo(&self, chave: &str) -> PathBuf {
        self.cache_dir
            .join("config-por-jogo")
            .join(format!("{}.txt", ajustes::hash_chave(chave)))
    }

    /// Configuração vigente: por jogo quando existe, senão global.
    fn cfg(&self) -> Ajustes {
        self.cfg_jogo.unwrap_or(self.cfg_global)
    }

    fn salvar_cfg_global(&self) {
        self.cfg_global.salvar(&self.caminho_cfg_global());
    }

    fn salvar_cfg_jogo(&self) {
        if let (Some(cfg), Some(s)) = (self.cfg_jogo, self.sessao.as_ref()) {
            cfg.salvar(&self.caminho_cfg_jogo(&s.chave));
        }
    }

    fn avisar(&mut self, texto: impl Into<String>) {
        self.toast = Some((texto.into(), Instant::now()));
    }

    fn abrir(&mut self, rom: &RomInfo) {
        let chave = chave_rom(rom);
        self.cfg_jogo = Ajustes::carregar(&self.caminho_cfg_jogo(&chave));
        self.escopo_jogo = false;
        let mut cfg = self.cfg();
        if self.cfg_jogo.is_none() {
            cfg.hardcore = false; // hardcore só existe por jogo
        }
        match abrir_sessao(rom, &self.cache_dir, &cfg) {
            Ok(sessao) => {
                self.mensagem.clear();
                self.registrar_jogado(rom);
                let aviso = sessao.aviso.clone();
                self.sessao = Some(sessao);
                self.painel_jogo = None;
                self.confirmacao = None;
                self.combo_anterior = Input::default();
                self.slot_texturas.clear();
                if !aviso.is_empty() {
                    self.avisar(aviso);
                }
            }
            Err(e) => {
                self.cfg_jogo = None;
                self.mensagem = e;
            }
        }
    }

    /// "Continuar jogando"/Recentes: último jogo persistido.
    fn registrar_jogado(&mut self, rom: &RomInfo) {
        let chave = chave_rom(rom);
        let agora = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.recentes.retain(|(_, c)| *c != chave);
        self.recentes.insert(0, (agora, chave));
        self.recentes.truncate(24);
        let texto: String = self
            .recentes
            .iter()
            .map(|(ts, c)| format!("{ts}|{c}\n"))
            .collect();
        let _ = std::fs::create_dir_all(&self.cache_dir);
        let _ = std::fs::write(self.cache_dir.join("recentes.txt"), texto);
    }

    fn alternar_favorito(&mut self, rom: &RomInfo) {
        let chave = chave_rom(rom);
        if !self.favoritos.remove(&chave) {
            self.favoritos.insert(chave);
        }
        let mut lista: Vec<&String> = self.favoritos.iter().collect();
        lista.sort();
        let texto: String = lista.iter().map(|c| format!("{c}\n")).collect();
        let _ = std::fs::create_dir_all(&self.cache_dir);
        let _ = std::fs::write(self.cache_dir.join("favoritos.txt"), texto);
    }

    fn ultimo_jogado(&self) -> Option<(RomInfo, u64)> {
        self.recentes.iter().find_map(|(ts, chave)| {
            self.roms
                .iter()
                .find(|r| chave_rom(r) == *chave)
                .map(|r| (r.clone(), *ts))
        })
    }

    /// Screenshot/teste: abre a primeira ROM da biblioteca.
    pub fn abrir_primeiro(&mut self) {
        if let Some(rom) = self.roms.first().cloned() {
            self.abrir(&rom);
        }
    }

    /// Screenshot/teste: força o modo de escala e roda quadros
    /// pra imagem assentar (prova visual dos modos de vídeo).
    pub fn preparar_teste_video(&mut self, escala: Escala) {
        self.cfg_global.escala = escala;
        if let Some(cfg) = self.cfg_jogo.as_mut() {
            cfg.escala = escala;
        }
        self.rodar_quadros_teste(240);
    }

    /// Screenshot/teste: abre o seletor de pasta.
    pub fn abrir_seletor_pasta(&mut self) {
        self.escolhendo_pasta = true;
        self.pasta_atual = self.roms_dir.clone();
    }

    /// Screenshot/teste: entra no editor com o botão A selecionado.
    pub fn abrir_ajustes(&mut self) {
        self.aba = Aba::Ajustes;
    }

    pub fn abrir_editor(&mut self) {
        self.editando = true;
        self.selecionado = Some(Botao::A);
    }

    /// Proteção ao sair: voltar/gesto/menu durante a partida
    /// não sai direto — pergunta antes (salvar estado e sair /
    /// sair sem salvar / continuar jogando).
    fn pedir_sair(&mut self) {
        if self.sessao.is_some() {
            self.painel_jogo = None;
            self.editando = false;
            self.confirmacao = None;
            self.dialogo_sair = true;
        }
    }

    fn fechar_sessao(&mut self) {
        self.dialogo_sair = false;
        self.editando = false;
        self.arrasto = None;
        self.painel_jogo = None;
        self.confirmacao = None;
        self.escopo_jogo = false;
        if let Some(mut s) = self.sessao.take() {
            gravar_save(&mut s, true);
        }
        self.cfg_jogo = None;
    }

    /// Screenshot/teste: abre o menu do jogo (☰).
    pub fn abrir_menu_jogo(&mut self) {
        self.rodar_quadros_teste(240);
        self.painel_jogo = Some(PainelJogo::Menu);
    }

    fn rodar_quadros_teste(&mut self, quadros: u32) {
        if let Some(s) = self.sessao.as_mut() {
            for _ in 0..quadros {
                s.sys.run_frame();
            }
            s.sys.discard_audio();
            s.fps = 59.7;
        }
    }

    /// Screenshot/teste: savestates com slots de exemplo reais
    /// (salva de verdade nos slots 1 e 3 da ROM de teste).
    pub fn abrir_estados_teste(&mut self) {
        if let Some(s) = self.sessao.as_mut() {
            for _ in 0..180 {
                s.sys.run_frame();
            }
            s.sys.discard_audio();
        }
        self.salvar_estado(1);
        if let Some(s) = self.sessao.as_mut() {
            for _ in 0..240 {
                s.sys.run_frame();
            }
            s.sys.discard_audio();
        }
        self.salvar_estado(3);
        self.toast = None;
        self.painel_jogo = Some(PainelJogo::Estados);
        self.recarregar_slots();
    }

    pub fn abrir_cheats_teste(&mut self) {
        self.rodar_quadros_teste(240);
        self.painel_jogo = Some(PainelJogo::Cheats);
    }

    /// Screenshot/teste: força o tema.
    pub fn definir_tema_teste(&mut self, escuro: bool) {
        self.cfg_global.tema = if escuro { Tema::Escuro } else { Tema::Claro };
    }

    /// Screenshot/teste: abre o campinho de busca do topo.
    pub fn abrir_busca_teste(&mut self, texto: &str) {
        self.busca_aberta = true;
        self.busca = texto.to_owned();
    }

    /// Screenshot/teste: diálogo de sair sobre o jogo.
    pub fn abrir_sair_teste(&mut self) {
        self.rodar_quadros_teste(240);
        self.pedir_sair();
    }

    /// Screenshot/teste: prévia com filtros fortes aplicados.
    pub fn preparar_previa_teste(&mut self) {
        self.cfg_global.grade_lcd = 42;
        self.cfg_global.scanlines = 36;
        self.cfg_global.ghosting = 55;
        self.cfg_global.perfil_cor = capixaba_emu::color::ColorProfile::Gba;
        self.cfg_global.saturacao = 145;
        self.cfg_global.escala = Escala::Preencher;
        self.cfg_global.filtro = FiltroTextura::Bilinear;
        self.aba = Aba::Ajustes;
    }

    /// Screenshot/teste: dispara Select+R pra mostrar o toast.
    pub fn preparar_atalhos_teste(&mut self) {
        self.rodar_quadros_teste(240);
        self.processar_atalhos(Input { select: true, r: true, ..Default::default() });
    }

    /// Screenshot/teste: analógico + skin verde no jogo.
    pub fn preparar_analogico_teste(&mut self) {
        self.cfg_global.direcional = TipoDirecional::Analogico;
        self.cfg_global.skin_botoes = SkinBotoes::Verde;
        self.rodar_quadros_teste(240);
    }

    pub fn preparar_crt_teste(&mut self) {
        self.cfg_global.crt = 80;
        self.cfg_global.moldura = Moldura::Colorida;
        self.rodar_quadros_teste(240);
    }
    pub fn abrir_ajustes_jogo(&mut self) {
        self.rodar_quadros_teste(240);
        self.painel_jogo = Some(PainelJogo::Ajustes);
    }

    // ---------- Savestates ----------

    fn rom_info_da_sessao(&self) -> Option<RomInfo> {
        let s = self.sessao.as_ref()?;
        Some(RomInfo {
            capa: None,
            path: s.rom_path.clone(),
            nome: s.nome.clone(),
            sistema: s.sistema,
            saf: s.saf.clone(),
        })
    }

    fn recarregar_slots(&mut self) {
        let Some(rom) = self.rom_info_da_sessao() else {
            self.slots.clear();
            return;
        };
        let chave = self.sessao.as_ref().unwrap().chave.clone();
        self.slots = (1..=8u8)
            .map(|slot| {
                let caminho = caminho_estado(&self.cache_dir, &rom, &chave, slot);
                match std::fs::metadata(&caminho) {
                    Ok(meta) => SlotInfo {
                        slot,
                        existe: true,
                        tamanho: meta.len(),
                        modificado: meta
                            .modified()
                            .ok()
                            .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_secs()),
                    },
                    Err(_) => SlotInfo { slot, existe: false, tamanho: 0, modificado: None },
                }
            })
            .collect();
    }

    /// Salva o estado no slot (com miniatura PNG). Nunca toca
    /// no .sav além da gravação normal protegida.
    fn salvar_estado(&mut self, slot: u8) {
        let Some(rom) = self.rom_info_da_sessao() else { return };
        let chave = self.sessao.as_ref().unwrap().chave.clone();
        let caminho = caminho_estado(&self.cache_dir, &rom, &chave, slot);
        let miniatura = caminho_miniatura(&self.cache_dir, &rom, &chave, slot);
        let Some(s) = self.sessao.as_mut() else { return };
        gravar_save(s, true);
        let dados = s.sys.save_state();
        let (w, h) = (s.sys.width(), s.sys.height());
        let pixels: Vec<u32> = s.sys.framebuffer().to_vec();
        if let Some(pai) = caminho.parent() {
            let _ = std::fs::create_dir_all(pai);
        }
        if capixaba_emu::write_atomic(&caminho, &dados).is_err() {
            self.avisar(format!("Não consegui salvar o estado no slot {slot}"));
            return;
        }
        ajustes::escrever_png(&miniatura, w, h, &pixels);
        self.slot_texturas.remove(&slot);
        // Lembra o último slot usado no escopo vigente.
        if self.cfg_jogo.is_some() {
            if let Some(cfg) = self.cfg_jogo.as_mut() {
                cfg.slot = slot;
            }
            self.salvar_cfg_jogo();
        } else {
            self.cfg_global.slot = slot;
            self.salvar_cfg_global();
        }
        self.recarregar_slots();
        self.avisar(format!("Estado salvo no slot {slot}"));
    }

    /// Carrega o estado do slot preservando a bateria atual
    /// (o .sav não reverte). Estado de outra ROM/corrompido é
    /// recusado pelo core e nada muda.
    fn carregar_estado(&mut self, slot: u8) {
        let Some(rom) = self.rom_info_da_sessao() else { return };
        if self.sessao.as_ref().map(|s| s.hardcore).unwrap_or(false) {
            self.avisar("Hardcore: carregar estado bloqueado");
            return;
        }
        let chave = self.sessao.as_ref().unwrap().chave.clone();
        let caminho = caminho_estado(&self.cache_dir, &rom, &chave, slot);
        let dados = match std::fs::read(&caminho) {
            Ok(d) => d,
            Err(_) => {
                self.avisar(format!("Slot {slot} vazio"));
                return;
            }
        };
        let Some(s) = self.sessao.as_mut() else { return };
        gravar_save(s, true);
        if !persistencia::restaurar(s.sys.as_mut(), &dados) {
            self.avisar(
                "Estado inválido ou de outra ROM — nada foi carregado",
            );
            return;
        }
        s.sys.set_input(Input::default());
        s.sys.run_frame();
        s.sys.discard_audio();
        s.ghost_prev.clear();
        s.rewind_ring.clear();
        s.rewind_bytes = 0;
        s.rewind_desde = 0;
        self.painel_jogo = None;
        self.avisar(format!("Estado {slot} carregado"));
    }

    fn apagar_estado(&mut self, slot: u8) {
        let Some(rom) = self.rom_info_da_sessao() else { return };
        let chave = self.sessao.as_ref().unwrap().chave.clone();
        let _ = std::fs::remove_file(caminho_estado(&self.cache_dir, &rom, &chave, slot));
        let _ = std::fs::remove_file(caminho_miniatura(&self.cache_dir, &rom, &chave, slot));
        self.slot_texturas.remove(&slot);
        self.recarregar_slots();
        self.avisar(format!("Slot {slot} apagado"));
    }

    // ---------- Cheats ----------

    fn persistir_cheats_ligados(&self) {
        let Some(s) = self.sessao.as_ref() else { return };
        match &s.saf {
            None => {
                let _ = cheats::save_enabled(&s.rom_path, &s.cheats);
            }
            Some(_) => {
                let caminho = self
                    .cache_dir
                    .join("cheats-ligados")
                    .join(format!("{}.txt", ajustes::hash_chave(&s.chave)));
                let nomes: Vec<&str> = s
                    .cheats
                    .iter()
                    .filter(|c| c.on)
                    .map(|c| c.name.as_str())
                    .collect();
                if nomes.is_empty() {
                    let _ = std::fs::remove_file(&caminho);
                } else {
                    if let Some(pai) = caminho.parent() {
                        let _ = std::fs::create_dir_all(pai);
                    }
                    let _ = std::fs::write(&caminho, nomes.join("\n"));
                }
            }
        }
    }

    /// Liga/desliga um cheat. Antes do primeiro ligado da
    /// sessão, guarda `.sav.antes-cheat` (ponto de retorno).
    fn alternar_cheat(&mut self, indice: usize) {
        let Some(s) = self.sessao.as_mut() else { return };
        if s.hardcore {
            self.avisar("Hardcore: cheats bloqueados");
            return;
        }
        let Some(entry) = s.cheats.get(indice) else { return };
        let ligando = !entry.on;
        if ligando && !s.cheat_backup_done {
            gravar_save(s, true);
            let bytes = match &s.saf {
                None => std::fs::read(s.rom_path.with_extension("sav"))
                    .unwrap_or_else(|_| s.sys.save_ram().to_vec()),
                Some(_) => s.sys.save_ram().to_vec(),
            };
            if !bytes.is_empty() {
                let ok = match &s.saf {
                    None => {
                        let backup = s.rom_path.with_extension("sav.antes-cheat");
                        std::fs::write(&backup, &bytes).is_ok()
                    }
                    Some(saf_rom) => {
                        let nome = nome_com_extensao(&saf_rom.arquivo, "sav.antes-cheat");
                        let existente = saf::listar(&saf_rom.tree_uri).ok().and_then(|itens| {
                            itens
                                .iter()
                                .find(|i| {
                                    !i.eh_pasta()
                                        && i.parent_doc_id == saf_rom.parent_doc_id
                                        && i.nome.eq_ignore_ascii_case(&nome)
                                })
                                .and_then(|i| {
                                    saf::uri_documento(&saf_rom.tree_uri, &i.doc_id).ok()
                                })
                        });
                        let uri = existente.or_else(|| {
                            saf::criar(
                                &saf_rom.tree_uri,
                                &saf_rom.parent_doc_id,
                                "application/octet-stream",
                                &nome,
                            )
                            .ok()
                        });
                        uri.map(|u| saf::escrever(&u, &bytes).is_ok()).unwrap_or(false)
                    }
                };
                if ok {
                    self.avisar("Backup do save guardado (.antes-cheat)");
                }
            }
            if let Some(s) = self.sessao.as_mut() {
                s.cheat_backup_done = true;
            }
        }
        let Some(s) = self.sessao.as_mut() else { return };
        if let Some(entry) = s.cheats.get_mut(indice) {
            entry.on = ligando;
        }
        aplicar_cheats(s.sys.as_mut(), &s.cheats, s.hardcore);
        self.persistir_cheats_ligados();
    }

    /// Adiciona cheat manual (nome + código), validado pelo
    /// core e persistido no `.cheats` ao lado da ROM (local)
    /// ou no cache (SAF).
    fn adicionar_cheat(&mut self) {
        let nome = self.novo_cheat_nome.trim().to_string();
        let codigo_bruto = self.novo_cheat_codigo.trim().to_string();
        let Some(s) = self.sessao.as_mut() else { return };
        if s.hardcore {
            self.avisar("Hardcore: cheats bloqueados");
            return;
        }
        if nome.is_empty() || codigo_bruto.is_empty() {
            self.avisar("Preencha nome e código do cheat");
            return;
        }
        let Some(codigo) = cheats::normalize_code(&codigo_bruto, s.kind) else {
            self.avisar("Código em formato não suportado pra este sistema");
            return;
        };
        if !s.sys.configure_cheats(&[&codigo]) {
            aplicar_cheats(s.sys.as_mut(), &s.cheats, s.hardcore);
            self.avisar("O core recusou esse código (criptografado/condicional?)");
            return;
        }
        s.cheats.retain(|c| c.name != nome);
        s.cheats.push(CheatEntry {
            name: nome.clone(),
            codes: vec![codigo.clone()],
            on: true,
            manual: true,
        });
        aplicar_cheats(s.sys.as_mut(), &s.cheats, s.hardcore);
        // Persiste no arquivo manual.
        let linha = format!("{codigo} # {nome}\n");
        match &s.saf {
            None => {
                let caminho = s.rom_path.with_extension("cheats");
                let mut texto = std::fs::read_to_string(&caminho).unwrap_or_default();
                if !texto.is_empty() && !texto.ends_with('\n') {
                    texto.push('\n');
                }
                texto.push_str(&linha);
                let _ = std::fs::write(&caminho, texto);
            }
            Some(_) => {
                let caminho = self
                    .cache_dir
                    .join("cheats-manual")
                    .join(format!("{}.txt", ajustes::hash_chave(&s.chave)));
                if let Some(pai) = caminho.parent() {
                    let _ = std::fs::create_dir_all(pai);
                }
                let mut texto = std::fs::read_to_string(&caminho).unwrap_or_default();
                if !texto.is_empty() && !texto.ends_with('\n') {
                    texto.push('\n');
                }
                texto.push_str(&linha);
                let _ = std::fs::write(&caminho, texto);
            }
        }
        self.persistir_cheats_ligados();
        self.novo_cheat_nome.clear();
        self.novo_cheat_codigo.clear();
        self.avisar(format!("Cheat \"{nome}\" adicionado e ligado"));
    }

    // ---------- Rewind / reiniciar / hardcore ----------

    fn rewind_capturar(s: &mut Sessao) {
        let estado = s.sys.save_state();
        s.rewind_bytes += estado.len();
        s.rewind_ring.push_back(estado);
        // Teto igual ao SDL: 24 MB ou 240 estados.
        while s.rewind_bytes > 24 * 1024 * 1024 || s.rewind_ring.len() > 240 {
            match s.rewind_ring.pop_front() {
                Some(velho) => s.rewind_bytes -= velho.len(),
                None => break,
            }
        }
    }

    /// Volta um passo do anel preservando a bateria atual.
    fn rewind_voltar(&mut self) -> bool {
        let Some(s) = self.sessao.as_mut() else { return false };
        if s.hardcore {
            return false;
        }
        let Some(estado) = s.rewind_ring.pop_back() else {
            return false;
        };
        s.rewind_bytes -= estado.len();
        if !persistencia::restaurar(s.sys.as_mut(), &estado) {
            return false;
        }
        s.sys.set_input(Input::default());
        s.sys.run_frame();
        s.sys.discard_audio();
        s.ghost_prev.clear();
        true
    }

    /// Reinicia o jogo preservando a bateria (grava o .sav
    /// antes, com a proteção de sempre).
    fn reiniciar_jogo(&mut self) {
        let Some(s) = self.sessao.as_mut() else { return };
        gravar_save(s, true);
        let bateria = s.sys.save_ram().to_vec();
        s.sys = make_system_arc(s.rom_bytes.clone(), s.kind);
        if !bateria.is_empty() && s.sys.accepts_save_size(bateria.len()) {
            s.sys.load_save_ram(&bateria);
        }
        s.save_baseline = s.sys.save_ram().to_vec();
        aplicar_cheats(s.sys.as_mut(), &s.cheats, s.hardcore);
        s.rewind_ring.clear();
        s.rewind_bytes = 0;
        s.rewind_desde = 0;
        s.ghost_prev.clear();
        s.pausado = false;
        s.acumulado = Duration::ZERO;
        s.ultimo = Instant::now();
        self.painel_jogo = None;
        self.avisar("Jogo reiniciado");
    }

    /// Liga/desliga o hardcore deste jogo (persiste por jogo
    /// e reinicia, igual ao SDL).
    fn definir_hardcore(&mut self, ligar: bool) {
        if self.sessao.is_none() {
            return;
        }
        if self.cfg_jogo.is_none() {
            self.cfg_jogo = Some(self.cfg_global);
        }
        if let Some(cfg) = self.cfg_jogo.as_mut() {
            cfg.hardcore = ligar;
            if ligar && cfg.velocidade_x10 < 10 {
                cfg.velocidade_x10 = 10;
            }
        }
        self.salvar_cfg_jogo();
        if let Some(s) = self.sessao.as_mut() {
            s.hardcore = ligar;
        }
        self.reiniciar_jogo();
        self.avisar(if ligar {
            "Modo hardcore ligado — sem load, cheats, rewind ou câmera lenta"
        } else {
            "Modo hardcore desligado"
        });
    }
}

fn listar_roms(dir: &Path) -> Vec<RomInfo> {
    let mut out = Vec::new();
    let mut pilha = vec![dir.to_path_buf()];
    while let Some(d) = pilha.pop() {
        let Ok(itens) = std::fs::read_dir(&d) else { continue };
        let inicio = out.len();
        let mut indice = capas_locais::Indice::default();
        for item in itens.flatten() {
            let path = item.path();
            if path.is_dir() {
                if out.len() < 2000 {
                    pilha.push(path);
                }
                continue;
            }
            let ext = path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if ext == "png" && item.file_type().is_ok_and(|t| t.is_file()) {
                indice.incluir(&item.file_name().to_string_lossy(), capas_locais::Fonte::Arquivo(path));
                continue;
            }
            if !matches!(ext.as_str(), "gb" | "gbc" | "gba" | "zip" | "7z") {
                continue;
            }
            let nome = capixaba_emu::covers::clean_title(
                &path.file_name().unwrap_or_default().to_string_lossy(),
            );
            let sistema = match ext.as_str() {
                "gba" => "GBA",
                "gbc" => "GBC",
                "gb" => "GB",
                _ => "ROM",
            };
            out.push(RomInfo {
                capa: None,
                nome: if nome.is_empty() {
                    path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
                } else {
                    nome
                },
                path,
                sistema,
                saf: None,
            });
        }
        for rom in &mut out[inicio..] {
            rom.capa = indice.buscar(&rom.path.file_name().unwrap_or_default().to_string_lossy());
        }
    }
    out.sort_by(|a, b| a.nome.to_lowercase().cmp(&b.nome.to_lowercase()));
    out
}

/// ROMs da pasta concedida pelo SAF (recursivo, via
/// ContentResolver). Erro = permissão revogada ou pasta sumiu.
fn listar_roms_saf(tree_uri: &str) -> Result<Vec<RomInfo>, String> {
    let itens = saf::listar(tree_uri)?;
    let capas = capas_locais::indexar_saf(tree_uri, &itens);
    let mut out = Vec::new();
    for item in itens {
        if item.eh_pasta() {
            continue;
        }
        let ext = item
            .nome
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(ext.as_str(), "gb" | "gbc" | "gba" | "zip" | "7z") {
            continue;
        }
        let nome = capixaba_emu::covers::clean_title(&item.nome);
        let sistema = match ext.as_str() {
            "gba" => "GBA",
            "gbc" => "GBC",
            "gb" => "GB",
            _ => "ROM",
        };
        out.push(RomInfo {
            nome: if nome.is_empty() {
                item.nome.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| item.nome.clone())
            } else {
                nome
            },
            capa: capas.get(&item.parent_doc_id).and_then(|i| i.buscar(&item.nome)),
            path: PathBuf::from("saf").join(&item.nome),
            sistema,
            saf: Some(RomSaf {
                tree_uri: tree_uri.to_string(),
                doc_id: item.doc_id,
                parent_doc_id: item.parent_doc_id,
                arquivo: item.nome,
            }),
        });
    }
    out.sort_by(|a, b| a.nome.to_lowercase().cmp(&b.nome.to_lowercase()));
    Ok(out)
}

fn decodificar_imagem(bytes: &[u8]) -> Option<egui::ColorImage> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info().ok()?;
        let (w, h) = reader.info().size();
        if w > 4096 || h > 4096 || w * h > 4_194_304 { return None; }
        let mut buf = vec![0u8; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut buf).ok()?;
        let (w, h) = (info.width as usize, info.height as usize);
        let px = &buf[..info.buffer_size()];
        let pixels: Vec<Color32> = match info.color_type {
            png::ColorType::Rgba => px
                .chunks_exact(4)
                .map(|c| Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]))
                .collect(),
            png::ColorType::Rgb => px
                .chunks_exact(3)
                .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
                .collect(),
            png::ColorType::GrayscaleAlpha => px
                .chunks_exact(2)
                .map(|c| Color32::from_rgba_unmultiplied(c[0], c[0], c[0], c[1]))
                .collect(),
            png::ColorType::Grayscale => px
                .iter()
                .map(|&g| Color32::from_rgb(g, g, g))
                .collect(),
            _ => return None,
        };
        if pixels.len() != w * h {
            return None;
        }
        return Some(egui::ColorImage::new([w, h], pixels));
    }
    if bytes.starts_with(&[0xFF, 0xD8]) {
        let mut dec = jpeg_decoder::Decoder::new(std::io::Cursor::new(bytes));
        let px = dec.decode().ok()?;
        let info = dec.info()?;
        let (w, h) = (info.width as usize, info.height as usize);
        let pixels: Vec<Color32> = match info.pixel_format {
            jpeg_decoder::PixelFormat::RGB24 => px
                .chunks_exact(3)
                .map(|c| Color32::from_rgb(c[0], c[1], c[2]))
                .collect(),
            jpeg_decoder::PixelFormat::L8 => {
                px.iter().map(|&g| Color32::from_rgb(g, g, g)).collect()
            }
            _ => return None,
        };
        if pixels.len() != w * h {
            return None;
        }
        return Some(egui::ColorImage::new([w, h], pixels));
    }
    None
}

/// "jogo.gba.zip" + "sav" -> "jogo.gba.sav" (troca só a última
/// extensão, igual ao save ao lado do arquivo compactado).
fn nome_com_extensao(arquivo: &str, extensao: &str) -> String {
    match arquivo.rsplit_once('.') {
        Some((base, _)) => format!("{base}.{extensao}"),
        None => format!("{arquivo}.{extensao}"),
    }
}

fn abrir_sessao(rom: &RomInfo, cache_dir: &Path, cfg: &Ajustes) -> Result<Sessao, String> {
    // ROM local lê do arquivo; ROM da pasta concedida lê pelo
    // ContentResolver (SAF) e descompacta dos bytes.
    let loaded = match &rom.saf {
        None => archive::load(&rom.path)?,
        Some(saf_rom) => {
            let uri = saf::uri_documento(&saf_rom.tree_uri, &saf_rom.doc_id)?;
            let bytes = saf::ler(&uri)?;
            archive::load_bytes(&bytes, &rom.path)?
        }
    };
    let kind = detect(&loaded.bytes)
        .ok_or_else(|| format!("{} não parece ROM GB/GBC/GBA", rom.nome))?;
    let rom_bytes = loaded.bytes;
    let mut sys = make_system_arc(rom_bytes.clone(), kind);
    // Vizinhos na pasta concedida (SAF): .sav, .cht e .cheats
    // ao lado da ROM, numa listagem só.
    let vizinhos_saf: Vec<saf::ItemSaf> = match &rom.saf {
        Some(saf_rom) => saf::listar(&saf_rom.tree_uri).unwrap_or_default(),
        None => Vec::new(),
    };
    let ler_vizinho_saf = |nome: &str| -> Option<(String, Vec<u8>)> {
        let saf_rom = rom.saf.as_ref()?;
        let item = vizinhos_saf.iter().find(|i| {
            !i.eh_pasta()
                && i.parent_doc_id == saf_rom.parent_doc_id
                && i.nome.eq_ignore_ascii_case(nome)
        })?;
        let uri = saf::uri_documento(&saf_rom.tree_uri, &item.doc_id).ok()?;
        let dados = saf::ler(&uri).ok()?;
        Some((uri, dados))
    };
    // Save existente: só carrega se o tamanho for aceito pelo
    // core; tamanho estranho = não toca no arquivo.
    let mut sav_uri: Option<String> = None;
    let dados_save: Option<Vec<u8>> = match &rom.saf {
        None => std::fs::read(rom.path.with_extension("sav")).ok(),
        Some(saf_rom) => {
            let nome_sav = nome_com_extensao(&saf_rom.arquivo, "sav");
            ler_vizinho_saf(&nome_sav).map(|(uri, dados)| {
                sav_uri = Some(uri);
                dados
            })
        }
    };
    let mut aviso = String::new();
    if let Some(dados) = dados_save {
        if sys.accepts_save_size(dados.len()) {
            sys.load_save_ram(&dados);
        } else if !dados.is_empty() {
            aviso = format!(
                "save existente com tamanho inesperado ({} bytes) — não carreguei nem vou sobrescrever",
                dados.len()
            );
        }
    }
    let chave = chave_rom(rom);
    // Cheats: banco (cache/cheats ou pasta da ROM), .cht e
    // .cheats manual ao lado da ROM. Validados pelo core;
    // ligados da última sessão voltam ligados (menos hardcore).
    let texto_cht: Option<String> = match &rom.saf {
        None => std::fs::read_to_string(rom.path.with_extension("cht")).ok(),
        Some(saf_rom) => ler_vizinho_saf(&nome_com_extensao(&saf_rom.arquivo, "cht"))
            .and_then(|(_, d)| String::from_utf8(d).ok()),
    };
    let texto_manual: Option<String> = match &rom.saf {
        None => std::fs::read_to_string(rom.path.with_extension("cheats")).ok(),
        Some(saf_rom) => {
            let do_cache = std::fs::read_to_string(
                cache_dir
                    .join("cheats-manual")
                    .join(format!("{}.txt", ajustes::hash_chave(&chave))),
            )
            .ok();
            do_cache.or_else(|| {
                ler_vizinho_saf(&nome_com_extensao(&saf_rom.arquivo, "cheats"))
                    .and_then(|(_, d)| String::from_utf8(d).ok())
            })
        }
    };
    let ligados: Vec<String> = match &rom.saf {
        None => cheats::load_enabled(&rom.path),
        Some(_) => std::fs::read_to_string(
            cache_dir
                .join("cheats-ligados")
                .join(format!("{}.txt", ajustes::hash_chave(&chave))),
        )
        .map(|t| t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect())
        .unwrap_or_default(),
    };
    let lista_cheats = carregar_cheats(
        sys.as_mut(),
        rom,
        kind,
        &rom_bytes,
        cache_dir,
        texto_cht.as_deref(),
        texto_manual.as_deref(),
        &ligados,
        cfg.hardcore,
    );
    // Carregar o savestate mais recente ao abrir (se ligado;
    // nunca no hardcore; bateria atual preservada).
    if cfg.auto_carregar_estado && !cfg.hardcore {
        let mut candidatos: Vec<(u64, u8, PathBuf)> = (1..=8u8)
            .filter_map(|slot| {
                let caminho = caminho_estado(cache_dir, rom, &chave, slot);
                let meta = std::fs::metadata(&caminho).ok()?;
                let modificado = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                Some((modificado, slot, caminho))
            })
            .collect();
        candidatos.sort();
        if let Some((_, slot, caminho)) = candidatos.last() {
            if let Ok(dados) = std::fs::read(caminho) {
                if persistencia::restaurar(sys.as_mut(), &dados) {
                    aviso = format!("Estado {slot} carregado ao iniciar");
                } else if aviso.is_empty() {
                    aviso = "Estado guardado inválido — início normal".into();
                }
            }
        }
    }
    let baseline = sys.save_ram().to_vec();
    Ok(Sessao {
        sys,
        nome: rom.nome.clone(),
        sistema: match kind {
            Kind::Gb => "GB",
            Kind::Gbc => "GBC",
            Kind::Gba => "GBA",
        },
        kind,
        rom_bytes,
        chave,
        rom_path: rom.path.clone(),
        saf: rom.saf.clone(),
        cheats: lista_cheats,
        cheat_backup_done: false,
        hardcore: cfg.hardcore,
        rewind_ring: VecDeque::new(),
        rewind_bytes: 0,
        rewind_desde: 0,
        ghost_prev: Vec::new(),
        fb_scratch: Vec::new(),
        upscale_scratch: Vec::new(),
        lut: None,
        lut_params: None,
        filtro_textura: None,
        filtro_chave: (0, 0, 0, 0),
        frameskip_contador: 0,
        sav_uri,
        textura: None,
        ultimo: Instant::now(),
        acumulado: Duration::ZERO,
        pausado: false,
        save_baseline: baseline,
        ultimo_save: Instant::now(),
        aviso,
        fps_contagem: 0,
        fps_desde: Instant::now(),
        fps: 0.0,
        audio: audio::Saida::abrir(cfg.latencia_audio_ms),
        input_anterior: Input::default(),
        ultima_vibracao: Instant::now() - Duration::from_secs(1),
    })
}

/// Onde mora o savestate do slot: ao lado da ROM quando ela é
/// arquivo local (mesmo nome do frontend SDL: `jogo.state1`),
/// e no cache/dados do app quando a ROM é do SAF (a pasta
/// concedida não vira depósito de estados/miniaturas).
fn caminho_estado(cache_dir: &Path, rom: &RomInfo, chave: &str, slot: u8) -> PathBuf {
    match &rom.saf {
        None => rom.path.with_extension(format!("state{slot}")),
        Some(_) => cache_dir
            .join("estados")
            .join(ajustes::hash_chave(chave))
            .join(format!("slot{slot}.state")),
    }
}

fn caminho_miniatura(cache_dir: &Path, rom: &RomInfo, chave: &str, slot: u8) -> PathBuf {
    match &rom.saf {
        None => rom.path.with_extension(format!("state{slot}.png")),
        Some(_) => cache_dir
            .join("estados")
            .join(ajustes::hash_chave(chave))
            .join(format!("slot{slot}.png")),
    }
}

/// Monta a lista de cheats do jogo validando cada entrada no
/// core (código que o motor não executa descarta a entrada).
/// Manual (.cheats) sobrescreve banco/.cht em nome igual.
#[allow(clippy::too_many_arguments)]
fn carregar_cheats(
    sys: &mut dyn System,
    rom: &RomInfo,
    kind: Kind,
    rom_bytes: &[u8],
    cache_dir: &Path,
    texto_cht: Option<&str>,
    texto_manual: Option<&str>,
    ligados: &[String],
    hardcore: bool,
) -> Vec<CheatEntry> {
    let mut lista: Vec<CheatEntry> = Vec::new();
    // Banco: cache do app (banco extraído) e pasta da ROM local.
    let mut dirs = vec![cache_dir.join("cheats")];
    if rom.saf.is_none() {
        if let Some(pai) = rom.path.parent() {
            dirs.push(pai.join("cheats"));
        }
    }
    #[cfg(not(target_os = "android"))]
    dirs.extend(cheats::bank_dirs(&rom.path));
    let banco = cheats::load_bank_from(&dirs, rom_bytes, kind, &rom.path);
    #[cfg(target_os = "android")]
    let banco = if banco.is_empty() {
        banco_android::buscar(rom_bytes, kind, &rom.path)
    } else {
        banco
    };
    for entry in banco {
        let codes: Vec<&str> = entry.codes.iter().map(String::as_str).collect();
        if sys.configure_cheats(&codes) {
            lista.push(entry);
        }
    }
    if let Some(texto) = texto_cht {
        for entry in cheats::parse_cht(texto, kind) {
            if lista.iter().any(|c| c.name == entry.name) {
                continue;
            }
            let codes: Vec<&str> = entry.codes.iter().map(String::as_str).collect();
            if sys.configure_cheats(&codes) {
                lista.push(entry);
            }
        }
    }
    if let Some(texto) = texto_manual {
        for linha in texto.lines() {
            let (codigo, nome) = match linha.split_once('#') {
                Some((c, n)) if !n.trim().is_empty() => (c.trim(), n.trim()),
                _ => (linha.trim(), linha.trim()),
            };
            if codigo.is_empty() {
                continue;
            }
            let Some(normalizado) = cheats::normalize_code(codigo, kind) else {
                continue;
            };
            if sys.configure_cheats(&[&normalizado]) {
                lista.retain(|c| c.name != nome);
                lista.push(CheatEntry {
                    name: nome.to_owned(),
                    codes: vec![normalizado],
                    on: false,
                    manual: true,
                });
            }
        }
    }
    for entry in &mut lista {
        entry.on = ligados.iter().any(|n| n == &entry.name);
    }
    aplicar_cheats(sys, &lista, hardcore);
    lista
}

fn aplicar_cheats(sys: &mut dyn System, lista: &[CheatEntry], hardcore: bool) {
    if hardcore {
        sys.configure_cheats(&[]);
        return;
    }
    let ativos: Vec<&str> = lista
        .iter()
        .filter(|c| c.on)
        .flat_map(|c| c.codes.iter().map(String::as_str))
        .collect();
    sys.configure_cheats(&ativos);
}

/// Grava o .sav se mudou. Proteção: backup do existente em
/// .sav.bak antes de qualquer sobrescrita; escrita via
/// temporário + rename; se o backup falhar, não sobrescreve.
fn gravar_save(s: &mut Sessao, forcado: bool) {
    let atual = s.sys.save_ram();
    if atual.is_empty() || atual == s.save_baseline.as_slice() {
        return;
    }
    if !forcado && s.ultimo_save.elapsed() < Duration::from_secs(5) {
        return;
    }
    if s.saf.is_some() {
        gravar_save_saf(s);
        return;
    }
    let sav = s.rom_path.with_extension("sav");
    // Save com tamanho que o core não aceita: nunca sobrescrever.
    if let Ok(meta) = std::fs::metadata(&sav) {
        if !s.sys.accepts_save_size(meta.len() as usize) && meta.len() > 0 {
            return;
        }
        let bak = s.rom_path.with_extension("sav.bak");
        if std::fs::read(&sav)
            .and_then(|bytes| capixaba_emu::write_atomic(&bak, &bytes))
            .is_err()
        {
            s.aviso = "não consegui fazer backup do save; gravação adiada".into();
            return;
        }
    }
    let dados = atual.to_vec();
    if capixaba_emu::write_atomic(&sav, &dados).is_ok() {
        s.save_baseline = dados;
        s.ultimo_save = Instant::now();
    } else {
        s.aviso = "falha ao gravar o save".into();
    }
}

/// Grava o .sav na pasta concedida (SAF), mesma regra do local:
/// backup .sav.bak antes de sobrescrever, tamanho estranho nunca
/// é sobrescrito, e se o backup falhar não grava. O SAF não tem
/// rename atômico garantido: escrevemos num temporário ao lado,
/// conferimos o tamanho relendo, e só então copiamos por cima do
/// .sav (o backup já existe nesse ponto) e apagamos o temporário.
fn gravar_save_saf(s: &mut Sessao) {
    let Some(saf_rom) = s.saf.clone() else { return };
    let dados = s.sys.save_ram().to_vec();
    let nome_sav = nome_com_extensao(&saf_rom.arquivo, "sav");
    // Estado atual da pasta (o .sav pode ter nascido nesta sessão).
    let itens = match saf::listar(&saf_rom.tree_uri) {
        Ok(itens) => itens,
        Err(e) => {
            s.aviso = format!("save não gravado: {e}");
            return;
        }
    };
    let vizinho = |nome: &str| {
        itens.iter().find(|i| {
            !i.eh_pasta()
                && i.parent_doc_id == saf_rom.parent_doc_id
                && i.nome.eq_ignore_ascii_case(nome)
        })
    };
    let existente = vizinho(&nome_sav);
    if let Some(item) = existente {
        if item.tamanho > 0 && !s.sys.accepts_save_size(item.tamanho as usize) {
            return; // tamanho estranho: nunca sobrescrever
        }
        // Backup antes de qualquer sobrescrita.
        let nome_bak = nome_com_extensao(&saf_rom.arquivo, "sav.bak");
        let backup_ok = (|| -> Result<(), String> {
            let uri_sav = saf::uri_documento(&saf_rom.tree_uri, &item.doc_id)?;
            let conteudo = saf::ler(&uri_sav)?;
            let uri_bak = match vizinho(&nome_bak) {
                Some(bak) => saf::uri_documento(&saf_rom.tree_uri, &bak.doc_id)?,
                None => saf::criar(
                    &saf_rom.tree_uri,
                    &saf_rom.parent_doc_id,
                    "application/octet-stream",
                    &nome_bak,
                )?,
            };
            saf::escrever(&uri_bak, &conteudo)
        })();
        if let Err(e) = backup_ok {
            s.aviso = format!("não consegui fazer backup do save ({e}); gravação adiada");
            return;
        }
    }
    // Temporário ao lado + conferência + cópia por cima.
    let nome_tmp = format!("{nome_sav}.tmp");
    let resultado = (|| -> Result<String, String> {
        if let Some(tmp) = vizinho(&nome_tmp) {
            let uri_tmp = saf::uri_documento(&saf_rom.tree_uri, &tmp.doc_id)?;
            let _ = saf::apagar(&uri_tmp);
        }
        let uri_tmp = saf::criar(
            &saf_rom.tree_uri,
            &saf_rom.parent_doc_id,
            "application/octet-stream",
            &nome_tmp,
        )?;
        saf::escrever(&uri_tmp, &dados)?;
        let relido = saf::ler(&uri_tmp)?;
        if relido != dados {
            let _ = saf::apagar(&uri_tmp);
            return Err("temporário do save não conferiu".into());
        }
        let uri_sav = match existente {
            Some(item) => saf::uri_documento(&saf_rom.tree_uri, &item.doc_id)?,
            None => saf::criar(
                &saf_rom.tree_uri,
                &saf_rom.parent_doc_id,
                "application/octet-stream",
                &nome_sav,
            )?,
        };
        saf::escrever(&uri_sav, &dados)?;
        let _ = saf::apagar(&uri_tmp);
        Ok(uri_sav)
    })();
    match resultado {
        Ok(uri_sav) => {
            s.sav_uri = Some(uri_sav);
            s.save_baseline = dados;
            s.ultimo_save = Instant::now();
        }
        Err(e) => s.aviso = format!("falha ao gravar o save: {e}"),
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.desenhar(ctx);
    }
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.fechar_sessao();
    }
}

impl App {
    /// Voltar do Android (voltar.txt da MainActivity, que não
    /// fecha a Activity): age conforme a tela, antes de
    /// renderizar. Jogando abre o diálogo de sair; na home
    /// fecha o app de verdade.
    fn processar_voltar_android(&mut self) {
        if !saf::consumir_voltar(&self.cache_dir) {
            return;
        }
        self.ultimo_voltar_android = Some(Instant::now());
        if self.privacidade {
            self.privacidade = false;
            return;
        }
        let acao = decidir_voltar(EstadoVoltar {
            jogando: self.sessao.is_some(),
            dialogo_sair: self.dialogo_sair,
            painel_aberto: self.painel_jogo.is_some(),
            editando: self.editando,
            busca_capa: self.busca_capa.is_some(),
            escolhendo_pasta: self.escolhendo_pasta,
            busca_aberta: self.busca_aberta,
            aba_inicio: self.aba == Aba::Inicio,
        });
        match acao {
            AcaoVoltar::FecharDialogoSair => self.dialogo_sair = false,
            AcaoVoltar::FecharPainel => {
                self.painel_jogo = None;
                self.confirmacao = None;
            }
            AcaoVoltar::SairEditor => {
                self.editando = false;
                self.arrasto = None;
                salvar_layouts(&self.cache_dir, &self.layouts);
            }
            AcaoVoltar::PedirSair => self.pedir_sair(),
            AcaoVoltar::FecharBuscaCapa => self.busca_capa = None,
            AcaoVoltar::FecharSeletorPasta => self.escolhendo_pasta = false,
            AcaoVoltar::FecharBusca => {
                self.busca_aberta = false;
                self.busca.clear();
            }
            AcaoVoltar::VoltarInicio => self.aba = Aba::Inicio,
            AcaoVoltar::FecharApp => {
                let _ = saf::fechar_app();
            }
        }
    }

    pub fn desenhar(&mut self, ctx: &egui::Context) {
        if self.privacidade {
            if saf::consumir_voltar(&self.cache_dir) || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.privacidade = false;
                return;
            }
            egui::CentralPanel::default().show(ctx, |ui| {
                if ui.button("← Voltar").clicked() { self.privacidade = false; }
                ui.heading("Política de privacidade");
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.set_max_width(720.0);
                    for bloco in include_str!("../../docs/privacidade-retronox.txt").split("\n\n") {
                        ui.add_space(12.0);
                        if let Some((titulo, texto)) = bloco.trim().split_once('\n') {
                            ui.strong(titulo);
                            ui.label(texto);
                        } else {
                            ui.label(bloco);
                        }
                    }
                });
            });
            return;
        }
        self.frames += 1;
        if let Some(i) = self.remapeando {
            let tecla = ctx.input(|inp| inp.events.iter().find_map(|e| match e {
                egui::Event::Key { key, pressed: true, .. } => Some(*key), _ => None }));
            if let Some(tecla) = tecla {
                if tecla != egui::Key::Escape {
                    self.teclas[i] = tecla;
                    salvar_teclas(&self.cache_dir, &self.teclas);
                    self.mensagem = format!("Tecla remapeada: {tecla:?}");
                }
                self.remapeando = None;
            }
        }
        self.processar_voltar_android();
        #[cfg(target_os = "android")]
        self.verificar_resultado_saf();
        #[cfg(not(target_os = "android"))]
        self.verificar_pasta_desktop();
        ctx.request_repaint();
        // Multitouch: acompanha cada dedo pelo id.
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Touch { id, pos, phase, .. } = e {
                    match phase {
                        egui::TouchPhase::Start | egui::TouchPhase::Move => {
                            self.toques.insert(id.0, *pos);
                        }
                        egui::TouchPhase::End | egui::TouchPhase::Cancel => {
                            self.toques.remove(&id.0);
                        }
                    }
                }
            }
        });
        self.screenshot_se_pedido(ctx);
        // Tema (Ajustes > Aparência): claro/escuro/sistema,
        // aplicado em todas as telas via paleta.
        let escuro = match self.cfg_global.tema {
            Tema::Claro => false,
            Tema::Escuro => true,
            Tema::Sistema => ctx.system_theme() == Some(egui::Theme::Dark),
        };
        definir_paleta(escuro);
        ctx.set_theme(if escuro { egui::Theme::Dark } else { egui::Theme::Light });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(pal().fundo))
            .show(ctx, |ui| {
                let area = ui.max_rect();
                if self.sessao.is_some() {
                    self.tela_jogo(ui, area);
                } else if self.busca_capa.is_some() {
                    self.tela_busca_capa(ui, area);
                } else if self.escolhendo_pasta {
                    self.seletor_pasta(ui, area);
                } else {
                    self.biblioteca(ui, area);
                }
            });
    }

    fn screenshot_se_pedido(&mut self, ctx: &egui::Context) {
        let Ok(caminho) = std::env::var("CAPIXABA_SHOT") else { return };
        if self.frames == 40 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
        }
        let imagem = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                egui::Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = imagem {
            let [w, h] = img.size;
            let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
            for p in &img.pixels {
                ppm.extend_from_slice(&[p.r(), p.g(), p.b()]);
            }
            let _ = std::fs::write(&caminho, ppm);
            std::process::exit(0);
        }
    }


    /// Alternativa ao SAF (PC ou falha do seletor do Android):
    /// navega pelas pastas locais acessíveis. No Android o
    /// caminho principal é o seletor do sistema, botão abaixo.
    fn seletor_pasta(&mut self, ui: &mut egui::Ui, area: Rect) {
        let p = ui.painter().clone();
        let margem = 20.0;
        p.text(Pos2::new(area.left() + margem, area.top() + 40.0),
            Align2::LEFT_CENTER, "Pasta de jogos", FontId::proportional(26.0), pal().texto);
        p.text(Pos2::new(area.left() + margem, area.top() + 68.0),
            Align2::LEFT_CENTER,
            texto_que_cabe(&p, &self.pasta_atual.display().to_string(),
                FontId::proportional(13.0), area.width() - margem * 2.0),
            FontId::proportional(13.0), TURQUESA);
        let qtd = listar_roms(&self.pasta_atual).len();
        p.text(Pos2::new(area.left() + margem, area.top() + 90.0),
            Align2::LEFT_CENTER,
            format!("{qtd} ROM(s) nesta pasta e subpastas"),
            FontId::proportional(13.0), pal().fraco);
        if !self.erro_pasta.is_empty() {
            p.text(Pos2::new(area.left() + margem, area.top() + 112.0),
                Align2::LEFT_CENTER,
                texto_que_cabe(&p, &self.erro_pasta, FontId::proportional(12.5),
                    area.width() - margem * 2.0),
                FontId::proportional(12.5), ROSA_B);
        }
        // Botão principal: seletor de pasta do Android (SAF)
        let saf_rect = Rect::from_min_size(
            Pos2::new(area.left() + margem, area.top() + 126.0),
            Vec2::new(area.width() - margem * 2.0, 44.0),
        );
        let resp_saf = ui.interact(saf_rect, egui::Id::new("seletor-android"), Sense::click());
        p.rect_filled(saf_rect, 22.0, TURQUESA);
        p.text(saf_rect.center(), Align2::CENTER_CENTER,
            "Selecionar pelo Android (Arquivos)", FontId::proportional(15.0),
            Color32::from_rgb(10, 40, 38));
        if resp_saf.clicked() {
            self.selecionar_pasta();
        }
        // Atalhos locais (alternativa)
        let atalhos = [
            ("Pasta do app", self.pasta_padrao.clone()),
        ];
        let mut navegar: Option<PathBuf> = None;
        for (i, (rotulo, destino)) in atalhos.iter().enumerate() {
            let atalho_w = ((area.width() - margem * 2.0 - 10.0) / 2.0).min(146.0);
            let r = Rect::from_min_size(
                Pos2::new(area.left() + margem + i as f32 * (atalho_w + 10.0),
                    area.top() + 182.0),
                Vec2::new(atalho_w, 34.0));
            let resp = ui.interact(r, egui::Id::new(("atalho-pasta", i)), Sense::click());
            p.rect_filled(r, 17.0, pal().superficie);
            p.text(r.center(), Align2::CENTER_CENTER, *rotulo, FontId::proportional(13.0), pal().texto);
            if resp.clicked() {
                navegar = Some(destino.clone());
            }
        }
        // Lista de subpastas (ou o erro de leitura, plainly)
        let topo = area.top() + 230.0;
        let rodape = area.bottom() - 76.0;
        let mut entradas: Vec<(String, PathBuf)> = Vec::new();
        if let Some(pai) = self.pasta_atual.parent().filter(|p| p.starts_with(&self.pasta_padrao)) {
            entradas.push((".. (voltar)".to_string(), pai.to_path_buf()));
        }
        match std::fs::read_dir(&self.pasta_atual) {
            Ok(itens) => {
                self.erro_pasta.clear();
                let mut pastas: Vec<(String, PathBuf)> = itens
                    .flatten()
                    .filter(|i| i.path().is_dir())
                    .map(|i| (i.file_name().to_string_lossy().into_owned(), i.path()))
                    .collect();
                pastas.sort_by(|a, b| a.0.to_lowercase().cmp(&b.0.to_lowercase()));
                entradas.extend(pastas);
            }
            Err(e) => {
                self.erro_pasta = format!(
                    "Sem acesso a esta pasta ({e}). O Android pode bloquear fora da pasta do app."
                );
            }
        }
        ui.add_space(topo - area.top());
        egui::ScrollArea::vertical()
            .max_height(rodape - topo)
            .show(ui, |ui| {
                let (rect_total, _) = ui.allocate_exact_size(
                    Vec2::new(area.width() - margem * 2.0, entradas.len() as f32 * 48.0),
                    Sense::hover(),
                );
                let rect_total = rect_total.translate(Vec2::new(margem, 0.0));
                let p = ui.painter().clone();
                for (i, (nome, caminho)) in entradas.iter().enumerate() {
                    let r = Rect::from_min_size(
                        Pos2::new(rect_total.left(), rect_total.top() + i as f32 * 48.0),
                        Vec2::new(rect_total.width(), 42.0),
                    );
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let resp = ui.interact(r, egui::Id::new(("pasta", caminho)), Sense::click());
                    p.rect_filled(r, 12.0, if resp.is_pointer_button_down_on() {
                        pal().lavanda_clara
                    } else {
                        pal().superficie_clara
                    });
                    p.text(Pos2::new(r.left() + 16.0, r.center().y),
                        Align2::LEFT_CENTER,
                        texto_que_cabe(&p, nome, FontId::proportional(15.0),
                            r.width() - 56.0),
                        FontId::proportional(15.0), pal().texto);
                    p.text(Pos2::new(r.right() - 16.0, r.center().y),
                        Align2::RIGHT_CENTER, "›", FontId::proportional(20.0), pal().fraco);
                    if resp.clicked() {
                        navegar = Some(caminho.clone());
                    }
                }
            });
        if let Some(destino) = navegar {
            self.pasta_atual = destino;
            self.erro_pasta.clear();
        }
        // Rodapé: cancelar / usar esta pasta
        let cancelar = Rect::from_min_size(
            Pos2::new(area.left() + margem, area.bottom() - 62.0), Vec2::new(120.0, 42.0));
        let usar = Rect::from_min_size(
            Pos2::new(area.right() - margem - 180.0, area.bottom() - 62.0), Vec2::new(180.0, 42.0));
        let resp_cancelar = ui.interact(cancelar, egui::Id::new("pasta-cancelar"), Sense::click());
        let resp_usar = ui.interact(usar, egui::Id::new("pasta-usar"), Sense::click());
        p.rect_filled(cancelar, 21.0, pal().superficie);
        p.text(cancelar.center(), Align2::CENTER_CENTER, "Cancelar", FontId::proportional(14.0), pal().texto);
        p.rect_filled(usar, 21.0, TURQUESA_ESCURO);
        p.text(usar.center(), Align2::CENTER_CENTER, "Usar esta pasta", FontId::proportional(15.0), Color32::WHITE);
        if resp_cancelar.clicked() {
            self.escolhendo_pasta = false;
        }
        if resp_usar.clicked() {
            if let Err(e) = self.usar_pasta_local(self.pasta_atual.clone()) {
                self.erro_pasta = e;
            }
        }
    }


    fn abrir_busca_capa(&mut self, rom: RomInfo) {
        self.busca_capa = Some(BuscaCapa {
            texto: rom.nome.clone(),
            rom,
            resultados: Vec::new(),
            buscando: false,
            erro: String::new(),
            rx: None,
        });
    }

    /// Screenshot/teste: busca de capa com resultados de exemplo.
    pub fn abrir_busca_capa_teste(&mut self) {
        let rom = self.roms.first().cloned().unwrap_or(RomInfo {
            capa: None,
            path: PathBuf::from("jogo.gba"),
            nome: "Jogo".into(),
            sistema: "GBA",
            saf: None,
        });
        self.abrir_busca_capa(rom);
        if let Some(b) = self.busca_capa.as_mut() {
            b.resultados = [
                "Legend of Zelda, The - The Minish Cap (USA)",
                "Legend of Zelda, The - The Minish Cap (Europe)",
                "Legend of Zelda, The - A Link to the Past (USA)",
                "Metroid Fusion (USA)",
                "Pokemon - FireRed Version (USA)",
                "Final Fantasy VI Advance (USA)",
            ]
            .iter()
            .map(|nome| ResultadoCapa {
                cand: CoverCandidate {
                    name: nome.to_string(),
                    system_dir: "Nintendo - Game Boy Advance".into(),
                    sub: "gba".into(),
                    repo: "Nintendo_-_Game_Boy_Advance".into(),
                },
                bytes: None,
                textura: None,
            })
            .collect();
        }
    }

    fn iniciar_busca_capa(&mut self) {
        let searcher = self.gerenciador_capas().searcher();
        let Some(busca) = self.busca_capa.as_mut() else { return };
        if busca.buscando {
            return;
        }
        busca.buscando = true;
        busca.erro.clear();
        busca.resultados.clear();
        let rom = busca.rom.path.clone();
        let texto = busca.texto.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        busca.rx = Some(rx);
        std::thread::spawn(move || {
            let candidatos = searcher.search(&rom, &texto);
            if candidatos.is_empty() {
                let _ = tx.send(Err(
                    "Nenhuma capa encontrada com esse nome. Tente o nome em inglês."
                        .to_string(),
                ));
                return;
            }
            // Miniaturas dos primeiros resultados.
            let resultados = candidatos
                .into_iter()
                .take(12)
                .map(|cand| {
                    let bytes = searcher.fetch_candidate(&cand);
                    (cand, bytes)
                })
                .collect();
            let _ = tx.send(Ok(resultados));
        });
    }

    /// Tela "Buscar capa": campo de nome + resultados com
    /// miniatura pra escolher; escolhida salva no cache
    /// associada à ROM e nunca é apagada/sobrescrita depois.
    fn tela_busca_capa(&mut self, ui: &mut egui::Ui, area: Rect) {
        // Resultado da thread de busca.
        let mut chegou: Option<Result<Vec<(CoverCandidate, Option<Vec<u8>>)>, String>> = None;
        if let Some(busca) = self.busca_capa.as_mut() {
            if let Some(rx) = &busca.rx {
                if let Ok(msg) = rx.try_recv() {
                    chegou = Some(msg);
                }
            }
        }
        if let Some(msg) = chegou {
            if let Some(busca) = self.busca_capa.as_mut() {
                busca.buscando = false;
                busca.rx = None;
                match msg {
                    Ok(resultados) => {
                        busca.resultados = resultados
                            .into_iter()
                            .map(|(cand, bytes)| ResultadoCapa { cand, bytes, textura: None })
                            .collect();
                    }
                    Err(e) => busca.erro = e,
                }
            }
        }
        let p = ui.painter().clone();
        let margem = 20.0;
        let Some(busca) = self.busca_capa.as_mut() else { return };
        p.text(Pos2::new(area.left() + margem, area.top() + 40.0),
            Align2::LEFT_CENTER, "Buscar capa", FontId::proportional(26.0), pal().texto);
        p.text(Pos2::new(area.left() + margem, area.top() + 68.0),
            Align2::LEFT_CENTER,
            texto_que_cabe(&p, &format!("para {}", busca.rom.nome),
                FontId::proportional(14.0), area.width() - margem * 2.0),
            FontId::proportional(14.0), pal().fraco);
        // Campo + botão Buscar + Voltar
        let campo = Rect::from_min_size(
            Pos2::new(area.left() + margem, area.top() + 88.0),
            Vec2::new(area.width() - margem * 2.0 - 104.0, 40.0),
        );
        let mut enter = false;
        ui.scope_builder(egui::UiBuilder::new().max_rect(campo), |ui| {
            let resp = ui.add_sized(
                campo.size(),
                egui::TextEdit::singleline(&mut busca.texto)
                    .hint_text(egui::RichText::new("Nome do jogo (em inglês acha mais)")
                        .color(pal().fraco))
                    .text_color(pal().texto),
            );
            enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        });
        let botao_buscar = Rect::from_min_size(
            Pos2::new(campo.right() + 10.0, area.top() + 88.0), Vec2::new(94.0, 40.0));
        let resp_buscar = ui.interact(botao_buscar, egui::Id::new("capa-buscar"), Sense::click());
        p.rect_filled(botao_buscar, 20.0, TURQUESA_ESCURO);
        p.text(botao_buscar.center(), Align2::CENTER_CENTER,
            if busca.buscando { "Buscando…" } else { "Buscar" },
            FontId::proportional(14.0), Color32::WHITE);
        let voltar = Rect::from_min_size(
            Pos2::new(area.left() + margem, area.bottom() - 62.0), Vec2::new(110.0, 42.0));
        let resp_voltar = ui.interact(voltar, egui::Id::new("capa-voltar"), Sense::click());
        p.rect_filled(voltar, 21.0, pal().superficie);
        p.text(voltar.center(), Align2::CENTER_CENTER, "Voltar", FontId::proportional(14.0), pal().texto);
        if resp_voltar.clicked() {
            self.busca_capa = None;
            return;
        }
        if resp_buscar.clicked() || enter {
            self.iniciar_busca_capa();
            return;
        }
        if !busca.erro.is_empty() {
            p.text(Pos2::new(area.center().x, area.top() + 160.0),
                Align2::CENTER_CENTER,
                texto_que_cabe(&p, &busca.erro, FontId::proportional(13.5),
                    area.width() - margem * 2.0),
                FontId::proportional(13.5), ROSA_B);
        } else if busca.buscando {
            p.text(Pos2::new(area.center().x, area.top() + 160.0),
                Align2::CENTER_CENTER, "Procurando no catálogo…",
                FontId::proportional(14.0), pal().fraco);
        } else if busca.resultados.is_empty() {
            p.text(Pos2::new(area.center().x, area.top() + 160.0),
                Align2::CENTER_CENTER,
                "Digite o nome e toque em Buscar. Toque numa capa pra usar ela.",
                FontId::proportional(13.5), pal().fraco);
        }
        // Grade de resultados com miniatura.
        let topo = area.top() + 142.0;
        let cols = if area.width() > area.height() { 4 } else { 3 };
        let gap = 14.0;
        let largura = (area.width() - margem * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
        let altura = largura;
        let mut escolhida: Option<usize> = None;
        ui.add_space(topo - area.top());
        egui::ScrollArea::vertical()
            .max_height(area.bottom() - 76.0 - topo)
            .show(ui, |ui| {
                let linhas = (busca.resultados.len() + cols - 1) / cols;
                let (rect_total, _) = ui.allocate_exact_size(
                    Vec2::new(area.width() - margem * 2.0, linhas as f32 * (altura + 40.0)),
                    Sense::hover(),
                );
                let rect_total = rect_total.translate(Vec2::new(margem, 0.0));
                let p = ui.painter().clone();
                for (i, resultado) in busca.resultados.iter_mut().enumerate() {
                    let x = rect_total.left() + (i % cols) as f32 * (largura + gap);
                    let y = rect_total.top() + (i / cols) as f32 * (altura + 40.0);
                    let capa = Rect::from_min_size(Pos2::new(x, y), Vec2::new(largura, altura));
                    if !ui.is_rect_visible(capa) {
                        continue;
                    }
                    if resultado.textura.is_none() {
                        if let Some(bytes) = &resultado.bytes {
                            if let Some(img) = decodificar_imagem(bytes) {
                                resultado.textura = Some(ui.ctx().load_texture(
                                    format!("busca-capa-{i}"),
                                    img,
                                    egui::TextureOptions::LINEAR,
                                ));
                            }
                        }
                    }
                    let resp = ui.interact(capa, egui::Id::new(("resultado-capa", i)), Sense::click());
                    p.rect_filled(capa.translate(Vec2::new(0.0, 5.0)), 14.0, Color32::from_black_alpha(110));
                    match &resultado.textura {
                        Some(tex) => {
                            let uv = uv_cover(tex.size_vec2(), capa.size());
                            p.image(tex.id(), capa, uv, Color32::WHITE);
                        }
                        None => {
                            let (c1, c2) = cores_do_nome(&resultado.cand.name);
                            gradiente_vertical(&p, capa, 14.0, c1, c2);
                            p.text(capa.center(), Align2::CENTER_CENTER,
                                if resultado.bytes.is_some() { "?" } else { "sem imagem" },
                                FontId::proportional(13.0), Color32::from_white_alpha(210));
                        }
                    }
                    p.rect_stroke(capa, 14.0,
                        Stroke::new(1.0, Color32::from_white_alpha(40)), StrokeKind::Inside);
                    p.text(Pos2::new(capa.left() + 2.0, capa.bottom() + 11.0),
                        Align2::LEFT_CENTER,
                        texto_que_cabe(&p, &resultado.cand.name,
                            FontId::proportional(11.5), capa.width()),
                        FontId::proportional(11.5), pal().texto);
                    if resp.clicked() {
                        escolhida = Some(i);
                    }
                }
            });
        if let Some(i) = escolhida {
            let (rom, cand, bytes) = {
                let busca = self.busca_capa.as_ref().unwrap();
                let r = &busca.resultados[i];
                (busca.rom.clone(), r.cand.clone(), r.bytes.clone())
            };
            match bytes {
                Some(bytes) => {
                    let searcher = self.gerenciador_capas().searcher();
                    if searcher.save_chosen(&rom.path, &cand, &bytes) {
                        self.texturas_capa.remove(&rom.path);
                        self.capas_falhas.remove(&rom.path);
                        self.capas_sem.remove(&rom.path);
                        self.capas_pedidas.remove(&rom.path);
                        self.mensagem = format!("Capa salva para {}", rom.nome);
                        self.busca_capa = None;
                    } else if let Some(busca) = self.busca_capa.as_mut() {
                        busca.erro = "Não consegui salvar a capa escolhida.".into();
                    }
                }
                None => {
                    if let Some(busca) = self.busca_capa.as_mut() {
                        busca.erro = "Essa capa não baixou; escolha outra.".into();
                    }
                }
            }
        }
    }

    /// Home concepção 2: lavanda e menta claro, premium.
    /// Vazio = cartucho ilustrado + escolher pasta (SAF);
    /// cheia = "Continuar jogando" + grade com favoritos.
    fn biblioteca(&mut self, ui: &mut egui::Ui, area: Rect) {
        self.locais.atualizar(ui.ctx());
        // Capas que terminaram de baixar: invalida textura/falha;
        // falha automática marca pra oferecer "Buscar capa".
        {
            let done = self.gerenciador_capas().poll();
            for (rom, ok) in done {
                self.capas_pedidas.remove(&rom);
                if ok {
                    self.texturas_capa.remove(&rom);
                    self.capas_falhas.remove(&rom);
                    self.capas_sem.remove(&rom);
                } else {
                    self.capas_sem.insert(rom);
                }
            }
        }
        // Download automático de todas as capas ao abrir a
        // biblioteca (gerenciador limita 2 por vez e deduplica).
        {
            let pendentes: Vec<PathBuf> = self
                .roms
                .iter()
                .filter(|r| !self.locais.preferir(r.capa.as_ref()))
                .map(|r| r.path.clone())
                .filter(|path| {
                    !self.capas_sem.contains(path)
                        && !self.capas_pedidas.contains(path)
                        && !self.texturas_capa.contains_key(path)
                })
                .collect();
            for path in pendentes {
                self.gerenciador_capas().request(&path);
                if self.gerenciador_capas().downloading(&path) {
                    self.capas_pedidas.insert(path);
                }
            }
        }
        let p = ui.painter().clone();
        // Fundo lavanda com manchas suaves (arte concepção 2).
        gradiente_vertical(&p, area, 0.0, pal().fundo_topo, pal().fundo);
        p.circle_filled(
            Pos2::new(area.right() - 30.0, area.top() + 190.0),
            130.0,
            pal().mancha_lavanda,
        );
        p.circle_filled(
            Pos2::new(area.left() + 10.0, area.bottom() - 210.0),
            110.0,
            pal().mancha_menta,
        );
        let margem = 20.0;
        let nav_h = 64.0;
        let conteudo = Rect::from_min_max(area.min, Pos2::new(area.right(), area.bottom() - nav_h));

        // Cabeçalho: logo + nome + engrenagem (Ajustes).
        desenhar_logo(&p, Pos2::new(area.left() + margem + 19.0, area.top() + 36.0), 38.0);
        let nome_x = area.left() + margem + 50.0;
        p.text(Pos2::new(nome_x, area.top() + 36.0), Align2::LEFT_CENTER,
            "Retro", FontId::proportional(21.0), pal().titulo);
        let larg = p.layout_no_wrap("Retro".into(), FontId::proportional(21.0), pal().titulo).size().x;
        p.text(Pos2::new(nome_x + larg, area.top() + 36.0), Align2::LEFT_CENTER,
            "Nox", FontId::proportional(21.0), pal().verde_texto);
        let engrenagem = Rect::from_center_size(
            Pos2::new(area.right() - margem - 20.0, area.top() + 36.0), Vec2::splat(40.0));
        let resp_eng = ui.interact(engrenagem, egui::Id::new("home-ajustes"), Sense::click());
        p.circle_filled(engrenagem.center(), 20.0, pal().card);
        p.circle_stroke(engrenagem.center(), 20.0, Stroke::new(1.0, pal().lavanda_clara));
        p.text(engrenagem.center(), Align2::CENTER_CENTER, "⚙", FontId::proportional(19.0), pal().titulo);
        if resp_eng.clicked() {
            self.aba = Aba::Ajustes;
            self.busca_aberta = false;
        }
        // Busca: só a lupa no topo, perto da engrenagem. Tocando
        // abre o campinho expandindo; fechada, a home fica limpa
        // (nada de caixa grande/pílula na biblioteca).
        let mut conteudo = conteudo;
        if !self.roms.is_empty() && self.aba != Aba::Ajustes {
            let lupa = Rect::from_center_size(
                Pos2::new(area.right() - margem - 68.0, area.top() + 36.0),
                Vec2::splat(40.0));
            let resp_lupa = ui.interact(lupa, egui::Id::new("home-busca"), Sense::click());
            p.circle_filled(lupa.center(), 20.0,
                if self.busca_aberta { pal().lavanda_clara } else { pal().card });
            p.circle_stroke(lupa.center(), 20.0, Stroke::new(1.0, pal().lavanda_clara));
            desenhar_lupa(&p, lupa.center(), pal().titulo);
            if !self.busca.is_empty() && !self.busca_aberta {
                p.circle_filled(lupa.center() + Vec2::new(13.0, -13.0), 5.0, pal().verde);
            }
            if resp_lupa.clicked() {
                self.busca_aberta = !self.busca_aberta;
                if self.busca_aberta {
                    ui.ctx().memory_mut(|m| {
                        m.request_focus(egui::Id::new("busca-jogo"))
                    });
                } else {
                    self.busca.clear();
                }
            }
            let t = ui.ctx().animate_value_with_time(
                egui::Id::new("busca-expande"),
                if self.busca_aberta { 1.0 } else { 0.0 },
                0.18);
            if t > 0.02 {
                conteudo = Rect::from_min_max(
                    Pos2::new(area.left(), area.top() + 58.0 * t),
                    conteudo.max);
                let largura_total = area.width() - margem * 2.0;
                let largura = 150.0 + (largura_total - 150.0) * t;
                let balao = Rect::from_min_size(
                    Pos2::new(area.right() - margem - largura, area.top() + 62.0),
                    Vec2::new(largura, 46.0));
                p.rect_filled(balao.translate(Vec2::new(0.0, 3.0)), 16.0,
                    Color32::from_black_alpha(if pal().escuro { 70 } else { 22 }));
                p.rect_filled(balao, 16.0, pal().card);
                p.rect_stroke(balao, 16.0, Stroke::new(1.0, pal().divisor),
                    StrokeKind::Inside);
                desenhar_lupa(&p, Pos2::new(balao.left() + 22.0, balao.center().y),
                    pal().fraco);
                // Fechar (pílula) + limpar (×) quando há texto.
                let fechar = Rect::from_min_size(
                    Pos2::new(balao.right() - 74.0, balao.center().y - 15.0),
                    Vec2::new(62.0, 30.0));
                let resp_fechar = ui.interact(fechar,
                    egui::Id::new("busca-fechar"), Sense::click());
                p.rect_filled(fechar, 15.0, pal().superficie);
                p.text(fechar.center(), Align2::CENTER_CENTER, "Fechar",
                    FontId::proportional(12.5), pal().titulo);
                let mut campo_direita = fechar.left() - 8.0;
                if !self.busca.is_empty() {
                    let limpar = Rect::from_center_size(
                        Pos2::new(campo_direita - 13.0, balao.center().y),
                        Vec2::splat(26.0));
                    let resp_limpar = ui.interact(limpar,
                        egui::Id::new("busca-limpar"), Sense::click());
                    p.circle_filled(limpar.center(), 11.0, pal().superficie);
                    p.text(limpar.center(), Align2::CENTER_CENTER, "×",
                        FontId::proportional(15.0), pal().fraco);
                    if resp_limpar.clicked() {
                        self.busca.clear();
                        ui.ctx().memory_mut(|m| {
                            m.request_focus(egui::Id::new("busca-jogo"))
                        });
                    }
                    campo_direita = limpar.left() - 4.0;
                }
                let campo = Rect::from_min_max(
                    Pos2::new(balao.left() + 40.0, balao.top() + 6.0),
                    Pos2::new(campo_direita, balao.bottom() - 6.0));
                if campo.width() > 40.0 {
                    ui.scope_builder(egui::UiBuilder::new().max_rect(campo), |ui| {
                        ui.visuals_mut().extreme_bg_color = pal().card;
                        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
                        ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
                        ui.visuals_mut().widgets.active.bg_stroke = Stroke::NONE;
                        ui.add_sized(campo.size(),
                            egui::TextEdit::singleline(&mut self.busca)
                                .id(egui::Id::new("busca-jogo"))
                                .hint_text(egui::RichText::new("Buscar jogo…")
                                    .color(pal().fraco).size(14.5))
                                .font(FontId::proportional(14.5))
                                .text_color(pal().texto)
                                .frame(false));
                    });
                }
                if resp_fechar.clicked()
                    || ui.ctx().input(|i| i.key_pressed(egui::Key::Escape))
                {
                    self.busca_aberta = false;
                    self.busca.clear();
                }
            }
        }

        if self.aba == Aba::Ajustes {
            self.tela_ajustes(ui, conteudo);
        } else if self.roms.is_empty() {
            self.home_vazia(ui, conteudo);
        } else {
            self.home_cheia(ui, conteudo);
        }

        // Mensagem (erro/aviso) acima da navegação, sem cortar.
        if !self.mensagem.is_empty() {
            let largura_texto = area.width() - margem * 2.0 - 24.0;
            let galley = p.layout(self.mensagem.clone(), FontId::proportional(13.0),
                pal().perigo, largura_texto);
            let caixa = Rect::from_center_size(
                Pos2::new(area.center().x, area.bottom() - nav_h - 16.0 - galley.size().y / 2.0),
                Vec2::new(galley.size().x + 24.0, galley.size().y + 16.0),
            );
            p.rect_filled(caixa.translate(Vec2::new(0.0, 3.0)), 14.0, Color32::from_black_alpha(36));
            p.rect_filled(caixa, 14.0, pal().card);
            p.galley(Pos2::new(caixa.center().x - galley.size().x / 2.0, caixa.top() + 8.0),
                galley, pal().perigo);
        }

        // Navegação inferior: Início / Biblioteca / Ajustes.
        let nav = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - nav_h), area.max);
        p.rect_filled(nav, 0.0, pal().card);
        p.line_segment([nav.left_top(), nav.right_top()],
            Stroke::new(1.0, pal().lavanda_clara));
        let abas = [(Aba::Inicio, "●", "Início"), (Aba::Biblioteca, "🎮", "Biblioteca"),
                    (Aba::Ajustes, "⚙", "Ajustes")];
        for (i, (aba, icone, rotulo)) in abas.iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(nav.left() + i as f32 * nav.width() / 3.0, nav.top()),
                Vec2::new(nav.width() / 3.0, nav_h),
            );
            let resp = ui.interact(r, egui::Id::new(("aba", i)), Sense::click());
            let ativo = self.aba == *aba;
            let cor = if ativo { pal().titulo } else { pal().fraco };
            if *aba == Aba::Inicio {
                // Casinha desenhada (a fonte não tem o glifo).
                let c = Pos2::new(r.center().x, r.top() + 22.0);
                p.add(egui::Shape::convex_polygon(
                    vec![c + Vec2::new(-9.0, 1.0), c + Vec2::new(0.0, -8.0), c + Vec2::new(9.0, 1.0)],
                    cor, Stroke::NONE));
                p.rect_filled(Rect::from_center_size(c + Vec2::new(0.0, 5.0), Vec2::new(13.0, 9.0)), 1.5, cor);
            } else {
                p.text(Pos2::new(r.center().x, r.top() + 22.0), Align2::CENTER_CENTER,
                    *icone, FontId::proportional(19.0), cor);
            }
            p.text(Pos2::new(r.center().x, r.top() + 45.0), Align2::CENTER_CENTER,
                *rotulo, FontId::proportional(12.5), cor);
            if resp.clicked() {
                self.aba = *aba;
            }
        }
    }

    /// Estado vazio: cartucho ilustrado + escolher pasta (SAF).
    fn home_vazia(&mut self, ui: &mut egui::Ui, area: Rect) {
        let p = ui.painter().clone();
        let margem = 20.0;
        let largura_texto = (area.width() - margem * 2.0).min(360.0);
        let centro_x = area.center().x;
        let topo_cartucho = area.top() + 84.0;
        desenhar_cartucho(&p, Pos2::new(centro_x, topo_cartucho + 104.0), 1.0);
        let mut y = topo_cartucho + 238.0;
        p.text(Pos2::new(centro_x, y), Align2::CENTER_CENTER,
            "Sua biblioteca", FontId::proportional(30.0), pal().titulo);
        p.text(Pos2::new(centro_x, y + 36.0), Align2::CENTER_CENTER,
            "está vazia", FontId::proportional(30.0), pal().titulo);
        y += 66.0;
        let galley = p.layout(
            "Adicione sua pasta de jogos para começar a jogar seus clássicos.".into(),
            FontId::proportional(14.5), pal().fraco, largura_texto - 30.0);
        p.galley(Pos2::new(centro_x - galley.size().x / 2.0, y), galley, pal().fraco);
        y += 52.0;
        let botao = Rect::from_center_size(Pos2::new(centro_x, y + 28.0),
            Vec2::new(largura_texto, 56.0));
        let resp = ui.interact(botao, egui::Id::new("home-escolher-pasta"), Sense::click());
        p.rect_filled(botao.translate(Vec2::new(0.0, 5.0)), 28.0,
            Color32::from_rgba_unmultiplied(62, 207, 155, 90));
        gradiente_vertical(&p, botao, 28.0,
            if resp.is_pointer_button_down_on() { pal().verde } else { pal().verde_claro },
            pal().verde_escuro);
        p.text(botao.center(), Align2::CENTER_CENTER, "Escolher pasta de jogos",
            FontId::proportional(16.5), Color32::WHITE);
        if resp.clicked() {
            self.selecionar_pasta();
        }
        y = botao.bottom() + 18.0;
        // Passos 1 → 2
        let passos = Rect::from_center_size(Pos2::new(centro_x, y + 24.0),
            Vec2::new(largura_texto, 48.0));
        p.rect_filled(passos, 16.0, pal().superficie);
        p.text(passos.center(), Align2::CENTER_CENTER,
            texto_que_cabe(&p, "1. Escolha a pasta    2. Seus jogos aparecem aqui",
                FontId::proportional(12.5), passos.width() - 24.0),
            FontId::proportional(12.5), pal().titulo);
        y = passos.bottom() + 16.0;
        // Formatos suportados
        let formatos = Rect::from_center_size(Pos2::new(centro_x, y + 42.0),
            Vec2::new(largura_texto, 84.0));
        p.rect_filled(formatos, 18.0, pal().superficie_menta);
        p.text(Pos2::new(formatos.left() + 18.0, formatos.top() + 20.0),
            Align2::LEFT_CENTER, "Formatos suportados", FontId::proportional(13.5), pal().titulo);
        let chip_w = ((formatos.width() - 36.0 - 32.0) / 5.0).min(54.0);
        for (i, ext) in [".gb", ".gbc", ".gba", ".zip", ".7z"].iter().enumerate() {
            let chip = Rect::from_min_size(
                Pos2::new(formatos.left() + 18.0 + i as f32 * (chip_w + 8.0),
                    formatos.top() + 38.0),
                Vec2::new(chip_w, 30.0));
            p.rect_filled(chip, 15.0, pal().card);
            p.text(chip.center(), Align2::CENTER_CENTER, *ext,
                FontId::proportional(13.0), pal().fraco);
        }
        p.text(Pos2::new(centro_x, formatos.bottom() + 22.0), Align2::CENTER_CENTER,
            texto_que_cabe(&p,
                &format!("Pasta atual: {}", self.nome_pasta_atual()),
                FontId::proportional(12.5), largura_texto),
            FontId::proportional(12.5), pal().fraco);
    }

    /// Biblioteca cheia: continuar jogando + busca/chips + grade.
    fn home_cheia(&mut self, ui: &mut egui::Ui, area: Rect) {
        let p = ui.painter().clone();
        let margem = 20.0;
        let paisagem = area.width() > area.height();
        let mut y = area.top() + 66.0;
        let ultimo = if self.aba == Aba::Inicio { self.ultimo_jogado() } else { None };
        if self.aba == Aba::Inicio {
            p.text(Pos2::new(area.left() + margem, y), Align2::LEFT_CENTER,
                "Olá, jogador!", FontId::proportional(14.0), pal().fraco);
            p.text(Pos2::new(area.left() + margem, y + 28.0), Align2::LEFT_CENTER,
                "Pronto para jogar?", FontId::proportional(25.0), pal().titulo);
            y += 58.0;
        }
        // Continuar jogando (último jogo, persistido)
        let mut abrir: Option<RomInfo> = None;
        if let Some((rom, ts)) = &ultimo {
            p.text(Pos2::new(area.left() + margem, y), Align2::LEFT_CENTER,
                "Continuar jogando", FontId::proportional(16.0), pal().titulo);
            y += 14.0;
            let largura = (area.width() - margem * 2.0).min(600.0);
            let compacto = largura < 360.0;
            let altura = if compacto { 96.0 } else { 118.0 };
            let card = Rect::from_min_size(Pos2::new(area.left() + margem, y),
                Vec2::new(largura, altura));
            let resp = ui.interact(card, egui::Id::new("continuar-jogando"), Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(&rom.nome);
            p.rect_filled(card.translate(Vec2::new(0.0, 4.0)), 18.0, Color32::from_black_alpha(32));
            gradiente_vertical(&p, card, 18.0, pal().roxo_medio, pal().roxo_fundo);

            // A capa ocupa uma caixa quadrada, independente da largura da janela.
            let caixa = Rect::from_min_size(card.min + Vec2::splat(10.0), Vec2::splat(altura - 20.0));
            if let Some(tex) = self.textura_capa(ui.ctx(), rom) {
                let imagem = ajustar_capa(caixa, tex.size_vec2());
                p.add(egui::epaint::RectShape::filled(imagem, 8.0, Color32::WHITE)
                    .with_texture(tex.id(), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0))));
            } else {
                let (cor, fundo) = cores_do_nome(&rom.nome);
                gradiente_vertical(&p, caixa, 10.0, cor, fundo);
                p.text(caixa.center(), Align2::CENTER_CENTER, rom.nome.chars().next().unwrap_or('?'),
                    FontId::proportional(32.0), Color32::WHITE);
            }
            let raio = if compacto { 19.0 } else { 24.0 };
            let play = Pos2::new(card.right() - raio - 16.0, card.center().y);
            p.circle_filled(play, raio, pal().menta);
            p.text(play + Vec2::new(1.5, 0.0), Align2::CENTER_CENTER, "▶",
                FontId::proportional(raio * 0.8), Color32::from_rgb(44, 34, 77));
            let x = caixa.right() + if compacto { 10.0 } else { 16.0 };
            let espaco = (play.x - raio - x - 10.0).max(1.0);
            let titulo = FontId::proportional(if compacto { 16.0 } else { 20.0 });
            p.text(Pos2::new(x, play.y - 12.0), Align2::LEFT_CENTER,
                texto_que_cabe(&p, &rom.nome, titulo.clone(), espaco), titulo, Color32::WHITE);
            let tempo = tempo_relativo(*ts);
            let detalhe = if rom.sistema == "ROM" || compacto {
                tempo
            } else {
                format!("{}  •  {tempo}", rom.sistema)
            };
            let fonte = FontId::proportional(13.0);
            p.text(Pos2::new(x, play.y + 14.0), Align2::LEFT_CENTER,
                texto_que_cabe(&p, &detalhe, fonte.clone(), espaco), fonte, pal().lavanda_texto);
            if resp.clicked() {
                abrir = Some(rom.clone());
            }
            y = card.bottom() + 24.0;
        }
        // Minha biblioteca + busca
        p.text(Pos2::new(area.left() + margem, y), Align2::LEFT_CENTER,
            "Minha biblioteca", FontId::proportional(16.0), pal().titulo);
        let titulo_larg = largura_texto(&p, "Minha biblioteca", FontId::proportional(16.0));
        p.text(Pos2::new(area.right() - margem, y), Align2::RIGHT_CENTER,
            texto_que_cabe(&p,
                &format!("{} jogos  •  {}", self.roms.len(), self.nome_pasta_atual()),
                FontId::proportional(12.0),
                (area.width() - margem * 2.0 - titulo_larg - 16.0).max(40.0)),
            FontId::proportional(12.0), pal().fraco);
        y += 34.0;
        // Chips Todos / Favoritos / Recentes + trocar pasta,
        // medidos na fonte e encolhendo o respiro se a tela
        // for estreita — nada estoura a largura.
        let chips = [(Filtro::Todos, "Todos"), (Filtro::Favoritos, "★ Favoritos"),
                     (Filtro::Recentes, "Recentes")];
        let fonte_chip = FontId::proportional(13.0);
        let larguras: Vec<f32> = chips.iter()
            .map(|(_, r)| largura_texto(&p, r, fonte_chip.clone()) + 26.0).collect();
        let trocar_w = largura_texto(&p, "Trocar pasta", FontId::proportional(12.5)) + 26.0;
        let disponivel = area.width() - margem * 2.0;
        let soma: f32 = larguras.iter().sum::<f32>() + trocar_w;
        let gap_chip = ((disponivel - soma) / 3.0).clamp(4.0, 10.0);
        let mut x = area.left() + margem;
        for ((filtro, rotulo), w) in chips.iter().zip(&larguras) {
            let chip = Rect::from_min_size(Pos2::new(x, y), Vec2::new(*w, 34.0));
            let resp = ui.interact(chip, egui::Id::new(("filtro", rotulo)), Sense::click());
            let ativo = self.filtro == *filtro;
            p.rect_filled(chip, 17.0, if ativo { pal().roxo_fundo } else { pal().card });
            if !ativo {
                p.rect_stroke(chip, 17.0, Stroke::new(1.0, pal().lavanda_clara), StrokeKind::Inside);
            }
            p.text(chip.center(), Align2::CENTER_CENTER, *rotulo,
                fonte_chip.clone(), if ativo { Color32::WHITE } else { pal().fraco });
            if resp.clicked() {
                self.filtro = *filtro;
            }
            x += w + gap_chip;
        }
        let trocar = Rect::from_min_size(
            Pos2::new((area.right() - margem - trocar_w).max(x), y),
            Vec2::new(trocar_w, 34.0));
        let resp_trocar = ui.interact(trocar, egui::Id::new("home-trocar-pasta"), Sense::click());
        p.rect_filled(trocar, 17.0, pal().lavanda_clara);
        p.text(trocar.center(), Align2::CENTER_CENTER, "Trocar pasta",
            FontId::proportional(12.5), pal().titulo);
        if resp_trocar.clicked() {
            self.selecionar_pasta();
        }
        y += 48.0;

        // Grade de capas
        let busca = self.busca.to_lowercase();
        let ordem_recentes: HashMap<String, usize> = self.recentes.iter().enumerate()
            .map(|(i, (_, c))| (c.clone(), i)).collect();
        let mut visiveis: Vec<RomInfo> = self.roms.iter()
            .filter(|r| busca.is_empty() || r.nome.to_lowercase().contains(&busca))
            .filter(|r| match self.filtro {
                Filtro::Todos => true,
                Filtro::Favoritos => self.favoritos.contains(&chave_rom(r)),
                Filtro::Recentes => ordem_recentes.contains_key(&chave_rom(r)),
            })
            .cloned()
            .collect();
        if self.filtro == Filtro::Recentes {
            visiveis.sort_by_key(|r| ordem_recentes.get(&chave_rom(r)).copied().unwrap_or(usize::MAX));
        }
        if visiveis.is_empty() {
            p.text(Pos2::new(area.center().x, y + 60.0), Align2::CENTER_CENTER,
                match self.filtro {
                    Filtro::Favoritos => "Nenhum favorito ainda — toque na estrela de um jogo.",
                    Filtro::Recentes => "Nenhum jogo jogado ainda.",
                    Filtro::Todos => "Nenhum jogo com esse nome.",
                },
                FontId::proportional(14.0), pal().fraco);
        }
        // Colunas pela largura real (card mínimo ~104px).
        let cols = (((area.width() - margem * 2.0 + 14.0) / 118.0).floor() as usize)
            .clamp(2, if paisagem { 6 } else { 4 });
        let gap = 14.0;
        let largura = (area.width() - margem * 2.0 - gap * (cols as f32 - 1.0)) / cols as f32;
        let altura_capa = largura;
        let altura_card = altura_capa + 46.0;
        let mut favoritar: Option<RomInfo> = None;
        let mut buscar_capa: Option<RomInfo> = None;
        let cursor_y = ui.cursor().min.y;
        if y > cursor_y {
            ui.add_space(y - cursor_y);
        }
        egui::ScrollArea::vertical()
            .max_height(area.bottom() - y)
            .show(ui, |ui| {
                let linhas = (visiveis.len() + cols - 1) / cols;
                let (rect_total, _) = ui.allocate_exact_size(
                    Vec2::new(area.width() - margem * 2.0, linhas as f32 * (altura_card + gap)),
                    Sense::hover());
                let rect_total = rect_total.translate(Vec2::new(margem, 0.0));
                let p = ui.painter().clone();
                for (i, rom) in visiveis.iter().enumerate() {
                    let cx = rect_total.left() + (i % cols) as f32 * (largura + gap);
                    let cy = rect_total.top() + (i / cols) as f32 * (altura_card + gap);
                    let card = Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(largura, altura_card));
                    if !ui.is_rect_visible(card) {
                        continue;
                    }
                    let capa = Rect::from_min_size(card.min, Vec2::new(largura, altura_capa));
                    let resp = ui.interact(capa, egui::Id::new(("capa", &rom.path)), Sense::click());
                    let elev = if resp.is_pointer_button_down_on() { 3.0 } else { 0.0 };
                    let capa = capa.translate(Vec2::new(0.0, -elev));
                    p.rect_filled(card.translate(Vec2::new(0.0, 4.0)), 16.0, Color32::from_black_alpha(30));
                    p.rect_filled(card, 16.0, pal().card);
                    let tem_capa = self.desenhar_capa(ui, capa, rom, 16.0);
                    // Selo do sistema
                    let selo_w = largura_texto(&p, rom.sistema, FontId::proportional(11.0)) + 16.0;
                    let selo = Rect::from_min_size(Pos2::new(capa.left() + 8.0, capa.top() + 8.0),
                        Vec2::new(selo_w, 18.0));
                    p.rect_filled(selo, 9.0, Color32::from_black_alpha(120));
                    p.text(selo.center(), Align2::CENTER_CENTER, rom.sistema,
                        FontId::proportional(11.0), Color32::WHITE);
                    // Estrela de favorito
                    let estrela_c = Pos2::new(capa.right() - 18.0, capa.top() + 18.0);
                    let estrela_rect = Rect::from_center_size(estrela_c, Vec2::splat(34.0));
                    let resp_estrela = ui.interact(estrela_rect,
                        egui::Id::new(("favorito", &rom.path)), Sense::click());
                    p.circle_filled(estrela_c, 13.0, Color32::from_white_alpha(225));
                    let favorito = self.favoritos.contains(&chave_rom(rom));
                    desenhar_estrela(&p, estrela_c, 8.0,
                        if favorito { pal().ouro } else { pal().texto_desativado });
                    if resp_estrela.clicked() {
                        favoritar = Some(rom.clone());
                    }
                    p.text(Pos2::new(card.left() + 8.0, capa.bottom() + 14.0),
                        Align2::LEFT_CENTER,
                        texto_que_cabe(&p, &rom.nome, FontId::proportional(12.5),
                            card.width() - 16.0),
                        FontId::proportional(12.5), pal().texto);
                    p.text(Pos2::new(card.left() + 8.0, capa.bottom() + 32.0),
                        Align2::LEFT_CENTER, rom.sistema,
                        FontId::proportional(11.0), pal().fraco);
                    // Sem capa: buscar pelo nome (fluxo GBA Forge)
                    let mut buscar = false;
                    if !tem_capa {
                        if self.capas_sem.contains(&rom.path) {
                            let botao = Rect::from_center_size(
                                Pos2::new(capa.center().x, capa.bottom() - 20.0),
                                Vec2::new((capa.width() - 16.0).min(104.0), 28.0));
                            let resp_botao = ui.interact(botao,
                                egui::Id::new(("buscar-capa", &rom.path)), Sense::click());
                            p.rect_filled(botao, 14.0, pal().roxo_fundo);
                            p.text(botao.center(), Align2::CENTER_CENTER, "Buscar capa",
                                FontId::proportional(13.0), Color32::WHITE);
                            buscar = resp_botao.clicked();
                        } else if self.capas_pedidas.contains(&rom.path) {
                            p.text(Pos2::new(capa.center().x, capa.bottom() - 20.0),
                                Align2::CENTER_CENTER, "baixando capa…",
                                FontId::proportional(12.0), Color32::from_white_alpha(220));
                        }
                    }
                    if buscar {
                        buscar_capa = Some(rom.clone());
                    } else if resp.clicked() && !resp_estrela.clicked() {
                        abrir = Some(rom.clone());
                    }
                }
            });
        if let Some(rom) = favoritar {
            self.alternar_favorito(&rom);
        }
        if let Some(rom) = buscar_capa {
            self.abrir_busca_capa(rom);
        } else if let Some(rom) = abrir {
            self.abrir(&rom);
        }
    }

    /// Capa da ROM (cache/download) ou placeholder em gradiente
    /// com inicial. Retorna se tem capa de verdade.
    fn desenhar_capa(&mut self, ui: &mut egui::Ui, capa: Rect, rom: &RomInfo, raio: f32) -> bool {
        let p = ui.painter().clone();
        let textura = self.textura_capa(ui.ctx(), rom);
        match textura {
            Some(tex) => {
                let uv = uv_cover(tex.size_vec2(), capa.size());
                // Recorte arredondado simples: imagem + borda.
                p.image(tex.id(), capa, uv, Color32::WHITE);
                p.rect_stroke(capa, raio, Stroke::new(1.0, Color32::from_black_alpha(24)), StrokeKind::Inside);
                true
            }
            None => {
                let (c1, c2) = cores_do_nome(&rom.nome);
                gradiente_vertical(&p, capa, raio, c1, c2);
                p.circle_filled(Pos2::new(capa.right() - 14.0, capa.top() + 30.0), 26.0,
                    Color32::from_white_alpha(36));
                p.circle_filled(Pos2::new(capa.left() + 16.0, capa.bottom() - 12.0), 18.0,
                    Color32::from_white_alpha(28));
                let inicial = rom.nome.chars().next().unwrap_or('?').to_string();
                p.text(capa.center() - Vec2::new(0.0, 8.0), Align2::CENTER_CENTER, inicial,
                    FontId::proportional(capa.width() * 0.36), Color32::from_white_alpha(225));
                p.text(Pos2::new(capa.center().x, capa.bottom() - 34.0), Align2::CENTER_CENTER,
                    texto_que_cabe(&p, &rom.nome, FontId::proportional(11.0),
                        capa.width() - 16.0),
                    FontId::proportional(11.0),
                    Color32::from_white_alpha(220));
                false
            }
        }
    }

    /// Ajustes dentro do jogo (folha sobre a tela, jogo congelado).
    fn painel_ajustes_jogo(&mut self, ui: &mut egui::Ui, area: Rect) {
        let p = ui.painter().clone();
        let card = folha(&p, area, 560.0);
        if cabecalho_folha(ui, &p, card, "Ajustes do emulador", "") {
            self.painel_jogo = Some(PainelJogo::Menu);
            return;
        }
        let conteudo = Rect::from_min_max(
            Pos2::new(card.left(), card.top() + 56.0), card.max);
        self.conteudo_ajustes(ui, conteudo, true);
    }

    /// Aba Ajustes da home: mesmo conteúdo, escopo global.
    fn tela_ajustes(&mut self, ui: &mut egui::Ui, area: Rect) {
        let conteudo = Rect::from_min_max(
            Pos2::new(area.left(), area.top() + 64.0), area.max);
        self.conteudo_ajustes(ui, conteudo, false);
    }

    /// Tela de configurações completa (concepção 2): vídeo,
    /// áudio, jogo, estados/rewind, cheats, biblioteca,
    /// controles e sistema.
    fn conteudo_ajustes(&mut self, ui: &mut egui::Ui, area: Rect, no_jogo: bool) {
        #[derive(Clone, Copy)]
        enum Acao {
            EscolherPasta,
            #[cfg(target_os = "android")]
            NavegarPastas,
            EditarBotoes,
            RestaurarLayout,
            AbrirEstados,
            AbrirCheats,
            Hardcore(bool),
            ApagarConfigJogo,
            RestaurarPadrao,
            Privacidade,
            ExportarBackup,
            RemapearTecla(usize),
            Aviso(&'static str),
        }
        enum Linha {
            Chips {
                rotulo: &'static str,
                desc: &'static str,
                opcoes: &'static [&'static str],
                ativo: usize,
                id: &'static str,
                aplicar: fn(&mut Ajustes, usize),
            },
            Interruptor {
                rotulo: &'static str,
                desc: &'static str,
                ligado: bool,
                id: &'static str,
                aplicar: fn(&mut Ajustes, bool),
            },
            Slider {
                rotulo: &'static str,
                desc: &'static str,
                min: f32,
                max: f32,
                valor: f32,
                texto_valor: String,
                id: &'static str,
                aplicar: fn(&mut Ajustes, f32),
            },
            Acao {
                rotulo: &'static str,
                desc: String,
                acao: Acao,
            },
            Hardcore { ligado: bool },
            Info { rotulo: &'static str, desc: String },
        }

        let p = ui.painter().clone();
        let margem = 20.0;
        let largura = (area.width() - margem * 2.0).min(620.0);
        let esquerda = area.center().x - largura / 2.0;
        let escopo_jogo = no_jogo && self.escopo_jogo && self.sessao.is_some();
        let mut cfg = if escopo_jogo {
            self.cfg_jogo.unwrap_or(self.cfg_global)
        } else {
            self.cfg_global
        };
        let antes = cfg;
        let hardcore_atual = self.sessao.as_ref().map(|s| s.hardcore).unwrap_or(false);
        let tem_config_jogo = self.cfg_jogo.is_some();

        // Cabeçalho + escopo.
        let mut y = area.top() + 26.0;
        if !no_jogo {
            p.text(Pos2::new(esquerda, y), Align2::LEFT_CENTER,
                "Ajustes", FontId::proportional(26.0), pal().titulo);
            y += 30.0;
            let galley = p.layout(
                "Vale pra todos os jogos. Dentro de um jogo, dá pra ajustar só pra ele."
                    .into(), FontId::proportional(12.5), pal().fraco, largura);
            let gh = galley.size().y;
            p.galley(Pos2::new(esquerda, y - 8.0), galley, pal().fraco);
            y += gh + 6.0;
        } else {
            let chips_rect = Rect::from_min_size(
                Pos2::new(esquerda, y - 18.0), Vec2::new(largura.min(320.0), 38.0));
            if let Some(i) = chips(ui, &p, chips_rect, &["Global", "Este jogo"],
                if self.escopo_jogo { 1 } else { 0 }, "ajustes-escopo") {
                self.escopo_jogo = i == 1;
                return; // redesenha já no escopo novo
            }
            p.text(Pos2::new(esquerda, y + 34.0), Align2::LEFT_CENTER,
                if escopo_jogo {
                    if tem_config_jogo {
                        "Estes ajustes valem só pra este jogo."
                    } else {
                        "Ao mexer, este jogo ganha ajustes próprios."
                    }
                } else if tem_config_jogo {
                    "Global — mas este jogo tem ajustes próprios por cima."
                } else {
                    "Estes ajustes valem pra todos os jogos."
                },
                FontId::proportional(12.5), pal().fraco);
            y += 56.0;
        }

        let secoes: Vec<(&str, &str, Vec<Linha>)> = vec![
            ("◐", "Aparência", vec![
                Linha::Chips { rotulo: "Tema", desc: "Claro, escuro ou o do sistema",
                    opcoes: &["Claro", "Escuro", "Sistema"],
                    ativo: match self.cfg_global.tema {
                        Tema::Claro => 0, Tema::Escuro => 1, Tema::Sistema => 2 },
                    id: "cfg-tema",
                    aplicar: |c, i| c.tema = [Tema::Claro, Tema::Escuro, Tema::Sistema][i] },
            ]),
            ("▶", "Vídeo", vec![
                Linha::Chips { rotulo: "Filtro da textura", desc: "Pixel nítido ou suavizado",
                    opcoes: &["Nearest", "Bilinear"],
                    ativo: match cfg.filtro { FiltroTextura::Nearest => 0, FiltroTextura::Bilinear => 1 },
                    id: "cfg-filtro",
                    aplicar: |c, i| c.filtro = if i == 1 { FiltroTextura::Bilinear } else { FiltroTextura::Nearest } },
                Linha::Chips { rotulo: "Escala da tela", desc: "Como a imagem ocupa a moldura",
                    opcoes: &["Ajustar", "Inteira", "Preencher", "Esticar"],
                    ativo: match cfg.escala { Escala::Ajustar => 0, Escala::Inteira => 1, Escala::Preencher => 2, Escala::Esticar => 3 },
                    id: "cfg-escala",
                    aplicar: |c, i| c.escala = [Escala::Ajustar, Escala::Inteira, Escala::Preencher, Escala::Esticar][i] },
                Linha::Slider { rotulo: "Grade LCD", desc: "Grade do painel original",
                    min: 0.0, max: 60.0, valor: f32::from(cfg.grade_lcd),
                    texto_valor: format!("{}%", cfg.grade_lcd), id: "cfg-grade",
                    aplicar: |c, v| c.grade_lcd = v.round() as u8 },
                Linha::Slider { rotulo: "Scanlines", desc: "Linhas horizontais escuras",
                    min: 0.0, max: 60.0, valor: f32::from(cfg.scanlines),
                    texto_valor: format!("{}%", cfg.scanlines), id: "cfg-scan",
                    aplicar: |c, v| c.scanlines = v.round() as u8 },
                Linha::Slider { rotulo: "Ghosting LCD", desc: "Persistência do quadro",
                    min: 0.0, max: 80.0, valor: f32::from(cfg.ghosting),
                    texto_valor: format!("{}%", cfg.ghosting), id: "cfg-ghost",
                    aplicar: |c, v| c.ghosting = v.round() as u8 },
                Linha::Chips { rotulo: "Correção de cor", desc: "Perfil do LCD original",
                    opcoes: &["Desligada", "GBA", "GBC"],
                    ativo: match cfg.perfil_cor {
                        capixaba_emu::color::ColorProfile::Desligada => 0,
                        capixaba_emu::color::ColorProfile::Gba => 1,
                        capixaba_emu::color::ColorProfile::Gbc => 2,
                    },
                    id: "cfg-perfil-cor",
                    aplicar: |c, i| c.perfil_cor = [
                        capixaba_emu::color::ColorProfile::Desligada,
                        capixaba_emu::color::ColorProfile::Gba,
                        capixaba_emu::color::ColorProfile::Gbc][i] },
                Linha::Slider { rotulo: "Saturação", desc: "Intensidade das cores",
                    min: 50.0, max: 150.0, valor: f32::from(cfg.saturacao),
                    texto_valor: format!("{}%", cfg.saturacao), id: "cfg-sat",
                    aplicar: |c, v| c.saturacao = v.round() as u8 },
                Linha::Slider { rotulo: "Brilho", desc: "",
                    min: 50.0, max: 150.0, valor: f32::from(cfg.brilho),
                    texto_valor: format!("{}%", cfg.brilho), id: "cfg-brilho",
                    aplicar: |c, v| c.brilho = v.round() as u8 },
                Linha::Slider { rotulo: "Contraste", desc: "",
                    min: 50.0, max: 150.0, valor: f32::from(cfg.contraste),
                    texto_valor: format!("{}%", cfg.contraste), id: "cfg-contraste",
                    aplicar: |c, v| c.contraste = v.round() as u8 },
                Linha::Slider { rotulo: "Gamma", desc: "Meios-tons claros/escuros",
                    min: 6.0, max: 16.0, valor: f32::from(cfg.gamma_x10),
                    texto_valor: format!("{:.1}", f32::from(cfg.gamma_x10) / 10.0),
                    id: "cfg-gamma",
                    aplicar: |c, v| c.gamma_x10 = v.round() as u8 },
                Linha::Chips { rotulo: "Upscale 2x", desc: "Suaviza as bordas",
                    opcoes: &["Desligado", "xBR 2x", "hq2x"],
                    ativo: match cfg.upscale {
                        capixaba_emu::color::UpscaleMode::Desligado => 0,
                        capixaba_emu::color::UpscaleMode::Xbr2 => 1,
                        capixaba_emu::color::UpscaleMode::Hqx2 => 2,
                    },
                    id: "cfg-upscale",
                    aplicar: |c, i| c.upscale = [
                        capixaba_emu::color::UpscaleMode::Desligado,
                        capixaba_emu::color::UpscaleMode::Xbr2,
                        capixaba_emu::color::UpscaleMode::Hqx2][i] },
                Linha::Interruptor { rotulo: "Paleta cinza", desc: "Preto e branco estilo GB",
                    ligado: cfg.paleta_cinza, id: "cfg-cinza",
                    aplicar: |c, v| c.paleta_cinza = v },
                Linha::Chips { rotulo: "Moldura / skin", desc: "Arte ao redor da tela do jogo",
                    opcoes: &["Capixaba", "Lavanda", "Menta", "Escura", "Colorida", "Sem"],
                    ativo: match cfg.moldura { Moldura::Capixaba=>0, Moldura::Lavanda=>1, Moldura::Menta=>2, Moldura::Escura=>3, Moldura::Colorida=>4, Moldura::SemMoldura=>5 },
                    id: "cfg-moldura",
                    aplicar: |c,i| c.moldura=[Moldura::Capixaba,Moldura::Lavanda,Moldura::Menta,Moldura::Escura,Moldura::Colorida,Moldura::SemMoldura][i] },
                Linha::Slider { rotulo: "Shader CRT", desc: "Curvatura, brilho, vinheta e máscara RGB",
                    min:0.0,max:100.0,valor:f32::from(cfg.crt),
                    texto_valor:format!("{}%",cfg.crt),id:"cfg-crt",
                    aplicar:|c,v| c.crt=v.round() as u8 },
            ]),
            ("♪", "Áudio", vec![
                Linha::Slider { rotulo: "Volume", desc: "Direto nas amostras",
                    min: 0.0, max: 100.0, valor: f32::from(cfg.volume),
                    texto_valor: format!("{}%", cfg.volume), id: "cfg-volume",
                    aplicar: |c, v| c.volume = v.round() as u8 },
                Linha::Interruptor { rotulo: "Mudo", desc: "Silencia sem mexer no volume",
                    ligado: cfg.mudo, id: "cfg-mudo",
                    aplicar: |c, v| c.mudo = v },
                Linha::Interruptor { rotulo: "Mono", desc: "Mistura esquerdo/direito",
                    ligado: cfg.mono, id: "cfg-mono",
                    aplicar: |c, v| c.mono = v },
                Linha::Chips { rotulo: "Latência do áudio", desc: "Tamanho da fila de som",
                    opcoes:&["20 ms","50 ms","100 ms","150 ms"],
                    ativo: match cfg.latencia_audio_ms {20=>0,100=>2,150=>3,_=>1},
                    id:"cfg-latencia", aplicar:|c,i| c.latencia_audio_ms=[20,50,100,150][i] },
                Linha::Interruptor { rotulo: "Vibração nos botões", desc: "Toque tátil ao apertar (Android)",
                    ligado:cfg.vibracao,id:"cfg-vibracao",aplicar:|c,v| c.vibracao=v },
            ]),
            ("🎮", "Jogo", vec![
                Linha::Chips { rotulo: "Velocidade", desc: if hardcore_atual {
                        "Hardcore bloqueia a câmera lenta"
                    } else {
                        "Câmera lenta ou aceleração"
                    },
                    opcoes: &["0,5×", "1×", "2×", "4×"],
                    ativo: [5u8, 10, 20, 40].iter().position(|&v| v == cfg.velocidade_x10).unwrap_or(1),
                    id: "cfg-velocidade",
                    aplicar: |c, i| c.velocidade_x10 = [5u8, 10, 20, 40][i] },
                Linha::Chips { rotulo: "Frameskip", desc: "Pula render pra manter o ritmo",
                    opcoes: &["Desligado", "Auto", "1", "2"],
                    ativo: match cfg.frameskip {
                        Frameskip::Desligado => 0, Frameskip::Auto => 1,
                        Frameskip::Fixo(1) => 2, Frameskip::Fixo(_) => 3,
                    },
                    id: "cfg-frameskip",
                    aplicar: |c, i| c.frameskip = [Frameskip::Desligado, Frameskip::Auto,
                        Frameskip::Fixo(1), Frameskip::Fixo(2)][i] },
                Linha::Interruptor { rotulo: "Mostrar FPS", desc: "Ritmo na barra do jogo",
                    ligado: cfg.mostrar_fps, id: "cfg-fps",
                    aplicar: |c, v| c.mostrar_fps = v },
                Linha::Interruptor { rotulo: "Carregar estado ao abrir",
                    desc: "Estado mais recente entra sozinho",
                    ligado: cfg.auto_carregar_estado, id: "cfg-autoload",
                    aplicar: |c, v| c.auto_carregar_estado = v },
                Linha::Slider { rotulo: "Opacidade dos botões", desc: "Botões mais discretos",
                    min: 40.0, max: 100.0, valor: f32::from(cfg.opacidade_botoes),
                    texto_valor: format!("{}%", cfg.opacidade_botoes), id: "cfg-opacidade",
                    aplicar: |c, v| c.opacidade_botoes = v.round() as u8 },
            ]),
            ("💾", "Estados e rewind", {
                let mut linhas = Vec::new();
                if no_jogo {
                    linhas.push(Linha::Acao { rotulo: "Savestates",
                        desc: "8 slots com foto e data".into(), acao: Acao::AbrirEstados });
                } else {
                    linhas.push(Linha::Info { rotulo: "Savestates",
                        desc: "Abra um jogo e toque em Menu › Savestates".into() });
                }
                linhas.push(Linha::Interruptor { rotulo: "Rewind",
                    desc: "Estados em memória p/ voltar",
                    ligado: cfg.rewind, id: "cfg-rewind",
                    aplicar: |c, v| c.rewind = v });
                linhas.push(Linha::Chips { rotulo: "Intervalo do rewind",
                    desc: "Quadros entre cada captura",
                    opcoes: &["15", "30", "60"],
                    ativo: match cfg.rewind_intervalo { 15 => 0, 60 => 2, _ => 1 },
                    id: "cfg-rewind-intervalo",
                    aplicar: |c, i| c.rewind_intervalo = [15u16, 30, 60][i] });
                if no_jogo {
                    linhas.push(Linha::Hardcore { ligado: hardcore_atual });
                } else {
                    linhas.push(Linha::Info { rotulo: "Modo hardcore",
                        desc: "Liga dentro do jogo, só pra ele (reinicia)".into() });
                }
                linhas
            }),
            ("★", "Cheats", {
                let mut linhas = Vec::new();
                if no_jogo {
                    let (total, ligados) = match self.sessao.as_ref() {
                        Some(s) => (s.cheats.len(), s.cheats.iter().filter(|c| c.on).count()),
                        None => (0, 0),
                    };
                    linhas.push(Linha::Acao { rotulo: "Cheats deste jogo",
                        desc: if total == 0 {
                            "Nenhum encontrado — dá pra adicionar código".into()
                        } else {
                            format!("{ligados} de {total} ligados")
                        },
                        acao: Acao::AbrirCheats });
                } else {
                    linhas.push(Linha::Info { rotulo: "Cheats",
                        desc: "Abra um jogo e toque em Menu › Cheats".into() });
                }
                linhas.push(Linha::Info { rotulo: "De onde vêm",
                    desc: ".cht/.cheats ao lado do jogo ou banco".into() });
                linhas
            }),
            ("☰", "Biblioteca", vec![
                Linha::Info { rotulo: "Pasta de jogos",
                    desc: format!("{}  •  {} jogos", self.nome_pasta_atual(), self.roms.len()) },
                Linha::Acao { rotulo: "Escolher pasta de jogos",
                    desc: if cfg!(target_os="android") { "Seletor de pastas do Android".into() } else { "Abrir o seletor de pastas do sistema".into() }, acao: Acao::EscolherPasta },
                #[cfg(target_os = "android")]
                Linha::Acao { rotulo: "Pasta local do aplicativo",
                    desc: "Alternativa sem o seletor do sistema".into(),
                    acao: Acao::NavegarPastas },
            ]),
            ("✚", "Controles", { let mut linhas_controle = vec![
                Linha::Chips { rotulo: "Direcional", desc: "Cruz de setinhas ou analógico redondo",
                    opcoes: &["Setinhas", "Analógico"],
                    ativo: match cfg.direcional {
                        TipoDirecional::Setinhas => 0, TipoDirecional::Analogico => 1 },
                    id: "cfg-direcional",
                    aplicar: |c, i| c.direcional = if i == 1 {
                        TipoDirecional::Analogico
                    } else {
                        TipoDirecional::Setinhas
                    } },
                Linha::Chips { rotulo: "Skin dos botões", desc: "Cor dos botões touch",
                    opcoes: &["Capixaba", "Preto", "Branco", "Verde", "Vermelho", "Azul"],
                    ativo: match cfg.skin_botoes {
                        SkinBotoes::Capixaba => 0, SkinBotoes::Preto => 1,
                        SkinBotoes::Branco => 2, SkinBotoes::Verde => 3,
                        SkinBotoes::Vermelho => 4, SkinBotoes::Azul => 5 },
                    id: "cfg-skin-botoes",
                    aplicar: |c, i| c.skin_botoes = [
                        SkinBotoes::Capixaba, SkinBotoes::Preto, SkinBotoes::Branco,
                        SkinBotoes::Verde, SkinBotoes::Vermelho, SkinBotoes::Azul][i] },
                Linha::Acao { rotulo: "Editar botões",
                    desc: "Arrastar e redimensionar".into(),
                    acao: Acao::EditarBotoes },
                Linha::Acao { rotulo: "Restaurar layout padrão",
                    desc: "Apaga os perfis de botões salvos".into(),
                    acao: Acao::RestaurarLayout },
                Linha::Info { rotulo: "Atalhos Select+...",
                    desc: "R salva · L carrega · Start menu · B pausa".into() },
                Linha::Info { rotulo: "Atalhos Select+setas",
                    desc: "↑/↓ troca o slot · ←/→ a velocidade".into() },
                Linha::Info { rotulo: "Teclado (PC)",
                    desc: "Setas, Z/X, Q/W, Enter, Shift=Select, F5/F8 estado".into() },
            ];
            #[cfg(not(target_os="android"))]
            {
                let nome_controle = self.controle.nome();
                linhas_controle.push(Linha::Info { rotulo:"Controle físico",
                    desc: nome_controle.unwrap_or_else(|| "Nenhum conectado (USB/Bluetooth)".into()) });
                for (i, nome) in ["Tecla Cima","Tecla Baixo","Tecla Esquerda","Tecla Direita","Tecla A","Tecla B","Tecla L","Tecla R","Tecla Start","Tecla Select"].iter().enumerate() {
                    linhas_controle.push(Linha::Acao { rotulo: nome,
                        desc: if self.remapeando==Some(i) { "Pressione a nova tecla… (Esc cancela)".into() } else { format!("{:?} — toque pra remapear", self.teclas[i]) },
                        acao: Acao::RemapearTecla(i) });
                }
            }
            linhas_controle }),
            ("⚙", "Sistema", {
                let mut linhas = vec![
                    Linha::Info { rotulo: "RetroNox",
                        desc: format!("Versão {} • GB/GBC/GBA, save com backup", capixaba_emu::VERSION) },
                    Linha::Acao { rotulo: "Política de privacidade",
                        desc: "Dados locais, capas e contato".into(), acao: Acao::Privacidade },
                    Linha::Info { rotulo: "Onde ficam os ajustes",
                        desc: "No app: configuracoes.txt e config-por-jogo/".into() },
                    Linha::Acao { rotulo: "Restaurar configurações padrão",
                        desc: "Vídeo, áudio e jogo voltam ao padrão".into(),
                        acao: Acao::RestaurarPadrao },
                ];
                if no_jogo && tem_config_jogo {
                    linhas.push(Linha::Acao { rotulo: "Apagar ajustes deste jogo",
                        desc: "Volta a usar as configurações globais".into(),
                        acao: Acao::ApagarConfigJogo });
                }
                linhas.push(Linha::Acao { rotulo: "Exportar backup",
                    desc: "Dados internos em ZIP. Saves externos ficam na pasta dos jogos".into(), acao: Acao::ExportarBackup });
                linhas
            }),
        ];

        let altura_linha = 56.0;
        let altura_de = |linha: &Linha| match linha {
            Linha::Chips { .. } => 90.0,
            _ => altura_linha,
        };
        let altura_secao = |linhas: &[Linha]| {
            54.0 + linhas.iter().map(&altura_de).sum::<f32>() + 10.0
        };
        // Prévia de vídeo FIXA no topo, fora da rolagem: mexe
        // nos filtros/escala lá embaixo e vê o resultado sem
        // precisar subir a tela de volta. Só as seções rolam.
        let altura_previa = (area.height() * 0.30).clamp(150.0, 204.0);
        let previa = self.preparar_previa(ui.ctx(), &cfg, largura, altura_previa);
        {
            let card = Rect::from_min_size(
                Pos2::new(esquerda, y), Vec2::new(largura, altura_previa));
            p.rect_filled(card.translate(Vec2::new(0.0, 4.0)), 20.0,
                Color32::from_black_alpha(24));
            p.rect_filled(card, 20.0, pal().card);
            p.rect_stroke(card, 20.0, Stroke::new(1.0, pal().lavanda_clara),
                StrokeKind::Inside);
            p.text(Pos2::new(card.left() + 18.0, card.top() + 22.0),
                Align2::LEFT_CENTER, "Prévia de vídeo",
                FontId::proportional(15.0), pal().texto);
            p.text(Pos2::new(card.right() - 18.0, card.top() + 22.0),
                Align2::RIGHT_CENTER,
                texto_que_cabe(&p, &previa.3, FontId::proportional(11.5),
                    card.width() * 0.55),
                FontId::proportional(11.5), pal().fraco);
            let area_img = Rect::from_min_size(
                Pos2::new(card.left() + 14.0, card.top() + 40.0),
                Vec2::new(card.width() - 28.0, altura_previa - 54.0));
            let (mtopo, mbase, _) = cores_moldura(cfg.moldura);
            gradiente_vertical(&p, area_img, 12.0, mtopo, mbase);
            let tela = previa.2.translate(card.min.to_vec2());
            p.image(previa.0, tela, previa.4, Color32::WHITE);
            if let Some(overlay) = previa.1 {
                p.image(overlay, tela,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE);
            }
            if cfg.crt > 0 { desenhar_crt(&p, tela, cfg.crt); }
            p.rect_stroke(area_img, 12.0, Stroke::new(1.0, pal().divisor),
                StrokeKind::Inside);
        }
        let altura_total: f32 =
            secoes.iter().map(|(_, _, l)| altura_secao(l) + 16.0).sum();
        let scroll_rect = Rect::from_min_max(
            Pos2::new(area.left(), y + altura_previa + 16.0),
            Pos2::new(area.right(), area.bottom()));
        let mut acoes: Vec<Acao> = Vec::new();
        ui.scope_builder(egui::UiBuilder::new().max_rect(scroll_rect), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                let (rect_total, _) = ui.allocate_exact_size(
                    Vec2::new(area.width(), altura_total), Sense::hover());
                let p = ui.painter().clone();
                let mut cy = rect_total.top();
                for (icone, titulo, linhas) in &secoes {
                    let card = Rect::from_min_size(
                        Pos2::new(esquerda, cy), Vec2::new(largura, altura_secao(linhas)));
                    p.rect_filled(card.translate(Vec2::new(0.0, 4.0)), 20.0,
                        Color32::from_black_alpha(24));
                    p.rect_filled(card, 20.0, pal().card);
                    p.rect_stroke(card, 20.0, Stroke::new(1.0, pal().lavanda_clara),
                        StrokeKind::Inside);
                    let c = Pos2::new(card.left() + 34.0, card.top() + 30.0);
                    p.circle_filled(c, 16.0, pal().lavanda_clara);
                    p.text(c, Align2::CENTER_CENTER, *icone,
                        FontId::proportional(15.0), pal().titulo);
                    p.text(Pos2::new(card.left() + 60.0, card.top() + 30.0),
                        Align2::LEFT_CENTER, *titulo,
                        FontId::proportional(16.0), pal().texto);
                    let mut ry = card.top() + 54.0;
                    for linha in linhas {
                        let r = Rect::from_min_size(
                            Pos2::new(card.left() + 18.0, ry),
                            Vec2::new(card.width() - 36.0, altura_de(linha)));
                        if ry > card.top() + 54.0 {
                            p.line_segment(
                                [Pos2::new(r.left(), ry), Pos2::new(r.right(), ry)],
                                Stroke::new(1.0, pal().divisor));
                        }
                        let (rotulo, desc): (&str, &str) = match linha {
                            Linha::Chips { rotulo, desc, .. } => (rotulo, desc),
                            Linha::Interruptor { rotulo, desc, .. } => (rotulo, desc),
                            Linha::Slider { rotulo, desc, .. } => (rotulo, desc),
                            Linha::Acao { rotulo, desc, .. } => (rotulo, desc),
                            Linha::Hardcore { .. } => (
                                "Modo hardcore",
                                "Sem load/cheats/rewind (reinicia)"),
                            Linha::Info { rotulo, desc } => (rotulo, desc),
                        };
                        let cor_rotulo = pal().texto;
                        // Controle à direita; rótulo ocupa o resto.
                        let largura_controle = match linha {
                            Linha::Chips { .. } => 0.0,
                            Linha::Slider { .. } => (r.width() * 0.44).min(280.0),
                            Linha::Interruptor { .. } | Linha::Hardcore { .. } => 52.0,
                            _ => 24.0,
                        };
                        let texto_largura = r.width() - largura_controle - 16.0;
                        let eh_chips = matches!(linha, Linha::Chips { .. });
                        let rotulo_y = if eh_chips { r.top() + 17.0 } else { r.center().y - 9.0 };
                        p.text(Pos2::new(r.left(), rotulo_y),
                            Align2::LEFT_CENTER,
                            texto_que_cabe(&p, rotulo, FontId::proportional(14.0),
                                texto_largura),
                            FontId::proportional(14.0), cor_rotulo);
                        if !desc.is_empty() {
                            p.text(Pos2::new(r.left(), rotulo_y + 20.0),
                                Align2::LEFT_CENTER,
                                texto_que_cabe(&p, desc, FontId::proportional(11.5),
                                    texto_largura),
                                FontId::proportional(11.5), pal().fraco);
                        }
                        match linha {
                            Linha::Chips { opcoes, ativo, id, aplicar, .. } => {
                                let cr = Rect::from_min_size(
                                    Pos2::new(r.left(), r.bottom() - 44.0),
                                    Vec2::new(r.width(), 36.0));
                                if let Some(i) = chips(ui, &p, cr, opcoes, *ativo, id) {
                                    if *id == "cfg-velocidade" && hardcore_atual && i == 0 {
                                        acoes.push(Acao::Aviso(
                                            "Hardcore: câmera lenta bloqueada"));
                                    } else {
                                        aplicar(&mut cfg, i);
                                    }
                                }
                            }
                            Linha::Interruptor { ligado, id, aplicar, .. } => {
                                let sw = Rect::from_min_size(
                                    Pos2::new(r.right() - 52.0, r.center().y - 14.0),
                                    Vec2::new(52.0, 28.0));
                                if interruptor(ui, &p, sw, *ligado,
                                    egui::Id::new(*id)) {
                                    aplicar(&mut cfg, !ligado);
                                }
                            }
                            Linha::Slider { min, max, valor, texto_valor, id, aplicar, .. } => {
                                let mut v = *valor;
                                let sr = Rect::from_min_size(
                                    Pos2::new(r.right() - largura_controle, r.center().y - 16.0),
                                    Vec2::new(largura_controle - 52.0, 32.0));
                                let mut mudou = false;
                                ui.scope_builder(
                                    egui::UiBuilder::new().max_rect(sr), |ui| {
                                        ui.visuals_mut().widgets.inactive.bg_fill =
                                            pal().lavanda_clara;
                                        ui.visuals_mut().widgets.hovered.bg_fill = pal().lavanda;
                                        ui.visuals_mut().widgets.active.bg_fill =
                                            pal().verde_escuro;
                                        ui.visuals_mut().selection.bg_fill = pal().verde;
                                        let resp = ui.add_sized(sr.size(),
                                            egui::Slider::new(&mut v, *min..=*max)
                                                .show_value(false));
                                        mudou = resp.changed();
                                        let _ = id;
                                    });
                                if mudou {
                                    aplicar(&mut cfg, v);
                                }
                                p.text(Pos2::new(r.right(), r.center().y),
                                    Align2::RIGHT_CENTER, texto_valor,
                                    FontId::proportional(13.0), pal().titulo);
                            }
                            Linha::Acao { acao, .. } => {
                                let resp = ui.interact(r,
                                    egui::Id::new(("ajuste-acao", rotulo)), Sense::click());
                                p.text(Pos2::new(r.right() - 4.0, r.center().y),
                                    Align2::RIGHT_CENTER, "›",
                                    FontId::proportional(22.0), pal().lavanda);
                                if resp.clicked() {
                                    acoes.push(*acao);
                                }
                            }
                            Linha::Hardcore { ligado } => {
                                let sw = Rect::from_min_size(
                                    Pos2::new(r.right() - 52.0, r.center().y - 14.0),
                                    Vec2::new(52.0, 28.0));
                                if interruptor(ui, &p, sw, *ligado,
                                    egui::Id::new("cfg-hardcore")) {
                                    acoes.push(Acao::Hardcore(!ligado));
                                }
                            }
                            Linha::Info { .. } => {}
                        }
                        ry += altura_de(linha);
                    }
                    cy += altura_secao(linhas) + 16.0;
                }
            });
        });

        // Persiste se algo mudou (no escopo certo).
        if cfg != antes {
            if escopo_jogo {
                self.cfg_jogo = Some(cfg);
                self.salvar_cfg_jogo();
            } else {
                self.cfg_global = cfg;
                self.salvar_cfg_global();
            }
            // Tema vale pro app inteiro, mesmo mexendo no
            // escopo "este jogo".
            if cfg.tema != antes.tema {
                self.cfg_global.tema = cfg.tema;
                self.salvar_cfg_global();
            }
        }
        for acao in acoes {
            match acao {
                Acao::EscolherPasta => self.selecionar_pasta(),
                #[cfg(target_os = "android")]
                Acao::NavegarPastas => {
                    self.painel_jogo = None;
                    self.escolhendo_pasta = true;
                    self.pasta_atual = self.roms_dir.clone();
                    self.erro_pasta.clear();
                }
                Acao::EditarBotoes => {
                    if self.sessao.is_some() {
                        self.painel_jogo = None;
                        self.editando = true;
                    } else {
                        match self.ultimo_jogado() {
                            Some((rom, _)) => {
                                self.abrir(&rom);
                                self.editando = true;
                            }
                            None => {
                                self.mensagem =
                                    "Abra um jogo primeiro: o editor abre sobre a tela dele."
                                        .into();
                            }
                        }
                    }
                }
                Acao::RestaurarLayout => {
                    self.layouts.clear();
                    salvar_layouts(&self.cache_dir, &self.layouts);
                    if self.sessao.is_some() {
                        self.avisar("Layout dos botões restaurado");
                    } else {
                        self.mensagem = "Layout dos botões restaurado.".into();
                    }
                }
                Acao::AbrirEstados => {
                    self.recarregar_slots();
                    self.painel_jogo = Some(PainelJogo::Estados);
                }
                Acao::AbrirCheats => self.painel_jogo = Some(PainelJogo::Cheats),
                Acao::Hardcore(ligar) => {
                    self.confirmacao = Some(Confirmacao::Hardcore(ligar));
                }
                Acao::ApagarConfigJogo => {
                    self.confirmacao = Some(Confirmacao::ApagarConfigJogo);
                }
                Acao::RestaurarPadrao => {
                    self.escopo_jogo = escopo_jogo;
                    self.confirmacao = Some(Confirmacao::RestaurarPadrao);
                }
                Acao::Privacidade => self.privacidade = true,
                Acao::ExportarBackup => {
                    let destino = self.cache_dir.join("backup-capixaba.zip");
                    let msg = match ajustes::exportar_backup(&self.cache_dir, &destino) {
                        Ok(n) => format!("Backup exportado ({n} arquivos): {}", destino.display()),
                        Err(e) => format!("Backup falhou: {e}"),
                    };
                    if self.sessao.is_some() { self.avisar(msg); } else { self.mensagem = msg; }
                }
                Acao::RemapearTecla(i) => { self.remapeando = Some(i); }
                Acao::Aviso(texto) => {
                    if self.sessao.is_some() {
                        self.avisar(texto);
                    } else {
                        self.mensagem = texto.into();
                    }
                }
            }
        }
    }

    /// Prévia de vídeo: frame do jogo atual (ou imagem de
    /// exemplo fora do jogo) com o pipeline inteiro aplicado —
    /// LUT/gray/ghosting/upscale na textura, nearest/bilinear
    /// nas opções, grade/scanlines como overlay e o modo de
    /// escala no retângulo/uv. Reconstrói só quando algo muda.
    /// Devolve (textura, overlay, tela relativa ao card, rótulo, uv).
    fn preparar_previa(
        &mut self,
        ctx: &egui::Context,
        cfg: &Ajustes,
        largura_card: f32,
        altura_card: f32,
    ) -> (egui::TextureId, Option<egui::TextureId>, Rect, String, Rect) {
        let (w, h, fonte, rotulo_fonte) = match self.sessao.as_ref() {
            Some(s) => (
                s.sys.width(),
                s.sys.height(),
                s.sys.framebuffer().to_vec(),
                s.nome.clone(),
            ),
            None => {
                let (w, h, px) = imagem_exemplo();
                (w, h, px, "imagem de exemplo".to_string())
            }
        };
        let area_img = Rect::from_min_size(
            Pos2::new(14.0, 40.0),
            Vec2::new(largura_card - 28.0, altura_card - 54.0));
        let proporcao = w as f32 / h as f32;
        let uv_cheio = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let (tela, uv) = match cfg.escala {
            Escala::Ajustar => (encaixar(area_img, proporcao), uv_cheio),
            Escala::Esticar => (area_img, uv_cheio),
            Escala::Preencher => {
                let alvo = area_img.width() / area_img.height();
                let uv = if proporcao > alvo {
                    let visivel = alvo / proporcao;
                    Rect::from_min_max(
                        Pos2::new((1.0 - visivel) / 2.0, 0.0),
                        Pos2::new((1.0 + visivel) / 2.0, 1.0))
                } else {
                    let visivel = proporcao / alvo;
                    Rect::from_min_max(
                        Pos2::new(0.0, (1.0 - visivel) / 2.0),
                        Pos2::new(1.0, (1.0 + visivel) / 2.0))
                };
                (area_img, uv)
            }
            Escala::Inteira => {
                let ppp = ctx.pixels_per_point().max(1.0);
                let escala = ((area_img.width() * ppp / w as f32)
                    .min(area_img.height() * ppp / h as f32))
                .floor()
                .max(1.0)
                    / ppp;
                (Rect::from_center_size(
                    area_img.center(),
                    Vec2::new(w as f32 * escala, h as f32 * escala)), uv_cheio)
            }
        };
        let escala_nome = match cfg.escala {
            Escala::Ajustar => "ajustar",
            Escala::Inteira => "inteira",
            Escala::Preencher => "preencher",
            Escala::Esticar => "esticar",
        };
        let chave = format!(
            "{rotulo_fonte}|{w}x{h}|{:?}|{:?}|{}|{}|{}|{:?}|{:?}|{}|{}|{}|{}|{}|{}|{:?}|{:.0}x{:.0}",
            cfg.filtro, cfg.escala, cfg.grade_lcd, cfg.scanlines, cfg.ghosting,
            cfg.upscale, cfg.perfil_cor, cfg.saturacao, cfg.brilho,
            cfg.contraste, cfg.gamma_x10, cfg.paleta_cinza, cfg.crt, cfg.moldura,
            tela.width(), tela.height());
        if chave != self.previa_chave || self.previa_textura.is_none() {
            self.previa_chave = chave;
            // Pipeline igual ao da tela do jogo.
            let params = cfg.color_params();
            let lut = params.active().then(|| ColorLut::build(&params));
            let mut px: Vec<u32> = fonte.iter().map(|&px| {
                let px = match &lut { Some(l) => l.map(px), None => px };
                if cfg.paleta_cinza {
                    let luma = (0.299 * f32::from((px >> 16) as u8)
                        + 0.587 * f32::from((px >> 8) as u8)
                        + 0.114 * f32::from(px as u8)) as u32;
                    (luma << 16) | (luma << 8) | luma
                } else {
                    px
                }
            }).collect();
            if cfg.ghosting > 0 {
                // Sem quadro anterior (prévia parada): mistura
                // com a imagem deslocada, que é o rastro que o
                // ghosting deixa em movimento.
                let mut prev = vec![0u32; px.len()];
                for y in 0..h {
                    for x in 0..w {
                        let sx = x.saturating_sub(7);
                        prev[y * w + x] = px[y * w + sx];
                    }
                }
                apply_ghosting(&mut px, &mut prev, cfg.ghosting);
            }
            let (fonte2, fw, fh): (Vec<u32>, usize, usize) =
                if cfg.upscale != capixaba_emu::color::UpscaleMode::Desligado {
                    let mut dst = Vec::new();
                    upscale2x(&px, w, h, cfg.upscale, &mut dst);
                    (dst, w * 2, h * 2)
                } else {
                    (px, w, h)
                };
            let pixels: Vec<Color32> = fonte2.iter()
                .map(|&px| Color32::from_rgb((px >> 16) as u8, (px >> 8) as u8, px as u8))
                .collect();
            let opcoes = match cfg.filtro {
                FiltroTextura::Nearest => egui::TextureOptions::NEAREST,
                FiltroTextura::Bilinear => egui::TextureOptions::LINEAR,
            };
            let imagem = egui::ColorImage::new([fw, fh], pixels);
            match &mut self.previa_textura {
                Some(tex) => tex.set(imagem, opcoes),
                None => {
                    self.previa_textura =
                        Some(ctx.load_texture("previa-video", imagem, opcoes));
                }
            }
            // Overlay grade LCD/scanlines no tamanho da tela.
            if cfg.grade_lcd > 0 || cfg.scanlines > 0 {
                let ppp = ctx.pixels_per_point().max(1.0);
                let dst_w = (tela.width() * ppp).round().max(1.0) as usize;
                let dst_h = (tela.height() * ppp).round().max(1.0) as usize;
                let filtro = filter_pixels(dst_w, dst_h, w, h,
                    cfg.grade_lcd, cfg.scanlines);
                let pixels: Vec<Color32> = filtro.iter()
                    .map(|&v| Color32::from_rgba_unmultiplied(0, 0, 0, (v >> 24) as u8))
                    .collect();
                let img = egui::ColorImage::new([dst_w, dst_h], pixels);
                match &mut self.previa_overlay {
                    Some(tex) => tex.set(img, egui::TextureOptions::NEAREST),
                    None => {
                        self.previa_overlay = Some(ctx.load_texture(
                            "previa-filtro", img, egui::TextureOptions::NEAREST));
                    }
                }
            } else {
                self.previa_overlay = None;
            }
        }
        (
            self.previa_textura.as_ref().unwrap().id(),
            self.previa_overlay.as_ref().map(|t| t.id()),
            tela,
            format!("{rotulo_fonte}  •  {escala_nome}"),
            uv,
        )
    }

    fn textura_capa(&mut self, ctx: &egui::Context, rom: &RomInfo) -> Option<egui::TextureHandle> {
        if let Some(fonte) = &rom.capa {
            if self.locais.preferir(Some(fonte)) {
                return self.locais.textura(ctx, fonte);
            }
        }
        if let Some(t) = self.texturas_capa.get(&rom.path) {
            return Some(t.clone());
        }
        if self.capas_falhas.contains(&rom.path) {
            return None;
        }
        // Sem capa local: só o cache do que já baixou/escolheu.
        let cache = self.cache_dir.join("capas");
        match capixaba_emu::covers::cached_path(&cache, &rom.path) {
            Some(c) => {
                let img = std::fs::read(&c).ok().and_then(|b| decodificar_imagem(&b));
                match img {
                    Some(img) => {
                        self.capas_sem.remove(&rom.path);
                        let tex = ctx.load_texture(
                            format!("capa-{}", rom.path.display()),
                            img,
                            egui::TextureOptions::LINEAR,
                        );
                        self.texturas_capa.insert(rom.path.clone(), tex.clone());
                        Some(tex)
                    }
                    None => {
                        self.capas_falhas.insert(rom.path.clone());
                        None
                    }
                }
            }
            None => {
                // Download automático (sempre; ainda não
                // tentou nesta sessão).
                if !self.capas_sem.contains(&rom.path)
                    && !self.capas_pedidas.contains(&rom.path)
                {
                    self.gerenciador_capas().request(&rom.path);
                    if self.gerenciador_capas().downloading(&rom.path) {
                        self.capas_pedidas.insert(rom.path.clone());
                    }
                }
                None
            }
        }
    }

    fn tela_jogo(&mut self, ui: &mut egui::Ui, area: Rect) {
        let paisagem = area.width() > area.height();
        let sistema = self.sessao.as_ref().map(|s| s.sistema).unwrap_or("GBA");
        // Layout padrão + overrides do perfil (orientação+sistema).
        let mut layout = if cfg!(target_os = "android") {
            Layout::calcular(area, paisagem)
        } else {
            Layout::calcular_desktop(area)
        };
        if let Some(perfil) = self.layouts.get(&(paisagem, sistema.to_string())) {
            layout.aplicar(area, perfil);
        }
        // Editando: nenhum input chega no jogo.
        let input_bruto = if self.editando || self.painel_jogo.is_some() || self.dialogo_sair {
            self.combo_anterior = Input::default();
            Input::default()
        } else {
            self.ler_input(ui.ctx(), &layout)
        };
        // F5 salva / F8 carrega o slot atual (teclado, igual SDL).
        if self.painel_jogo.is_none() && !self.editando && !self.dialogo_sair {
            let (f5, f8) = ui.ctx().input(|i| {
                (i.key_pressed(egui::Key::F5), i.key_pressed(egui::Key::F8))
            });
            if f5 {
                self.salvar_estado(self.cfg().slot.clamp(1, 8));
            } else if f8 {
                self.carregar_estado(self.cfg().slot.clamp(1, 8));
            }
        }
        let input = self.processar_atalhos(input_bruto);
        if self.cfg().vibracao {
            if let Some(s) = self.sessao.as_mut() {
                let novo = (input.a && !s.input_anterior.a) || (input.b && !s.input_anterior.b)
                    || (input.l && !s.input_anterior.l) || (input.r && !s.input_anterior.r)
                    || (input.start && !s.input_anterior.start)
                    || (input.select && !s.input_anterior.select)
                    || (input.up && !s.input_anterior.up) || (input.down && !s.input_anterior.down)
                    || (input.left && !s.input_anterior.left) || (input.right && !s.input_anterior.right);
                if novo && s.ultima_vibracao.elapsed() >= Duration::from_millis(70) {
                    s.ultima_vibracao = Instant::now();
                    saf::vibrar(16);
                }
                s.input_anterior = input;
            }
        }
        // Fundo concepção 2: lavanda com manchas suaves.
        let p = ui.painter().clone();
        gradiente_vertical(&p, area, 0.0, pal().fundo_topo, pal().fundo);
        p.circle_filled(Pos2::new(area.right() - 20.0, area.top() + 150.0), 120.0,
            pal().mancha_lavanda);
        p.circle_filled(Pos2::new(area.left() + 0.0, area.bottom() - 160.0), 100.0,
            pal().mancha_menta);
        // Barra superior: botões brancos com sombra, nome do
        // jogo e fps em chip menta.
        let voltar = Rect::from_min_size(Pos2::new(area.left() + 14.0, area.top() + 14.0), Vec2::splat(40.0));
        let resp_voltar = ui.interact(voltar, egui::Id::new("voltar"), Sense::click());
        p.circle_filled(voltar.center() + Vec2::new(0.0, 2.0), 19.0, Color32::from_black_alpha(28));
        p.circle_filled(voltar.center(), 19.0, pal().card);
        p.circle_stroke(voltar.center(), 19.0, Stroke::new(1.0, pal().lavanda_clara));
        p.text(voltar.center(), Align2::CENTER_CENTER, "‹", FontId::proportional(26.0), pal().titulo);
        let menu_rect = Rect::from_min_size(Pos2::new(area.right() - 150.0, area.top() + 14.0), Vec2::new(86.0, 40.0));
        let resp_menu = ui.interact(menu_rect, egui::Id::new("menu-jogo"), Sense::click());
        p.rect_filled(menu_rect.translate(Vec2::new(0.0, 2.0)), 20.0, Color32::from_black_alpha(28));
        p.rect_filled(menu_rect, 20.0, if self.painel_jogo.is_some() { pal().lavanda_clara } else { pal().card });
        p.rect_stroke(menu_rect, 20.0, Stroke::new(1.0, pal().lavanda_clara), StrokeKind::Inside);
        p.text(menu_rect.center(), Align2::CENTER_CENTER, "☰  Menu", FontId::proportional(14.0), pal().titulo);
        if resp_menu.clicked() && !self.dialogo_sair {
            self.painel_jogo = if self.painel_jogo.is_some() {
                None
            } else {
                Some(PainelJogo::Menu)
            };
            self.confirmacao = None;
        }
        let pausa_rect = Rect::from_min_size(Pos2::new(area.right() - 54.0, area.top() + 14.0), Vec2::splat(40.0));
        let resp_pausa = ui.interact(pausa_rect, egui::Id::new("pausa"), Sense::click());
        p.circle_filled(pausa_rect.center() + Vec2::new(0.0, 2.0), 19.0, Color32::from_black_alpha(28));
        p.circle_filled(pausa_rect.center(), 19.0, pal().card);
        p.circle_stroke(pausa_rect.center(), 19.0, Stroke::new(1.0, pal().lavanda_clara));

        // Proteção ao sair: voltar (botão, Esc ou gesto/botão
        // voltar do Android) não sai direto — abre o diálogo.
        // Com o diálogo aberto, voltar de novo = continuar.
        // O voltar do Android chega pelo voltar.txt (ver
        // processar_voltar_android); se o mesmo toque também
        // virar BrowserBack/Esc aqui, ignora por ~500 ms pra
        // não abrir e fechar o diálogo no mesmo gesto.
        let voltar_recente = self
            .ultimo_voltar_android
            .is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        let voltar_tecla = !voltar_recente
            && ui.ctx().input(|i| {
                i.key_pressed(egui::Key::Escape) || i.key_pressed(egui::Key::BrowserBack)
            });
        if self.dialogo_sair {
            if voltar_tecla {
                self.dialogo_sair = false;
            }
        } else if resp_voltar.clicked() || voltar_tecla {
            self.pedir_sair();
        }
        let cfg = self.cfg();
        let Some(s) = self.sessao.as_mut() else { return };
        if resp_pausa.clicked() && !self.dialogo_sair {
            s.pausado = !s.pausado;
            s.ultimo = Instant::now();
            s.acumulado = Duration::ZERO;
            if s.pausado {
                gravar_save(s, true);
            }
        }
        p.text(
            pausa_rect.center(),
            Align2::CENTER_CENTER,
            if s.pausado { "▶" } else { "II" },
            FontId::proportional(14.0),
            pal().titulo,
        );
        // Chip de FPS com lugar fixo colado no Menu: antes ele só
        // desenhava se coubesse depois do nome, e nome de jogo
        // longo empurrava o chip pra fora — sumia no aparelho.
        // Agora quem encolhe é o nome.
        let fps_txt = if s.hardcore {
            "hardcore".to_string()
        } else if cfg.velocidade_x10 != 10 {
            format!("{:.0} fps  •  {}×", s.fps, cfg.velocidade())
        } else {
            format!("{:.0} fps", s.fps)
        };
        let larg_fps = p.layout_no_wrap(fps_txt.clone(), FontId::proportional(12.0), pal().verde_texto).size().x;
        let chip_fps = Rect::from_min_size(
            Pos2::new(menu_rect.left() - 8.0 - (larg_fps + 20.0), area.top() + 22.0),
            Vec2::new(larg_fps + 20.0, 24.0));
        let larg_max_nome = (chip_fps.left() - 8.0 - (area.left() + 64.0)).max(30.0);
        let mut nome_jogo = s.nome.clone();
        while nome_jogo.chars().count() > 4
            && p.layout_no_wrap(nome_jogo.clone(), FontId::proportional(16.0), pal().texto).size().x > larg_max_nome
        {
            nome_jogo.pop();
        }
        if nome_jogo != s.nome {
            nome_jogo = format!("{}…", nome_jogo.trim_end());
        }
        p.text(
            Pos2::new(area.left() + 64.0, area.top() + 34.0),
            Align2::LEFT_CENTER,
            &nome_jogo,
            FontId::proportional(16.0),
            pal().texto,
        );
        if cfg.mostrar_fps {
            p.rect_filled(chip_fps, 12.0, pal().chip_fps);
            p.text(chip_fps.center(), Align2::CENTER_CENTER, fps_txt,
                FontId::proportional(12.0), pal().verde_texto);
        }

        // Emulação com acumulador e velocidade (0,5×–4×).
        // Painel aberto/editor/pausa congela; Backspace segurado
        // no PC é rewind (igual ao SDL).
        let rewind_tecla = ui.ctx().input(|i| i.key_down(egui::Key::Backspace));
        if rewind_tecla && self.painel_jogo.is_none() && !self.editando && !self.dialogo_sair && cfg.rewind {
            self.rewind_voltar();
            if let Some(s) = self.sessao.as_mut() {
                s.ultimo = Instant::now();
                s.acumulado = Duration::ZERO;
            }
        }
        let Some(s) = self.sessao.as_mut() else { return };
        if !s.pausado && !self.editando && self.painel_jogo.is_none() && !self.dialogo_sair && !rewind_tecla {
            let velocidade = if s.hardcore && cfg.velocidade_x10 < 10 {
                1.0
            } else {
                cfg.velocidade()
            };
            s.acumulado += s.ultimo.elapsed().mul_f32(velocidade);
            s.ultimo = Instant::now();
            // Teto anti-espiral: no máximo ~3 quadros de atraso
            // além do que a velocidade pede por apresentação.
            let teto = FRAME * (3 + (velocidade.ceil() as u32));
            if s.acumulado > teto {
                s.acumulado = teto;
            }
            let atrasado = s.acumulado >= FRAME * 2;
            s.sys.set_input(input);
            let mut passos = 0u32;
            while s.acumulado >= FRAME && passos < 16 {
                let ultimo_passo = s.acumulado < FRAME * 2;
                // Render só no quadro que vai pra tela: passos
                // intermediários da velocidade alta e o frameskip
                // pulam a renderização da PPU (CPU/áudio rodam).
                let pular_render = if !ultimo_passo && velocidade > 1.0 {
                    true
                } else {
                    match cfg.frameskip {
                        Frameskip::Desligado => false,
                        Frameskip::Auto => atrasado && passos % 2 == 0 && !ultimo_passo,
                        Frameskip::Fixo(n) => {
                            s.frameskip_contador =
                                (s.frameskip_contador + 1) % (u16::from(n) + 1) as u8;
                            s.frameskip_contador != 0
                        }
                    }
                };
                s.sys.run_frame_skip_render(pular_render);
                s.acumulado -= FRAME;
                passos += 1;
                s.fps_contagem += 1;
                let mut audio = s.sys.take_audio();
                if velocidade > 1.0 && !ultimo_passo {
                    // Áudio excedente da aceleração é descartado;
                    // só o último passo soa.
                    drop(audio);
                } else {
                    ajustes::aplicar_volume(&mut audio, cfg.volume, cfg.mudo, cfg.mono);
                    if s.audio.is_none() {
                        s.audio = audio::Saida::abrir(cfg.latencia_audio_ms);
                    }
                    if let Some(saida) = s.audio.as_mut() {
                        saida.definir_latencia(cfg.latencia_audio_ms);
                        saida.escrever(&audio);
                    }
                }
            }
            // Rewind: captura a cada N quadros (anel em memória).
            if cfg.rewind && !s.hardcore && passos > 0 {
                s.rewind_desde += passos;
                if s.rewind_desde >= u32::from(cfg.rewind_intervalo.max(1)) {
                    s.rewind_desde = 0;
                    Self::rewind_capturar(s);
                }
            }
            if s.fps_desde.elapsed() >= Duration::from_millis(500) {
                s.fps = s.fps_contagem as f32 / s.fps_desde.elapsed().as_secs_f32();
                s.fps_contagem = 0;
                s.fps_desde = Instant::now();
            }
            gravar_save(s, false);
        } else {
            s.ultimo = Instant::now();
        }

        // Framebuffer -> textura: LUT de cor/paleta cinza,
        // ghosting e upscale 2x reusam o color.rs do core;
        // filtro nearest/bilinear vai nas opções da textura.
        let (w, h) = (s.sys.width(), s.sys.height());
        let params = cfg.color_params();
        if params.active() {
            if s.lut_params != Some(params) {
                s.lut = Some(ColorLut::build(&params));
                s.lut_params = Some(params);
            }
        } else {
            s.lut = None;
            s.lut_params = None;
        }
        let (tex_w, tex_h, pixels): (usize, usize, Vec<Color32>) = {
            let precisa_scratch = s.lut.is_some()
                || cfg.paleta_cinza
                || cfg.ghosting > 0
                || cfg.upscale != capixaba_emu::color::UpscaleMode::Desligado;
            if precisa_scratch {
                s.fb_scratch.clear();
                s.fb_scratch.extend(s.sys.framebuffer().iter().map(|&px| {
                    let px = match &s.lut {
                        Some(lut) => lut.map(px),
                        None => px,
                    };
                    if cfg.paleta_cinza {
                        let luma = (0.299 * f32::from((px >> 16) as u8)
                            + 0.587 * f32::from((px >> 8) as u8)
                            + 0.114 * f32::from(px as u8)) as u32;
                        (luma << 16) | (luma << 8) | luma
                    } else {
                        px
                    }
                }));
                if cfg.ghosting > 0 {
                    let mut prev = std::mem::take(&mut s.ghost_prev);
                    apply_ghosting(&mut s.fb_scratch, &mut prev, cfg.ghosting);
                    s.ghost_prev = prev;
                }
                let (fonte, fw, fh): (&[u32], usize, usize) =
                    if cfg.upscale != capixaba_emu::color::UpscaleMode::Desligado {
                        let mut dst = std::mem::take(&mut s.upscale_scratch);
                        upscale2x(&s.fb_scratch, w, h, cfg.upscale, &mut dst);
                        s.upscale_scratch = dst;
                        (&s.upscale_scratch, w * 2, h * 2)
                    } else {
                        (&s.fb_scratch, w, h)
                    };
                let pixels = fonte
                    .iter()
                    .map(|&px| Color32::from_rgb((px >> 16) as u8, (px >> 8) as u8, px as u8))
                    .collect();
                (fw, fh, pixels)
            } else {
                s.ghost_prev.clear();
                let pixels = s
                    .sys
                    .framebuffer()
                    .iter()
                    .map(|&px| Color32::from_rgb((px >> 16) as u8, (px >> 8) as u8, px as u8))
                    .collect();
                (w, h, pixels)
            }
        };
        let opcoes_textura = match cfg.filtro {
            FiltroTextura::Nearest => egui::TextureOptions::NEAREST,
            FiltroTextura::Bilinear => egui::TextureOptions::LINEAR,
        };
        let imagem = egui::ColorImage::new([tex_w, tex_h], pixels);
        match &mut s.textura {
            Some(tex) => tex.set(imagem, opcoes_textura),
            None => {
                s.textura = Some(ui.ctx().load_texture("framebuffer", imagem, opcoes_textura));
            }
        }
        let tex_id = s.textura.as_ref().unwrap().id();
        let aviso = s.aviso.clone();
        let pausado = s.pausado;

        // Tela do jogo conforme a escala escolhida, ocupando a
        // área de apresentação (não só a moldura 3:2).
        let proporcao = w as f32 / h as f32;
        let (tela, uv) = match cfg.escala {
            Escala::Ajustar => (
                encaixar(layout.area_tela, proporcao),
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            ),
            Escala::Esticar => (
                layout.area_tela,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            ),
            Escala::Preencher => {
                // Cobre a moldura cortando o excesso (uv central).
                let alvo = layout.area_tela.width() / layout.area_tela.height();
                let uv = if proporcao > alvo {
                    let visivel = alvo / proporcao;
                    Rect::from_min_max(
                        Pos2::new((1.0 - visivel) / 2.0, 0.0),
                        Pos2::new((1.0 + visivel) / 2.0, 1.0),
                    )
                } else {
                    let visivel = proporcao / alvo;
                    Rect::from_min_max(
                        Pos2::new(0.0, (1.0 - visivel) / 2.0),
                        Pos2::new(1.0, (1.0 + visivel) / 2.0),
                    )
                };
                (layout.area_tela, uv)
            }
            Escala::Inteira => {
                // Múltiplo inteiro do nativo (em pixels físicos).
                let ppp = ui.ctx().pixels_per_point().max(1.0);
                let escala = ((layout.area_tela.width() * ppp / w as f32)
                    .min(layout.area_tela.height() * ppp / h as f32))
                .floor()
                .max(1.0)
                    / ppp;
                (
                    Rect::from_center_size(
                        layout.area_tela.center(),
                        Vec2::new(w as f32 * escala, h as f32 * escala),
                    ),
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                )
            }
        };
        desenhar_corpo(&p, &layout, paisagem, tela, cfg.moldura);
        p.image(tex_id, tela, uv, Color32::WHITE);
        // Grade LCD/scanlines: textura do filtro do core,
        // regenerada só quando tamanho/intensidade mudam.
        if cfg.grade_lcd > 0 || cfg.scanlines > 0 {
            let ppp = ui.ctx().pixels_per_point().max(1.0);
            let dst_w = (tela.width() * ppp).round().max(1.0) as usize;
            let dst_h = (tela.height() * ppp).round().max(1.0) as usize;
            let chave_filtro = (dst_w, dst_h, cfg.grade_lcd, cfg.scanlines);
            if let Some(s) = self.sessao.as_mut() {
                if s.filtro_chave != chave_filtro || s.filtro_textura.is_none() {
                    let px = filter_pixels(dst_w, dst_h, w, h, cfg.grade_lcd, cfg.scanlines);
                    let pixels: Vec<Color32> = px
                        .iter()
                        .map(|&v| Color32::from_rgba_unmultiplied(0, 0, 0, (v >> 24) as u8))
                        .collect();
                    let img = egui::ColorImage::new([dst_w, dst_h], pixels);
                    match &mut s.filtro_textura {
                        Some(tex) => tex.set(img, egui::TextureOptions::NEAREST),
                        None => {
                            s.filtro_textura = Some(ui.ctx().load_texture(
                                "filtro-lcd",
                                img,
                                egui::TextureOptions::NEAREST,
                            ));
                        }
                    }
                    s.filtro_chave = chave_filtro;
                }
                if let Some(tex) = &s.filtro_textura {
                    p.image(
                        tex.id(),
                        tela,
                        Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                        Color32::WHITE,
                    );
                }
            }
        }
        if pausado && self.painel_jogo.is_none() {
            p.rect_filled(tela, 6.0, Color32::from_rgba_unmultiplied(43, 34, 74, 110));
            let pil = Rect::from_center_size(tela.center(), Vec2::new(150.0, 44.0));
            p.rect_filled(pil, 22.0, pal().card);
            p.text(pil.center(), Align2::CENTER_CENTER, "❚❚  Pausado",
                FontId::proportional(16.0), pal().titulo);
        }
        let analogico = if cfg.direcional == TipoDirecional::Analogico {
            let mut pontos: Vec<Pos2> = self.toques.values().copied().collect();
            ui.ctx().input(|i| {
                if i.pointer.primary_down() {
                    if let Some(pos) = i.pointer.interact_pos() {
                        pontos.push(pos);
                    }
                }
            });
            vetor_analogico(&pontos, &layout)
        } else {
            None
        };
        if cfg.crt > 0 { desenhar_crt(&p, tela, cfg.crt); }
        if cfg!(target_os = "android") || self.editando {
            desenhar_controles(&p, &layout, &input, &cfg, analogico);
        }
        match self.painel_jogo {
            Some(PainelJogo::Menu) => self.menu_do_jogo(ui, area, pausado),
            Some(PainelJogo::Estados) => self.painel_estados(ui, area),
            Some(PainelJogo::Cheats) => self.painel_cheats(ui, area),
            Some(PainelJogo::Ajustes) => self.painel_ajustes_jogo(ui, area),
            Some(PainelJogo::Rewind) => self.painel_rewind(ui, area),
            None => {}
        }
        if self.editando {
            self.editor_layout(ui, area, &layout, paisagem, sistema);
        }
        if self.confirmacao.is_some() {
            self.dialogo_confirmacao(ui, area);
        }
        if self.dialogo_sair {
            self.dialogo_sair(ui, area);
        }
        // Toast (aviso passageiro) + aviso persistente do save.
        let toast_texto = match &self.toast {
            Some((texto, quando)) if quando.elapsed() < Duration::from_secs(4) => {
                Some(texto.clone())
            }
            _ => None,
        };
        if let Some(texto) = toast_texto {
            let galley = p.layout(texto, FontId::proportional(13.5), pal().titulo,
                area.width() - 64.0);
            let caixa = Rect::from_center_size(
                Pos2::new(area.center().x, area.bottom() - 34.0),
                Vec2::new(galley.size().x + 32.0, galley.size().y + 18.0),
            );
            p.rect_filled(caixa.translate(Vec2::new(0.0, 3.0)), 16.0,
                Color32::from_black_alpha(40));
            p.rect_filled(caixa, 16.0, pal().card);
            p.rect_stroke(caixa, 16.0, Stroke::new(1.0, pal().lavanda_clara),
                StrokeKind::Inside);
            p.galley(Pos2::new(caixa.center().x - galley.size().x / 2.0,
                caixa.top() + 9.0), galley, pal().titulo);
        } else if !aviso.is_empty() {
            p.text(
                Pos2::new(area.center().x, area.bottom() - 16.0),
                Align2::CENTER_CENTER,
                aviso,
                FontId::proportional(12.0),
                pal().perigo,
            );
        }
    }

    /// Menu do jogo (☰) em folha concepção 2: estados,
    /// cheats, ajustes, rewind, velocidade rápida e sair.
    fn menu_do_jogo(&mut self, ui: &mut egui::Ui, area: Rect, pausado: bool) {
        let p = ui.painter().clone();
        let card = folha(&p, area, 380.0);
        let (nome, sistema, hardcore, qtd_cheats, cheats_ligados) =
            match self.sessao.as_ref() {
                Some(s) => (
                    s.nome.clone(),
                    s.sistema,
                    s.hardcore,
                    s.cheats.len(),
                    s.cheats.iter().filter(|c| c.on).count(),
                ),
                None => (String::new(), "", false, 0, 0),
            };
        if cabecalho_folha(ui, &p, card, &truncar(&nome, 26),
            &format!("{sistema}{}", if hardcore { "  •  hardcore" } else { "" })) {
            self.painel_jogo = None;
            return;
        }
        let cfg = self.cfg();
        let margem = 18.0;
        let mut y = card.top() + 92.0;
        // Velocidade rápida + mudo, sem sair do menu.
        p.text(Pos2::new(card.left() + margem, y), Align2::LEFT_CENTER,
            "Velocidade", FontId::proportional(13.0), pal().fraco);
        let opcoes_vel = ["0,5×", "1×", "2×", "4×"];
        let valores_vel = [5u8, 10, 20, 40];
        let ativo_vel = valores_vel.iter().position(|&v| v == cfg.velocidade_x10).unwrap_or(1);
        let chips_rect = Rect::from_min_size(
            Pos2::new(card.left() + margem, y + 14.0),
            Vec2::new(card.width() - margem * 2.0 - 62.0, 38.0));
        if let Some(i) = chips(ui, &p, chips_rect, &opcoes_vel, ativo_vel, "menu-velocidade") {
            if hardcore && valores_vel[i] < 10 {
                self.avisar("Hardcore: câmera lenta bloqueada");
            } else if self.cfg_jogo.is_some() {
                if let Some(c) = self.cfg_jogo.as_mut() {
                    c.velocidade_x10 = valores_vel[i];
                }
                self.salvar_cfg_jogo();
            } else {
                self.cfg_global.velocidade_x10 = valores_vel[i];
                self.salvar_cfg_global();
            }
        }
        let mudo_rect = Rect::from_min_size(
            Pos2::new(chips_rect.right() + 10.0, y + 14.0), Vec2::new(52.0, 38.0));
        let resp_mudo = ui.interact(mudo_rect, egui::Id::new("menu-mudo"), Sense::click());
        p.rect_filled(mudo_rect, 19.0,
            if cfg.mudo { pal().rosa_suave } else { pal().lavanda_clara });
        p.text(mudo_rect.center(), Align2::CENTER_CENTER,
            if cfg.mudo { "🔇" } else { "🔊" }, FontId::proportional(16.0), pal().titulo);
        if resp_mudo.clicked() {
            if self.cfg_jogo.is_some() {
                if let Some(c) = self.cfg_jogo.as_mut() {
                    c.mudo = !c.mudo;
                }
                self.salvar_cfg_jogo();
            } else {
                self.cfg_global.mudo = !self.cfg_global.mudo;
                self.salvar_cfg_global();
            }
        }
        y += 72.0;
        p.line_segment(
            [Pos2::new(card.left() + margem, y), Pos2::new(card.right() - margem, y)],
            Stroke::new(1.0, pal().lavanda_clara));
        y += 12.0;
        // Itens do menu (rolável em paisagem).
        let itens: [(&str, &str, String); 8] = [
            ("▶", if pausado { "Continuar" } else { "Pausar" }, String::new()),
            ("💾", "Savestates", format!("slot {}", cfg.slot)),
            ("★", "Cheats", if hardcore {
                "bloqueado no hardcore".into()
            } else if qtd_cheats == 0 {
                "nenhum pra este jogo".into()
            } else {
                format!("{cheats_ligados} de {qtd_cheats} ligados")
            }),
            ("⚙", "Ajustes do emulador", String::new()),
            ("⟲", "Rewind — voltar no tempo", if hardcore {
                "bloqueado no hardcore".into()
            } else if !cfg.rewind {
                "desligado nos ajustes".into()
            } else {
                String::new()
            }),
            ("✚", "Editar botões", String::new()),
            ("↻", "Reiniciar jogo", String::new()),
            ("‹", "Sair do jogo", String::new()),
        ];
        let topo_lista = y;
        let mut acao: Option<usize> = None;
        ui.add_space(topo_lista - area.top());
        egui::ScrollArea::vertical()
            .max_height(card.bottom() - topo_lista - 14.0)
            .show(ui, |ui| {
                let (rect_total, _) = ui.allocate_exact_size(
                    Vec2::new(card.width() - margem * 2.0, itens.len() as f32 * 56.0),
                    Sense::hover());
                let rect_total = Rect::from_min_size(
                    Pos2::new(card.left() + margem, rect_total.top()), rect_total.size());
                let p = ui.painter().clone();
                for (i, (icone, rotulo, detalhe)) in itens.iter().enumerate() {
                    let r = Rect::from_min_size(
                        Pos2::new(rect_total.left(), rect_total.top() + i as f32 * 56.0),
                        Vec2::new(rect_total.width(), 50.0));
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let resp = ui.interact(r, egui::Id::new(("menu-item", i)), Sense::click());
                    if resp.hovered() || resp.is_pointer_button_down_on() {
                        p.rect_filled(r, 16.0, pal().superficie);
                    }
                    let c = Pos2::new(r.left() + 28.0, r.center().y);
                    let perigo = i == 7;
                    p.circle_filled(c, 17.0, if perigo {
                        pal().rosa_suave
                    } else {
                        pal().lavanda_clara
                    });
                    p.text(c, Align2::CENTER_CENTER, *icone, FontId::proportional(15.0),
                        if perigo { pal().perigo } else { pal().titulo });
                    let detalhe_w = if detalhe.is_empty() {
                        0.0
                    } else {
                        largura_texto(&p, detalhe, FontId::proportional(12.0)) + 20.0
                    };
                    p.text(Pos2::new(r.left() + 58.0, r.center().y), Align2::LEFT_CENTER,
                        texto_que_cabe(&p, rotulo, FontId::proportional(15.5),
                            r.width() - 58.0 - detalhe_w),
                        FontId::proportional(15.5), pal().texto);
                    if !detalhe.is_empty() {
                        p.text(Pos2::new(r.right() - 12.0, r.center().y),
                            Align2::RIGHT_CENTER,
                            texto_que_cabe(&p, detalhe, FontId::proportional(12.0),
                                r.width() * 0.45),
                            FontId::proportional(12.0), pal().fraco);
                    }
                    if resp.clicked() {
                        acao = Some(i);
                    }
                }
            });
        match acao {
            Some(0) => {
                self.painel_jogo = None;
                if let Some(s) = self.sessao.as_mut() {
                    s.pausado = !s.pausado;
                    s.ultimo = Instant::now();
                    s.acumulado = Duration::ZERO;
                    if s.pausado {
                        gravar_save(s, true);
                    }
                }
            }
            Some(1) => {
                self.recarregar_slots();
                self.painel_jogo = Some(PainelJogo::Estados);
            }
            Some(2) => self.painel_jogo = Some(PainelJogo::Cheats),
            Some(3) => self.painel_jogo = Some(PainelJogo::Ajustes),
            Some(4) => self.painel_jogo = Some(PainelJogo::Rewind),
            Some(5) => {
                self.painel_jogo = None;
                self.editando = true;
                self.arrasto = None;
            }
            Some(6) => self.confirmacao = Some(Confirmacao::Reiniciar),
            Some(7) => self.pedir_sair(),
            _ => {}
        }
    }

    /// Savestates: 8 slots com miniatura, data/hora, salvar/
    /// carregar/apagar e confirmação de sobrescrita.
    fn painel_estados(&mut self, ui: &mut egui::Ui, area: Rect) {
        if self.slots.is_empty() {
            self.recarregar_slots();
        }
        let p = ui.painter().clone();
        let card = folha(&p, area, 520.0);
        let (nome, hardcore, saf) = match self.sessao.as_ref() {
            Some(s) => (s.nome.clone(), s.hardcore, s.saf.is_some()),
            None => (String::new(), false, false),
        };
        if cabecalho_folha(ui, &p, card, "Savestates", &truncar(&nome, 30)) {
            self.painel_jogo = Some(PainelJogo::Menu);
            return;
        }
        let margem = 18.0;
        let nota = if hardcore {
            "Hardcore: salvar pode, carregar é bloqueado. O save do jogo (.sav) nunca é tocado pelos estados."
        } else if saf {
            "Guardados no app (a pasta do jogo é do Android). O save do jogo (.sav) nunca é tocado pelos estados."
        } else {
            "Guardados ao lado do jogo (jogo.state1, jogo.state2…). O save do jogo (.sav) nunca é tocado pelos estados."
        };
        let galley = p.layout(nota.into(), FontId::proportional(12.5), pal().fraco,
            card.width() - margem * 2.0);
        let nota_h = galley.size().y;
        p.galley(Pos2::new(card.left() + margem, card.top() + 86.0), galley, pal().fraco);
        let topo = card.top() + 94.0 + nota_h;
        let slot_atual = self.cfg().slot;
        let mut acao: Option<(u8, u8)> = None; // (slot, 0 salvar 1 carregar 2 apagar)
        // Miniaturas preguiçosas.
        let rom = self.rom_info_da_sessao();
        let chave = self.sessao.as_ref().map(|s| s.chave.clone()).unwrap_or_default();
        if let Some(rom) = &rom {
            for info in &self.slots {
                if info.existe && !self.slot_texturas.contains_key(&info.slot) {
                    let caminho =
                        caminho_miniatura(&self.cache_dir, rom, &chave, info.slot);
                    if let Some(img) = std::fs::read(&caminho)
                        .ok()
                        .and_then(|b| decodificar_imagem(&b))
                    {
                        let tex = ui.ctx().load_texture(
                            format!("slot-{}", info.slot),
                            img,
                            egui::TextureOptions::NEAREST,
                        );
                        self.slot_texturas.insert(info.slot, tex);
                    }
                }
            }
        }
        ui.add_space(topo - area.top());
        egui::ScrollArea::vertical()
            .max_height(card.bottom() - topo - 14.0)
            .show(ui, |ui| {
                let altura_linha = 86.0;
                let (rect_total, _) = ui.allocate_exact_size(
                    Vec2::new(card.width() - margem * 2.0, 8.0 * altura_linha),
                    Sense::hover());
                let rect_total = Rect::from_min_size(
                    Pos2::new(card.left() + margem, rect_total.top()), rect_total.size());
                let p = ui.painter().clone();
                for info in &self.slots {
                    let r = Rect::from_min_size(
                        Pos2::new(rect_total.left(),
                            rect_total.top() + (info.slot as f32 - 1.0) * altura_linha),
                        Vec2::new(rect_total.width(), altura_linha - 8.0));
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    let atual = info.slot == slot_atual;
                    p.rect_filled(r, 16.0, if atual {
                        pal().superficie
                    } else {
                        pal().superficie_clara
                    });
                    p.rect_stroke(r, 16.0, Stroke::new(
                        if atual { 1.5 } else { 1.0 },
                        if atual { pal().lavanda } else { pal().lavanda_clara }),
                        StrokeKind::Inside);
                    // Miniatura + slot/data em cima, botões embaixo.
                    let mini = Rect::from_min_size(
                        Pos2::new(r.left() + 10.0, r.top() + 7.0), Vec2::new(58.0, 38.0));
                    p.rect_filled(mini, 8.0, Color32::from_rgb(30, 26, 48));
                    match self.slot_texturas.get(&info.slot) {
                        Some(tex) if info.existe => {
                            let uv = uv_cover(tex.size_vec2(), mini.size());
                            p.image(tex.id(), mini, uv, Color32::WHITE);
                        }
                        _ => {
                            p.text(mini.center(), Align2::CENTER_CENTER,
                                if info.existe { "sem foto" } else { "vazio" },
                                FontId::proportional(11.0),
                                Color32::from_white_alpha(170));
                        }
                    }
                    p.text(Pos2::new(mini.right() + 12.0, r.top() + 20.0),
                        Align2::LEFT_CENTER, format!("Slot {}", info.slot),
                        FontId::proportional(15.0), pal().texto);
                    let detalhe = if info.existe {
                        match info.modificado {
                            Some(ts) => format!("{}  •  {} KB",
                                ajustes::formatar_data_hora(ts),
                                info.tamanho / 1024),
                            None => format!("{} KB", info.tamanho / 1024),
                        }
                    } else {
                        "Nenhum estado guardado".to_string()
                    };
                    p.text(Pos2::new(mini.right() + 12.0, r.top() + 38.0),
                        Align2::LEFT_CENTER,
                        texto_que_cabe(&p, &detalhe, FontId::proportional(12.0),
                            r.right() - mini.right() - 24.0),
                        FontId::proportional(12.0), pal().fraco);
                    let botoes: [(&str, bool); 3] = [
                        ("Salvar", true),
                        ("Carregar", info.existe && !hardcore),
                        ("Apagar", info.existe),
                    ];
                    let bw = (r.width() - 20.0 - 16.0) / 3.0;
                    for (i, (rotulo, ativo)) in botoes.iter().enumerate() {
                        let b = Rect::from_min_size(
                            Pos2::new(r.left() + 10.0 + i as f32 * (bw + 8.0),
                                r.bottom() - 27.0),
                            Vec2::new(bw, 22.0));
                        let resp = ui.interact(b,
                            egui::Id::new(("slot-botao", info.slot, i)), Sense::click());
                        let cor_fundo = if !ativo {
                            pal().desativado
                        } else if i == 0 {
                            pal().verde
                        } else if i == 2 {
                            pal().rosa_suave
                        } else {
                            pal().lavanda_clara
                        };
                        p.rect_filled(b, 12.0, cor_fundo);
                        p.text(b.center(), Align2::CENTER_CENTER, *rotulo,
                            FontId::proportional(12.5),
                            if !ativo {
                                pal().texto_desativado
                            } else if i == 0 {
                                Color32::WHITE
                            } else if i == 2 {
                                pal().perigo
                            } else {
                                pal().titulo
                            });
                        if resp.clicked() && *ativo {
                            acao = Some((info.slot, i as u8));
                        }
                    }
                }
            });
        match acao {
            Some((slot, 0)) => {
                let ocupado = self.slots.iter().any(|s| s.slot == slot && s.existe);
                if ocupado {
                    self.confirmacao = Some(Confirmacao::SobrescreverSlot(slot));
                } else {
                    self.salvar_estado(slot);
                }
            }
            Some((slot, 1)) => {
                self.confirmacao = Some(Confirmacao::CarregarSlot(slot));
            }
            Some((slot, 2)) => {
                self.confirmacao = Some(Confirmacao::ApagarSlot(slot));
            }
            _ => {}
        }
    }

    /// Cheats do jogo: lista com interruptores + adicionar manual.
    fn painel_cheats(&mut self, ui: &mut egui::Ui, area: Rect) {
        let p = ui.painter().clone();
        let card = folha(&p, area, 520.0);
        let (nome, hardcore, total) = match self.sessao.as_ref() {
            Some(s) => (s.nome.clone(), s.hardcore, s.cheats.len()),
            None => (String::new(), false, 0),
        };
        if cabecalho_folha(ui, &p, card, "Cheats", &truncar(&nome, 30)) {
            self.painel_jogo = Some(PainelJogo::Menu);
            return;
        }
        let margem = 18.0;
        let mut y = card.top() + 86.0;
        if hardcore {
            let galley = p.layout(
                "Modo hardcore: cheats bloqueados nesta sessão. Desligue o hardcore nos ajustes (reinicia o jogo) pra usar."
                    .into(), FontId::proportional(13.0), pal().perigo,
                card.width() - margem * 2.0);
            p.galley(Pos2::new(card.left() + margem, y), galley, pal().perigo);
            y += 48.0;
        }
        // Lista rolável (deixa espaço pro formulário embaixo).
        let altura_form = 168.0;
        let topo_lista = y;
        let mut alternar: Option<usize> = None;
        if total == 0 {
            let galley = p.layout(
                "Nenhum cheat encontrado pra este jogo. Coloque um arquivo .cht ou .cheats ao lado do jogo, ou adicione um código aqui embaixo."
                    .into(), FontId::proportional(13.5), pal().fraco,
                card.width() - margem * 2.0);
            p.galley(Pos2::new(card.left() + margem, y + 8.0), galley, pal().fraco);
        } else if let Some(s) = self.sessao.as_ref() {
            let entradas: Vec<(String, bool, bool)> = s
                .cheats
                .iter()
                .map(|c| (c.name.clone(), c.on, c.manual))
                .collect();
            ui.add_space(topo_lista - area.top());
            egui::ScrollArea::vertical()
                .max_height((card.bottom() - altura_form - topo_lista).max(80.0))
                .show(ui, |ui| {
                    let (rect_total, _) = ui.allocate_exact_size(
                        Vec2::new(card.width() - margem * 2.0, entradas.len() as f32 * 58.0),
                        Sense::hover());
                    let rect_total = Rect::from_min_size(
                        Pos2::new(card.left() + margem, rect_total.top()), rect_total.size());
                    let p = ui.painter().clone();
                    for (i, (nome_cheat, ligado, manual)) in entradas.iter().enumerate() {
                        let r = Rect::from_min_size(
                            Pos2::new(rect_total.left(), rect_total.top() + i as f32 * 58.0),
                            Vec2::new(rect_total.width(), 52.0));
                        if !ui.is_rect_visible(r) {
                            continue;
                        }
                        p.rect_filled(r, 14.0, pal().superficie_clara);
                        p.rect_stroke(r, 14.0, Stroke::new(1.0, pal().lavanda_clara),
                            StrokeKind::Inside);
                        p.text(Pos2::new(r.left() + 14.0, r.center().y - 8.0),
                            Align2::LEFT_CENTER,
                            texto_que_cabe(&p, nome_cheat, FontId::proportional(14.0),
                                r.width() - 96.0),
                            FontId::proportional(14.0), pal().texto);
                        p.text(Pos2::new(r.left() + 14.0, r.center().y + 12.0),
                            Align2::LEFT_CENTER,
                            if *manual { "manual" } else { "banco / .cht" },
                            FontId::proportional(11.5), pal().fraco);
                        let sw = Rect::from_min_size(
                            Pos2::new(r.right() - 66.0, r.center().y - 14.0),
                            Vec2::new(52.0, 28.0));
                        if interruptor(ui, &p, sw, *ligado && !hardcore,
                            egui::Id::new(("cheat-sw", i))) && !hardcore {
                            alternar = Some(i);
                        }
                    }
                });
        }
        if let Some(i) = alternar {
            self.alternar_cheat(i);
        }
        // Formulário: adicionar cheat manual.
        let form = Rect::from_min_max(
            Pos2::new(card.left() + margem, card.bottom() - altura_form + 8.0),
            Pos2::new(card.right() - margem, card.bottom() - 14.0));
        p.line_segment([Pos2::new(form.left(), form.top() - 4.0),
                        Pos2::new(form.right(), form.top() - 4.0)],
            Stroke::new(1.0, pal().lavanda_clara));
        p.text(Pos2::new(form.left(), form.top() + 14.0), Align2::LEFT_CENTER,
            "Adicionar cheat", FontId::proportional(15.0), pal().texto);
        let campo_nome = Rect::from_min_size(
            Pos2::new(form.left(), form.top() + 28.0), Vec2::new(form.width(), 38.0));
        let campo_codigo = Rect::from_min_size(
            Pos2::new(form.left(), form.top() + 74.0),
            Vec2::new(form.width() - 128.0, 38.0));
        campo_texto(ui, campo_nome, &mut self.novo_cheat_nome, "Nome (ex.: Vida infinita)");
        campo_texto(ui, campo_codigo, &mut self.novo_cheat_codigo,
            "Código (ex.: 82005230 03E7)");
        let botao = Rect::from_min_size(
            Pos2::new(campo_codigo.right() + 10.0, form.top() + 74.0),
            Vec2::new(118.0, 38.0));
        let resp = ui.interact(botao, egui::Id::new("cheat-adicionar"), Sense::click());
        gradiente_vertical(&p, botao, 19.0, pal().verde_claro, pal().verde_escuro);
        p.text(botao.center(), Align2::CENTER_CENTER, "Adicionar",
            FontId::proportional(14.0), Color32::WHITE);
        if resp.clicked() {
            self.adicionar_cheat();
        }
        p.text(Pos2::new(form.left(), form.top() + 128.0), Align2::LEFT_CENTER,
            "Antes do 1º cheat ligado, guardamos .sav.antes-cheat.",
            FontId::proportional(11.5), pal().fraco);
    }

    /// Rewind: segurar o botão volta no tempo (anel em memória).
    fn painel_rewind(&mut self, ui: &mut egui::Ui, area: Rect) {
        let p = ui.painter().clone();
        p.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(43, 34, 74, 90));
        let card = Rect::from_center_size(area.center(),
            Vec2::new((area.width() - 40.0).min(380.0), 340.0));
        p.rect_filled(card.translate(Vec2::new(0.0, 6.0)), 24.0,
            Color32::from_black_alpha(44));
        p.rect_filled(card, 24.0, pal().card);
        p.rect_stroke(card, 24.0, Stroke::new(1.0, pal().lavanda_clara), StrokeKind::Inside);
        let cfg = self.cfg();
        let (hardcore, estados) = match self.sessao.as_ref() {
            Some(s) => (s.hardcore, s.rewind_ring.len()),
            None => (false, 0),
        };
        let segundos = estados as f32 * f32::from(cfg.rewind_intervalo) / 59.73;
        p.text(Pos2::new(card.center().x, card.top() + 38.0), Align2::CENTER_CENTER,
            "⟲  Rewind", FontId::proportional(22.0), pal().titulo);
        let texto = if hardcore {
            "Bloqueado no modo hardcore.".to_string()
        } else if !cfg.rewind {
            "Desligado nos ajustes do emulador.".to_string()
        } else if estados == 0 {
            "Ainda sem estados guardados — jogue um pouco e volte aqui.".to_string()
        } else {
            format!("Segure o botão pra voltar no tempo.\n≈ {segundos:.0} s guardados ({estados} estados).")
        };
        let galley = p.layout(texto, FontId::proportional(13.5), pal().fraco,
            card.width() - 48.0);
        p.galley(Pos2::new(card.center().x - galley.size().x / 2.0, card.top() + 62.0),
            galley, pal().fraco);
        let botao = Rect::from_center_size(
            Pos2::new(card.center().x, card.center().y + 34.0), Vec2::new(220.0, 76.0));
        let ativo = !hardcore && cfg.rewind && estados > 0;
        let resp = ui.interact(botao, egui::Id::new("rewind-segurar"), Sense::click_and_drag());
        let segurando = ativo && resp.is_pointer_button_down_on();
        gradiente_vertical(&p, botao, 38.0,
            if segurando { pal().verde } else if ativo { pal().lavanda } else { pal().lavanda_clara },
            if segurando { pal().verde_escuro } else { pal().roxo_vivo });
        p.text(botao.center(), Align2::CENTER_CENTER,
            if segurando { "Voltando…" } else { "Segurar pra voltar" },
            FontId::proportional(16.0), Color32::WHITE);
        if segurando && self.rewind_ultimo_pop.elapsed() >= Duration::from_millis(100) {
            self.rewind_ultimo_pop = Instant::now();
            self.rewind_voltar();
        }
        let fechar = Rect::from_center_size(
            Pos2::new(card.center().x, card.bottom() - 36.0), Vec2::new(150.0, 40.0));
        let resp_fechar = ui.interact(fechar, egui::Id::new("rewind-fechar"), Sense::click());
        p.rect_filled(fechar, 20.0, pal().lavanda_clara);
        p.text(fechar.center(), Align2::CENTER_CENTER, "Voltar ao jogo",
            FontId::proportional(14.0), pal().titulo);
        if resp_fechar.clicked() {
            self.painel_jogo = None;
        }
    }

    /// Diálogo de confirmação (sobrescrever/carregar/apagar
    /// slot, hardcore, reiniciar, restaurar).
    fn dialogo_confirmacao(&mut self, ui: &mut egui::Ui, area: Rect) {
        let Some(confirmacao) = self.confirmacao else { return };
        let (titulo, corpo, rotulo_ok, perigo) = match confirmacao {
            Confirmacao::SobrescreverSlot(slot) => (
                format!("Sobrescrever o slot {slot}?"),
                "O estado guardado nele será substituído pelo momento atual do jogo.".into(),
                "Sobrescrever", false),
            Confirmacao::CarregarSlot(slot) => (
                format!("Carregar o slot {slot}?"),
                "O jogo volta pro momento guardado. O save do jogo (.sav) é preservado.".into(),
                "Carregar", false),
            Confirmacao::ApagarSlot(slot) => (
                format!("Apagar o slot {slot}?"),
                "O estado e a miniatura serão apagados. O save do jogo (.sav) não é tocado.".into(),
                "Apagar", true),
            Confirmacao::Hardcore(true) => (
                "Ligar o modo hardcore?".into(),
                "Sem carregar estados, cheats, rewind ou câmera lenta — e o jogo reinicia agora. Vale só pra este jogo.".into(),
                "Ligar e reiniciar", true),
            Confirmacao::Hardcore(false) => (
                "Desligar o modo hardcore?".into(),
                "Estados, cheats e rewind voltam a valer — e o jogo reinicia agora.".into(),
                "Desligar e reiniciar", false),
            Confirmacao::Reiniciar => (
                "Reiniciar o jogo?".into(),
                "Volta pra tela inicial do jogo. O save (.sav) é gravado antes.".into(),
                "Reiniciar", false),
            Confirmacao::ApagarConfigJogo => (
                "Apagar ajustes deste jogo?".into(),
                "Este jogo volta a usar as configurações globais.".into(),
                "Apagar", true),
            Confirmacao::RestaurarPadrao => (
                "Restaurar configurações?".into(),
                "Vídeo, áudio e jogo voltam ao padrão neste escopo.".into(),
                "Restaurar", true),
        };
        let p = ui.painter().clone();
        p.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(43, 34, 74, 110));
        let largura = (area.width() - 48.0).min(360.0);
        let galley = p.layout(corpo, FontId::proportional(13.5), pal().fraco, largura - 40.0);
        let altura = 118.0 + galley.size().y;
        let card = Rect::from_center_size(area.center(), Vec2::new(largura, altura));
        p.rect_filled(card.translate(Vec2::new(0.0, 6.0)), 22.0,
            Color32::from_black_alpha(50));
        p.rect_filled(card, 22.0, pal().card);
        p.text(Pos2::new(card.left() + 20.0, card.top() + 30.0), Align2::LEFT_CENTER,
            texto_que_cabe(&p, &titulo, FontId::proportional(17.0), largura - 40.0),
            FontId::proportional(17.0), pal().titulo);
        p.galley(Pos2::new(card.left() + 20.0, card.top() + 50.0), galley, pal().fraco);
        let cancelar = Rect::from_min_size(
            Pos2::new(card.left() + 20.0, card.bottom() - 60.0),
            Vec2::new((largura - 52.0) / 2.0, 42.0));
        let ok = Rect::from_min_size(
            Pos2::new(cancelar.right() + 12.0, card.bottom() - 60.0),
            Vec2::new((largura - 52.0) / 2.0, 42.0));
        let resp_cancelar = ui.interact(cancelar, egui::Id::new("confirmar-cancelar"),
            Sense::click());
        let resp_ok = ui.interact(ok, egui::Id::new("confirmar-ok"), Sense::click());
        p.rect_filled(cancelar, 21.0, pal().lavanda_clara);
        p.text(cancelar.center(), Align2::CENTER_CENTER, "Cancelar",
            FontId::proportional(14.0), pal().titulo);
        if perigo {
            p.rect_filled(ok, 21.0, Color32::from_rgb(190, 24, 93));
        } else {
            gradiente_vertical(&p, ok, 21.0, pal().verde_claro,
                pal().verde_escuro);
        }
        p.text(ok.center(), Align2::CENTER_CENTER, rotulo_ok,
            FontId::proportional(14.0), Color32::WHITE);
        if resp_cancelar.clicked() {
            self.confirmacao = None;
        }
        if resp_ok.clicked() {
            self.confirmacao = None;
            match confirmacao {
                Confirmacao::SobrescreverSlot(slot) => self.salvar_estado(slot),
                Confirmacao::CarregarSlot(slot) => self.carregar_estado(slot),
                Confirmacao::ApagarSlot(slot) => self.apagar_estado(slot),
                Confirmacao::Hardcore(ligar) => self.definir_hardcore(ligar),
                Confirmacao::Reiniciar => self.reiniciar_jogo(),
                Confirmacao::ApagarConfigJogo => {
                    if let Some(s) = self.sessao.as_ref() {
                        let caminho = self.caminho_cfg_jogo(&s.chave);
                        let _ = std::fs::remove_file(caminho);
                    }
                    let hardcore_antes = self.sessao.as_ref().map(|s| s.hardcore);
                    self.cfg_jogo = None;
                    self.escopo_jogo = false;
                    if hardcore_antes == Some(true) {
                        if let Some(s) = self.sessao.as_mut() {
                            s.hardcore = false;
                        }
                        self.reiniciar_jogo();
                    }
                    self.avisar("Ajustes deste jogo apagados");
                }
                Confirmacao::RestaurarPadrao => {
                    let hardcore = self.cfg().hardcore;
                    let mut padrao = Ajustes::default();
                    padrao.hardcore = hardcore;
                    padrao.tema = self.cfg_global.tema;
                    if self.escopo_jogo && self.sessao.is_some() {
                        self.cfg_jogo = Some(padrao);
                        self.salvar_cfg_jogo();
                    } else {
                        self.cfg_global = padrao;
                        self.salvar_cfg_global();
                    }
                    self.avisar("Configurações restauradas");
                }
            }
        }
    }

    /// Diálogo "Sair do jogo?": salvar estado e sair / sair
    /// sem salvar / continuar jogando. O .sav do jogo é
    /// gravado protegido nos dois caminhos de saída; o que
    /// muda é o savestate.
    fn dialogo_sair(&mut self, ui: &mut egui::Ui, area: Rect) {
        let (nome, slot) = match self.sessao.as_ref() {
            Some(s) => (s.nome.clone(), self.cfg().slot),
            None => {
                self.dialogo_sair = false;
                return;
            }
        };
        let p = ui.painter().clone();
        p.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(43, 34, 74, 110));
        let largura = (area.width() - 48.0).min(360.0);
        let corpo = format!(
            "Salvar estado guarda o momento atual no slot {slot} e você volta nele ao abrir. O save do jogo (.sav) é gravado de qualquer jeito."
        );
        let galley = p.layout(corpo, FontId::proportional(13.5), pal().fraco,
            largura - 40.0);
        let altura = 108.0 + galley.size().y + 3.0 * 54.0;
        let card = Rect::from_center_size(area.center(), Vec2::new(largura, altura));
        p.rect_filled(card.translate(Vec2::new(0.0, 6.0)), 22.0,
            Color32::from_black_alpha(50));
        p.rect_filled(card, 22.0, pal().card);
        p.text(Pos2::new(card.left() + 20.0, card.top() + 30.0), Align2::LEFT_CENTER,
            "Sair do jogo?", FontId::proportional(18.0), pal().titulo);
        p.text(Pos2::new(card.left() + 20.0, card.top() + 54.0), Align2::LEFT_CENTER,
            texto_que_cabe(&p, &nome, FontId::proportional(13.0), largura - 40.0),
            FontId::proportional(13.0), pal().fraco);
        p.galley(Pos2::new(card.left() + 20.0, card.top() + 72.0), galley, pal().fraco);
        let botoes: [(&str, u8); 3] = [
            ("Salvar estado e sair", 0),
            ("Sair sem salvar", 1),
            ("Continuar jogando", 2),
        ];
        let mut acao: Option<u8> = None;
        for (i, (rotulo, id)) in botoes.iter().enumerate() {
            let r = Rect::from_min_size(
                Pos2::new(card.left() + 20.0,
                    card.bottom() - 20.0 - (3 - i) as f32 * 54.0 + 12.0),
                Vec2::new(largura - 40.0, 44.0));
            let resp = ui.interact(r, egui::Id::new(("sair-botao", id)), Sense::click());
            match id {
                0 => gradiente_vertical(&p, r, 22.0, pal().verde_claro, pal().verde_escuro),
                1 => { p.rect_filled(r, 22.0, pal().rosa_suave); }
                _ => { p.rect_filled(r, 22.0, pal().superficie); }
            }
            p.text(r.center(), Align2::CENTER_CENTER, *rotulo,
                FontId::proportional(15.0),
                match id {
                    0 => Color32::WHITE,
                    1 => pal().perigo,
                    _ => pal().titulo,
                });
            if resp.clicked() {
                acao = Some(*id);
            }
        }
        match acao {
            Some(0) => {
                self.dialogo_sair = false;
                self.salvar_estado(slot);
                self.fechar_sessao();
            }
            Some(1) => self.fechar_sessao(),
            Some(2) => self.dialogo_sair = false,
            _ => {}
        }
    }


    /// Atalhos Select+... (iguais ao SDL/R36S, adaptados ao
    /// touch/teclado): Select+R salva e Select+L carrega o
    /// slot atual, Select+Start abre o menu, Select+B pausa,
    /// Select+↑/↓ troca o slot e Select+←/→ a velocidade.
    /// Dispara na borda (segurar não repete) e consome o
    /// combo: o jogo não recebe Select nem o botão parceiro.
    /// Devolve o input que sobra pro jogo.
    fn processar_atalhos(&mut self, input: Input) -> Input {
        let antes = self.combo_anterior;
        self.combo_anterior = input;
        if !input.select || self.sessao.is_none() {
            return input;
        }
        // Borda do par: apertou o parceiro com Select segurado
        // ou apertou Select com o parceiro já segurado.
        let borda = |agora: bool, era: bool| agora && !(antes.select && era);
        let slot = self.cfg().slot.clamp(1, 8);
        if borda(input.r, antes.r) {
            self.salvar_estado(slot);
        } else if borda(input.l, antes.l) {
            self.carregar_estado(slot);
        } else if borda(input.start, antes.start) {
            self.painel_jogo = Some(PainelJogo::Menu);
            self.confirmacao = None;
        } else if borda(input.b, antes.b) {
            if let Some(s) = self.sessao.as_mut() {
                s.pausado = !s.pausado;
                s.ultimo = Instant::now();
                s.acumulado = Duration::ZERO;
                let pausado = s.pausado;
                if pausado {
                    gravar_save(s, true);
                }
                self.avisar(if pausado { "Pausado (Select+B)" } else { "Continuando" });
            }
        } else if borda(input.up, antes.up) || borda(input.down, antes.down) {
            let novo = if input.up {
                if slot >= 8 { 1 } else { slot + 1 }
            } else if slot <= 1 { 8 } else { slot - 1 };
            self.definir_slot(novo);
            self.avisar(format!("Slot {novo} (Select+↑/↓)"));
        } else if borda(input.right, antes.right) || borda(input.left, antes.left) {
            let valores = [5u8, 10, 20, 40];
            let atual = valores.iter().position(|&v| v == self.cfg().velocidade_x10).unwrap_or(1);
            let novo = if input.right {
                (atual + 1).min(valores.len() - 1)
            } else {
                atual.saturating_sub(1)
            };
            let hardcore = self.sessao.as_ref().map(|s| s.hardcore).unwrap_or(false);
            if hardcore && valores[novo] < 10 {
                self.avisar("Hardcore: câmera lenta bloqueada");
            } else {
                self.definir_velocidade(valores[novo]);
                self.avisar(format!("Velocidade {}× (Select+←/→)",
                    f32::from(valores[novo]) / 10.0));
            }
        }
        // Combo consumido enquanto Select estiver com parceiro.
        let mut resto = input;
        if input.r || input.l || input.start || input.b
            || input.up || input.down || input.left || input.right {
            resto.select = false;
            resto.r = false;
            resto.l = false;
            resto.start = false;
            resto.b = false;
            resto.up = false;
            resto.down = false;
            resto.left = false;
            resto.right = false;
        }
        resto
    }

    fn definir_slot(&mut self, slot: u8) {
        if self.cfg_jogo.is_some() {
            if let Some(cfg) = self.cfg_jogo.as_mut() { cfg.slot = slot; }
            self.salvar_cfg_jogo();
        } else {
            self.cfg_global.slot = slot;
            self.salvar_cfg_global();
        }
    }

    fn definir_velocidade(&mut self, velocidade_x10: u8) {
        if self.cfg_jogo.is_some() {
            if let Some(cfg) = self.cfg_jogo.as_mut() {
                cfg.velocidade_x10 = velocidade_x10;
            }
            self.salvar_cfg_jogo();
        } else {
            self.cfg_global.velocidade_x10 = velocidade_x10;
            self.salvar_cfg_global();
        }
    }

    fn ler_input(&mut self, ctx: &egui::Context, layout: &Layout) -> Input {
        let mut pontos: Vec<Pos2> = self.toques.values().copied().collect();
        ctx.input(|i| {
            if i.pointer.primary_down() {
                if let Some(pos) = i.pointer.interact_pos() {
                    pontos.push(pos);
                }
            }
        });
        let dentro = |r: Rect| pontos.iter().any(|pos| r.contains(*pos));
        // Analógico: vetor do dedo dentro do círculo vira
        // direção (com diagonal e zona morta); setinhas usam
        // os retângulos da cruz como antes.
        let analogico = if self.cfg().direcional == TipoDirecional::Analogico {
            vetor_analogico(&pontos, layout)
        } else {
            None
        };
        let (up, down, left, right) = match analogico {
            Some(v) => (v.y < -0.35, v.y > 0.35, v.x < -0.35, v.x > 0.35),
            None if self.cfg().direcional == TipoDirecional::Analogico => {
                (false, false, false, false)
            }
            None => (
                dentro(layout.cima),
                dentro(layout.baixo),
                dentro(layout.esquerda),
                dentro(layout.direita),
            ),
        };
        let mut input = Input {
            a: dentro(layout.a),
            b: dentro(layout.b),
            l: dentro(layout.l),
            r: dentro(layout.r),
            start: dentro(layout.start),
            select: dentro(layout.select),
            up,
            down,
            left,
            right,
        };
        // Teclado remapeável (PC) + Shift=Select sempre.
        let teclas = self.teclas;
        ctx.input(|i| {
            input.up |= i.key_down(teclas[0]);
            input.down |= i.key_down(teclas[1]);
            input.left |= i.key_down(teclas[2]);
            input.right |= i.key_down(teclas[3]);
            input.a |= i.key_down(teclas[4]);
            input.b |= i.key_down(teclas[5]);
            input.l |= i.key_down(teclas[6]);
            input.r |= i.key_down(teclas[7]);
            input.start |= i.key_down(teclas[8]);
            input.select |= i.key_down(teclas[9]) || i.modifiers.shift;
        });
        #[cfg(not(target_os = "android"))]
        {
            let pad = self.controle.ler();
            input.a |= pad.a; input.b |= pad.b; input.l |= pad.l; input.r |= pad.r;
            input.start |= pad.start; input.select |= pad.select;
            input.up |= pad.up; input.down |= pad.down;
            input.left |= pad.left; input.right |= pad.right;
        }
        input
    }

    /// Editor de layout: arrastar botões, slider/pinch de
    /// tamanho, perfis por orientação+sistema, restaurar
    /// padrão. Jogo congelado e sem input enquanto edita.
    fn editor_layout(&mut self, ui: &mut egui::Ui, area: Rect, layout: &Layout, paisagem: bool, sistema: &'static str) {
        let p = ui.painter().clone();
        let painel = Rect::from_min_max(
            Pos2::new(area.left() + 12.0, area.bottom() - 140.0),
            Pos2::new(area.right() - 12.0, area.bottom() - 12.0),
        );
        // Pontos ativos: dedos (multitouch) + mouse (PC).
        let mut pontos: Vec<(u64, Pos2)> =
            self.toques.iter().map(|(k, v)| (*k, *v)).collect();
        ui.ctx().input(|i| {
            if i.pointer.primary_down() {
                if let Some(pos) = i.pointer.interact_pos() {
                    pontos.push((u64::MAX, pos));
                }
            }
        });
        let chave = (paisagem, sistema.to_string());
        // Arrastar: dedo novo sobre um botão começa; segue o
        // mesmo dedo; soltou, persiste.
        match self.arrasto {
            None => {
                for (id, pos) in &pontos {
                    if self.pontos_anteriores.contains(id) || painel.contains(*pos) {
                        continue;
                    }
                    if let Some(botao) = Botao::TODOS
                        .iter()
                        .copied()
                        .find(|b| layout.rect_botao(*b).expand(12.0).contains(*pos))
                    {
                        self.selecionado = Some(botao);
                        self.arrasto = Some((*id, botao, layout.centro_botao(botao) - *pos));
                        break;
                    }
                }
            }
            Some((id, botao, desloc)) => {
                match pontos.iter().find(|(pid, _)| *pid == id) {
                    Some((_, pos)) => {
                        let centro = *pos + desloc;
                        let perfil = self.layouts.entry(chave.clone()).or_default();
                        let escala = perfil.get(&botao).map(|p| p.escala).unwrap_or(1.0);
                        perfil.insert(botao, PosBotao {
                            x: ((centro.x - area.left()) / area.width()).clamp(0.03, 0.97),
                            y: ((centro.y - area.top()) / area.height()).clamp(0.03, 0.97),
                            escala,
                        });
                    }
                    None => {
                        self.arrasto = None;
                        salvar_layouts(&self.cache_dir, &self.layouts);
                    }
                }
            }
        }
        self.pontos_anteriores = pontos.iter().map(|(id, _)| *id).collect();
        // Pinch com dois dedos ajusta o tamanho do selecionado.
        if let (Some(botao), Some(mt)) = (self.selecionado, ui.ctx().input(|i| i.multi_touch())) {
            if (mt.zoom_delta - 1.0).abs() > f32::EPSILON {
                let centro = layout.centro_botao(botao);
                let perfil = self.layouts.entry(chave.clone()).or_default();
                let atual = perfil.get(&botao).copied().unwrap_or(PosBotao {
                    x: (centro.x - area.left()) / area.width(),
                    y: (centro.y - area.top()) / area.height(),
                    escala: 1.0,
                });
                perfil.insert(botao, PosBotao {
                    escala: (atual.escala * mt.zoom_delta).clamp(0.6, 1.8),
                    ..atual
                });
            }
        }
        // Contornos: selecionado em turquesa, demais discretos.
        for botao in Botao::TODOS {
            let r = layout.rect_botao(botao).expand(6.0);
            let sel = self.selecionado == Some(botao);
            p.rect_stroke(
                r,
                14.0,
                Stroke::new(if sel { 3.0 } else { 1.5 },
                    if sel { pal().verde_texto } else { Color32::from_rgba_unmultiplied(120, 100, 190, 110) }),
                StrokeKind::Outside,
            );
            if sel {
                p.text(
                    Pos2::new(r.center().x, r.top() - 12.0),
                    Align2::CENTER_CENTER,
                    botao.nome(),
                    FontId::proportional(13.0),
                    pal().verde_escuro,
                );
            }
        }
        // Painel inferior.
        p.rect_filled(painel.translate(Vec2::new(0.0, 4.0)), 18.0,
            Color32::from_rgba_unmultiplied(120, 100, 190, 70));
        p.rect_filled(painel, 18.0, pal().card);
        p.rect_stroke(painel, 18.0, Stroke::new(1.0, pal().lavanda_clara), StrokeKind::Inside);
        p.text(
            Pos2::new(painel.left() + 16.0, painel.top() + 20.0),
            Align2::LEFT_CENTER,
            texto_que_cabe(&p,
                &format!("Editar botões  •  {}  •  {}",
                    if paisagem { "Paisagem" } else { "Retrato" }, sistema),
                FontId::proportional(16.0), painel.width() - 32.0),
            FontId::proportional(16.0),
            pal().titulo,
        );
        p.text(
            Pos2::new(painel.left() + 16.0, painel.top() + 42.0),
            Align2::LEFT_CENTER,
            texto_que_cabe(&p,
                "Arraste um botão pra mover. Pinch ou slider muda o tamanho.",
                FontId::proportional(12.5), painel.width() - 32.0),
            FontId::proportional(12.5),
            pal().fraco,
        );
        // Slider de tamanho do selecionado.
        if let Some(botao) = self.selecionado {
            let centro = layout.centro_botao(botao);
            let mut escala = self
                .layouts
                .get(&chave)
                .and_then(|perfil| perfil.get(&botao))
                .map(|pos| pos.escala)
                .unwrap_or(1.0);
            let slider_rect = Rect::from_min_size(
                Pos2::new(painel.left() + 16.0, painel.top() + 58.0),
                Vec2::new(painel.width() - 32.0, 32.0),
            );
            let mut mudou = false;
            ui.scope_builder(egui::UiBuilder::new().max_rect(slider_rect), |ui| {
                ui.horizontal(|ui| {
                    ui.label(format!("{}:", botao.nome()));
                    if ui.add(egui::Slider::new(&mut escala, 0.6..=1.8).text("tamanho")).changed() {
                        mudou = true;
                    }
                });
            });
            if mudou {
                let perfil = self.layouts.entry(chave.clone()).or_default();
                let atual = perfil.get(&botao).copied().unwrap_or(PosBotao {
                    x: (centro.x - area.left()) / area.width(),
                    y: (centro.y - area.top()) / area.height(),
                    escala: 1.0,
                });
                perfil.insert(botao, PosBotao { escala, ..atual });
                salvar_layouts(&self.cache_dir, &self.layouts);
            }
        } else {
            p.text(
                Pos2::new(painel.left() + 16.0, painel.top() + 74.0),
                Align2::LEFT_CENTER,
                "Toque num botão pra selecionar.",
                FontId::proportional(13.0),
                pal().fraco,
            );
        }
        // Restaurar padrão / Concluir
        let restaurar = Rect::from_min_size(
            Pos2::new(painel.left() + 16.0, painel.bottom() - 44.0),
            Vec2::new(150.0, 34.0),
        );
        let concluir = Rect::from_min_size(
            Pos2::new(painel.right() - 126.0, painel.bottom() - 44.0),
            Vec2::new(110.0, 34.0),
        );
        let resp_restaurar = ui.interact(restaurar, egui::Id::new("editor-restaurar"), Sense::click());
        let resp_concluir = ui.interact(concluir, egui::Id::new("editor-concluir"), Sense::click());
        p.rect_filled(restaurar, 17.0, pal().rosa_suave);
        p.text(restaurar.center(), Align2::CENTER_CENTER, "Restaurar padrão", FontId::proportional(13.0), pal().perigo);
        gradiente_vertical(&p, concluir, 17.0, pal().verde_claro, pal().verde_escuro);
        p.text(concluir.center(), Align2::CENTER_CENTER, "Concluir", FontId::proportional(14.0), Color32::WHITE);
        if resp_restaurar.clicked() {
            self.layouts.remove(&chave);
            self.selecionado = None;
            self.arrasto = None;
            salvar_layouts(&self.cache_dir, &self.layouts);
        }
        if resp_concluir.clicked() {
            self.editando = false;
            self.arrasto = None;
            salvar_layouts(&self.cache_dir, &self.layouts);
        }
    }
}

struct Layout {
    corpo: Rect,
    moldura: Rect,
    tela: Rect,
    /// Área de apresentação dos modos de escala. No retrato é
    /// maior que a tela 3:2 da moldura: sem isso, num jogo GBA
    /// (240x160 = 3:2) ajustar/preencher/esticar davam o mesmo
    /// retângulo e os modos pareciam mortos.
    area_tela: Rect,
    l: Rect,
    r: Rect,
    cima: Rect,
    baixo: Rect,
    esquerda: Rect,
    direita: Rect,
    dpad_centro: Pos2,
    dpad_braco: f32,
    a: Rect,
    b: Rect,
    a_centro: Pos2,
    b_centro: Pos2,
    ab_raio: f32,
    a_raio: f32,
    b_raio: f32,
    start: Rect,
    select: Rect,
}

impl Layout {
    fn calcular(area: Rect, paisagem: bool) -> Self {
        if paisagem {
            // Paisagem: tela grande no centro, controles nas laterais.
            let corpo = Rect::from_min_max(
                Pos2::new(area.left() + 10.0, area.top() + 60.0),
                Pos2::new(area.right() - 10.0, area.bottom() - 10.0),
            );
            let lado = corpo.width() * 0.20;
            let moldura = Rect::from_min_max(
                Pos2::new(corpo.left() + lado, corpo.top() + 8.0),
                Pos2::new(corpo.right() - lado, corpo.bottom() - 8.0),
            );
            let tela = moldura.shrink(12.0);
            let cy = corpo.center().y;
            let dpad_centro = Pos2::new(corpo.left() + lado * 0.52, cy);
            let braco = (lado * 0.36).min(64.0);
            let esp = braco * 0.62;
            let ab_centro = Pos2::new(corpo.right() - lado * 0.52, cy);
            let raio = (lado * 0.20).min(38.0);
            let a_centro = ab_centro + Vec2::new(raio * 1.15, -raio * 0.75);
            let b_centro = ab_centro + Vec2::new(-raio * 1.15, raio * 0.75);
            Self {
                corpo,
                moldura,
                tela,
                area_tela: tela,
                l: Rect::from_min_size(Pos2::new(corpo.left() + 16.0, corpo.top() + 12.0), Vec2::new(76.0, 30.0)),
                r: Rect::from_min_size(Pos2::new(corpo.right() - 92.0, corpo.top() + 12.0), Vec2::new(76.0, 30.0)),
                cima: Rect::from_center_size(dpad_centro + Vec2::new(0.0, -braco * 0.62), Vec2::new(esp, braco * 0.76)),
                baixo: Rect::from_center_size(dpad_centro + Vec2::new(0.0, braco * 0.62), Vec2::new(esp, braco * 0.76)),
                esquerda: Rect::from_center_size(dpad_centro + Vec2::new(-braco * 0.62, 0.0), Vec2::new(braco * 0.76, esp)),
                direita: Rect::from_center_size(dpad_centro + Vec2::new(braco * 0.62, 0.0), Vec2::new(braco * 0.76, esp)),
                dpad_centro,
                dpad_braco: braco,
                a: Rect::from_center_size(a_centro, Vec2::splat(raio * 2.2)),
                b: Rect::from_center_size(b_centro, Vec2::splat(raio * 2.2)),
                a_centro,
                b_centro,
                ab_raio: raio,
                a_raio: raio,
                b_raio: raio,
                select: Rect::from_center_size(Pos2::new(corpo.left() + lado * 0.52, corpo.bottom() - 26.0), Vec2::new(72.0, 24.0)),
                start: Rect::from_center_size(Pos2::new(corpo.right() - lado * 0.52, corpo.bottom() - 26.0), Vec2::new(72.0, 24.0)),
            }
        } else {
            // Retrato concepção 1: corpo Game Boy, tela logo
            // acima dos controles.
            let corpo = Rect::from_min_max(
                Pos2::new(area.left() + 16.0, area.top() + 64.0),
                Pos2::new(area.right() - 16.0, area.bottom() - 12.0),
            );
            let largura_tela = corpo.width() - 56.0;
            let altura_tela = largura_tela * 2.0 / 3.0;
            let moldura = Rect::from_min_size(
                Pos2::new(corpo.center().x - (largura_tela + 24.0) / 2.0, corpo.top() + 104.0),
                Vec2::new(largura_tela + 24.0, altura_tela + 34.0),
            );
            let tela = Rect::from_min_size(
                Pos2::new(moldura.left() + 12.0, moldura.top() + 12.0),
                Vec2::new(largura_tela, altura_tela),
            );
            let cy = moldura.bottom() + (corpo.bottom() - moldura.bottom()) * 0.42;
            let dpad_centro = Pos2::new(corpo.left() + corpo.width() * 0.26, cy);
            let braco = corpo.width() * 0.17;
            let esp = braco * 0.62;
            let ab_centro = Pos2::new(corpo.left() + corpo.width() * 0.74, cy);
            let raio = corpo.width() * 0.085;
            let a_centro = ab_centro + Vec2::new(raio * 1.15, -raio * 0.75);
            let b_centro = ab_centro + Vec2::new(-raio * 1.15, raio * 0.75);
            let sy = corpo.bottom() - 64.0;
            // Área de apresentação: largura quase total do corpo e
            // altura até acima dos controles (proporção ~0,88 da
            // largura). É ela que os modos de escala ocupam:
            // ajustar encaixa, preencher corta, esticar distorce,
            // inteira usa múltiplo inteiro — todos visíveis.
            let area_largura = corpo.width() - 28.0;
            let area_topo = moldura.top() + 12.0;
            let area_altura = (area_largura * 0.88)
                .min((cy - braco - 34.0 - area_topo).max(altura_tela));
            let area_tela = Rect::from_min_size(
                Pos2::new(corpo.center().x - area_largura / 2.0, area_topo),
                Vec2::new(area_largura, area_altura),
            );
            Self {
                corpo,
                moldura,
                tela,
                area_tela,
                l: Rect::from_min_size(Pos2::new(corpo.left() + 26.0, corpo.top() + 16.0), Vec2::new(86.0, 30.0)),
                r: Rect::from_min_size(Pos2::new(corpo.right() - 112.0, corpo.top() + 16.0), Vec2::new(86.0, 30.0)),
                cima: Rect::from_center_size(dpad_centro + Vec2::new(0.0, -braco * 0.62), Vec2::new(esp, braco * 0.76)),
                baixo: Rect::from_center_size(dpad_centro + Vec2::new(0.0, braco * 0.62), Vec2::new(esp, braco * 0.76)),
                esquerda: Rect::from_center_size(dpad_centro + Vec2::new(-braco * 0.62, 0.0), Vec2::new(braco * 0.76, esp)),
                direita: Rect::from_center_size(dpad_centro + Vec2::new(braco * 0.62, 0.0), Vec2::new(braco * 0.76, esp)),
                dpad_centro,
                dpad_braco: braco,
                a: Rect::from_center_size(a_centro, Vec2::splat(raio * 2.2)),
                b: Rect::from_center_size(b_centro, Vec2::splat(raio * 2.2)),
                a_centro,
                b_centro,
                ab_raio: raio,
                a_raio: raio,
                b_raio: raio,
                select: Rect::from_center_size(Pos2::new(corpo.center().x - 52.0, sy), Vec2::new(64.0, 22.0)),
                start: Rect::from_center_size(Pos2::new(corpo.center().x + 52.0, sy), Vec2::new(64.0, 22.0)),
            }
        }
    }
}

impl Layout {
    /// Desktop: tela grande central, sem botões touch.
    fn calcular_desktop(area: Rect) -> Self {
        let corpo = Rect::from_min_max(
            Pos2::new(area.left() + 18.0, area.top() + 64.0),
            Pos2::new(area.right() - 18.0, area.bottom() - 18.0));
        let moldura = corpo.shrink(10.0);
        let tela = moldura.shrink(14.0);
        let fora = Rect::from_min_size(Pos2::new(-500.0, -500.0), Vec2::splat(10.0));
        Self { corpo, moldura, tela, area_tela: tela,
            l: fora, r: fora, cima: fora, baixo: fora, esquerda: fora, direita: fora,
            dpad_centro: Pos2::new(-500.0, -500.0), dpad_braco: 40.0,
            a: fora, b: fora, a_centro: Pos2::new(-500.0, -500.0),
            b_centro: Pos2::new(-500.0, -500.0), ab_raio: 30.0, a_raio: 30.0, b_raio: 30.0,
            start: fora, select: fora }
    }

    /// Aplica os overrides do perfil (posições/escalas que o
    /// usuário mexeu no editor) sobre o layout padrão.
    fn aplicar(&mut self, area: Rect, perfil: &Perfil) {
        for (botao, pos) in perfil {
            let centro = Pos2::new(
                area.left() + pos.x * area.width(),
                area.top() + pos.y * area.height(),
            );
            let e = pos.escala;
            match botao {
                Botao::Dpad => {
                    self.dpad_centro = centro;
                    self.dpad_braco *= e;
                    let braco = self.dpad_braco;
                    let esp = braco * 0.62;
                    self.cima = Rect::from_center_size(centro + Vec2::new(0.0, -braco * 0.62), Vec2::new(esp, braco * 0.76));
                    self.baixo = Rect::from_center_size(centro + Vec2::new(0.0, braco * 0.62), Vec2::new(esp, braco * 0.76));
                    self.esquerda = Rect::from_center_size(centro + Vec2::new(-braco * 0.62, 0.0), Vec2::new(braco * 0.76, esp));
                    self.direita = Rect::from_center_size(centro + Vec2::new(braco * 0.62, 0.0), Vec2::new(braco * 0.76, esp));
                }
                Botao::A => {
                    self.a_centro = centro;
                    self.a_raio = self.ab_raio * e;
                    self.a = Rect::from_center_size(centro, Vec2::splat(self.a_raio * 2.2));
                }
                Botao::B => {
                    self.b_centro = centro;
                    self.b_raio = self.ab_raio * e;
                    self.b = Rect::from_center_size(centro, Vec2::splat(self.b_raio * 2.2));
                }
                Botao::L => self.l = Rect::from_center_size(centro, self.l.size() * e),
                Botao::R => self.r = Rect::from_center_size(centro, self.r.size() * e),
                Botao::Start => self.start = Rect::from_center_size(centro, self.start.size() * e),
                Botao::Select => self.select = Rect::from_center_size(centro, self.select.size() * e),
            }
        }
    }

    fn rect_botao(&self, botao: Botao) -> Rect {
        match botao {
            Botao::Dpad => Rect::from_center_size(self.dpad_centro, Vec2::splat(self.dpad_braco * 2.0)),
            Botao::A => self.a,
            Botao::B => self.b,
            Botao::L => self.l,
            Botao::R => self.r,
            Botao::Start => self.start,
            Botao::Select => self.select,
        }
    }

    fn centro_botao(&self, botao: Botao) -> Pos2 {
        self.rect_botao(botao).center()
    }
}


/// Folha (sheet) concepção 2 sobre o jogo: véu lavanda +
/// card branco arredondado. Devolve o card.
fn folha(p: &egui::Painter, area: Rect, largura_max: f32) -> Rect {
    p.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(43, 34, 74, 90));
    let largura = (area.width() - 24.0).min(largura_max);
    let card = Rect::from_min_size(
        Pos2::new(area.center().x - largura / 2.0, area.top() + 56.0),
        Vec2::new(largura, area.height() - 72.0));
    p.rect_filled(card.translate(Vec2::new(0.0, 6.0)), 24.0,
        Color32::from_black_alpha(44));
    p.rect_filled(card, 24.0, pal().card);
    p.rect_stroke(card, 24.0, Stroke::new(1.0, pal().lavanda_clara), StrokeKind::Inside);
    card
}

/// Cabeçalho da folha: título, subtítulo e botão ✕.
/// Devolve true se o ✕ foi tocado.
fn cabecalho_folha(ui: &mut egui::Ui, p: &egui::Painter, card: Rect,
                   titulo: &str, subtitulo: &str) -> bool {
    p.text(Pos2::new(card.left() + 20.0, card.top() + 34.0), Align2::LEFT_CENTER,
        texto_que_cabe(p, titulo, FontId::proportional(21.0), card.width() - 92.0),
        FontId::proportional(21.0), pal().titulo);
    if !subtitulo.is_empty() {
        p.text(Pos2::new(card.left() + 20.0, card.top() + 58.0), Align2::LEFT_CENTER,
            texto_que_cabe(p, subtitulo, FontId::proportional(13.0), card.width() - 92.0),
            FontId::proportional(13.0), pal().fraco);
    }
    let fechar = Rect::from_center_size(
        Pos2::new(card.right() - 30.0, card.top() + 34.0), Vec2::splat(38.0));
    let resp = ui.interact(fechar, egui::Id::new(("folha-fechar", titulo)), Sense::click());
    p.circle_filled(fechar.center(), 17.0, pal().lavanda_clara);
    p.text(fechar.center(), Align2::CENTER_CENTER, "×",
        FontId::proportional(14.0), pal().titulo);
    resp.clicked()
}

/// Interruptor concepção 2. Devolve true se foi tocado.
fn interruptor(ui: &mut egui::Ui, p: &egui::Painter, rect: Rect, ligado: bool,
               id: egui::Id) -> bool {
    let resp = ui.interact(rect, id, Sense::click());
    p.rect_filled(rect, rect.height() / 2.0,
        if ligado { pal().verde } else { pal().lavanda_clara });
    let knob = Pos2::new(
        if ligado { rect.right() - rect.height() / 2.0 } else { rect.left() + rect.height() / 2.0 },
        rect.center().y);
    p.circle_filled(knob + Vec2::new(0.0, 1.5), rect.height() / 2.0 - 3.0,
        Color32::from_black_alpha(36));
    p.circle_filled(knob, rect.height() / 2.0 - 3.0, Color32::WHITE);
    resp.clicked()
}

/// Chips segmentados concepção 2. Devolve o índice tocado.
fn chips(ui: &mut egui::Ui, p: &egui::Painter, rect: Rect, opcoes: &[&str],
         ativo: usize, id: &str) -> Option<usize> {
    p.rect_filled(rect, rect.height() / 2.0, pal().superficie);
    let largura = rect.width() / opcoes.len() as f32;
    let mut tocado = None;
    for (i, opcao) in opcoes.iter().enumerate() {
        let r = Rect::from_min_size(
            Pos2::new(rect.left() + i as f32 * largura, rect.top()),
            Vec2::new(largura, rect.height()));
        let resp = ui.interact(r, egui::Id::new((id, i)), Sense::click());
        if i == ativo {
            let interno = r.shrink(3.0);
            p.rect_filled(interno.translate(Vec2::new(0.0, 2.0)),
                interno.height() / 2.0, Color32::from_black_alpha(28));
            p.rect_filled(interno, interno.height() / 2.0, pal().card);
        }
        let fonte = if opcao.chars().count() as f32 * 7.0 > largura - 8.0 {
            11.0
        } else {
            12.5
        };
        p.text(r.center(), Align2::CENTER_CENTER, *opcao,
            FontId::proportional(fonte),
            if i == ativo { pal().titulo } else { pal().fraco });
        if resp.clicked() {
            tocado = Some(i);
        }
    }
    tocado
}

/// Campo de texto no tema (fundo lavanda claro, sem borda dura).
fn campo_texto(ui: &mut egui::Ui, rect: Rect, texto: &mut String, dica: &str) {
    let p = ui.painter().clone();
    p.rect_filled(rect, 12.0, pal().superficie);
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect.shrink2(Vec2::new(12.0, 2.0))), |ui| {
        ui.visuals_mut().extreme_bg_color = pal().superficie;
        ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
        ui.visuals_mut().widgets.hovered.bg_stroke = Stroke::NONE;
        ui.visuals_mut().widgets.active.bg_stroke = Stroke::NONE;
        ui.add_sized(rect.shrink2(Vec2::new(12.0, 2.0)).size(),
            egui::TextEdit::singleline(texto)
                .hint_text(dica)
                .text_color(pal().texto)
                .frame(false));
    });
}

fn cores_moldura(m: Moldura) -> (Color32, Color32, Color32) {
    match m {
        Moldura::Capixaba => (pal().corpo_topo, pal().corpo_base, pal().card),
        Moldura::Lavanda => (rgb(214,204,246), rgb(168,140,230), rgb(238,232,255)),
        Moldura::Menta => (rgb(190,245,220), rgb(94,222,172), rgb(232,250,242)),
        Moldura::Escura => (rgb(38,36,58), rgb(16,15,28), rgb(30,28,46)),
        Moldura::Colorida => (rgb(255,214,224), rgb(168,240,214), Color32::WHITE),
        Moldura::SemMoldura => (rgb(24,22,38), rgb(24,22,38), rgb(24,22,38)),
    }
}

/// CRT desenhado (sem shader GPU): máscara RGB, scanlines,
/// vinheta, brilho de tubo e cantos curvados simulados.
fn desenhar_crt(p: &egui::Painter, tela: Rect, intensidade: u8) {
    let k = f32::from(intensidade.min(100)) / 100.0;
    let clip = p.with_clip_rect(tela);
    // Máscara RGB vertical.
    let passo = 3.0;
    let mut x = tela.left();
    let cores = [(255,60,60),(60,255,120),(70,120,255)];
    let mut i = 0;
    while x < tela.right() {
        let (r,g,b) = cores[i % 3];
        clip.rect_filled(Rect::from_min_size(Pos2::new(x,tela.top()),Vec2::new(1.0,tela.height())),
            0.0, Color32::from_rgba_unmultiplied(r,g,b,(28.0*k) as u8));
        x += passo; i += 1;
    }
    // Scanlines + brilho central.
    let mut y = tela.top();
    while y < tela.bottom() {
        clip.line_segment([Pos2::new(tela.left(),y),Pos2::new(tela.right(),y)],
            Stroke::new(1.0, Color32::from_black_alpha((70.0*k) as u8)));
        y += 3.0;
    }
    clip.circle_filled(tela.center(), tela.width()*0.42,
        Color32::from_white_alpha((14.0*k) as u8));
    // Vinheta: bordas escurecendo em camadas.
    for j in 0..6 {
        let r = tela.shrink(j as f32 * 3.0);
        clip.rect_stroke(r, 10.0, Stroke::new(3.0,
            Color32::from_black_alpha(((46 - j*6) as f32 * k) as u8)), StrokeKind::Inside);
    }
    // Cantos curvados.
    let c = 18.0 + 26.0*k;
    for (canto, dx, dy) in [(tela.left_top(),1.0,1.0),(tela.right_top(),-1.0,1.0),
                            (tela.left_bottom(),1.0,-1.0),(tela.right_bottom(),-1.0,-1.0)] {
        clip.add(egui::Shape::convex_polygon(vec![canto,
            canto+Vec2::new(dx*c,0.0), canto+Vec2::new(0.0,dy*c)],
            Color32::from_black_alpha((120.0*k) as u8), Stroke::NONE));
    }
}

const TECLAS_PADRAO: [egui::Key; 10] = [egui::Key::ArrowUp, egui::Key::ArrowDown,
    egui::Key::ArrowLeft, egui::Key::ArrowRight, egui::Key::X, egui::Key::Z,
    egui::Key::Q, egui::Key::W, egui::Key::Enter, egui::Key::Space];
fn carregar_teclas(cache: &Path) -> [egui::Key; 10] {
    let mut teclas = TECLAS_PADRAO;
    if let Ok(texto) = std::fs::read_to_string(cache.join("teclas.txt")) {
        for (i, nome) in texto.lines().take(10).enumerate() {
            if let Some(k) = egui::Key::from_name(nome.trim()) { teclas[i] = k; }
        }
    }
    teclas
}
fn salvar_teclas(cache: &Path, teclas: &[egui::Key; 10]) {
    let texto: Vec<String> = teclas.iter().map(|k| k.name().to_string()).collect();
    let _ = std::fs::write(cache.join("teclas.txt"), texto.join("\n"));
}

fn desenhar_corpo(p: &egui::Painter, layout: &Layout, paisagem: bool, tela: Rect, moldura_tipo: Moldura) {
    let corpo = layout.corpo;
    p.rect_filled(corpo.translate(Vec2::new(0.0, 10.0)), 36.0,
        Color32::from_rgba_unmultiplied(120, 100, 190, 70));
    let (ctopo, cbase, cframe) = cores_moldura(moldura_tipo);
    if moldura_tipo != Moldura::SemMoldura {
        gradiente_vertical(p, corpo, 36.0, ctopo, cbase);
        if moldura_tipo == Moldura::Colorida {
            for (i, cor) in [rgb(239,68,68), rgb(245,183,49), rgb(62,207,155), rgb(56,189,248)].iter().enumerate() {
                let y = corpo.top() + 18.0 + i as f32 * 7.0;
                p.line_segment([Pos2::new(corpo.left()+24.0,y), Pos2::new(corpo.right()-24.0,y)], Stroke::new(3.0,*cor));
            }
        }
    }
    textura_corpo(p, corpo);
    p.rect_stroke(corpo, 36.0, Stroke::new(1.5, pal().lavanda_clara), StrokeKind::Inside);
    // Moldura acompanha a tela final do modo de escala, pra
    // preencher/esticar não vazarem pra fora do card branco.
    let moldura = Rect::from_min_max(
        Pos2::new(tela.left() - 12.0, tela.top() - 12.0),
        Pos2::new(tela.right() + 12.0, tela.bottom() + 24.0),
    );
    p.rect_filled(moldura.translate(Vec2::new(0.0, 4.0)), 18.0,
        Color32::from_rgba_unmultiplied(120, 100, 190, 60));
    p.rect_filled(moldura, 18.0, if moldura_tipo == Moldura::SemMoldura { Color32::from_rgb(24,22,38) } else { cframe });
    // Miolo escuro atrás da tela, pra contraste do jogo.
    p.rect_filled(tela.expand(5.0), 10.0, Color32::from_rgb(30, 26, 48));
    p.circle_filled(Pos2::new(moldura.left() + 22.0, moldura.bottom() - 11.0), 3.5, pal().verde);
    p.text(
        Pos2::new(moldura.center().x, moldura.bottom() - 11.0),
        Align2::CENTER_CENTER,
        "RETRONOX",
        FontId::proportional(11.0),
        pal().fraco,
    );
    if !paisagem {
        p.text(
            Pos2::new(corpo.center().x, corpo.top() + 72.0),
            Align2::CENTER_CENTER,
            "RetroNox",
            FontId::proportional(22.0),
            pal().titulo,
        );
        for i in 0..5 {
            let x = corpo.right() - 34.0 - i as f32 * 11.0;
            p.line_segment(
                [Pos2::new(x, corpo.bottom() - 40.0), Pos2::new(x - 12.0, corpo.bottom() - 22.0)],
                Stroke::new(3.5, pal().lavanda),
            );
        }
    }
}

/// Vetor do analógico touch: dedo dentro do círculo do
/// direcional, normalizado pelo raio (comprimento até 1).
/// Fora da zona morta de 0,28 o vetor vale; dentro, é centro.
fn vetor_analogico(pontos: &[Pos2], layout: &Layout) -> Option<Vec2> {
    let raio = layout.dpad_braco * 1.18;
    pontos.iter().find_map(|pos| {
        let d = *pos - layout.dpad_centro;
        if d.length() <= raio {
            let v = d / layout.dpad_braco;
            let v = if v.length() > 1.0 { v.normalized() } else { v };
            Some(if v.length() < 0.28 { Vec2::ZERO } else { v })
        } else {
            None
        }
    })
}

/// Cores da skin (principal, escura, texto). None = Capixaba,
/// que mantém A turquesa / B rosa / D-pad roxo / pílulas claras.
fn cores_skin(skin: SkinBotoes) -> Option<(Color32, Color32, Color32)> {
    match skin {
        SkinBotoes::Capixaba => None,
        SkinBotoes::Preto => Some((rgb(52, 52, 58), rgb(18, 18, 22), Color32::WHITE)),
        SkinBotoes::Branco => Some((rgb(245, 245, 248), rgb(198, 200, 210), rgb(43, 34, 74))),
        SkinBotoes::Verde => Some((rgb(34, 197, 94), rgb(21, 128, 61), Color32::WHITE)),
        SkinBotoes::Vermelho => Some((rgb(239, 68, 68), rgb(185, 28, 28), Color32::WHITE)),
        SkinBotoes::Azul => Some((rgb(37, 99, 235), rgb(30, 64, 175), Color32::WHITE)),
    }
}

fn desenhar_controles(
    p: &egui::Painter,
    layout: &Layout,
    input: &Input,
    cfg: &Ajustes,
    analogico: Option<Vec2>,
) {
    // Opacidade dos botões: desenha numa camada com alfa global.
    let mut p_opaco = p.clone();
    p_opaco.set_opacity(f32::from(cfg.opacidade_botoes.clamp(40, 100)) / 100.0);
    let p = &p_opaco;
    let skin = cores_skin(cfg.skin_botoes);
    pilula(p, layout.l, "L", input.l, skin);
    pilula(p, layout.r, "R", input.r, skin);
    pilula(p, layout.select, "SELECT", input.select, skin);
    pilula(p, layout.start, "START", input.start, skin);
    if cfg.direcional == TipoDirecional::Analogico {
        desenhar_analogico(p, layout, analogico.unwrap_or(Vec2::ZERO), skin);
        let (cor_a, esc_a) = skin.map(|(c, e, _)| (c, e)).unwrap_or((TURQUESA, TURQUESA_ESCURO));
        let (cor_b, esc_b) = skin.map(|(c, e, _)| (c, e)).unwrap_or((ROSA_B, pal().perigo));
        redondo(p, layout.a_centro, layout.a_raio, "A", cor_a, esc_a, input.a);
        redondo(p, layout.b_centro, layout.b_raio, "B", cor_b, esc_b, input.b);
        return;
    }
    // D-pad em cruz
    let centro = layout.dpad_centro;
    let braco = layout.dpad_braco;
    let esp = braco * 0.62;
    let vertical = Rect::from_center_size(centro, Vec2::new(esp, braco * 2.0));
    let horizontal = Rect::from_center_size(centro, Vec2::new(braco * 2.0, esp));
    for r in [vertical, horizontal] {
        p.rect_filled(r.translate(Vec2::new(0.0, 5.0)), 10.0,
            Color32::from_rgba_unmultiplied(61, 43, 107, 70));
    }
    for r in [vertical, horizontal] {
        let (topo, base) = skin
            .map(|(c, e, _)| (c, e))
            .unwrap_or((pal().roxo_medio, pal().roxo_fundo));
        gradiente_vertical(p, r, 10.0, topo, base);
    }
    for (rect, apertado) in [
        (layout.cima, input.up),
        (layout.baixo, input.down),
        (layout.esquerda, input.left),
        (layout.direita, input.right),
    ] {
        if apertado {
            p.rect_filled(rect, 8.0, Color32::from_white_alpha(48));
        }
    }
    p.circle_filled(centro, esp * 0.30, pal().lavanda);
    let seta = Color32::from_white_alpha(150);
    let tri = |c: Pos2, dir: Vec2| {
        let perp = Vec2::new(-dir.y, dir.x);
        p.add(egui::Shape::convex_polygon(
            vec![c + dir * 7.0, c - dir * 5.0 + perp * 6.0, c - dir * 5.0 - perp * 6.0],
            seta,
            Stroke::NONE,
        ));
    };
    tri(centro + Vec2::new(0.0, -braco * 0.72), Vec2::new(0.0, -1.0));
    tri(centro + Vec2::new(0.0, braco * 0.72), Vec2::new(0.0, 1.0));
    tri(centro + Vec2::new(-braco * 0.72, 0.0), Vec2::new(-1.0, 0.0));
    tri(centro + Vec2::new(braco * 0.72, 0.0), Vec2::new(1.0, 0.0));
    let (cor_a, esc_a) = skin.map(|(c, e, _)| (c, e)).unwrap_or((TURQUESA, TURQUESA_ESCURO));
    let (cor_b, esc_b) = skin.map(|(c, e, _)| (c, e)).unwrap_or((ROSA_B, pal().perigo));
    redondo(p, layout.a_centro, layout.a_raio, "A", cor_a, esc_a, input.a);
    redondo(p, layout.b_centro, layout.b_raio, "B", cor_b, esc_b, input.b);
}

/// Analógico redondo tipo thumbstick: base côncava, anel e
/// chapéu que inclina pro lado do dedo (com pontinhos de grip).
fn desenhar_analogico(
    p: &egui::Painter,
    layout: &Layout,
    vetor: Vec2,
    skin: Option<(Color32, Color32, Color32)>,
) {
    let centro = layout.dpad_centro;
    let braco = layout.dpad_braco;
    let (cor, escura, _) = skin.unwrap_or((pal().roxo_medio, pal().roxo_fundo, Color32::WHITE));
    // Base: sombra, prato escuro e anel interno.
    p.circle_filled(centro + Vec2::new(0.0, 6.0), braco * 1.02,
        Color32::from_rgba_unmultiplied(61, 43, 107, 80));
    p.circle_filled(centro, braco * 1.02, escura);
    p.circle_filled(centro, braco * 0.94, cor);
    p.circle_filled(centro, braco * 0.80, escura);
    p.circle_stroke(centro, braco * 0.80, Stroke::new(2.0,
        Color32::from_white_alpha(70)));
    // Haste + chapéu inclinado.
    let chapeu = centro + vetor * braco * 0.42;
    p.line_segment([centro, chapeu], Stroke::new(braco * 0.34, escura));
    let raio = braco * 0.58;
    p.circle_filled(chapeu + Vec2::new(0.0, 5.0), raio, Color32::from_black_alpha(80));
    p.circle_filled(chapeu, raio, escura);
    p.circle_filled(chapeu + Vec2::new(0.0, -raio * 0.12), raio * 0.92, cor);
    // Topo côncavo + grip.
    p.circle_filled(chapeu + Vec2::new(0.0, -raio * 0.10), raio * 0.62, escura);
    p.circle_filled(chapeu + Vec2::new(0.0, -raio * 0.14), raio * 0.56, cor);
    for i in 0..8 {
        let ang = i as f32 / 8.0 * std::f32::consts::TAU;
        let pos = chapeu + Vec2::new(ang.cos(), ang.sin()) * raio * 0.78
            + Vec2::new(0.0, -raio * 0.10);
        p.circle_filled(pos, 2.4, Color32::from_white_alpha(110));
    }
    p.circle_filled(chapeu + Vec2::new(-raio * 0.34, -raio * 0.46), raio * 0.24,
        Color32::from_white_alpha(80));
}

fn pilula(
    p: &egui::Painter,
    rect: Rect,
    rotulo: &str,
    apertado: bool,
    skin: Option<(Color32, Color32, Color32)>,
) {
    let r = if apertado { rect.translate(Vec2::new(0.0, 2.0)) } else { rect };
    if !apertado {
        p.rect_filled(rect.translate(Vec2::new(0.0, 3.0)), rect.height() / 2.0,
            Color32::from_rgba_unmultiplied(120, 100, 190, 55));
    }
    let (fundo, texto) = match skin {
        Some((cor, escura, texto)) => (if apertado { escura } else { cor }, texto),
        None => (
            if apertado { pal().menta } else { pal().card },
            if apertado { Color32::from_rgb(43, 34, 74) } else { pal().titulo },
        ),
    };
    p.rect_filled(r, r.height() / 2.0, fundo);
    p.rect_stroke(r, r.height() / 2.0, Stroke::new(1.0, pal().lavanda_clara), StrokeKind::Inside);
    p.text(r.center(), Align2::CENTER_CENTER, rotulo, FontId::proportional(12.0), texto);
}

fn redondo(p: &egui::Painter, centro: Pos2, raio: f32, rotulo: &str, cor: Color32, cor_escura: Color32, apertado: bool) {
    let c = if apertado { centro + Vec2::new(0.0, 3.0) } else { centro };
    if !apertado {
        p.circle_filled(centro + Vec2::new(0.0, 5.0), raio, Color32::from_black_alpha(70));
    }
    p.circle_filled(c, raio, cor_escura);
    p.circle_filled(c + Vec2::new(0.0, -raio * 0.14), raio * 0.92, cor);
    p.circle_filled(c + Vec2::new(-raio * 0.32, -raio * 0.42), raio * 0.30, Color32::from_white_alpha(70));
    p.text(c, Align2::CENTER_CENTER, rotulo, FontId::proportional(raio * 0.85), Color32::WHITE);
}

fn encaixar(area: Rect, proporcao: f32) -> Rect {
    let mut w = area.width();
    let mut h = w / proporcao;
    if h > area.height() {
        h = area.height();
        w = h * proporcao;
    }
    Rect::from_center_size(area.center(), Vec2::new(w, h))
}

fn ajustar_capa(caixa: Rect, tamanho: Vec2) -> Rect {
    let escala = (caixa.width() / tamanho.x).min(caixa.height() / tamanho.y);
    Rect::from_center_size(caixa.center(), tamanho * escala)
}

fn uv_cover(tex: Vec2, alvo: Vec2) -> Rect {
    let escala = (alvo.x / tex.x).max(alvo.y / tex.y);
    let visivel = Vec2::new(alvo.x / (tex.x * escala), alvo.y / (tex.y * escala));
    let min = Pos2::new((1.0 - visivel.x) / 2.0, (1.0 - visivel.y) / 2.0);
    Rect::from_min_size(min, visivel)
}

fn truncar(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_owned()
    } else {
        format!("{}…", s.chars().take(max - 1).collect::<String>())
    }
}

fn cores_do_nome(nome: &str) -> (Color32, Color32) {
    const PALETA: [(u8, u8, u8); 8] = [
        (34, 197, 94), (56, 189, 248), (249, 115, 22), (168, 85, 247),
        (239, 68, 68), (234, 179, 8), (45, 212, 191), (99, 102, 241),
    ];
    let h = nome.bytes().fold(0usize, |a, b| a.wrapping_mul(31) + b as usize);
    let (r, g, b) = PALETA[h % PALETA.len()];
    (
        Color32::from_rgb(r, g, b),
        Color32::from_rgb(r / 3, g / 3, b / 3),
    )
}

const ECLIPSE_PNG: &[u8] = include_bytes!("../../packaging/capixaba-emu.png");

fn desenhar_logo(p: &egui::Painter, centro: Pos2, tamanho: f32) {
    let ctx = p.ctx();
    let id = egui::Id::new("retronox-eclipse");
    let logo = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)).unwrap_or_else(|| {
        let pixels = decodificar_imagem(ECLIPSE_PNG).expect("ícone Eclipse inválido");
        let textura = ctx.load_texture("Eclipse", pixels, egui::TextureOptions::LINEAR);
        ctx.data_mut(|d| d.insert_temp(id, textura.clone()));
        textura
    });
    let r = Rect::from_center_size(centro, Vec2::splat(tamanho));
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    p.add(egui::epaint::RectShape::filled(r, 10.0, Color32::WHITE).with_texture(logo.id(), uv));
}

/// Cartucho retrô ilustrado do estado vazio (concepção 2).
fn desenhar_cartucho(p: &egui::Painter, centro: Pos2, escala: f32) {
    // Anel pontilhado + brilhos ao redor.
    for i in 0..44 {
        let ang = i as f32 / 44.0 * std::f32::consts::TAU;
        let pos = centro + Vec2::new(ang.cos() * 128.0 * escala, ang.sin() * 112.0 * escala);
        p.circle_filled(pos, 2.0, Color32::from_rgba_unmultiplied(185, 168, 242, 120));
    }
    for (dx, dy, cor) in [(-118.0, -64.0, pal().lavanda), (112.0, -78.0, pal().lavanda),
                          (124.0, 26.0, pal().menta), (-126.0, 44.0, pal().menta)] {
        let c = centro + Vec2::new(dx * escala, dy * escala);
        p.line_segment([c - Vec2::new(7.0, 0.0), c + Vec2::new(7.0, 0.0)], Stroke::new(3.0, cor));
        p.line_segment([c - Vec2::new(0.0, 7.0), c + Vec2::new(0.0, 7.0)], Stroke::new(3.0, cor));
    }
    // Coração pixel lavanda.
    let coracao = centro + Vec2::new(98.0 * escala, -88.0 * escala);
    for (dx, dy) in [(-8.0, -4.0), (8.0, -4.0), (-12.0, 4.0), (0.0, 4.0), (12.0, 4.0),
                     (-8.0, 12.0), (8.0, 12.0), (0.0, 20.0)] {
        p.rect_filled(Rect::from_center_size(coracao + Vec2::new(dx, dy) * escala,
            Vec2::splat(9.0 * escala)), 2.0, pal().lavanda);
    }
    // Corpo do cartucho.
    let corpo = Rect::from_center_size(centro, Vec2::new(168.0, 196.0) * escala);
    p.rect_filled(corpo.translate(Vec2::new(0.0, 12.0)), 16.0,
        Color32::from_rgba_unmultiplied(120, 100, 190, 70));
    gradiente_vertical(p, corpo, 16.0, pal().cartucho_topo,
        pal().cartucho_base);
    p.rect_stroke(corpo, 16.0, Stroke::new(1.5, pal().cartucho_borda), StrokeKind::Inside);
    // Ranhuras do topo.
    for i in 0..5 {
        let x = corpo.left() + 18.0 + i as f32 * 10.0;
        p.line_segment([Pos2::new(x, corpo.top() + 10.0), Pos2::new(x, corpo.top() + 34.0)],
            Stroke::new(3.0, pal().cartucho_borda));
        let x2 = corpo.right() - 18.0 - i as f32 * 10.0;
        p.line_segment([Pos2::new(x2, corpo.top() + 10.0), Pos2::new(x2, corpo.top() + 34.0)],
            Stroke::new(3.0, pal().cartucho_borda));
    }
    // Rótulo.
    let rotulo = Rect::from_min_size(
        Pos2::new(corpo.left() + 20.0, corpo.top() + 48.0),
        Vec2::new(corpo.width() - 40.0, corpo.height() - 84.0));
    p.rect_filled(rotulo, 10.0, pal().superficie_clara);
    p.rect_stroke(rotulo, 10.0, Stroke::new(1.0, pal().lavanda_clara), StrokeKind::Inside);
    desenhar_logo(p, Pos2::new(rotulo.center().x, rotulo.top() + 34.0), 44.0);
    p.text(Pos2::new(rotulo.center().x, rotulo.top() + 74.0), Align2::CENTER_CENTER,
        "RetroNox", FontId::proportional(15.0), pal().titulo);
    p.text(Pos2::new(rotulo.center().x, rotulo.top() + 94.0), Align2::CENTER_CENTER,
        "GAME BOY • GBA", FontId::proportional(10.0), pal().fraco);
    // Seta de encaixe embaixo.
    let seta = Pos2::new(corpo.center().x, corpo.bottom() - 16.0);
    p.add(egui::Shape::convex_polygon(
        vec![seta + Vec2::new(-11.0, -6.0), seta + Vec2::new(11.0, -6.0), seta + Vec2::new(0.0, 7.0)],
        pal().cartucho_borda, Stroke::NONE));
}

/// Lupa desenhada (a fonte não tem glifo confiável).
fn desenhar_lupa(p: &egui::Painter, centro: Pos2, cor: Color32) {
    let c = centro + Vec2::new(-2.0, -2.0);
    p.circle_stroke(c, 7.0, Stroke::new(2.2, cor));
    p.line_segment(
        [c + Vec2::new(5.0, 5.0), c + Vec2::new(10.5, 10.5)],
        Stroke::new(2.6, cor));
}

/// Cena de exemplo da prévia de vídeo (240x160): céu, sol,
/// montanhas, chão xadrez, personagem e moedas — cores e
/// bordas o bastante pra enxergar cada filtro.
fn imagem_exemplo() -> (usize, usize, Vec<u32>) {
    let (w, h) = (240usize, 160usize);
    let mut px = vec![0u32; w * h];
    let mut set = |px: &mut Vec<u32>, x: i32, y: i32, cor: u32| {
        if x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < h {
            px[y as usize * w + x as usize] = cor;
        }
    };
    // Céu em gradiente + sol + nuvens.
    for y in 0..110 {
        let t = y as f32 / 110.0;
        let cor = ((64.0 + 90.0 * t) as u32) << 16
            | ((140.0 + 80.0 * t) as u32) << 8
            | 235;
        for x in 0..w {
            set(&mut px, x as i32, y, cor);
        }
    }
    for y in -16..=16 {
        for x in -16..=16 {
            if x * x + y * y <= 256 {
                set(&mut px, 196 + x, 34 + y, 0xFFD93B);
            }
            if x * x + y * y <= 100 {
                set(&mut px, 44 + x * 2, 30 + y / 2, 0xFFFFFF);
                set(&mut px, 150 + x * 2, 52 + y / 2, 0xFFFFFF);
            }
        }
    }
    // Montanhas roxas + colinas verdes.
    for x in 0..w as i32 {
        let pico = 108 - ((x - 60).abs() / 2).min(52);
        for y in pico..112 {
            set(&mut px, x, y, 0x6D54C4);
        }
        let pico2 = 112 - ((x - 185).abs() / 2).min(44);
        for y in pico2..112 {
            set(&mut px, x, y, 0x54389E);
        }
    }
    // Chão xadrez.
    for y in 112..h as i32 {
        for x in 0..w as i32 {
            let cor = if ((x / 16) + (y / 12)) % 2 == 0 { 0x3ECF9B } else { 0x17A06E };
            set(&mut px, x, y, cor);
        }
    }
    // Plataforma + personagem vermelho + moedas douradas.
    for y in 96..104 {
        for x in 78..150 {
            set(&mut px, x, y, 0x8B5A2B);
        }
    }
    for y in 64..96 {
        for x in 102..126 {
            set(&mut px, x, y, 0xE63946);
        }
    }
    for y in 52..66 {
        for x in 104..124 {
            set(&mut px, x, y, 0xFFD6A5);
        }
    }
    for (x, y) in [(110, 58), (118, 58)] {
        set(&mut px, x, y, 0x1A1A2E);
        set(&mut px, x + 1, y, 0x1A1A2E);
        set(&mut px, x, y + 1, 0x1A1A2E);
        set(&mut px, x + 1, y + 1, 0x1A1A2E);
    }
    for cx in [88, 140, 164] {
        for y in -7..=7 {
            for x in -7..=7 {
                if x * x + y * y <= 49 {
                    set(&mut px, cx + x, 82 + y, 0xF5B731);
                }
            }
        }
    }
    // HUD embaixo (barras de vida/energia).
    for y in 146..154 {
        for x in 10..110 {
            set(&mut px, x, y, if x < 82 { 0xE63946 } else { 0x2B234A });
        }
        for x in 130..230 {
            set(&mut px, x, y, if x < 196 { 0x45D2BF } else { 0x2B234A });
        }
    }
    (w, h, px)
}

fn desenhar_estrela(p: &egui::Painter, centro: Pos2, raio: f32, cor: Color32) {
    let mut pontos = Vec::new();
    for i in 0..10 {
        let r = if i % 2 == 0 { raio } else { raio * 0.45 };
        let ang = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        pontos.push(centro + Vec2::new(ang.cos() * r, ang.sin() * r));
    }
    p.add(egui::Shape::convex_polygon(pontos, cor, Stroke::NONE));
}

fn tempo_relativo(ts: u64) -> String {
    let agora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(ts);
    let diff = agora.saturating_sub(ts);
    if diff < 3600 {
        "agora há pouco".into()
    } else if diff < 86_400 {
        format!("há {} h", diff / 3600)
    } else if diff < 172_800 {
        "ontem".into()
    } else {
        format!("há {} dias", diff / 86_400)
    }
}


fn gradiente_vertical(p: &egui::Painter, rect: Rect, raio: f32, topo: Color32, base: Color32) {
    let raio = raio.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let mut pontos: Vec<Pos2> = Vec::new();
    let cantos = [
        (Pos2::new(rect.right() - raio, rect.top() + raio), -90.0f32),
        (Pos2::new(rect.right() - raio, rect.bottom() - raio), 0.0),
        (Pos2::new(rect.left() + raio, rect.bottom() - raio), 90.0),
        (Pos2::new(rect.left() + raio, rect.top() + raio), 180.0),
    ];
    for (centro, inicio) in cantos {
        for i in 0..=8 {
            let ang = (inicio + i as f32 * 90.0 / 8.0).to_radians();
            pontos.push(centro + Vec2::new(ang.cos(), ang.sin()) * raio);
        }
    }
    let cor_em = |y: f32| mistura(topo, base, ((y - rect.top()) / rect.height()).clamp(0.0, 1.0));
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.center(), cor_em(rect.center().y));
    for pt in &pontos {
        mesh.colored_vertex(*pt, cor_em(pt.y));
    }
    let n = pontos.len() as u32;
    for i in 0..n {
        mesh.add_triangle(0, 1 + i, 1 + (i + 1) % n);
    }
    p.add(egui::Shape::mesh(mesh));
}

fn mistura(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

fn textura_corpo(p: &egui::Painter, corpo: Rect) {
    let clip = p.with_clip_rect(corpo.shrink(10.0));
    let passo = 14.0;
    let mut y = corpo.top() + 12.0;
    let mut linha = 0;
    while y < corpo.bottom() - 10.0 {
        let mut x = corpo.left() + 12.0 + if linha % 2 == 0 { 0.0 } else { passo / 2.0 };
        while x < corpo.right() - 10.0 {
            clip.circle_filled(Pos2::new(x, y), 1.1, Color32::from_rgba_unmultiplied(139, 116, 230, 34));
            x += passo;
        }
        y += passo;
        linha += 1;
    }
}

/// Áudio Android via AAudio (FFI direto na libaaudio, API 26+):
/// sem Java/Kotlin/JNI. Estéreo i16 a 44,1 kHz, escrita
/// não-bloqueante; se a fila encher, descarta o excesso.
#[cfg(target_os = "android")]
mod audio {
    use std::ffi::{c_int, c_void};

    #[link(name = "aaudio")]
    extern "C" {
        fn AAudio_createStreamBuilder(builder: *mut *mut c_void) -> c_int;
        fn AAudioStreamBuilder_setSampleRate(builder: *mut c_void, rate: i32);
        fn AAudioStreamBuilder_setChannelCount(builder: *mut c_void, count: i32);
        fn AAudioStreamBuilder_setFormat(builder: *mut c_void, format: i32);
        fn AAudioStreamBuilder_setPerformanceMode(builder: *mut c_void, mode: i32);
        fn AAudioStreamBuilder_setBufferCapacityInFrames(builder: *mut c_void, frames: i32);
        fn AAudioStreamBuilder_openStream(builder: *mut c_void, stream: *mut *mut c_void) -> c_int;
        fn AAudioStreamBuilder_delete(builder: *mut c_void) -> c_int;
        fn AAudioStream_requestStart(stream: *mut c_void) -> c_int;
        fn AAudioStream_requestStop(stream: *mut c_void) -> c_int;
        fn AAudioStream_close(stream: *mut c_void) -> c_int;
        fn AAudioStream_write(stream: *mut c_void, buffer: *const c_void, frames: i32, timeout_ns: i64) -> i32;
    }

    pub struct Saida {
        stream: *mut c_void,
        latencia_ms: u16,
    }
    // AAudioStream é thread-safe pra write/close.
    unsafe impl Send for Saida {}

    impl Saida {
        pub fn abrir(latencia_ms: u16) -> Option<Self> {
            unsafe {
                let mut builder: *mut c_void = std::ptr::null_mut();
                if AAudio_createStreamBuilder(&mut builder) != 0 || builder.is_null() {
                    return None;
                }
                AAudioStreamBuilder_setSampleRate(builder, 44_100);
                AAudioStreamBuilder_setChannelCount(builder, 2);
                AAudioStreamBuilder_setFormat(builder, 1); // AAUDIO_FORMAT_PCM_I16
                AAudioStreamBuilder_setPerformanceMode(builder, 12); // LOW_LATENCY
                AAudioStreamBuilder_setBufferCapacityInFrames(builder, (44_100 * i32::from(latencia_ms.max(10)) / 1000).max(256));
                let mut stream: *mut c_void = std::ptr::null_mut();
                let ok = AAudioStreamBuilder_openStream(builder, &mut stream) == 0
                    && !stream.is_null();
                AAudioStreamBuilder_delete(builder);
                if !ok {
                    return None;
                }
                if AAudioStream_requestStart(stream) != 0 {
                    AAudioStream_close(stream);
                    return None;
                }
                Some(Self { stream, latencia_ms })
            }
        }

        pub fn definir_latencia(&mut self, latencia_ms: u16) {
            if latencia_ms != self.latencia_ms {
                if let Some(nova) = Self::abrir(latencia_ms) {
                    *self = nova;
                }
            }
        }
        pub fn escrever(&mut self, amostras: &[i16]) {
            if amostras.is_empty() {
                return;
            }
            let frames = (amostras.len() / 2) as i32;
            unsafe {
                AAudioStream_write(
                    self.stream,
                    amostras.as_ptr() as *const c_void,
                    frames,
                    0, // não bloqueia a emulação
                );
            }
        }
    }

    impl Drop for Saida {
        fn drop(&mut self) {
            unsafe {
                AAudioStream_requestStop(self.stream);
                AAudioStream_close(self.stream);
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
mod audio {
    pub use crate::desktop::Saida;
}

fn pastas_desktop() -> (PathBuf, PathBuf) {
    let roms = std::env::var_os("CAPIXABA_ROMS").map(PathBuf::from).unwrap_or_else(|| {
        // Ao lado do executável primeiro (portátil), senão ~/roms.
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                let ao_lado = dir.join("roms");
                if ao_lado.is_dir() { return ao_lado; }
            }
        }
        std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
            .map(|h| PathBuf::from(h).join("roms"))
            .unwrap_or_else(|| PathBuf::from("roms"))
    });
    let cache = if cfg!(target_os = "windows") {
        std::env::var_os("APPDATA").map(|h| PathBuf::from(h).join("capixaba-emu"))
    } else {
        std::env::var_os("XDG_CACHE_HOME").map(|h| PathBuf::from(h).join("capixaba-eframe"))
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/capixaba-eframe")))
    }.unwrap_or_else(|| PathBuf::from(".cache-capixaba-eframe"));
    (roms, cache)
}

pub fn rodar() -> eframe::Result {
    let (roms, cache) = pastas_desktop();
    let opcoes = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([720.0, 520.0])
            .with_title("RetroNox")
            .with_icon(eframe::icon_data::from_png_bytes(ECLIPSE_PNG)
                .expect("ícone Eclipse inválido")),
        ..Default::default()
    };
    eframe::run_native(
        "capixaba-eframe",
        opcoes,
        Box::new(move |_cc| Ok(Box::new(App::novo(roms, cache)))),
    )
}

#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: winit::platform::android::activity::AndroidApp) {
    // Pasta de jogos: seletor do Android (SAF) é o caminho
    // principal; a pasta externa do app
    // (Android/data/<pkg>/files/roms) é o fallback.
    // internal_data_path = filesDir, onde a MainActivity grava
    // o resultado do seletor (saf-pasta.txt) e onde fica o cache.
    // SAF via JNI: guarda VM + Activity pra chamar a
    // MainActivity (seletor de pasta do Android, ContentResolver).
    saf::registrar(app.vm_as_ptr(), app.activity_as_ptr());
    let externo = app.external_data_path();
    let interno = app.internal_data_path();
    let base = externo.or_else(|| interno.clone()).unwrap_or_else(|| PathBuf::from("."));
    let roms = base.join("roms");
    let cache = interno.unwrap_or_else(|| base.clone());
    let opcoes = eframe::NativeOptions {
        android_app: Some(app),
        ..Default::default()
    };
    let _ = eframe::run_native(
        "capixaba-eframe",
        opcoes,
        Box::new(move |_cc| Ok(Box::new(App::novo(roms, cache)))),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rom_gba_sintetica() -> Vec<u8> {
        let mut rom = vec![0u8; 0x8000];
        // Logo Nintendo (detecção) + título + código do cartucho.
        rom[0x04..0x0C].copy_from_slice(&[0x24, 0xFF, 0xAE, 0x51, 0x69, 0x9A, 0xA2, 0x21]);
        rom[0xA0..0xAC].copy_from_slice(b"TESTE       ");
        rom[0xAC..0xB0].copy_from_slice(b"TEST");
        rom
    }

    fn app_teste(nome: &str) -> (App, PathBuf, RomInfo) {
        let base = std::env::temp_dir().join(format!(
            "capixaba-eframe-teste-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let roms = base.join("roms");
        let cache = base.join("cache");
        std::fs::create_dir_all(&roms).unwrap();
        let caminho = roms.join("teste.gba");
        std::fs::write(&caminho, rom_gba_sintetica()).unwrap();
        std::fs::write(roms.join("teste.cheats"),
            "02000018 0000270F # Dinheiro\n").unwrap();
        let app = App::novo(roms, cache);
        let rom = app.roms.first().cloned().expect("ROM de teste listada");
        (app, base, rom)
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn seletor_desktop_preserva_cancelamento_e_reabre_pasta() {
        let (mut app, base, _) = app_teste("pasta-desktop");
        let original = app.roms_dir.clone();
        let nova = base.join("Jogos de ação");
        std::fs::create_dir(&nova).unwrap();
        std::fs::write(nova.join("novo.gba"), rom_gba_sintetica()).unwrap();
        for escolha in [Some(nova.clone()), None, Some(base.join("ausente"))] {
            app.seletor_desktop = Some(std::thread::spawn(move || escolha));
            while app.seletor_desktop.is_some() {
                app.verificar_pasta_desktop();
                std::thread::yield_now();
            }
            assert_eq!(app.roms_dir, nova);
            assert_eq!(app.roms[0].path, nova.join("novo.gba"));
            assert!(!app.escolhendo_pasta);
        }
        assert_eq!(App::novo(original, base.join("cache")).roms_dir, nova);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn continuar_preserva_proporcao_da_capa() {
        for lado in [76.0, 98.0] {
            let caixa = Rect::from_min_size(Pos2::new(30.0, 140.0), Vec2::splat(lado));
            for tamanho in [Vec2::splat(300.0), Vec2::new(160.0, 240.0), Vec2::new(320.0, 180.0)] {
                let r = ajustar_capa(caixa, tamanho);
                assert!(caixa.expand(0.001).contains_rect(r));
                assert!((r.width() / r.height() - tamanho.x / tamanho.y).abs() < 0.001);
                assert!((r.width().max(r.height()) - lado).abs() < 0.001);
            }
        }
    }

    #[test]
    fn analogico_vetor_zona_morta_e_diagonal() {
        let area = Rect::from_min_size(Pos2::ZERO, Vec2::new(412.0, 915.0));
        let layout = Layout::calcular(area, false);
        let c = layout.dpad_centro;
        // Centro e zona morta: vetor zero, nenhuma direção.
        assert_eq!(vetor_analogico(&[c], &layout), Some(Vec2::ZERO));
        // Diagonal cima-direita forte: x>0,35 e y<-0,35.
        let v = vetor_analogico(
            &[c + Vec2::new(layout.dpad_braco * 0.7, -layout.dpad_braco * 0.7)], &layout)
            .unwrap();
        assert!(v.x > 0.35 && v.y < -0.35, "{v:?}");
        // Fora do círculo: nada.
        assert_eq!(vetor_analogico(&[Pos2::new(400.0, 100.0)], &layout), None);
    }

    #[test]
    fn atualizacao_preserva_save_backup_estado_e_preferencias() {
        let (mut app, base, rom) = app_teste("atualizacao");
        let mut bytes = rom_gba_sintetica();
        bytes[512..520].copy_from_slice(b"SRAM_V11");
        std::fs::write(&rom.path, bytes).unwrap();
        app.abrir(&rom);
        let sys = &mut app.sessao.as_mut().unwrap().sys;
        let tamanho = sys.save_ram().len();
        assert!(tamanho > 0);
        let antiga = vec![3; tamanho];
        let nova = vec![7; tamanho];
        sys.load_save_ram(&antiga);
        app.salvar_estado(2);
        let s = app.sessao.as_mut().unwrap();
        s.sys.load_save_ram(&nova);
        gravar_save(s, true);
        let cache = base.join("cache");
        app.salvar_cfg_global();
        let zip = cache.join("backup-capixaba.zip");
        let n = ajustes::exportar_backup(&cache, &zip).unwrap();
        assert!(n > 0);
        let copia = std::fs::read(&zip).unwrap();
        assert!(copia.starts_with(b"PK"));
        drop(app);
        let mut atualizado = App::novo(base.join("roms"), cache.clone());
        atualizado.abrir(&rom);
        atualizado.carregar_estado(2);
        assert_eq!(atualizado.toast.as_ref().unwrap().0, "Estado 2 carregado");
        assert_eq!(atualizado.sessao.as_ref().unwrap().sys.save_ram(), nova);
        assert_eq!(std::fs::read(rom.path.with_extension("sav")).unwrap(), nova);
        assert_eq!(std::fs::read(rom.path.with_extension("sav.bak")).unwrap(), antiga);
        assert_eq!(std::fs::read(&zip).unwrap(), copia);
        assert_eq!(ajustes::exportar_backup(&cache, &zip).unwrap(), n);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn savestate_salva_carrega_e_recusa_invalido() {
        let (mut app, base, rom) = app_teste("estados");
        app.abrir(&rom);
        assert!(app.sessao.is_some());
        app.rodar_quadros_teste(120);
        app.salvar_estado(2);
        let estado = base.join("roms/teste.state2");
        assert!(estado.exists(), "estado ao lado da ROM");
        assert!(base.join("roms/teste.state2.png").exists(), "miniatura");
        assert!(!base.join("roms/teste.sav").exists(), ".sav não nasceu à toa");
        app.rodar_quadros_teste(120);
        app.carregar_estado(2);
        assert_eq!(app.toast.as_ref().map(|(t, _)| t.as_str()),
            Some("Estado 2 carregado"));
        // Estado corrompido/de outra ROM: recusado, sem carregar.
        std::fs::write(&estado, b"lixo").unwrap();
        app.carregar_estado(2);
        assert!(app.toast.as_ref().unwrap().0.contains("inválido"));
        app.apagar_estado(2);
        assert!(!estado.exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cheat_liga_persiste_e_hardcore_bloqueia() {
        let (mut app, base, rom) = app_teste("cheats");
        app.abrir(&rom);
        let s = app.sessao.as_ref().unwrap();
        assert_eq!(s.cheats.len(), 1);
        assert!(!s.cheats[0].on);
        app.alternar_cheat(0);
        assert!(app.sessao.as_ref().unwrap().cheats[0].on);
        assert!(base.join("roms/teste.cheats-on").exists(), "ligado persistido");
        // Hardcore: reinicia, bloqueia load e cheat.
        app.salvar_estado(1);
        app.definir_hardcore(true);
        assert!(app.sessao.as_ref().unwrap().hardcore);
        app.carregar_estado(1);
        assert!(app.toast.as_ref().unwrap().0.contains("Hardcore"));
        app.alternar_cheat(0);
        assert!(app.toast.as_ref().unwrap().0.contains("Hardcore"));
        // Config por jogo gravada com hardcore.
        let cfg_jogo = std::fs::read_dir(base.join("cache/config-por-jogo"))
            .unwrap().next().unwrap().unwrap().path();
        let texto = std::fs::read_to_string(cfg_jogo).unwrap();
        assert!(texto.contains("hardcore=sim"), "{texto}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn sair_pede_confirmacao_e_salva_estado() {
        let (mut app, base, rom) = app_teste("sair");
        app.abrir(&rom);
        app.rodar_quadros_teste(60);
        // Voltar não fecha direto: abre o diálogo, jogo vivo.
        app.pedir_sair();
        assert!(app.dialogo_sair);
        assert!(app.sessao.is_some());
        // "Salvar estado e sair": estado no slot, sessão fecha.
        app.dialogo_sair = false;
        app.salvar_estado(app.cfg().slot);
        app.fechar_sessao();
        assert!(app.sessao.is_none());
        assert!(!app.dialogo_sair);
        assert!(base.join("roms/teste.state1").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn atalhos_select_estado_slot_velocidade_menu() {
        let (mut app, base, rom) = app_teste("atalhos");
        app.abrir(&rom);
        app.rodar_quadros_teste(60);
        // Select+R salva no slot atual e consome o combo.
        let resto = app.processar_atalhos(Input { select: true, r: true, ..Default::default() });
        assert!(!resto.select && !resto.r, "combo consumido");
        assert!(base.join("roms/teste.state1").exists(), "Select+R salvou");
        // Segurar não repete: limpa o toast e mantém o combo.
        app.toast = None;
        app.processar_atalhos(Input { select: true, r: true, ..Default::default() });
        assert!(app.toast.is_none(), "segurar não salva de novo");
        app.processar_atalhos(Input::default());
        // Select+L carrega.
        app.rodar_quadros_teste(60);
        app.processar_atalhos(Input { select: true, l: true, ..Default::default() });
        assert_eq!(app.toast.as_ref().map(|(t, _)| t.as_str()),
            Some("Estado 1 carregado"));
        app.processar_atalhos(Input::default());
        // Select+↑ troca o slot; Select+→ sobe a velocidade.
        app.processar_atalhos(Input { select: true, up: true, ..Default::default() });
        assert_eq!(app.cfg().slot, 2);
        app.processar_atalhos(Input::default());
        app.processar_atalhos(Input { select: true, right: true, ..Default::default() });
        assert_eq!(app.cfg().velocidade_x10, 20);
        app.processar_atalhos(Input::default());
        // Select+B pausa; Select+Start abre o menu.
        app.processar_atalhos(Input { select: true, b: true, ..Default::default() });
        assert!(app.sessao.as_ref().unwrap().pausado);
        app.processar_atalhos(Input::default());
        app.processar_atalhos(Input { select: true, start: true, ..Default::default() });
        assert!(app.painel_jogo == Some(PainelJogo::Menu));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rewind_captura_e_volta() {
        let (mut app, base, rom) = app_teste("rewind");
        app.abrir(&rom);
        app.rodar_quadros_teste(60);
        {
            let s = app.sessao.as_mut().unwrap();
            App::rewind_capturar(s);
            assert_eq!(s.rewind_ring.len(), 1);
        }
        app.rodar_quadros_teste(60);
        assert!(app.rewind_voltar());
        assert_eq!(app.sessao.as_ref().unwrap().rewind_ring.len(), 0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn voltar_android_decide_por_tela() {
        // Jogando, sem nada aberto: abre o diálogo de sair.
        assert_eq!(
            decidir_voltar(EstadoVoltar { jogando: true, ..Default::default() }),
            AcaoVoltar::PedirSair
        );
        // Diálogo aberto: voltar de novo = continuar jogando.
        assert_eq!(
            decidir_voltar(EstadoVoltar {
                jogando: true,
                dialogo_sair: true,
                ..Default::default()
            }),
            AcaoVoltar::FecharDialogoSair
        );
        // Painel/editor sobre o jogo fecham antes do diálogo.
        assert_eq!(
            decidir_voltar(EstadoVoltar {
                jogando: true,
                painel_aberto: true,
                ..Default::default()
            }),
            AcaoVoltar::FecharPainel
        );
        assert_eq!(
            decidir_voltar(EstadoVoltar {
                jogando: true,
                editando: true,
                ..Default::default()
            }),
            AcaoVoltar::SairEditor
        );
        // Fora do jogo: fecha o que está aberto, aba volta pra
        // Início, e só a home fecha o app (sem diálogo).
        assert_eq!(
            decidir_voltar(EstadoVoltar { busca_capa: true, ..Default::default() }),
            AcaoVoltar::FecharBuscaCapa
        );
        assert_eq!(
            decidir_voltar(EstadoVoltar { escolhendo_pasta: true, ..Default::default() }),
            AcaoVoltar::FecharSeletorPasta
        );
        assert_eq!(
            decidir_voltar(EstadoVoltar { busca_aberta: true, ..Default::default() }),
            AcaoVoltar::FecharBusca
        );
        assert_eq!(
            decidir_voltar(EstadoVoltar::default()),
            AcaoVoltar::VoltarInicio
        );
        assert_eq!(
            decidir_voltar(EstadoVoltar { aba_inicio: true, ..Default::default() }),
            AcaoVoltar::FecharApp
        );
        // Consumo único do voltar.txt + flag velha apagada no
        // App::novo (não dispara diálogo ao abrir).
        let base = std::env::temp_dir().join(format!(
            "capixaba-eframe-teste-voltar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let roms = base.join("roms");
        let cache = base.join("cache");
        std::fs::create_dir_all(&roms).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("voltar.txt"), "123").unwrap();
        let app = App::novo(roms, cache.clone());
        assert!(!app.dialogo_sair);
        assert!(!cache.join("voltar.txt").exists(), "flag velha apagada");
        std::fs::write(cache.join("voltar.txt"), "456").unwrap();
        assert!(saf::consumir_voltar(&cache));
        assert!(!saf::consumir_voltar(&cache), "consumo único");
        let _ = std::fs::remove_dir_all(&base);
    }
}
