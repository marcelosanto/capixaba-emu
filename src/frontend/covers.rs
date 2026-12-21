//! Capas por CRC32 e título. Só os nomes candidatos saem do aparelho.
//! Catálogo No-Intro e imagens via HTTPS fora da thread de desenho.
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    mpsc::{channel, Receiver, Sender},
    Arc, Mutex,
};
use std::time::{Duration, Instant};

const INDEX: &str =
    "https://raw.githubusercontent.com/libretro/libretro-database/master/metadat/no-intro/";
const MIRROR: &str = "https://raw.githubusercontent.com/libretro-thumbnails/";
fn limit(url: &str) -> Option<usize> {
    if url.starts_with(INDEX) {
        Some(8 * 1024 * 1024)
    } else if url.starts_with(MIRROR) || url.starts_with("https://thumbnails.libretro.com/") {
        Some(MAX_BYTES)
    } else {
        None
    }
}
const HOST: &str = "thumbnails.libretro.com";
const MAX_BYTES: usize = 4 * 1024 * 1024;
const RETRY_AFTER: Duration = Duration::from_secs(60);

fn unpack_name(file: &str) -> &str {
    if let Some((base, ext)) = file.rsplit_once('.') {
        if (ext.eq_ignore_ascii_case("zip") || ext.eq_ignore_ascii_case("7z"))
            && matches!(
                base.rsplit('.')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str(),
                "gba" | "gbc" | "gb"
            )
        {
            return base;
        }
    }
    file
}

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
    let file = rom.file_name().unwrap_or_default().to_string_lossy();
    match Path::new(unpack_name(&file))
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
    let stem = unpack_name(file_name)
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
        for region in [
            " (USA)",
            "",
            " (Europe)",
            " (World)",
            " (USA, Europe)",
            " (Japan)",
        ] {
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
        "https://{HOST}/{}/Named_Boxarts/{}.png",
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
        let path = cache_dir
            .join(sub)
            .join(format!("{}.png", cache_key(&title)));
        if path.is_file() {
            return Some(path);
        }
    }
    None
}

pub type Fetcher = std::sync::Arc<dyn Fn(&str) -> Option<Vec<u8>> + Send + Sync>;

type Catalog = Vec<(u32, String)>;
#[derive(Default)]
struct Catalogs(Mutex<HashMap<String, (Instant, Arc<Catalog>)>>);

fn parse_index(bytes: &[u8], system: &str) -> Catalog {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| {
            let row = line
                .trim_start()
                .strip_prefix("rom")?
                .trim_start()
                .strip_prefix('(')?
                .trim_start()
                .strip_prefix("name")?
                .trim_start()
                .strip_prefix('"')?;
            let (file, fields) = row.split_once('"')?;
            let (name, ext) = file.rsplit_once('.')?;
            if !ext.eq_ignore_ascii_case(system) || name.is_empty() {
                return None;
            }
            let mut words = fields.split_whitespace();
            words.find(|w| w.eq_ignore_ascii_case("crc"))?;
            let hex = words.next()?.trim_end_matches(')');
            if hex.len() != 8 {
                return None;
            }
            Some((u32::from_str_radix(hex, 16).ok()?, name.to_owned()))
        })
        .collect()
}

impl Catalogs {
    fn get(&self, dir: &str, system: &str, fetch: &Fetcher) -> Arc<Catalog> {
        let mut cache = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((time, entries)) = cache.get(system) {
            if !entries.is_empty() || time.elapsed() < RETRY_AFTER {
                return entries.clone();
            }
        }
        let url = format!("{INDEX}{}.dat", url_encode(dir));
        let entries = Arc::new(
            fetch(&url)
                .map(|b| parse_index(&b, system))
                .unwrap_or_default(),
        );
        cache.insert(system.to_owned(), (Instant::now(), entries.clone()));
        entries
    }
}

