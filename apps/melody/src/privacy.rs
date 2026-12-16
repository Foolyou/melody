#[cfg(windows)]
pub fn screen_locked() -> bool {
    use windows_sys::Win32::System::RemoteDesktop::*;
    let mut data = std::ptr::null_mut();
    let mut size = 0;
    unsafe {
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut data,
            &mut size,
        ) == 0
            || data.is_null()
        {
            return true;
        }
        let active = if size as usize >= std::mem::size_of::<WTSINFOEXW>() {
            let info = &*data.cast::<WTSINFOEXW>();
            info.Level == 1
                && info.Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32
        } else {
            false
        };
        WTSFreeMemory(data.cast());
        !active
    }
}
#[cfg(target_os = "android")]
pub fn screen_locked() -> bool {
    use jni::objects::{JObject, JValue};
    nsh::with_env(|env| {
        let app = unsafe { JObject::from_raw(ndk_context::android_context().context().cast()) };
        let key = env.new_string("keyguard")?;
        let manager = env
            .call_method(
                &app,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&key)],
            )?
            .l()?;
        let locked = env
            .call_method(manager, "isKeyguardLocked", "()Z", &[])?
            .z()?;
        let key = env.new_string("power")?;
        let power = env
            .call_method(
                &app,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&key)],
            )?
            .l()?;
        let interactive = env.call_method(power, "isInteractive", "()Z", &[])?.z()?;
        Ok(locked || !interactive)
    })
    .unwrap_or(true)
}
#[cfg(target_os = "android")]
pub fn secure_task() {
    use jni::objects::JValue;
    drop(nsh_core::element::run_on_main_thread(|| {
        nsh::with_env(|env| {
            if let Some(activity) = nsh::presenting_activity(env)? {
                let window = env
                    .call_method(&activity, "getWindow", "()Landroid/view/Window;", &[])?
                    .l()?;
                env.call_method(window, "addFlags", "(I)V", &[JValue::Int(0x2000)])?;
                let version = env
                    .get_static_field("android/os/Build$VERSION", "SDK_INT", "I")?
                    .i()?;
                if version >= 33 {
                    env.call_method(
                        &activity,
                        "setRecentsScreenshotEnabled",
                        "(Z)V",
                        &[JValue::Bool(0)],
                    )?;
                }
            }
            Ok(())
        })
        .is_ok()
    }));
}

#[cfg(target_os = "ios")]
pub use super::ios::screen_locked;
#[cfg(not(any(windows, target_os = "android", target_os = "ios")))]
pub fn screen_locked() -> bool {
    true
}
