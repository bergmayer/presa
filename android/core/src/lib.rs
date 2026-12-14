//! JNI transport for the Android phone and its playback service.
use anyhow::{Context, Result};
use jni::{
    JNIEnv,
    objects::{JIntArray, JObject, JString, JValue},
    sys::{jboolean, jbyteArray, jint},
};
use presa::mobile::{Client, Options};
use std::sync::{Arc, Mutex};

static SESSION: Mutex<Option<Arc<Client>>> = Mutex::new(None);

fn with_client<T>(operation: impl FnOnce(&Client) -> Result<T>) -> Result<T> {
    let client = SESSION
        .lock()
        .map_err(|_| anyhow::anyhow!("Session lock poisoned"))?
        .clone()
        .context("Presa is not running")?;
    operation(&client)
}

fn report<T: Default>(env: &mut JNIEnv, result: Result<T>) -> T {
    result.unwrap_or_else(|error| {
        if !env.exception_check().unwrap_or(true) {
            let _ = env.throw_new("java/lang/IllegalStateException", error.to_string());
        }
        T::default()
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_presa_mobile_Core_start(
    mut env: JNIEnv,
    core: JObject,
    context: JObject,
    silent: jboolean,
) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut session = SESSION
            .lock()
            .map_err(|_| anyhow::anyhow!("Session lock poisoned"))?;
        if session.is_none() {
            let vm = Arc::new(env.get_java_vm()?);
            let application = env.new_global_ref(context)?;
            static APPLICATION: std::sync::OnceLock<jni::objects::GlobalRef> =
                std::sync::OnceLock::new();
            APPLICATION.get_or_init(|| {
                // CPAL queries Android's AudioManager through this process-lifetime reference.
                unsafe {
                    ndk_context::initialize_android_context(
                        vm.get_java_vm_pointer().cast(),
                        application.as_obj().as_raw().cast(),
                    )
                };
                application
            });
            let core = env.new_global_ref(core)?;
            let update_vm = vm.clone();
            let update_core = core.clone();
            *session = Some(Arc::new(Client::start_notifying(
                Options {
                    silent: silent != 0,
                },
                move |active| {
                    let mut env = vm.attach_current_thread()?;
                    let accepted = env
                        .call_method(
                            &core,
                            "audioSession",
                            "(Z)Z",
                            &[JValue::Bool(active.into())],
                        )?
                        .z()?;
                    anyhow::ensure!(accepted, "Android audio focus unavailable");
                    Ok(())
                },
                move || {
                    if let Ok(mut env) = update_vm.attach_current_thread_permanently()
                        && env
                            .call_method(&update_core, "updatesAvailable", "()V", &[])
                            .is_err()
                    {
                        let _ = env.exception_clear();
                    }
                },
            )?));
        }
        Ok(())
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Presa core failed")));
    report(&mut env, result)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_presa_mobile_Core_send(
    mut env: JNIEnv,
    _: JObject,
    command: JString,
) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let command: String = env.get_string(&command)?.into();
        with_client(|client| client.send(&command))
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Presa core failed")));
    report(&mut env, result)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_presa_mobile_Core_drain(mut env: JNIEnv, _: JObject) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_client(|client| {
            let update = client.drain();
            if update.is_null() {
                return Ok(std::ptr::null_mut());
            }
            Ok(env
                .byte_array_from_slice(&serde_json::to_vec(&update)?)?
                .into_raw())
        })
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Presa core failed")));
    report(&mut env, result)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_presa_mobile_Core_asset(
    mut env: JNIEnv,
    _: JObject,
    id: JString,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let id: String = env.get_string(&id)?.into();
        with_client(|client| match client.asset(&id) {
            Some(bytes) => Ok(env.byte_array_from_slice(&bytes)?.into_raw()),
            None => Ok(std::ptr::null_mut()),
        })
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Presa core failed")));
    report(&mut env, result)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_presa_mobile_Core_resync(mut env: JNIEnv, _: JObject) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        with_client(|client| {
            client.resync();
            Ok(())
        })
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Presa core failed")));
    report(&mut env, result)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_presa_mobile_Core_stop(mut env: JNIEnv, _: JObject) {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        SESSION
            .lock()
            .map(|mut session| session.take())
            .map_err(|_| anyhow::anyhow!("Session lock poisoned"))
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Presa core failed")));
    drop(report(&mut env, result));
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_presa_mobile_Core_activityHistory(
    mut env: JNIEnv,
    _: JObject,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        env.byte_array_from_slice(presa::util::activity_history_text().as_bytes())
            .map(|array| array.into_raw())
            .map_err(Into::into)
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Presa core failed")));
    report(&mut env, result)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_org_presa_mobile_Core_characterArt(
    mut env: JNIEnv,
    _: JObject,
    source: JIntArray,
    width: jint,
    height: jint,
    mode: JString,
) -> jbyteArray {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let count = env.get_array_length(&source)?;
        anyhow::ensure!(
            width > 0 && height > 0 && width.checked_mul(height) == Some(count),
            "Invalid character artwork dimensions"
        );
        let mode: String = env.get_string(&mode)?.into();
        let mut pixels = vec![0; count as usize];
        env.get_int_array_region(&source, 0, &mut pixels)?;
        let rgba = pixels
            .into_iter()
            .flat_map(|argb| argb.rotate_left(8).to_be_bytes())
            .collect();
        let Some(cells) =
            presa::mobile::character_art_rgba(width as u32, height as u32, rgba, &mode)
        else {
            return Ok(std::ptr::null_mut());
        };
        Ok(env
            .byte_array_from_slice(&serde_json::to_vec(&cells)?)?
            .into_raw())
    }))
    .unwrap_or_else(|_| Err(anyhow::anyhow!("Presa core failed")));
    report(&mut env, result)
}
