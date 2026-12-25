pub mod board_db;
pub mod bridge;
pub mod rich;
pub mod schema;
pub mod sync_settings;

use std::panic::{AssertUnwindSafe, catch_unwind};

use jni::EnvUnowned;
use jni::objects::{JClass, JString};
use jni::sys::{jboolean, jint};

fn panic_payload(payload: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "unexpected Rust panic".to_string()
    }
}

fn jstr_required(env: &jni::Env<'_>, s: &JString<'_>) -> jni::errors::Result<String> {
    if s.is_null() {
        return Ok(String::new());
    }
    s.try_to_string(env)
}

fn jstr_opt(env: &jni::Env<'_>, s: &JString<'_>) -> jni::errors::Result<Option<String>> {
    if s.is_null() {
        return Ok(None);
    }
    Ok(Some(s.try_to_string(env)?))
}

fn run_jni<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    f: impl FnOnce(&jni::Env<'_>) -> jni::errors::Result<String>,
) -> JString<'caller> {
    unowned_env
        .with_env(|env| -> jni::errors::Result<JString<'caller>> {
            let json = match catch_unwind(AssertUnwindSafe(|| f(env))) {
                Ok(Ok(s)) => s,
                Ok(Err(e)) => bridge::error_json("invalid_arg", &e.to_string()),
                Err(p) => bridge::error_json("panic", &panic_payload(p)),
            };
            JString::from_str(env, json)
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_call<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    method: JString<'caller>,
    args_json: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let m = jstr_required(env, &method)?;
        let args = jstr_required(env, &args_json)?;
        Ok(bridge::call(&m, &args))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_initLibrary<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    library_dir: JString<'caller>,
    app_data_dir: JString<'caller>,
    device_name: JString<'caller>,
    seed_if_empty: jboolean,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let lib = jstr_required(env, &library_dir)?;
        let app = jstr_required(env, &app_data_dir)?;
        let dev = jstr_required(env, &device_name)?;
        Ok(bridge::init_library(&lib, &app, &dev, seed_if_empty))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_listEntries<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    folder_id: JString<'caller>,
    query: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let fid = jstr_opt(env, &folder_id)?;
        let q = jstr_opt(env, &query)?;
        Ok(bridge::list_entries(fid.as_deref(), q.as_deref()))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_listTrash<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |_env| Ok(bridge::list_trash()))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_loadDocument<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let doc_id = jstr_required(env, &id)?;
        Ok(bridge::load_document(&doc_id))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_saveDocument<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
    title: JString<'caller>,
    markdown_body: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let doc_id = jstr_required(env, &id)?;
        let t = jstr_required(env, &title)?;
        let body = jstr_required(env, &markdown_body)?;
        Ok(bridge::save_document(&doc_id, &t, &body))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_toggleTodo<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
    block_index: jint,
    done: jboolean,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let doc_id = jstr_required(env, &id)?;
        Ok(bridge::toggle_todo(&doc_id, block_index, done))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_createDocument<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    title: JString<'caller>,
    parent_id: JString<'caller>,
    markdown: jboolean,
    initial_markdown: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let t = jstr_required(env, &title)?;
        let pid = jstr_opt(env, &parent_id)?;
        let init_md = jstr_opt(env, &initial_markdown)?;
        Ok(bridge::create_document(
            &t,
            pid.as_deref(),
            markdown,
            init_md.as_deref(),
        ))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_createFolder<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    title: JString<'caller>,
    parent_id: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let t = jstr_required(env, &title)?;
        let pid = jstr_opt(env, &parent_id)?;
        Ok(bridge::create_folder(&t, pid.as_deref()))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_renameEntry<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
    new_title: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let entry_id = jstr_required(env, &id)?;
        let t = jstr_required(env, &new_title)?;
        Ok(bridge::rename_entry(&entry_id, &t))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_setPinned<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
    pinned: jboolean,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let entry_id = jstr_required(env, &id)?;
        Ok(bridge::set_pinned(&entry_id, pinned))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_duplicateEntry<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
    new_title: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let entry_id = jstr_required(env, &id)?;
        let t = jstr_opt(env, &new_title)?;
        Ok(bridge::duplicate_entry(&entry_id, t.as_deref()))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_duplicateAsMarkdown<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
    new_title: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let entry_id = jstr_required(env, &id)?;
        let t = jstr_opt(env, &new_title)?;
        Ok(bridge::duplicate_as_markdown(&entry_id, t.as_deref()))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_trashEntry<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let entry_id = jstr_required(env, &id)?;
        Ok(bridge::trash_entry(&entry_id))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_restoreTrash<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let entry_id = jstr_required(env, &id)?;
        Ok(bridge::restore_trash(&entry_id))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_purgeTrash<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let entry_id = jstr_required(env, &id)?;
        Ok(bridge::purge_trash(&entry_id))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_searchDocuments<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    query: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let q = jstr_required(env, &query)?;
        Ok(bridge::search_documents(&q))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_getDocumentStats<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    id: JString<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |env| {
        let doc_id = jstr_required(env, &id)?;
        Ok(bridge::get_document_stats(&doc_id))
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_importGuides<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    chinese: jboolean,
) -> JString<'caller> {
    run_jni(unowned_env, |_env| Ok(bridge::import_guides(chinese)))
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_com_ohmynotes_android_core_NativeCore_getLibraryInfo<'caller>(
    unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
) -> JString<'caller> {
    run_jni(unowned_env, |_env| Ok(bridge::get_library_info()))
}
