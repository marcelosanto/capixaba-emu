//! Baixar capas no navegador: fonte pública libretro-thumbnails
//! (`thumbnails.libretro.com`, HTTP puro — sem crate de TLS, o
//! mesmo caminho serve Linux, Windows e Android/SAF, onde as
//! ROMs já vivem copiadas na pasta do app).
//!
//! O servidor oficial ficou vazio/fora do ar (conferido em
//! 19/12/2026: 404 em tudo, inclusive títulos conhecidos), então
//! quando o HTTP falha tentamos o espelho oficial no GitHub
//! (`raw.githubusercontent.com/libretro-thumbnails/...`) — HTTPS
//! sem crate nova: no PC/R36S via `curl`/`wget` do sistema, no
//! Android via `HttpsURLConnection` da casca Java chamado por
//! JNI (`CoverHttps.fetch`, TLS do sistema; Android não tem
//! curl/wget).
//!
//! Privacidade: só o título limpo do arquivo vai na URL. Nada de
//! caminho, usuário ou conteúdo da ROM. Desligável no menu
//! (Sistema → Baixar capas) e com F3 no navegador.
//!
//! Cache em `<pasta da biblioteca>/capas/<sistema>/<jogo>.png`,
//! gravado atomicamente; sem capa/offline grava marcador
//! `.sem-capa2` e só tenta de novo depois de 7 dias (o `.sem-capa`
//! da 0.19.7/7a é ignorado: foi gravado com o download quebrado
//! e envenenava o cache). Diagnóstico em `capas/capas.log`.
//! Download em
//! thread com timeout — a UI nunca espera a rede.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, SystemTime};

const HOST: &str = "thumbnails.libretro.com";
const MAX_BYTES: usize = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(6);
const RETRY_AFTER: Duration = Duration::from_secs(7 * 24 * 3600);

/// Sistema pela extensão (zip/7z tenta GBA, GBC, GB nesta ordem).
fn systems_for(rom: &Path) -> &'static [(&'static str, &'static str, &'static str)] {
    // (pasta no servidor, pasta no cache, repositório no GitHub)
    const GBA: (&str, &str, &str) = (
        "Nintendo - Game Boy Advance",
        "gba",
        "Nintendo_-_Game_Boy_Advance",
    );
    const GBC: (&str, &str, &str) = (
        "Nintendo - Game Boy Color",
        "gbc",
        "Nintendo_-_Game_Boy_Color",
    );
    const GB: (&str, &str, &str) = ("Nintendo - Game Boy", "gb", "Nintendo_-_Game_Boy");
    match rom
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .as_deref()
    {
        Some("gba") => &[GBA],
        Some("gbc") => &[GBC],
        Some("gb") => &[GB],
        _ => &[GBA, GBC, GB],
    }
}

/// Título limpo do nome do arquivo: tira extensão, tags entre
/// parênteses/colchetes, `www.…`, tradução `(BR)`, `T1.5` etc.
/// "Avatar - The Last Airbender (BR) (www.x.com).gba" vira
/// "Avatar - The Last Airbender".
pub fn clean_title(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .unwrap_or(file_name);
    let mut out = String::new();
    let mut depth = 0i32;
    for ch in stem.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = (depth - 1).max(0),
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    let mut words: Vec<&str> = out.split_whitespace().collect();
    // Caudas comuns de dump traduzido: "- BR", "T1.5", "www.…".
    while let Some(last) = words.last() {
        let l = last.to_ascii_lowercase();
        let junk = l == "-"
            || l == "br"
            || l.starts_with("www.")
            || (l.starts_with('t')
                && l[1..].chars().all(|c| c.is_ascii_digit() || c == '.')
                && l.len() > 1);
        if junk {
            words.pop();
        } else {
            break;
        }
    }
    let mut title = words.join(" ");
    // Cauda colada com hífen: "FF6-BR-T1.5", "Jogo-www.x.com".
    while let Some((head, tail)) = title.rsplit_once('-') {
        let (head, t) = (head.to_owned(), tail.trim().to_ascii_lowercase());
        let junk = t == "br"
            || t.starts_with("www.")
            || (t.starts_with('t')
                && t.len() > 1
                && t[1..].chars().all(|c| c.is_ascii_digit() || c == '.'));
        if junk && !head.trim().is_empty() {
            title = head.trim_end().to_owned();
        } else {
            break;
        }
    }
    title.trim_matches(['-', ' ']).to_owned()
}

