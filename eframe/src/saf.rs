//! SAF (Storage Access Framework) via JNI.
//!
//! O seletor de pasta é o do Android (Arquivos), lançado pela
//! MainActivity Java (subclasse de NativeActivity) com
//! ACTION_OPEN_DOCUMENT_TREE; a permissão fica persistida lá
//! (takePersistableUriPermission) e o resultado volta num arquivo
//! no filesDir que a UI lê ao retomar. Listar/ler/criar/escrever
//! documentos da árvore concedida chama os métodos da Activity
//! via JNI (ContentResolver + DocumentsContract do lado Java) —
//! a classe vem do objeto Activity, sem FindClass de thread
//! nativa (que não enxerga classe do app).
//!
//! Fora do Android tudo vira erro amigável: PC usa pasta comum.

use std::path::PathBuf;

/// Documento da árvore concedida (arquivo ou pasta).
#[derive(Clone, Debug)]
pub struct ItemSaf {
    pub doc_id: String,
    pub nome: String,
    pub mime: String,
    pub tamanho: i64,
    pub parent_doc_id: String,
}

impl ItemSaf {
    pub fn eh_pasta(&self) -> bool {
        self.mime == "vnd.android.document/directory"
    }
}

#[cfg(target_os = "android")]
mod imp {
    use super::ItemSaf;
    use jni::objects::{JByteArray, JObject, JString, JValue};
    use std::sync::Mutex;
    use jni::{jni_sig, jni_str, JavaVM};
    
    /// VM + Activity (global ref não-dona, válida enquanto o
    /// AndroidApp vive; guardamos os ponteiros crus e nunca
    /// deletamos a referência).
    static ESTADO: Mutex<Option<(usize, usize)>> = Mutex::new(None);

    pub fn registrar(vm: *mut std::ffi::c_void, activity: *mut std::ffi::c_void) {
        *ESTADO.lock().unwrap() = Some((vm as usize, activity as usize));
    }

    fn com_env<T>(
        f: impl FnOnce(&mut jni::Env, &JObject) -> Result<T, String>,
    ) -> Result<T, String> {
        let (vm_ptr, act_ptr) = ESTADO
            .lock()
            .unwrap()
            .ok_or("SAF indisponível: Activity não registrada")?;
        // SAFETY: ponteiros vêm do AndroidApp (vm_as_ptr /
        // activity_as_ptr) e valem enquanto o app roda.
        let vm = unsafe { JavaVM::from_raw(vm_ptr as *mut jni::sys::JavaVM) };
        let mut resultado: Result<T, String> = Err("SAF: thread não anexou".into());
        let attach = vm.attach_current_thread(|env| -> jni::errors::Result<()> {
            // SAFETY: global ref não-dona; não deletar.
            let activity = unsafe {
                JObject::from_raw(env, act_ptr as jni::sys::jobject)
            };
            resultado = f(env, &activity);
            std::mem::forget(activity);
            Ok(())
        });
        if let Err(e) = attach {
            return Err(format!("SAF/JNI: {e}"));
        }
        resultado
    }

    fn erro_java(env: &mut jni::Env, activity: &JObject) -> String {
        let campo = env.get_field(
            activity,
            jni_str!("ultimoErro"),
            jni_sig!("Ljava/lang/String;"),
        );
        if let Ok(valor) = campo {
            if let Ok(obj) = valor.l() {
                if !obj.is_null() {
                    let texto = env
                        .cast_local::<JString>(obj)
                        .ok()
                        .and_then(|js| env.get_string(&js).ok().map(|t| -> String { t.into() }));
                    if let Some(s) = texto {
                        if !s.is_empty() {
                            return s;
                        }
                    }
                }
            }
        }
        "erro do Android sem detalhe".into()
    }

    fn chamar_string(
        metodo: &'static jni::strings::JNIStr,
        sig: jni::signature::MethodSignature<'static, 'static>,
        args_texto: &[&str],
    ) -> Result<String, String> {
        com_env(|env, activity| {
            let mut args = Vec::new();
            let mut strings = Vec::new();
            for texto in args_texto {
                let s = env
                    .new_string(texto)
                    .map_err(|e| format!("SAF/JNI: {e}"))?;
                strings.push(s);
            }
            for s in &strings {
                args.push(JValue::Object(s.as_ref()));
            }
            let retorno = env
                .call_method(activity, metodo, &sig, &args)
                .map_err(|e| {
                    let _ = env.exception_clear();
                    format!("SAF/JNI: {e}")
                })?;
            let obj = retorno.l().map_err(|e| format!("SAF/JNI: {e}"))?;
            if obj.is_null() {
                return Err(erro_java(env, activity));
            }
            let js = env
                .cast_local::<JString>(obj)
                .map_err(|e| format!("SAF/JNI: {e}"))?;
            let texto = env
                .get_string(&js)
                .map_err(|e| format!("SAF/JNI: {e}"))?;
            let s: String = texto.into();
            if let Some(erro) = s.strip_prefix("ERRO: ") {
                return Err(erro.to_string());
            }
            Ok(s)
        })
    }

