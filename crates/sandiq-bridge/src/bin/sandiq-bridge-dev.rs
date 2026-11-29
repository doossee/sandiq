//! Development server for the browser extension: a test vault with entries for
//! github.com, google.com and app.example.uz, served on the bridge socket.
//! Pairing is confirmed automatically (the code is printed). Never use it with
//! real data.
//!
//!     SANDIQ_HOME=/tmp/vault-dev cargo run -p sandiq-bridge --bin sandiq-bridge-dev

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
        v.modify(|db| {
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
    let socket = sandiq_bridge::socket_path(&paths.home);
    #[cfg(unix)]
    {
        let handle = sandiq_bridge::serve_unix(bridge, &socket).expect("serve");
        println!("READY {}", socket.display());
        let _ = handle.join();
    }
}