fn normalized(name: &str) -> String {
    name.to_lowercase()
        .chars()
        .filter_map(|c| match c {
            'á' | 'à' | 'ã' | 'â' | 'ä' => Some('a'),
            'é' | 'ê' | 'è' | 'ë' => Some('e'),
            'í' | 'ì' | 'î' | 'ï' => Some('i'),
            'ó' | 'õ' | 'ô' | 'ò' | 'ö' => Some('o'),
            'ú' | 'ù' | 'ü' | 'û' => Some('u'),
            'ç' => Some('c'),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}
fn ranked(
    entries: &Catalog,
    crc: Option<u32>,
    title: &str,
    header: &str,
    region: &str,
) -> Vec<String> {
    let keys = [
        normalized(title),
        normalized(&no_intro_title(title).unwrap_or_default()),
        normalized(header),
    ];
    let mut matches = Vec::new();
    for (hash, name) in entries {
        let key = normalized(name.split(" (").next().unwrap_or(name));
        let priority = if Some(*hash) == crc {
            0
        } else if !key.is_empty() && keys[..2].contains(&key) {
            1
        } else if !key.is_empty() && key == keys[2] {
            2
        } else {
            continue;
        };
        matches.push((priority, !name.contains(region), name));
    }
    matches.sort_by_key(|m| (m.0, m.1));
    let mut out = Vec::new();
    for (_, _, name) in matches {
        let safe = name
            .chars()
            .map(|c| if "&*/:`<>?\\|".contains(c) { '_' } else { c })
            .collect();
        if !out.contains(&safe) {
            out.push(safe)
        }
        if out.len() == 8 {
            break;
        }
    }
    out
}

pub fn https_fetch(url: &str) -> Option<Vec<u8>> {
    #[cfg(all(target_os = "android", feature = "frontend"))]
    {
        android_https::fetch(url)
    }
    #[cfg(all(target_os = "android", not(feature = "frontend")))]
    {
        // Sem SDL/Java (ex.: eframe): quem chama injeta o
        // próprio fetcher via CoverManager::with_fetcher.
        let _ = url;
        None
    }
    #[cfg(not(target_os = "android"))]
    {
        https_fetch_external(url)
    }
}

#[cfg(not(target_os = "android"))]
fn https_fetch_external(url: &str) -> Option<Vec<u8>> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let max = limit(url)?;
    let mut curl = Command::new("curl");
    curl.args([
        "-q",
        "-fsS",
        "--max-time",
        "6",
        "--max-filesize",
        &max.to_string(),
        "-A",
        "CapixabaEmu",
        url,
    ]);
    let mut child = match curl.stdout(Stdio::piped()).stderr(Stdio::null()).spawn() {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Command::new("wget")
            .args(["-qO-", "-T", "6", "-t", "1", "--max-redirect=0", url])
            .stdout(Stdio::piped())
            .spawn()
            .ok()?,
        Err(_) => return None,
    };
    let mut data = Vec::new();
    let read = child
        .stdout
        .take()?
        .take(max as u64 + 1)
        .read_to_end(&mut data);
    if read.is_err() || data.len() > max {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    (read.is_ok() && status.success() && !data.is_empty() && data.len() <= max).then_some(data)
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
#[cfg(all(target_os = "android", feature = "frontend"))]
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
    /// HTTPS — o cache segue valendo.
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
        let class = find_class(env, c"com/capixabaapps/capixabaemu/CoverHttps".as_ptr());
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
            JEnv,
            JClass,
            *const c_char,
            *const c_char,
        ) -> JMethodId = jni_fn(env, GET_METHOD_ID);
        let call_object_method: unsafe extern "C" fn(JEnv, JObject, JMethodId) -> JObject =
            jni_fn(env, CALL_OBJECT_METHOD);
        let call_object_method_arg: unsafe extern "C" fn(
            JEnv,
            JObject,
            JMethodId,
            JObject,
        ) -> JObject = jni_fn(env, CALL_OBJECT_METHOD);
        let delete_local_ref: unsafe extern "C" fn(JEnv, JObject) = jni_fn(env, DELETE_LOCAL_REF);
        let act_class = get_object_class(env, activity);
        let get_loader = get_method_id(
            env,
            act_class,
            c"getClassLoader".as_ptr(),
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
            env,
            loader_class,
            c"loadClass".as_ptr(),
            c"(Ljava/lang/String;)Ljava/lang/Class;".as_ptr(),
        );
        if load_class.is_null() {
            clear_exception(env);
            return std::ptr::null_mut();
        }
        let new_string_utf: unsafe extern "C" fn(JEnv, *const c_char) -> JObject =
            jni_fn(env, NEW_STRING_UTF);
        let name = new_string_utf(env, c"com.capixabaapps.capixabaemu.CoverHttps".as_ptr());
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
    /// oficial e catálogo, corpo com limite por URL, None em qualquer falha.
    /// Roda na thread de download do CoverManager.
    pub fn fetch(url: &str) -> Option<Vec<u8>> {
        if super::limit(url).is_none() {
            return None;
        }
        // Sem init aqui: FindClass nesta thread usaria o
        // classloader do sistema e envenenaria o OnceLock com
        // None. Quem resolve é o SDL_main; se falhou lá, o
        // fallback HTTPS fica desligado e vale o cache.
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
        let delete_local_ref: unsafe extern "C" fn(JEnv, JObject) = jni_fn(env, DELETE_LOCAL_REF);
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
        let bytes = if len > 0 && (len as usize) <= super::limit(url)? {
            let mut out = vec![0u8; len as usize];
            let get_byte_array_region: unsafe extern "C" fn(JEnv, JObject, c_int, c_int, *mut u8) =
                jni_fn(env, GET_BYTE_ARRAY_REGION);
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
#[cfg(all(target_os = "android", feature = "frontend"))]
pub fn android_init() {
    android_https::init();
}

/// Estado do caminho HTTPS pra diagnóstico (capas.log).
pub fn https_status() -> &'static str {
    #[cfg(all(target_os = "android", feature = "frontend"))]
    {
        android_https::status()
    }
    #[cfg(all(target_os = "android", not(feature = "frontend")))]
    {
        "fetcher externo"
    }
    #[cfg(not(target_os = "android"))]
    {
        "https via curl/wget"
    }
}


/// Validação mínima da capa baixada (PNG/JPEG/BMP/PPM) sem
/// depender do decodificador do frontend SDL.
fn parece_imagem(b: &[u8]) -> bool {
    b.len() <= 16 * 1024 * 1024
        && (b.starts_with(&[0x89, b'P', b'N', b'G'])
            || b.starts_with(&[0xFF, 0xD8])
            || b.starts_with(b"BM")
            || b.starts_with(b"P6"))
}

/// Grava a capa via temporário + rename, sem nunca apagar uma
/// capa já existente no destino.
fn write_cover_atomic(dest: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    if dest.exists() {
        return Ok(());
    }
    let mut name = dest.as_os_str().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = PathBuf::from(name);
    let result = (|| {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        if dest.exists() {
            let _ = std::fs::remove_file(&tmp);
            return Ok(());
        }
        std::fs::rename(&tmp, dest)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

fn download_with(cache_dir: &Path, rom: &Path, fetch: &Fetcher, catalogs: &Catalogs) -> bool {
    let Some(file_name) = rom.file_name().map(|n| n.to_string_lossy().into_owned()) else {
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
    let started = Instant::now();
    let identity = std::fs::metadata(rom)
        .ok()
        .filter(|m| m.is_file() && m.len() <= 64 * 1024 * 1024)
        .and_then(|_| crate::archive::load(rom).ok())
        .map(|loaded| {
            let data = &loaded.bytes;
            let kind = crate::detect(data);
            let header = kind.map(|k| crate::title_of(data, k)).unwrap_or_default();
            let region = match (kind, data.get(0xaf)) {
                (Some(crate::Kind::Gba), Some(b'P')) => "(Europe)",
                (Some(crate::Kind::Gba), Some(b'J')) => "(Japan)",
                _ => "(USA)",
            };
            let system = match kind {
                Some(crate::Kind::Gba) => "gba",
                Some(crate::Kind::Gbc) => "gbc",
                Some(crate::Kind::Gb) => "gb",
                None => "",
            };
            (Some(crate::archive::crc32(data)), header, region, system)
        })
        .unwrap_or((None, String::new(), "(USA)", ""));
    let (crc, header, region, system) = identity;
    let systems = systems_for(rom);
    for &(system_dir, sub, repo) in systems {
        if systems.len() > 1 && !system.is_empty() && sub != system {
            continue;
        }
        let entries = catalogs.get(system_dir, sub, fetch);
        let mut names = ranked(&entries, crc, &title, &header, region);
        log(&format!(
            "{sub}: catálogo {} jogos, {} candidatos",
            entries.len(),
            names.len()
        ));
        if names.is_empty() {
            names = candidates(&title)
        }
        for name in names {
            if started.elapsed() >= Duration::from_secs(24) {
                log("tempo limite da busca atingido");
                return false;
            }
            let bytes = [github_cover_url(repo, &name), cover_url(system_dir, &name)]
                .iter()
                .find_map(|base| {
                    fetch(base).filter(|b| parece_imagem(b))
                });
            let Some(bytes) = bytes else {
                continue;
            };
            let dir = cache_dir.join(sub);
            if std::fs::create_dir_all(&dir).is_err() {
                return false;
            }
            let dest = dir.join(format!("{}.png", cache_key(&title)));
            if write_cover_atomic(&dest, &bytes).is_ok() {
                log(&format!("OK {name} -> {}", dest.display()));
                return true;
            }
            return false;
        }
    }
    log("sem capa (nenhum candidato baixou)");
    false
}

/// Gerenciador não-bloqueante pro navegador: pede, a thread
/// baixa, `poll` avisa o que chegou. Deduplica pedidos e não
/// repete falha por um minuto.
pub struct CoverManager {
    cache_dir: PathBuf,
    fetch: Fetcher,
    catalogs: Arc<Catalogs>,
    tx: Sender<(PathBuf, bool)>,
    rx: Receiver<(PathBuf, bool)>,
    in_flight: HashSet<PathBuf>,
    attempted: HashMap<PathBuf, Instant>,
}

impl CoverManager {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self::with_fetcher(cache_dir, Arc::new(https_fetch))
    }

    pub fn with_fetcher(cache_dir: PathBuf, fetch: Fetcher) -> Self {
        let (tx, rx) = channel();
        Self {
            cache_dir,
            fetch,
            catalogs: Arc::default(),
            tx,
            rx,
            in_flight: HashSet::new(),
            attempted: HashMap::new(),
        }
    }

    pub fn cache_dir(&self) -> &Path {
        &self.cache_dir
    }

    /// Pede a capa da ROM selecionada (no-op se já tem, falhou há pouco ou está baixando).
    pub fn request(&mut self, rom: &Path) {
        if self.in_flight.len() >= 2
            || self.in_flight.contains(rom)
            || self
                .attempted
                .get(rom)
                .is_some_and(|t| t.elapsed() < RETRY_AFTER)
            || cached_path(&self.cache_dir, rom).is_some()
        {
            return;
        }
        self.in_flight.insert(rom.to_path_buf());
        let (cache_dir, fetch, catalogs, tx, rom) = (
            self.cache_dir.clone(),
            self.fetch.clone(),
            self.catalogs.clone(),
            self.tx.clone(),
            rom.to_path_buf(),
        );
        std::thread::spawn(move || {
            let ok = download_with(&cache_dir, &rom, &fetch, &catalogs);
            let _ = tx.send((rom, ok));
        });
    }

    /// (ROM, baixou?) das tentativas que terminaram — pra
    /// redesenhar e mostrar diagnóstico na tela.
    pub fn poll(&mut self) -> Vec<(PathBuf, bool)> {
        let mut done = Vec::new();
        while let Ok((rom, ok)) = self.rx.try_recv() {
            self.in_flight.remove(&rom);
            if !ok {
                self.attempted.insert(rom.clone(), Instant::now());
            }
            done.push((rom, ok));
        }
        done
    }

    pub fn downloading(&self, rom: &Path) -> bool {
        self.in_flight.contains(rom)
    }

    /// Buscador manual por nome compartilhando fetcher,
    /// catálogos e cache deste gerenciador.
    pub fn searcher(&self) -> CoverSearcher {
        CoverSearcher {
            cache_dir: self.cache_dir.clone(),
            fetch: self.fetch.clone(),
            catalogs: self.catalogs.clone(),
        }
    }
}

/// Candidato de capa pra busca manual por nome (fluxo GBA
/// Forge: automático não achou, a pessoa digita e escolhe).
#[derive(Clone, Debug)]
pub struct CoverCandidate {
    pub name: String,
    pub system_dir: String,
    pub sub: String,
    pub repo: String,
}

/// Buscador clonável (thread própria na UI): compartilha
/// fetcher, catálogos e cache com o CoverManager.
#[derive(Clone)]
pub struct CoverSearcher {
    cache_dir: PathBuf,
    fetch: Fetcher,
    catalogs: Arc<Catalogs>,
}

impl CoverSearcher {
    /// Busca no catálogo No-Intro do sistema da ROM nomes que
    /// contêm todas as palavras da consulta (sem acento/caixa).
    /// Bloqueante (baixa o índice na primeira vez): chamar fora
    /// da thread de desenho.
    pub fn search(&self, rom: &Path, query: &str) -> Vec<CoverCandidate> {
        let palavras: Vec<String> = query
            .split_whitespace()
            .map(normalized)
            .filter(|w| !w.is_empty())
            .collect();
        if palavras.is_empty() {
            return Vec::new();
        }
        let consulta = normalized(query);
        let mut achados: Vec<(u8, usize, CoverCandidate)> = Vec::new();
        for &(system_dir, sub, repo) in systems_for(rom) {
            let entries = self.catalogs.get(system_dir, sub, &self.fetch);
            let mut vistos: HashSet<String> = HashSet::new();
            for (_, name) in entries.iter() {
                let base = name.split(" (").next().unwrap_or(name);
                let chave = normalized(base);
                if !palavras.iter().all(|w| chave.contains(w.as_str())) {
                    continue;
                }
                let safe: String = name
                    .chars()
                    .map(|c| if "&*/:`<>?\\|".contains(c) { '_' } else { c })
                    .collect();
                if !vistos.insert(safe.clone()) {
                    continue;
                }
                let prioridade = if chave == consulta {
                    0
                } else if chave.starts_with(&consulta) {
                    1
                } else {
                    2
                };
                achados.push((prioridade, name.len(), CoverCandidate {
                    name: safe,
                    system_dir: system_dir.to_string(),
                    sub: sub.to_string(),
                    repo: repo.to_string(),
                }));
            }
        }
        achados.sort_by_key(|a| (a.0, a.1));
        achados.truncate(24);
        achados.into_iter().map(|a| a.2).collect()
    }

    /// Baixa a imagem do candidato (espelho GitHub, depois
    /// libretro). Bloqueante: fora da thread de desenho.
    pub fn fetch_candidate(&self, cand: &CoverCandidate) -> Option<Vec<u8>> {
        [github_cover_url(&cand.repo, &cand.name), cover_url(&cand.system_dir, &cand.name)]
            .iter()
            .find_map(|url| (self.fetch)(url).filter(|b| parece_imagem(b)))
    }

    /// Salva a capa escolhida no cache associada à ROM.
    /// Nunca apaga nem sobrescreve capa já existente no
    /// destino: se já houver uma, ela fica.
    pub fn save_chosen(&self, rom: &Path, cand: &CoverCandidate, bytes: &[u8]) -> bool {
        if !parece_imagem(bytes) {
            return false;
        }
        let Some(file_name) = rom.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            return false;
        };
        let title = clean_title(&file_name);
        if title.is_empty() {
            return false;
        }
        let dir = self.cache_dir.join(&cand.sub);
        if std::fs::create_dir_all(&dir).is_err() {
            return false;
        }
        let dest = dir.join(format!("{}.png", cache_key(&title)));
        write_cover_atomic(&dest, bytes).is_ok() && dest.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("capixaba-capas-{tag}-{}", std::process::id()));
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
        assert_eq!(clean_title("The Hobbit (USA).gba"), "The Hobbit");
        assert_eq!(clean_title("FF6-BR-T1.5.gba"), "FF6");
        // Artigo inicial invertido (No-Intro) vem primeiro.
        let c = candidates("The Hobbit");
        assert_eq!(c[0], "Hobbit, The (USA)");
        assert!(c.contains(&"The Hobbit (USA)".to_owned()));
        let zelda = candidates("The Legend of Zelda - The Minish Cap");
        assert_eq!(zelda[0], "Legend of Zelda, The - The Minish Cap (USA)");
        assert!(cover_url("Nintendo - Game Boy Advance", &c[0]).contains(
            "Nintendo%20-%20Game%20Boy%20Advance/Named_Boxarts/Hobbit%2C%20The%20%28USA%29.png"
        ));
        assert!(github_cover_url("Nintendo_-_Game_Boy_Advance", &zelda[0]).starts_with(
            "https://raw.githubusercontent.com/libretro-thumbnails/Nintendo_-_Game_Boy_Advance/master/Named_Boxarts/Legend%20of%20Zelda%2C%20The"
        ));
    }

    #[test]
    fn download_mock_cache_sem_bloqueio() {
        let dir = temp_dir("mock");
        let rom = dir.join("The Hobbit (BR).gba");
        let png = png_1x1();
        assert!(parece_imagem(&png));
        let fetch: Fetcher = std::sync::Arc::new(move |url: &str| {
            url.contains("Hobbit%2C%20The%20%28USA%29")
                .then(|| png.clone())
        });
        assert!(download_with(&dir, &rom, &fetch, &Catalogs::default()));
        let cached = cached_path(&dir, &rom).expect("capa no cache");
        assert!(cached.ends_with("gba/the-hobbit.png"));
        let rom2 = dir.join("Jogo Inexistente.gba");
        let fetch404: Fetcher = Arc::new(|_| None);
        assert!(!download_with(&dir, &rom2, &fetch404, &Catalogs::default()));
        assert!(!dir.join("gba/jogo-inexistente.sem-capa2").exists());
        // Corpo inválido não vira capa.
        let rom3 = dir.join("Outro Jogo.gba");
        let fetch_html: Fetcher = std::sync::Arc::new(|_| Some(b"<html>404</html>".to_vec()));
        assert!(!download_with(
            &dir,
            &rom3,
            &fetch_html,
            &Catalogs::default()
        ));
        assert!(cached_path(&dir, &rom3).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn https_rejeita_origens_externas() {
        // Fora do espelho oficial nem tenta a rede (vale pro
        // curl/wget do PC e pro JNI/HttpsURLConnection Android).
        assert!(https_fetch("https://example.com/capa.png").is_none());
        assert!(
            https_fetch("http://raw.githubusercontent.com/libretro-thumbnails/x.png").is_none()
        );
        assert!(https_fetch(
            "https://raw.githubusercontent.com.evil.example/libretro-thumbnails/x.png"
        )
        .is_none());
    }

    #[test]
    fn catalogo_prioriza_crc_e_regiao() {
        let dat = br#" rom ( name "Pokemon (Europe) (Rev 1).gba" size 32 crc AABBCCDD )
 rom ( name "Pokemon (USA).gba" crc 11111111 )
 rom ( name "Outro.gbc" crc 12345678 )"#;
        let entries = parse_index(dat, "gba");
        assert_eq!(entries.len(), 2);
        assert_eq!(
            ranked(&entries, Some(0xaabbccdd), "Renomeado", "", "(USA)"),
            ["Pokemon (Europe) (Rev 1)"]
        );
        assert_eq!(
            ranked(&entries, None, "Pokémon", "", "(USA)")[0],
            "Pokemon (USA)"
        );
        assert_eq!(clean_title("Jogo (BR).gba.7z"), "Jogo");
        assert_eq!(systems_for(Path::new("Jogo.GBC.zip"))[0].1, "gbc");
    }
    #[test]
    fn crc_real_e_espelho_com_marcador_antigo() {
        let dir = temp_dir("crc");
        let rom = dir.join("Teste.gba");
        std::fs::write(&rom, b"123456789").unwrap();
        std::fs::create_dir_all(dir.join("gba")).unwrap();
        std::fs::write(dir.join("gba/teste.sem-capa2"), b"").unwrap();
        let fetch: Fetcher = Arc::new(|url| {
            if url.starts_with(INDEX) {
                return Some(br#"rom ( name "Jogo (USA) (Rev 2).gba" crc CBF43926 )"#.to_vec());
            }
            if url.starts_with(MIRROR) {
                return None;
            }
            (url == cover_url("Nintendo - Game Boy Advance", "Jogo (USA) (Rev 2)")).then(png_1x1)
        });
        let mut manager = CoverManager::with_fetcher(dir.clone(), fetch);
        manager.request(&rom);
        for _ in 0..100 {
            if !manager.poll().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(cached_path(&dir, &rom).is_some());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn catalogo_compartilhado_e_retentativa() {
        let catalogs = Catalogs::default();
        let fetch: Fetcher = Arc::new(|_| None);
        let dir = "Nintendo - Game Boy";
        assert!(catalogs.get(dir, "gb", &fetch).is_empty());
        catalogs.0.lock().unwrap().get_mut("gb").unwrap().0 -= RETRY_AFTER;
        let online: Fetcher =
            Arc::new(|_| Some(br#"rom ( name "Teste (Japan).gb" crc 12345678 )"#.to_vec()));
        assert_eq!(catalogs.get(dir, "gb", &online).len(), 1);
        assert_eq!(catalogs.get(dir, "gb", &fetch).len(), 1);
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

    #[test]
    fn busca_manual_por_nome_e_escolha() {
        let dir = temp_dir("busca-manual");
        let rom = dir.join("jogo-desconhecido.gba");
        let dat = concat!(
            "rom ( name \"Legend of Zelda, The - The Minish Cap (USA).gba\" crc 12345678 )\n",
            "rom ( name \"Legend of Zelda, The - A Link to the Past (USA).gba\" crc 23456789 )\n",
            "rom ( name \"Metroid Fusion (USA).gba\" crc 3456789A )\n",
        );
        let png = png_1x1();
        let fetch: Fetcher = std::sync::Arc::new(move |url: &str| {
            if url.ends_with(".dat") {
                Some(dat.as_bytes().to_vec())
            } else {
                Some(png.clone())
            }
        });
        let manager = CoverManager::with_fetcher(dir.clone(), fetch);
        let searcher = manager.searcher();
        let achados = searcher.search(&rom, "zelda minish");
        assert_eq!(achados.len(), 1);
        assert!(achados[0].name.contains("Minish Cap"));
        let bytes = searcher.fetch_candidate(&achados[0]).unwrap();
        assert!(searcher.save_chosen(&rom, &achados[0], &bytes));
        let dest = cached_path(&dir, &rom).expect("capa escolhida no cache");
        // Escolher de novo nunca sobrescreve a existente.
        assert!(searcher.save_chosen(&rom, &achados[0], &bytes));
        assert_eq!(std::fs::read(&dest).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
