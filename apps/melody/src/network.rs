use jni::objects::{JObject, JValue};

#[derive(Default)]
pub struct Network {
    previous: Option<i64>,
}

impl Network {
    pub fn poll(&mut self) {
        if let Some(next) = active_network() {
            let previous = self.previous.replace(next);
            if previous != Some(next) && (previous.is_some() || next == 0) {
                melody_engine::transport::network_changed(next != 0);
            }
        }
    }
}

fn active_network() -> Option<i64> {
    nsh::with_env(|env| {
        let app = unsafe { JObject::from_raw(ndk_context::android_context().context().cast()) };
        let name = env.new_string("connectivity")?;
        let manager = env
            .call_method(
                &app,
                "getSystemService",
                "(Ljava/lang/String;)Ljava/lang/Object;",
                &[JValue::Object(&name)],
            )?
            .l()?;
        let network = env
            .call_method(&manager, "getActiveNetwork", "()Landroid/net/Network;", &[])?
            .l()?;
        if network.is_null() {
            return Ok(0);
        }
        let handle = env
            .call_method(&network, "getNetworkHandle", "()J", &[])?
            .j()?;
        Ok(handle)
    })
    .ok()
}
