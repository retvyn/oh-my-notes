pub(crate) mod board_db;
pub(crate) mod bridge;
pub(crate) mod rich;
pub(crate) mod schema;
pub(crate) mod sync_settings;

use std::panic::{AssertUnwindSafe, catch_unwind};

use jni::EnvUnowned;
use jni::objects::{JClass, JString};
use jni::sys::jboolean;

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
