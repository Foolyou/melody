use anyhow::{Result, ensure};
use jni::{
    JNIEnv, JavaVM,
    objects::{JByteArray, JObject, JValue},
};
use zeroize::Zeroizing;

const STORE: &str = "AndroidKeyStore";
const ALIAS: &str = "dev.melody.device.v1";
const MAGIC: &[u8; 4] = b"MK01";

fn key<'a>(env: &mut JNIEnv<'a>, create: bool) -> Result<JObject<'a>> {
    let provider = env.new_string(STORE)?;
    let alias = env.new_string(ALIAS)?;
    let keystore = env
        .call_static_method(
            "java/security/KeyStore",
            "getInstance",
            "(Ljava/lang/String;)Ljava/security/KeyStore;",
            &[JValue::Object(&provider)],
        )?
        .l()?;
    let null = JObject::null();
    env.call_method(
        &keystore,
        "load",
        "(Ljava/security/KeyStore$LoadStoreParameter;)V",
        &[JValue::Object(&null)],
    )?;
    let exists = env
        .call_method(
            &keystore,
            "containsAlias",
            "(Ljava/lang/String;)Z",
            &[JValue::Object(&alias)],
        )?
        .z()?;
    if exists {
        let k = env
            .call_method(
                keystore,
                "getKey",
                "(Ljava/lang/String;[C)Ljava/security/Key;",
                &[JValue::Object(&alias), JValue::Object(&null)],
            )?
            .l()?;
        ensure!(!k.is_null(), "device key unavailable");
        return Ok(k);
    }
    ensure!(create, "device key unavailable");
    let aes = env.new_string("AES")?;
    let generator = env
        .call_static_method(
            "javax/crypto/KeyGenerator",
            "getInstance",
            "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;",
            &[JValue::Object(&aes), JValue::Object(&provider)],
        )?
        .l()?;
    let builder = env.new_object(
        "android/security/keystore/KeyGenParameterSpec$Builder",
        "(Ljava/lang/String;I)V",
        &[JValue::Object(&alias), JValue::Int(3)],
    )?;
    for (name, value) in [
        ("setBlockModes", "GCM"),
        ("setEncryptionPaddings", "NoPadding"),
    ] {
        let item = env.new_string(value)?;
        let values = env.new_object_array(1, "java/lang/String", &item)?;
        env.call_method(
            &builder,
            name,
            "([Ljava/lang/String;)Landroid/security/keystore/KeyGenParameterSpec$Builder;",
            &[JValue::Object(&values)],
        )?;
    }
    env.call_method(
        &builder,
        "setKeySize",
        "(I)Landroid/security/keystore/KeyGenParameterSpec$Builder;",
        &[JValue::Int(256)],
    )?;
    let spec = env
        .call_method(
            &builder,
            "build",
            "()Landroid/security/keystore/KeyGenParameterSpec;",
            &[],
        )?
        .l()?;
    env.call_method(
        &generator,
        "init",
        "(Ljava/security/spec/AlgorithmParameterSpec;)V",
        &[JValue::Object(&spec)],
    )?;
    Ok(env
        .call_method(generator, "generateKey", "()Ljavax/crypto/SecretKey;", &[])?
        .l()?)
}
fn transform(env: &mut JNIEnv<'_>, bytes: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    ensure!(
        if protect {
            bytes.len() == 32
        } else {
            bytes.len() == 64 && bytes.starts_with(MAGIC)
        },
        "invalid device material"
    );
    let device = key(env, protect)?;
    let algorithm = env.new_string("AES/GCM/NoPadding")?;
    let cipher = env
        .call_static_method(
            "javax/crypto/Cipher",
            "getInstance",
            "(Ljava/lang/String;)Ljavax/crypto/Cipher;",
            &[JValue::Object(&algorithm)],
        )?
        .l()?;
    let mut output = Zeroizing::new(Vec::with_capacity(64));
    if protect {
        env.call_method(
            &cipher,
            "init",
            "(ILjava/security/Key;)V",
            &[JValue::Int(1), JValue::Object(&device)],
        )?;
        let iv = env.call_method(&cipher, "getIV", "()[B", &[])?.l()?;
        let nonce = env.convert_byte_array(JByteArray::from(iv))?;
        ensure!(nonce.len() == 12, "invalid nonce");
        output.extend_from_slice(MAGIC);
        output.extend_from_slice(&nonce);
    } else {
        let nonce = env.byte_array_from_slice(&bytes[4..16])?;
        let spec = env.new_object(
            "javax/crypto/spec/GCMParameterSpec",
            "(I[B)V",
            &[JValue::Int(128), JValue::Object(&nonce)],
        )?;
        env.call_method(
            &cipher,
            "init",
            "(ILjava/security/Key;Ljava/security/spec/AlgorithmParameterSpec;)V",
            &[
                JValue::Int(2),
                JValue::Object(&device),
                JValue::Object(&spec),
            ],
        )?;
    }
    let aad = env.byte_array_from_slice(ALIAS.as_bytes())?;
    env.call_method(&cipher, "updateAAD", "([B)V", &[JValue::Object(&aad)])?;
    let data = env.byte_array_from_slice(if protect { bytes } else { &bytes[16..] })?;
    let answer = env
        .call_method(&cipher, "doFinal", "([B)[B", &[JValue::Object(&data)])?
        .l()?;
    let raw = JByteArray::from(answer);
    let value = Zeroizing::new(env.convert_byte_array(&raw)?);
    env.set_byte_array_region(if protect { &data } else { &raw }, 0, &[0; 32])?;
    output.extend_from_slice(&value);
    Ok(output)
}

pub fn protect(input: &[u8], protect: bool) -> Result<Zeroizing<Vec<u8>>> {
    let context = ndk_context::android_context();
    let vm = unsafe { JavaVM::from_raw(context.vm().cast())? };
    let mut env = vm.attach_current_thread()?;
    let result = env.with_local_frame(48, |env| transform(env, input, protect));
    if env.exception_check()? {
        env.exception_clear()?;
    }
    result.map_err(|_: anyhow::Error| anyhow::anyhow!("device key unavailable"))
}