    pub fn abrir_seletor() -> Result<(), String> {
        com_env(|env, activity| {
            env.call_method(
                activity,
                jni_str!("abrirSeletorPasta"),
                jni_sig!("()V"),
                &[],
            )
            .map_err(|e| {
                let _ = env.exception_clear();
                format!("não consegui abrir o seletor de pasta: {e}")
            })?;
            Ok(())
        })
    }

    /// Fecha o app de verdade (MainActivity.fecharApp ->
    /// finish() na UI thread). Só a home chama: jogando, o
    /// voltar abre o diálogo de sair, nunca fecha direto.
    pub fn vibrar(ms: i64) {
        let _ = com_env(|env, activity| {
            env.call_method(activity, jni_str!("vibrar"), jni_sig!("(J)V"),
                &[JValue::Long(ms)]).map_err(|e| { let _ = env.exception_clear(); e.to_string() })?;
            Ok(())
        });
    }
    pub fn fechar_app() -> Result<(), String> {
        com_env(|env, activity| {
            env.call_method(
                activity,
                jni_str!("fecharApp"),
                jni_sig!("()V"),
                &[],
            )
            .map_err(|e| {
                let _ = env.exception_clear();
                format!("não consegui fechar o app: {e}")
            })?;
            Ok(())
        })
    }

