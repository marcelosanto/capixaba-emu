//! Renderiza a UI em software (sem janela/GPU) e salva PPM.
//! Uso: screenshot <saida.ppm> [biblioteca|jogo]
//! Existe porque a VM não tem libxkbcommon-x11 pra abrir janela;
//! no aparelho/PC quem desenha é o eframe com GPU normalmente.

use capixaba_eframe_teste::ajustes::Escala;
use capixaba_eframe_teste::App;
use eframe::egui;
use std::collections::HashMap;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let saida = args.get(1).map(String::as_str).unwrap_or("/tmp/eframe.ppm");
    let modo = args.get(2).map(String::as_str).unwrap_or("biblioteca");
    let jogo = matches!(modo, "desktop" | "crt" | "jogo" | "analogico" | "atalhos" | "editor" | "jogo-paisagem" | "menu" | "estados" | "cheats" | "ajustes-jogo" | "escuro-jogo" | "sair") || modo.starts_with("video-");
    let (w, h) = match modo {
        "desktop" => (1280usize, 800usize),
        "jogo-paisagem" | "video-paisagem-ajustar" | "video-paisagem-inteira" | "video-paisagem-preencher" | "video-paisagem-esticar" => (915usize, 412usize),
        // Ajustes completos: viewport alto pra caber todas as seções.
        "ajustes" => (412usize, 3600usize),
        _ => (412usize, 915usize),
    };
    let ctx = egui::Context::default();
    let roms = std::env::var_os("CAPIXABA_ROMS")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from("/tmp/roms-teste"));
    let mut app = App::novo(roms, std::path::PathBuf::from("/tmp/cache-eframe-teste"));
    if jogo {
        app.abrir_primeiro();
    }
    if let Some(nome) = modo.strip_prefix("video-") {
        let escala = match nome.rsplit('-').next().unwrap_or("") {
            "inteira" => Escala::Inteira,
            "preencher" => Escala::Preencher,
            "esticar" => Escala::Esticar,
            _ => Escala::Ajustar,
        };
        app.preparar_teste_video(escala);
    }
    if modo == "editor" {
        app.abrir_editor();
    }
    if modo == "capa" {
        app.abrir_busca_capa_teste();
    }
    if modo == "ajustes" {
        app.abrir_ajustes();
    }
    if modo == "menu" {
        app.abrir_menu_jogo();
    }
    if modo == "estados" {
        app.abrir_estados_teste();
    }
    if modo == "cheats" {
        app.abrir_cheats_teste();
    }
    if modo == "ajustes-jogo" {
        app.abrir_ajustes_jogo();
    }
    if modo == "pasta" {
        app.abrir_seletor_pasta();
    }
    if modo.starts_with("escuro") {
        app.definir_tema_teste(true);
    }
    if modo == "busca" || modo == "escuro-busca" {
        app.abrir_busca_teste("Folha");
    }
    if modo == "sair" {
        app.abrir_sair_teste();
    }
    if modo == "previa" || modo == "previa-rolada" {
        app.abrir_ajustes();
    }
    if modo == "crt" { app.preparar_crt_teste(); }
    if modo == "analogico" {
        app.preparar_analogico_teste();
    }
    if modo == "atalhos" {
        app.preparar_atalhos_teste();
    }
    if modo == "previa-filtro" {
        app.preparar_previa_teste();
    }
    let mut texturas: HashMap<egui::TextureId, egui::ColorImage> = HashMap::new();
    let mut primitivas = Vec::new();
    // Alguns frames pra fonte/layout assentarem; tempo fixo pra cena fake.
    for i in 0..90 {
        let mut eventos = Vec::new();
        if modo == "previa-rolada" && i > 5 && i < 25 {
            eventos.push(egui::Event::PointerMoved(egui::pos2(
                w as f32 / 2.0, h as f32 * 0.75)));
            eventos.push(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(0.0, -90.0),
                modifiers: egui::Modifiers::NONE,
            });
        }
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(w as f32, h as f32),
            )),
            time: Some(1.35 + i as f64 * 0.016),
            events: eventos,
            ..Default::default()
        };
        std::thread::sleep(std::time::Duration::from_millis(17));
        let out = ctx.run(input, |ctx| app.desenhar(ctx));
        for (id, delta) in out.textures_delta.set {
            if let egui::ImageData::Color(img) = delta.image {
                match delta.pos {
                    None => {
                        texturas.insert(id, (*img).clone());
                    }
                    Some(pos) => {
                        if let Some(base) = texturas.get_mut(&id) {
                            for y in 0..img.size[1] {
                                for x in 0..img.size[0] {
                                    base.pixels[(pos[1] + y) * base.size[0] + pos[0] + x] =
                                        img.pixels[y * img.size[0] + x];
                                }
                            }
                        }
                    }
                }
            }
        }
        primitivas = ctx.tessellate(out.shapes, 1.0);
    }

    // Rasterizador simples: triângulos com cor por vértice + textura
    // da fonte, alpha-blend sobre o fundo.
    let mut fb = vec![[244u8, 242, 251]; w * h];
    for prim in &primitivas {
        let egui::epaint::Primitive::Mesh(mesh) = &prim.primitive else { continue };
        let clip = prim.clip_rect;
        for tri in mesh.indices.chunks_exact(3) {
            let v: Vec<_> = tri.iter().map(|&i| mesh.vertices[i as usize]).collect();
            let (min_x, max_x) = (
                v.iter().map(|v| v.pos.x).fold(f32::MAX, f32::min).max(clip.left()).floor() as i32,
                v.iter().map(|v| v.pos.x).fold(f32::MIN, f32::max).min(clip.right()).ceil() as i32,
            );
            let (min_y, max_y) = (
                v.iter().map(|v| v.pos.y).fold(f32::MAX, f32::min).max(clip.top()).floor() as i32,
                v.iter().map(|v| v.pos.y).fold(f32::MIN, f32::max).min(clip.bottom()).ceil() as i32,
            );
            let area2 = (v[1].pos.x - v[0].pos.x) * (v[2].pos.y - v[0].pos.y)
                - (v[2].pos.x - v[0].pos.x) * (v[1].pos.y - v[0].pos.y);
            if area2.abs() < f32::EPSILON {
                continue;
            }
            for y in min_y.max(0)..=max_y.min(h as i32 - 1) {
                for x in min_x.max(0)..=max_x.min(w as i32 - 1) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let b0 = ((v[1].pos.x - px) * (v[2].pos.y - py)
                        - (v[2].pos.x - px) * (v[1].pos.y - py))
                        / area2;
                    let b1 = ((v[2].pos.x - px) * (v[0].pos.y - py)
                        - (v[0].pos.x - px) * (v[2].pos.y - py))
                        / area2;
                    let b2 = 1.0 - b0 - b1;
                    if b0 < 0.0 || b1 < 0.0 || b2 < 0.0 {
                        continue;
                    }
                    let mistura = |f: fn(&egui::epaint::Vertex) -> f32| {
                        b0 * f(&v[0]) + b1 * f(&v[1]) + b2 * f(&v[2])
                    };
                    let (u, vv) = (mistura(|v| v.uv.x), mistura(|v| v.uv.y));
                    let mut cor = [
                        mistura(|v| v.color.r() as f32),
                        mistura(|v| v.color.g() as f32),
                        mistura(|v| v.color.b() as f32),
                        mistura(|v| v.color.a() as f32),
                    ];
                    if let Some(tex) = texturas.get(&mesh.texture_id) {
                        let tx = ((u * tex.size[0] as f32) as usize).min(tex.size[0] - 1);
                        let ty = ((vv * tex.size[1] as f32) as usize).min(tex.size[1] - 1);
                        let t = tex.pixels[ty * tex.size[0] + tx];
                        cor[0] = cor[0] * t.r() as f32 / 255.0;
                        cor[1] = cor[1] * t.g() as f32 / 255.0;
                        cor[2] = cor[2] * t.b() as f32 / 255.0;
                        cor[3] = cor[3] * t.a() as f32 / 255.0;
                    }
                    let a = (cor[3] / 255.0).clamp(0.0, 1.0);
                    let dst = &mut fb[y as usize * w + x as usize];
                    for c in 0..3 {
                        dst[c] = (cor[c] * a + dst[c] as f32 * (1.0 - a)) as u8;
                    }
                }
            }
        }
    }
    let mut ppm = format!("P6\n{w} {h}\n255\n").into_bytes();
    for px in &fb {
        ppm.extend_from_slice(px);
    }
    std::fs::write(saida, ppm).expect("escrever ppm");
    println!("screenshot: {saida}");
}
