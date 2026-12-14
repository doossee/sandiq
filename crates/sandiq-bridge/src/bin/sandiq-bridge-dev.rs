//! Development server for the browser extension: a test vault with entries for
//! github.com, google.com and app.example.uz, served on the bridge socket.
//! Pairing is confirmed automatically (the code is printed). Never use it with
//! real data.
//!
//!     SANDIQ_HOME=/tmp/vault-dev cargo run -p sandiq-bridge --bin sandiq-bridge-dev
//!
//! SANDIQ_DEV_DEMO=1 fills a new vault with made-up entries on example.com and example.net
//! sites instead (the store screenshots); SANDIQ_DEV_PAIR_DELAY_MS holds a
//! pairing that long before confirming it.

use std::sync::{Arc, Mutex};

use sandiq_bridge::{Backend, Bridge};
use sandiq_core::{
    config::{Paths, Settings},
    model::{self, EntryData},
    store::KdfParams,
    Vault,
};

const PASSWORD: &str = "development only password not secret";

struct Dev {
    vault: Mutex<Option<Vault>>,
}

impl Backend for Dev {
    fn is_locked(&self) -> bool {
        self.vault.lock().unwrap().is_none()
    }
    fn request_unlock(&self) {
        eprintln!("[dev] unlock requested");
    }
    fn confirm_pairing(&self, name: &str, code: &str) -> bool {
        println!("PAIRING {name} CODE {code}");
        if let Some(ms) = std::env::var("SANDIQ_DEV_PAIR_DELAY_MS").ok().and_then(|v| v.parse().ok()) {
            std::thread::sleep(std::time::Duration::from_millis(ms));
        }
        true
    }
    fn with_vault(&self, f: &mut dyn FnMut(&mut Vault)) -> bool {
        match self.vault.lock().unwrap().as_mut() {
            Some(v) => {
                f(v);
                true
            }
            None => false,
        }
    }
    fn changed(&self) {
        if let Some(v) = self.vault.lock().unwrap().as_mut() {
            let _ = v.save();
        }
        println!("CHANGED");
    }
}

fn entry(title: &str, user: &str, pw: &str, url: &str, otp: &str) -> EntryData {
    let mut d = EntryData::default();
    d.title = title.into();
    d.username = user.into();
    d.password = pw.into();
    d.urls = vec![url.into()];
    d.otp = otp.into();
    d
}

fn main() {
    let paths = Paths::from_env().expect("SANDIQ_HOME");
    let vault = if paths.is_initialized() {
        Vault::unlock(paths.clone(), PASSWORD).expect("unlock dev vault")
    } else {
        let mut v = Vault::create(paths.clone(), Settings::default(), PASSWORD, KdfParams::insecure_for_tests())
            .expect("create dev vault");
        let demo = std::env::var_os("SANDIQ_DEV_DEMO").is_some();
        v.modify(|db| {
            if demo {
                let otp = "otpauth://totp/Mail:anna?secret=JBSWY3DPEHPK3PXP";
                model::add_entry(db, None, &entry("Почта", "anna@example.com", "Vk7-qPz2-Lm9w", "https://mail.example.com", otp))?;
                model::add_entry(db, None, &entry("Почта · работа", "a.petrova@example.org", "r8Tz-4Nwq-Hc2e", "https://mail.example.com", ""))?;
                return model::add_entry(db, None, &entry("Магазин", "anna", "Qe5m-Xa7v-Jt3k", "https://shop.example.net", ""));
            }
            model::add_entry(db, None, &entry("GitHub", "octo", "gh-pass-1", "https://github.com", "otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP"))?;
            model::add_entry(db, None, &entry("Google", "me@gmail.com", "g-pass-1", "https://accounts.google.com", ""))?;
            model::add_entry(db, None, &entry("Example", "admin", "example-pass-1", "example.uz", ""))?;
            model::add_entry(db, None, &entry("Local test", "tester", "local-pass", "http://localhost:8080", ""))
        })
        .expect("fixtures");
        v.save().expect("save");
        v
    };
    let locked = std::env::var_os("SANDIQ_DEV_LOCKED").is_some();
    let backend = Arc::new(Dev {
        vault: Mutex::new(if locked { None } else { Some(vault) }),
    });
    let bridge = Arc::new(Bridge::new(&sandiq_bridge::bridge_dir(&paths.home), backend).expect("bridge"));
    #[cfg(unix)]
    {
        let socket = sandiq_bridge::socket_path(&paths.home);
        let handle = sandiq_bridge::serve_unix(bridge, &socket).expect("serve");
        println!("READY {}", socket.display());
        let _ = handle.join();
    }
    #[cfg(windows)]
    {
        let pipe = sandiq_bridge::pipe_name(&paths.home);
        let handle = sandiq_bridge::serve_pipe(bridge, &pipe).expect("serve");
        println!("READY {pipe}");
        let _ = handle.join();
    }
}