/// Forma No-Intro do título: artigo inicial vai pro fim
/// ("The Legend of Zelda - The Minish Cap" vira
/// "Legend of Zelda, The - The Minish Cap" — conferido no
/// espelho: a forma direta dá 404, a invertida baixa).
fn no_intro_title(title: &str) -> Option<String> {
    let rest = title.strip_prefix("The ")?;
    Some(match rest.split_once(" - ") {
        Some((head, tail)) => format!("{head}, The - {tail}"),
        None => format!("{rest}, The"),
    })
}

/// Nomes candidatos no servidor (convenção No-Intro): título
/// puro e com região, na ordem mais provável. Caracteres que o
/// libretro troca por `_` no nome do arquivo (`&*/:`<>?\|`)
/// já vão substituídos.
pub fn candidates(title: &str) -> Vec<String> {
    let mut bases = Vec::new();
    if let Some(inverted) = no_intro_title(title) {
        bases.push(inverted);
    }
    bases.push(title.to_owned());
    let mut out = Vec::new();
    for base in &bases {
        for region in [" (USA)", "", " (Europe)", " (World)", " (USA, Europe)", " (Japan)"] {
            let name = format!("{base}{region}")
                .chars()
                .map(|c| if "&*/:`<>?\\|".contains(c) { '_' } else { c })
                .collect::<String>();
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// URL (só título/sistema — privacidade) de um candidato.
pub fn cover_url(system_dir: &str, name: &str) -> String {
    format!(
        "http://{HOST}/{}/Named_Boxarts/{}.png",
        url_encode(system_dir),
        url_encode(name)
    )
}

/// URL do espelho oficial no GitHub (HTTPS), mesmo candidato.
pub fn github_cover_url(repo: &str, name: &str) -> String {
    format!(
        "https://raw.githubusercontent.com/libretro-thumbnails/{repo}/master/Named_Boxarts/{}.png",
        url_encode(name)
    )
}

fn cache_key(title: &str) -> String {
    title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .trim_matches('-')
        .to_owned()
}

/// Capa já baixada pra esta ROM, se houver no cache.
pub fn cached_path(cache_dir: &Path, rom: &Path) -> Option<PathBuf> {
    let title = clean_title(&rom.file_name()?.to_string_lossy());
    if title.is_empty() {
        return None;
    }
    for (_, sub, _) in systems_for(rom) {
        let path = cache_dir.join(sub).join(format!("{}.png", cache_key(&title)));
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

fn negative_path(cache_dir: &Path, rom: &Path) -> Option<PathBuf> {
    let title = clean_title(&rom.file_name()?.to_string_lossy());
    let (_, sub, _) = systems_for(rom)[0];
    Some(cache_dir.join(sub).join(format!("{}.sem-capa2", cache_key(&title))))
}

fn recently_failed(cache_dir: &Path, rom: &Path) -> bool {
    let Some(path) = negative_path(cache_dir, rom) else { return false };
    std::fs::metadata(&path)
        .and_then(|m| m.modified())
        .map(|t| {
            SystemTime::now()
                .duration_since(t)
                .map(|age| age < RETRY_AFTER)
                .unwrap_or(true)
        })
        .unwrap_or(false)
}

/// Busca HTTP/1.1 pura (timeout, teto de tamanho). Devolve o
/// corpo só em 200; 404/redirect pra https/offline viram None.
/// Injetável nos testes (mock sem rede).
pub type Fetcher = std::sync::Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

pub fn http_fetch(url: &str) -> Option<Vec<u8>> {
    let rest = url.strip_prefix("http://")?;
    let (host, path) = rest.split_once('/')?;
    let mut stream = TcpStream::connect((host, 80)).ok()?;
    stream.set_read_timeout(Some(TIMEOUT)).ok()?;
    stream.set_write_timeout(Some(TIMEOUT)).ok()?;
    let request = format!(
        "GET /{path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: CapixabaEmu\r\nAccept: image/png\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).ok()?;
    let mut raw = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                raw.extend_from_slice(&buf[..n]);
                if raw.len() > MAX_BYTES + 65536 {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    parse_http_response(&raw)
}

/// Separa cabeçalho/corpo, aceita Content-Length e chunked.
pub fn parse_http_response(raw: &[u8]) -> Option<Vec<u8>> {
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..split]).ok()?;
    let mut lines = head.lines();
    let status = lines.next()?;
    if !status.contains(" 200") {
        return None;
    }
    let mut chunked = false;
    let mut length: Option<usize> = None;
    for line in lines {
        let (key, value) = line.split_once(':')?;
        match key.trim().to_ascii_lowercase().as_str() {
            "transfer-encoding" => chunked = value.contains("chunked"),
            "content-length" => length = value.trim().parse().ok(),
            _ => {}
        }
    }
    let body = &raw[split + 4..];
    let out = if chunked {
        decode_chunked(body)?
    } else if let Some(n) = length {
        body.get(..n.min(body.len()))?.to_vec()
    } else {
        body.to_vec()
    };
    (out.len() <= MAX_BYTES).then_some(out)
}

fn decode_chunked(body: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        let eol = rest.windows(2).position(|w| w == b"\r\n")?;
        let size = usize::from_str_radix(
            std::str::from_utf8(&rest[..eol]).ok()?.trim(),
            16,
        )
        .ok()?;
        rest = &rest[eol + 2..];
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(rest.get(..size)?);
        if out.len() > MAX_BYTES {
            return None;
        }
        rest = rest.get(size + 2..)?;
    }
}

/// HTTPS do espelho no GitHub pelo caminho de cada plataforma:
/// Android usa a casca Java (JNI + HttpsURLConnection), o resto
/// usa `curl`/`wget` do sistema. Mesmas regras nos dois: só a
/// URL do espelho oficial, prazo de 6 s, teto de 4 MiB.
pub fn https_fetch(url: &str) -> Option<Vec<u8>> {
    #[cfg(target_os = "android")]
    {
        android_https::fetch(url)
    }
    #[cfg(not(target_os = "android"))]
    {
        https_fetch_external(url)
    }
}

/// HTTPS via ferramenta do sistema (`curl`, senão `wget`) —
/// sem crate de TLS. Só URLs montadas aqui dentro, sem shell:
/// título vai percent-encoded num único argumento. Sem a
/// ferramenta, devolve None e vale só o HTTP.
#[cfg(not(target_os = "android"))]
pub fn https_fetch_external(url: &str) -> Option<Vec<u8>> {
    if !url.starts_with("https://raw.githubusercontent.com/libretro-thumbnails/") {
        return None;
    }
    let attempts: [(&str, Vec<String>); 2] = [
        (
            "curl",
            vec![
                "-fsSL".into(),
                "--max-time".into(),
                "6".into(),
                "--max-filesize".into(),
                MAX_BYTES.to_string(),
                "-A".into(),
                "CapixabaEmu".into(),
                url.into(),
            ],
        ),
        (
            "wget",
            vec![
                "-qO-".into(),
                "-T".into(),
                "6".into(),
                "--user-agent=CapixabaEmu".into(),
                url.into(),
            ],
        ),
    ];
    for (program, args) in attempts {
        if let Ok(out) = std::process::Command::new(program).args(&args).output() {
            if out.status.success() && !out.stdout.is_empty() && out.stdout.len() <= MAX_BYTES {
                return Some(out.stdout);
            }
        }
    }
    None
}

/// HTTPS no Android via JNI: chama `CoverHttps.fetch(String)`
/// da casca Java, que usa o `HttpsURLConnection` do sistema
/// (TLS validado pela plataforma). Sem crate de TLS e sem
/// curl/wget, que o Android não tem.
///
/// A classe é resolvida e guardada como referência global em
/// `init`, chamado do `SDL_main` — thread criada pela Java, com
/// o classloader do app. Na thread de download (criada pelo
/// Rust) `FindClass` usaria o classloader do sistema e não
/// acharia a classe; por isso só a chamada vai pra lá, com o
/// `JNIEnv` do SDL, que anexa a thread e a desanexa sozinho
/// no fim dela (destrutor pthread_key do SDL). NÃO desanexar
/// na mão: o SDL guarda o JNIEnv em TLS e a próxima chamada
/// na mesma thread reusaria env de thread desanexada,
/// abortando o app (crash da 0.19.7 ao baixar capas).
#[cfg(target_os = "android")]
mod android_https {
    use std::ffi::CString;
    use std::os::raw::{c_char, c_int, c_void};
    use std::sync::OnceLock;

    extern "C" {
        fn SDL_AndroidGetJNIEnv() -> *mut c_void;
        fn SDL_AndroidGetActivity() -> *mut c_void;
    }

    type JObject = *mut c_void;
    type JClass = *mut c_void;
    type JMethodId = *mut c_void;
    /// `JNIEnv*`: ponteiro pra tabela de funções JNI.
    type JEnv = *mut *const usize;

    // Índices na tabela JNINativeInterface (conferidos no
    // jni.h do JDK 17; a ordem é a da especificação JNI).
    const FIND_CLASS: usize = 6;
    const GET_OBJECT_CLASS: usize = 31;
    const GET_METHOD_ID: usize = 33;
    const CALL_OBJECT_METHOD: usize = 34;
    const EXCEPTION_CLEAR: usize = 17;
    const NEW_GLOBAL_REF: usize = 21;
    const DELETE_LOCAL_REF: usize = 23;
    const GET_STATIC_METHOD_ID: usize = 113;
    const CALL_STATIC_OBJECT_METHOD: usize = 114;
    const NEW_STRING_UTF: usize = 167;
    const GET_ARRAY_LENGTH: usize = 171;
    const GET_BYTE_ARRAY_REGION: usize = 200;
    const EXCEPTION_CHECK: usize = 228;

    /// (jclass global, jmethodID de CoverHttps.fetch).
    static COVER_HTTPS: OnceLock<Option<(usize, usize)>> = OnceLock::new();

    /// Função da tabela JNI pelo índice. O chamador garante a
    /// assinatura certa de `T`.
    unsafe fn jni_fn<T>(env: JEnv, index: usize) -> T {
        let slot = (*env).add(index).read();
        std::mem::transmute_copy(&slot)
    }

    unsafe fn clear_exception(env: JEnv) {
        let check: unsafe extern "C" fn(JEnv) -> u8 = jni_fn(env, EXCEPTION_CHECK);
        if check(env) != 0 {
            let clear: unsafe extern "C" fn(JEnv) = jni_fn(env, EXCEPTION_CLEAR);
            clear(env);
        }
    }

    fn env() -> Option<JEnv> {
        let env = unsafe { SDL_AndroidGetJNIEnv() } as JEnv;
        (!env.is_null()).then_some(env)
    }

    /// Resolve e guarda a classe/método. Chamado do SDL_main
    /// (classloader do app); falha aqui só desliga o fallback
    /// HTTPS — o HTTP e o cache seguem valendo.
    pub fn status() -> &'static str {
        match COVER_HTTPS.get() {
            Some(Some(_)) => "https android pronto",
            Some(None) => "https android FALHOU no init",
            None => "https android sem init",
        }
    }

    /// FindClass pode falhar se a thread do SDL_main não tiver o
    /// classloader do app; aí carrega via Activity.getClassLoader.
    unsafe fn load_cover_class(env: JEnv) -> JClass {
        let find_class: unsafe extern "C" fn(JEnv, *const c_char) -> JClass =
            jni_fn(env, FIND_CLASS);
        let class = find_class(
            env,
            c"com/capixabaapps/capixabaemu/CoverHttps".as_ptr(),
        );
        if !class.is_null() {
            return class;
        }
        clear_exception(env);
        let activity = SDL_AndroidGetActivity();
        if activity.is_null() {
            return std::ptr::null_mut();
        }
        let get_object_class: unsafe extern "C" fn(JEnv, JObject) -> JClass =
            jni_fn(env, GET_OBJECT_CLASS);
        let get_method_id: unsafe extern "C" fn(
            JEnv, JClass, *const c_char, *const c_char,
        ) -> JMethodId = jni_fn(env, GET_METHOD_ID);
        let call_object_method: unsafe extern "C" fn(
            JEnv, JObject, JMethodId,
        ) -> JObject = jni_fn(env, CALL_OBJECT_METHOD);
        let call_object_method_arg: unsafe extern "C" fn(
            JEnv, JObject, JMethodId, JObject,
        ) -> JObject = jni_fn(env, CALL_OBJECT_METHOD);
        let delete_local_ref: unsafe extern "C" fn(JEnv, JObject) =
            jni_fn(env, DELETE_LOCAL_REF);
        let act_class = get_object_class(env, activity);
        let get_loader = get_method_id(
            env, act_class, c"getClassLoader".as_ptr(),
            c"()Ljava/lang/ClassLoader;".as_ptr(),
        );
        if get_loader.is_null() {
            clear_exception(env);
            return std::ptr::null_mut();
        }
        let loader = call_object_method(env, activity, get_loader);
        if loader.is_null() {
            clear_exception(env);
            return std::ptr::null_mut();
        }
        let loader_class = get_object_class(env, loader);
        let load_class = get_method_id(
            env, loader_class, c"loadClass".as_ptr(),
            c"(Ljava/lang/String;)Ljava/lang/Class;".as_ptr(),
        );
        if load_class.is_null() {
            clear_exception(env);
            return std::ptr::null_mut();
        }
        let new_string_utf: unsafe extern "C" fn(JEnv, *const c_char) -> JObject =
            jni_fn(env, NEW_STRING_UTF);
        let name = new_string_utf(
            env, c"com.capixabaapps.capixabaemu.CoverHttps".as_ptr(),
        );
        if name.is_null() {
            clear_exception(env);
            return std::ptr::null_mut();
        }
        let class = call_object_method_arg(env, loader, load_class, name);
        delete_local_ref(env, name);
        if class.is_null() {
            clear_exception(env);
        }
        class
    }

    pub fn init() {
        COVER_HTTPS.get_or_init(|| unsafe {
            let env = env()?;
            let class = load_cover_class(env);
            if class.is_null() {
                clear_exception(env);
                return None;
            }
            let new_global_ref: unsafe extern "C" fn(JEnv, JObject) -> JObject =
                jni_fn(env, NEW_GLOBAL_REF);
            let global = new_global_ref(env, class);
            let get_static_method_id: unsafe extern "C" fn(
                JEnv,
                JClass,
                *const c_char,
                *const c_char,
            ) -> JMethodId = jni_fn(env, GET_STATIC_METHOD_ID);
            let method = get_static_method_id(
                env,
                class,
                c"fetch".as_ptr(),
                c"(Ljava/lang/String;)[B".as_ptr(),
            );
            let delete_local_ref: unsafe extern "C" fn(JEnv, JObject) =
                jni_fn(env, DELETE_LOCAL_REF);
            delete_local_ref(env, class);
            if global.is_null() || method.is_null() {
                clear_exception(env);
                return None;
            }
            Some((global as usize, method as usize))
        });
    }

    /// Mesmo contrato do caminho curl/wget: só o espelho
    /// oficial, corpo de até 4 MiB, None em qualquer falha.
    /// Roda na thread de download do CoverManager.
    pub fn fetch(url: &str) -> Option<Vec<u8>> {
        if !url.starts_with("https://raw.githubusercontent.com/libretro-thumbnails/") {
            return None;
        }
        // Sem init aqui: FindClass nesta thread usaria o
        // classloader do sistema e envenenaria o OnceLock com
        // None. Quem resolve é o SDL_main; se falhou lá, o
        // fallback HTTPS fica desligado e vale HTTP/cache.
        let (class, method) = (*COVER_HTTPS.get()?)?;
        let env = env()?;
        unsafe { fetch_attached(env, class as JClass, method as JMethodId, url) }
    }

    unsafe fn fetch_attached(
        env: JEnv,
        class: JClass,
        method: JMethodId,
        url: &str,
    ) -> Option<Vec<u8>> {
        let delete_local_ref: unsafe extern "C" fn(JEnv, JObject) =
            jni_fn(env, DELETE_LOCAL_REF);
        let c_url = CString::new(url).ok()?;
        let new_string_utf: unsafe extern "C" fn(JEnv, *const c_char) -> JObject =
            jni_fn(env, NEW_STRING_UTF);
        let j_url = new_string_utf(env, c_url.as_ptr());
        if j_url.is_null() {
            clear_exception(env);
            return None;
        }
        let call_static_object_method: unsafe extern "C" fn(
            JEnv,
            JClass,
            JMethodId,
            JObject,
        ) -> JObject = jni_fn(env, CALL_STATIC_OBJECT_METHOD);
        let array = call_static_object_method(env, class, method, j_url);
        delete_local_ref(env, j_url);
        if array.is_null() {
            clear_exception(env);
            return None;
        }
        let get_array_length: unsafe extern "C" fn(JEnv, JObject) -> c_int =
            jni_fn(env, GET_ARRAY_LENGTH);
        let len = get_array_length(env, array);
        let bytes = if len > 0 && (len as usize) <= super::MAX_BYTES {
            let mut out = vec![0u8; len as usize];
            let get_byte_array_region: unsafe extern "C" fn(
                JEnv,
                JObject,
                c_int,
                c_int,
                *mut u8,
            ) = jni_fn(env, GET_BYTE_ARRAY_REGION);
            get_byte_array_region(env, array, 0, len, out.as_mut_ptr());
            Some(out)
        } else {
            None
        };
        delete_local_ref(env, array);
        clear_exception(env);
        bytes
    }
}

/// Prepara o HTTPS das capas no Android (chamado do SDL_main,
/// onde o classloader é o do app).
#[cfg(target_os = "android")]
pub fn android_init() {
    android_https::init();
}

/// Estado do caminho HTTPS pra diagnóstico (capas.log).
pub fn https_status() -> &'static str {
    #[cfg(target_os = "android")]
    {
        android_https::status()
    }
    #[cfg(not(target_os = "android"))]
    {
        "https via curl/wget"
    }
}

/// Baixa (na thread chamadora) a capa da ROM pro cache.
/// True se gravou. Valida que é imagem decodificável antes de
/// gravar — 404 com corpo HTML não vira "capa". Tenta o servidor
/// HTTP e, se ele não entregar, o espelho HTTPS no GitHub.
fn download_with(
    cache_dir: &Path,
    rom: &Path,
    fetch: &Fetcher,
    https_fetch: &dyn Fn(&str) -> Option<Vec<u8>>,
) -> bool {
    let Some(file_name) = rom.file_name().map(|n| n.to_string_lossy().into_owned())
    else {
        return false;
    };
    let title = clean_title(&file_name);
    if title.is_empty() {
        return false;
    }
    let log = |msg: &str| {
        let _ = std::fs::create_dir_all(cache_dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(cache_dir.join("capas.log"))
        {
            use std::io::Write as _;
            let _ = writeln!(f, "{title}: {msg}");
        }
    };
    log(&format!("tentando ({})", https_status()));
    for (system_dir, sub, repo) in systems_for(rom) {
        for name in candidates(&title) {
            // HTTPS (espelho) primeiro: o host HTTP está morto e
            // cada tentativa nele só atrasa; HTTP vira fallback.
            let bytes = https_fetch(&github_cover_url(repo, &name))
                .filter(|b| super::browser::decode_cover_bytes(b).is_some())
                .or_else(|| {
                    fetch(&cover_url(system_dir, &name))
                        .filter(|b| super::browser::decode_cover_bytes(b).is_some())
                });
            let Some(bytes) = bytes else {
                continue;
            };
            let dir = cache_dir.join(sub);
            if std::fs::create_dir_all(&dir).is_err() {
                return false;
            }
            let dest = dir.join(format!("{}.png", cache_key(&title)));
            if super::storage::write_atomic(&dest, &bytes).is_ok() {
                log(&format!("OK {name} -> {}", dest.display()));
                if let Some(neg) = negative_path(cache_dir, rom) {
                    let _ = std::fs::remove_file(neg);
                }
                return true;
            }
            return false;
        }
    }
    log("sem capa (nenhum candidato baixou)");
    // Sem capa/offline: marcador pra não martelar a rede a cada
    // navegação; tenta de novo em 7 dias.
    if let Some(neg) = negative_path(cache_dir, rom) {
        if let Some(dir) = neg.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&neg, b"");
    }
    false
}

/// Gerenciador não-bloqueante pro navegador: pede, a thread
/// baixa, `poll` avisa o que chegou. Deduplica pedidos e não
/// repete falha na mesma sessão.
pub struct CoverManager {
    cache_dir: PathBuf,
    fetch: Fetcher,
    https: Fetcher,
    tx: Sender<(PathBuf, bool)>,
    rx: Receiver<(PathBuf, bool)>,
    in_flight: HashSet<PathBuf>,
    attempted: HashSet<PathBuf>,
}

impl CoverManager {
    pub fn new(cache_dir: PathBuf) -> Self {
        let mut manager =
            Self::with_fetcher(cache_dir, std::sync::Arc::new(http_fetch));
        manager.https = std::sync::Arc::new(https_fetch);
        manager
    }

    pub fn with_fetcher(cache_dir: PathBuf, fetch: Fetcher) -> Self {
        let (tx, rx) = channel();
        Self {
            cache_dir,
            fetch,
            // Teste injeta só HTTP; HTTPS real só no `new`.
            https: std::sync::Arc::new(|_| None),
            tx,
            rx,
            in_flight: HashSet::new(),
            attempted: HashSet::new(),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Pede a capa da ROM selecionada (no-op se já tem, já
    /// tentou nesta sessão, falhou há pouco ou está baixando).
    pub fn request(&mut self, rom: &Path) {
        if self.attempted.contains(rom)
            || cached_path(&self.cache_dir, rom).is_some()
            || recently_failed(&self.cache_dir, rom)
        {
            return;
        }
        self.attempted.insert(rom.to_path_buf());
        self.in_flight.insert(rom.to_path_buf());
        let (cache_dir, fetch, https, tx, rom) = (
            self.cache_dir.clone(),
            self.fetch.clone(),
            self.https.clone(),
            self.tx.clone(),
            rom.to_path_buf(),
        );
        std::thread::spawn(move || {
            let ok = download_with(&cache_dir, &rom, &fetch, &*https);
            let _ = tx.send((rom, ok));
        });
    }

    /// (ROM, baixou?) das tentativas que terminaram — pra
    /// redesenhar e mostrar diagnóstico na tela.
    pub fn poll(&mut self) -> Vec<(PathBuf, bool)> {
        let mut done = Vec::new();
        while let Ok((rom, ok)) = self.rx.try_recv() {
            self.in_flight.remove(&rom);
            done.push((rom, ok));
        }
        done
    }

    pub fn downloading(&self, rom: &Path) -> bool {
        self.in_flight.contains(rom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("capixaba-capas-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// PNG 1x1 válido (gerado pelo decodificador de skins ao
    /// contrário: monta via PPM? não — usa bytes PNG mínimos
    /// conhecidos do teste de skin se houver; aqui gera com o
    /// codificador de screenshot? Simplifica: usa o PNG 1x1
    /// transparente clássico em base64 decodificado à mão.)
    fn png_1x1() -> Vec<u8> {
        // PNG 1x1 vermelho gerado em teste de referência.
        const B64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==";
        let mut out = Vec::new();
        let mut acc = 0u32;
        let mut bits = 0;
        for ch in B64.bytes() {
            let v = match ch {
                b'A'..=b'Z' => ch - b'A',
                b'a'..=b'z' => ch - b'a' + 26,
                b'0'..=b'9' => ch - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                _ => continue,
            } as u32;
            acc = (acc << 6) | v;
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
            }
        }
        out
    }

    #[test]
    fn titulo_limpo_e_candidatos() {
        assert_eq!(
            clean_title("Avatar - The Last Airbender (BR) (www.romsportugues.com).gba"),
            "Avatar - The Last Airbender"
        );
        assert_eq!(
            clean_title("The Hobbit (USA).gba"),
            "The Hobbit"
        );
        assert_eq!(clean_title("FF6-BR-T1.5.gba"), "FF6");
        // Artigo inicial invertido (No-Intro) vem primeiro.
        let c = candidates("The Hobbit");
        assert_eq!(c[0], "Hobbit, The (USA)");
        assert!(c.contains(&"The Hobbit (USA)".to_owned()));
        let zelda = candidates("The Legend of Zelda - The Minish Cap");
        assert_eq!(zelda[0], "Legend of Zelda, The - The Minish Cap (USA)");
        assert!(cover_url("Nintendo - Game Boy Advance", &c[0])
            .contains("Nintendo%20-%20Game%20Boy%20Advance/Named_Boxarts/Hobbit%2C%20The%20%28USA%29.png"));
        assert!(github_cover_url("Nintendo_-_Game_Boy_Advance", &zelda[0]).starts_with(
            "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy_Advance/master/Named_Boxarts/Legend%20of%20Zelda%2C%20The"
        ));
    }

    #[test]
    fn download_mock_cache_e_negativo() {
        let dir = temp_dir("mock");
        let rom = dir.join("The Hobbit (BR).gba");
        let png = png_1x1();
        assert!(crate::frontend::browser::decode_cover_bytes(&png).is_some());
        let fetch: Fetcher = std::sync::Arc::new(move |url: &str| {
            url.contains("Hobbit%2C%20The%20%28USA%29").then(|| png.clone())
        });
        assert!(download_with(&dir, &rom, &fetch, &|_| None));
        let cached = cached_path(&dir, &rom).expect("capa no cache");
        assert!(cached.ends_with("gba/the-hobbit.png"));
        // Servidor HTTP fora do ar: cai pro espelho HTTPS.
        let rom_gh = dir.join("Metroid Fusion (BR).gba");
        let png_gh = png_1x1();
        let https = move |url: &str| {
            (url.starts_with("https://raw.githubusercontent.com/libretro-thumbnails/")
                && url.contains("Metroid%20Fusion%20%28USA%29"))
            .then(|| png_gh.clone())
        };
        let fetch_down: Fetcher = std::sync::Arc::new(|_| None);
        assert!(download_with(&dir, &rom_gh, &fetch_down, &https));
        assert!(cached_path(&dir, &rom_gh).is_some());
        // Sem capa: marcador negativo e recently_failed.
        let rom2 = dir.join("Jogo Inexistente.gba");
        let fetch404: Fetcher = std::sync::Arc::new(|_| None);
        assert!(!download_with(&dir, &rom2, &fetch404, &|_| None));
        assert!(recently_failed(&dir, &rom2));
        // Corpo inválido não vira capa.
        let rom3 = dir.join("Outro Jogo.gba");
        let fetch_html: Fetcher =
            std::sync::Arc::new(|_| Some(b"<html>404</html>".to_vec()));
        assert!(!download_with(&dir, &rom3, &fetch_html, &|_| None));
        assert!(cached_path(&dir, &rom3).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn https_so_espelho_oficial() {
        // Fora do espelho oficial nem tenta a rede (vale pro
        // curl/wget do PC e pro JNI/HttpsURLConnection Android).
        assert!(https_fetch("https://example.com/capa.png").is_none());
        assert!(https_fetch(
            "http://raw.githubusercontent.com/libretro-thumbnails/x.png"
        )
        .is_none());
        assert!(https_fetch(
            "https://raw.githubusercontent.com.evil.example/libretro-thumbnails/x.png"
        )
        .is_none());
    }

    #[test]
    fn http_parse_length_e_chunked() {
        let raw = b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nabcXYZ";
        assert_eq!(parse_http_response(raw).unwrap(), b"abc");
        let raw = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert_eq!(parse_http_response(raw).unwrap(), b"abcde");
        let raw = b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n";
        assert!(parse_http_response(raw).is_none());
    }

    #[test]
    fn marcador_antigo_envenenado_e_ignorado() {
        // 0.19.7/7a gravaram .sem-capa com download quebrado;
        // ele não pode bloquear a capa por 7 dias.
        let dir = temp_dir("marcador");
        let rom = dir.join("Metroid Fusion.gba");
        let sub = dir.join("gba");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(sub.join("metroid-fusion.sem-capa"), b"").unwrap();
        assert!(!recently_failed(&dir, &rom));
        std::fs::write(sub.join("metroid-fusion.sem-capa2"), b"").unwrap();
        assert!(recently_failed(&dir, &rom));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn manager_nao_bloqueia_e_avisa() {
        let dir = temp_dir("manager");
        let rom = dir.join("The Hobbit.gba");
        let png = png_1x1();
        let fetch: Fetcher = std::sync::Arc::new(move |_| Some(png.clone()));
        let mut manager = CoverManager::with_fetcher(dir.clone(), fetch);
        manager.request(&rom);
        manager.request(&rom); // dedup
        let mut done = Vec::new();
        for _ in 0..100 {
            done = manager.poll();
            if !done.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(done, vec![(rom.clone(), true)]);
        assert!(cached_path(&dir, &rom).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
