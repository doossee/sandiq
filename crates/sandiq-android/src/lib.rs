//! The Sandiq core for the Android app: the calls of [`sandiq_mobile`] behind
//! one JNI method, plus what only Android needs. The app asks for passkeys in
//! WebAuthn JSON, and the GitHub token is kept by the Kotlin side, encrypted
//! with a key from the Android Keystore.

mod webauthn;

use sandiq_core::Error;
use sandiq_mobile::App;
use serde_json::{json, Value};

/// One call: `{"ok": …}` or `{"error": "…", "kind": "…"}`.
pub fn call(app: &App, method: &str, args: Value) -> Value {
    match method {
        "passkey_get_json" => webauthn::get(app, args),
        "passkey_create_json" => webauthn::create(app, args),
        #[cfg(target_os = "android")]
        "open" => {
            let ready = android::prepare(&args);
            sandiq_mobile::answer(ready.and_then(|_| app.call(method, args)))
        }
        // the Kotlin side puts the token away: hand it over once
        #[cfg(target_os = "android")]
        "login_wait" => sandiq_mobile::answer(app.call(method, args).map(|_| {
            let token = sandiq_core::github::TokenStore::load();
            json!({ "token": token.as_ref().map(|t| t.as_str()) })
        })),
        _ => sandiq_mobile::answer(app.call(method, args)),
    }
}

pub(crate) fn failed(text: &str, kind: &str) -> Value {
    json!({ "error": text, "kind": kind })
}

/// Method and arguments as the bytes Java hands over; the answer as bytes.
pub fn call_bytes(app: &App, method: &[u8], args: &[u8]) -> Vec<u8> {
    let run = || {
        let args = serde_json::from_slice(if args.is_empty() { b"null" } else { args })
            .map_err(|e| Error::Invalid(e.to_string()));
        match (std::str::from_utf8(method), args) {
            (Ok(m), Ok(a)) => call(app, m, a),
            (_, Err(e)) => sandiq_mobile::answer(Err(e)),
            (Err(_), _) => failed("метод", "other"),
        }
    };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(run))
        .unwrap_or_else(|_| failed("внутренняя ошибка", "other"))
        .to_string()
        .into_bytes()
}

#[cfg(target_os = "android")]
mod android {
    use std::{io::Write, path::Path, sync::OnceLock};

    use jni::{
        objects::{JByteArray, JClass},
        sys::jbyteArray,
        JNIEnv,
    };
    use sandiq_core::{github::TokenStore, Error, Result};
    use sandiq_mobile::App;
    use serde_json::Value;

    /// `open` also brings the token and tells OpenSSL which certificates to trust.
    pub fn prepare(args: &Value) -> Result<()> {
        if let Some(token) = args["token"].as_str() {
            TokenStore::save(token)?;
        }
        static READY: OnceLock<()> = OnceLock::new();
        if READY.get().is_none() {
            let home = args["home"].as_str().ok_or_else(|| Error::Invalid("home".into()))?;
            trust_system_certificates(Path::new(home))?;
            let _ = READY.set(());
        }
        Ok(())
    }

    /// OpenSSL does not find Android's certificates by itself: their file names
    /// use an older hash. All of them go into one file instead. Certificates the
    /// person added to the phone are not among them.
    fn trust_system_certificates(home: &Path) -> Result<()> {
        // updated with Play system updates since Android 14; the old place before
        let dir = ["/apex/com.android.conscrypt/cacerts", "/system/etc/security/cacerts"]
            .into_iter()
            .find(|d| std::fs::read_dir(d).is_ok_and(|mut l| l.next().is_some()))
            .ok_or_else(|| Error::Config("не найдены сертификаты Android".into()))?;
        let base = home.parent().unwrap_or(home);
        std::fs::create_dir_all(base)?;
        let file = base.join("certificates.pem");
        let fresh = base.join("certificates.new");
        let mut out = std::fs::File::create(&fresh)?;
        for entry in std::fs::read_dir(dir)? {
            out.write_all(&std::fs::read(entry?.path())?)?;
            out.write_all(b"\n")?;
        }
        out.sync_all()?;
        std::fs::rename(&fresh, &file)?;
        // SAFETY: called once, before the first network call of this process
        unsafe { git2::opts::set_ssl_cert_file(&file) }.map_err(|e| Error::Config(e.message().to_string()))
    }

    static APP: OnceLock<App> = OnceLock::new();

    /// `app.sandiq.Native.call(byte[] method, byte[] json): byte[]`
    #[no_mangle]
    pub extern "system" fn Java_app_sandiq_Native_call<'l>(
        env: JNIEnv<'l>,
        _: JClass<'l>,
        method: JByteArray<'l>,
        json: JByteArray<'l>,
    ) -> jbyteArray {
        let answer = match (env.convert_byte_array(&method), env.convert_byte_array(&json)) {
            (Ok(m), Ok(j)) => super::call_bytes(APP.get_or_init(App::default), &m, &j),
            _ => return std::ptr::null_mut(),
        };
        env.byte_array_from_slice(&answer).map(|a| a.into_raw()).unwrap_or(std::ptr::null_mut())
    }
}