    pub fn nome_arvore(tree_uri: &str) -> Result<String, String> {
        chamar_string(
            jni_str!("nomeArvore"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
            &[tree_uri],
        )
    }

    pub fn listar(tree_uri: &str) -> Result<Vec<ItemSaf>, String> {
        let texto = chamar_string(
            jni_str!("listarArvore"),
            jni_sig!("(Ljava/lang/String;)Ljava/lang/String;"),
            &[tree_uri],
        )?;
        let mut itens = Vec::new();
        for linha in texto.lines() {
            let mut campos = linha.split('\t');
            let (Some(doc_id), Some(nome), Some(mime), Some(tamanho), Some(pai)) = (
                campos.next(),
                campos.next(),
                campos.next(),
                campos.next(),
                campos.next(),
            ) else {
                continue;
            };
            itens.push(ItemSaf {
                doc_id: doc_id.to_string(),
                nome: nome.to_string(),
                mime: mime.to_string(),
                tamanho: tamanho.parse().unwrap_or(-1),
                parent_doc_id: pai.to_string(),
            });
        }
        Ok(itens)
    }

    pub fn uri_documento(tree_uri: &str, doc_id: &str) -> Result<String, String> {
        chamar_string(
            jni_str!("uriDocumento"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
            &[tree_uri, doc_id],
        )
    }

    pub fn ler(doc_uri: &str) -> Result<Vec<u8>, String> {
        ler_limitado(doc_uri, 96 * 1024 * 1024)
    }

    pub fn ler_limitado(doc_uri: &str, limite: i32) -> Result<Vec<u8>, String> {
        com_env(|env, activity| {
            let uri = env
                .new_string(doc_uri)
                .map_err(|e| format!("SAF/JNI: {e}"))?;
            let retorno = env
                .call_method(
                    activity,
                    jni_str!("lerDocumento"),
                    jni_sig!("(Ljava/lang/String;I)[B"),
                    &[JValue::Object(uri.as_ref()), JValue::Int(limite)],
                )
                .map_err(|e| {
                    let _ = env.exception_clear();
                    format!("SAF/JNI: {e}")
                })?;
            let obj = retorno.l().map_err(|e| format!("SAF/JNI: {e}"))?;
            if obj.is_null() {
                return Err(erro_java(env, activity));
            }
            let array = env
                .cast_local::<JByteArray>(obj)
                .map_err(|e| format!("SAF/JNI: {e}"))?;
            env.convert_byte_array(&array)
                .map_err(|e| format!("SAF/JNI: {e}"))
        })
    }

    pub fn criar(
        tree_uri: &str,
        parent_doc_id: &str,
        mime: &str,
        nome: &str,
    ) -> Result<String, String> {
        chamar_string(
            jni_str!("criarDocumento"),
            jni_sig!(
                "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"
            ),
            &[tree_uri, parent_doc_id, mime, nome],
        )
    }

    pub fn escrever(doc_uri: &str, dados: &[u8]) -> Result<(), String> {
        com_env(|env, activity| {
            let uri = env
                .new_string(doc_uri)
                .map_err(|e| format!("SAF/JNI: {e}"))?;
            let array = env
                .new_byte_array(dados.len())
                .map_err(|e| format!("SAF/JNI: {e}"))?;
            // SAFETY: região dentro do array recém-criado.
            let bytes_i8: Vec<i8> = dados.iter().map(|b| *b as i8).collect();
            env.set_byte_array_region(&array, 0, &bytes_i8)
                .map_err(|e| format!("SAF/JNI: {e}"))?;
            let retorno = env
                .call_method(
                    activity,
                    jni_str!("escreverDocumento"),
                    jni_sig!("(Ljava/lang/String;[B)Z"),
                    &[
                        JValue::Object(uri.as_ref()),
                        JValue::Object(array.as_ref()),
                    ],
                )
                .map_err(|e| {
                    let _ = env.exception_clear();
                    format!("SAF/JNI: {e}")
                })?;
            if retorno.z().map_err(|e| format!("SAF/JNI: {e}"))? {
                Ok(())
            } else {
                Err(erro_java(env, activity))
            }
        })
    }

    pub fn renomear(doc_uri: &str, novo_nome: &str) -> Result<String, String> {
        chamar_string(
            jni_str!("renomearDocumento"),
            jni_sig!("(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
            &[doc_uri, novo_nome],
        )
    }

    pub fn apagar(doc_uri: &str) -> Result<(), String> {
        com_env(|env, activity| {
            let uri = env
                .new_string(doc_uri)
                .map_err(|e| format!("SAF/JNI: {e}"))?;
            let retorno = env
                .call_method(
                    activity,
                    jni_str!("apagarDocumento"),
                    jni_sig!("(Ljava/lang/String;)Z"),
                    &[JValue::Object(uri.as_ref())],
                )
                .map_err(|e| {
                    let _ = env.exception_clear();
                    format!("SAF/JNI: {e}")
                })?;
            if retorno.z().map_err(|e| format!("SAF/JNI: {e}"))? {
                Ok(())
            } else {
                Err(erro_java(env, activity))
            }
        })
    }
}

#[cfg(not(target_os = "android"))]
mod imp {
    use super::ItemSaf;

    fn indisponivel<T>() -> Result<T, String> {
        Err("seletor de pasta do Android só existe no Android".into())
    }
    pub fn vibrar(_ms: i64) {}
    pub fn fechar_app() -> Result<(), String> {
        Err("fechar o app pela Activity só existe no Android".into())
    }
    pub fn nome_arvore(_tree_uri: &str) -> Result<String, String> {
        indisponivel()
    }
    pub fn listar(_tree_uri: &str) -> Result<Vec<ItemSaf>, String> {
        indisponivel()
    }
    pub fn uri_documento(_tree_uri: &str, _doc_id: &str) -> Result<String, String> {
        indisponivel()
    }
    pub fn ler_limitado(uri: &str, _: i32) -> Result<Vec<u8>, String> {
        ler(uri)
    }
    pub fn ler(_doc_uri: &str) -> Result<Vec<u8>, String> {
        indisponivel()
    }
    pub fn criar(_t: &str, _p: &str, _m: &str, _n: &str) -> Result<String, String> {
        indisponivel()
    }
    pub fn escrever(_doc_uri: &str, _dados: &[u8]) -> Result<(), String> {
        indisponivel()
    }
    pub fn renomear(_doc_uri: &str, _novo_nome: &str) -> Result<String, String> {
        indisponivel()
    }
    pub fn apagar(_doc_uri: &str) -> Result<(), String> {
        indisponivel()
    }
}

#[cfg(target_os = "android")]
pub use imp::{abrir_seletor, registrar};
pub use imp::{apagar, criar, escrever, fechar_app, ler, ler_limitado, listar, uri_documento, vibrar};
#[allow(unused_imports)]
pub use imp::{nome_arvore, renomear};

/// Resultado do seletor gravado pela MainActivity em
/// filesDir/saf-pasta.txt: "URI\nNome" | "CANCELADO" | "ERRO\nmsg".
/// Devolve e apaga o arquivo (consumo único).
#[cfg(target_os = "android")]
pub fn consumir_resultado(cache_dir: &std::path::Path) -> Option<Result<(String, String), String>> {
    let caminho: PathBuf = cache_dir.join("saf-pasta.txt");
    let texto = std::fs::read_to_string(&caminho).ok()?;
    let _ = std::fs::remove_file(&caminho);
    let mut linhas = texto.lines();
    match linhas.next()? {
        "CANCELADO" => None,
        "ERRO" => Some(Err(linhas
            .next()
            .unwrap_or("não consegui abrir o seletor de pasta")
            .to_string())),
        uri => {
            let nome = linhas.next().unwrap_or("Pasta de jogos").to_string();
            Some(Ok((uri.to_string(), nome)))
        }
    }
}

/// Voltar do Android gravado pela MainActivity em
/// filesDir/voltar.txt (onBackPressed / OnBackInvokedCallback,
/// que NÃO fecham a Activity). Devolve true e apaga o arquivo
/// (consumo único, igual consumir_resultado): quem decide o
/// que o voltar faz é a UI, conforme a tela.
pub fn consumir_voltar(cache_dir: &std::path::Path) -> bool {
    let caminho: PathBuf = cache_dir.join("voltar.txt");
    if std::fs::read_to_string(&caminho).is_err() {
        return false;
    }
    let _ = std::fs::remove_file(&caminho);
    true
}
