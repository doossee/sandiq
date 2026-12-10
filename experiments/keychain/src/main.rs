//! Which keychain operations on an item another build created need a dialog?
//! User interaction is disabled, so "needs a dialog" shows up as -25308.
use security_framework::os::macos::keychain::SecKeychain;
use security_framework::passwords as sf;

fn svc() -> &'static str {
    Box::leak(std::env::var("KC_SVC").unwrap_or_else(|_| "SandiqTest".into()).into_boxed_str())
}

fn kr() -> keyring::Entry {
    keyring::Entry::new(svc(), "token").unwrap()
}

fn main() {
    let variant = env!("VARIANT");
    #[allow(non_snake_case)]
    let SVC = svc();
    let _lock = SecKeychain::disable_user_interaction().unwrap();
    for op in std::env::args().skip(1) {
        let r: Result<String, String> = match op.as_str() {
            "add" => {
                let _ = sf::delete_generic_password(SVC, "quick");
                let _ = kr().delete_credential();
                sf::set_generic_password(SVC, "quick", b"key")
                    .map_err(|e| format!("{} {e}", e.code()))
                    .and_then(|_| kr().set_password("tok").map_err(|e| format!("{e:?}")))
                    .map(|_| "added".into())
            }
            "kr-get" => kr().get_password().map_err(|e| format!("{e:?}")),
            "kr-set" => kr().set_password("tok2").map(|_| "set".into()).map_err(|e| format!("{e:?}")),
            "kr-del" => kr().delete_credential().map(|_| "deleted".into()).map_err(|e| format!("{e:?}")),
            "sf-get" => sf::get_generic_password(SVC, "quick")
                .map(|v| String::from_utf8_lossy(&v).into_owned())
                .map_err(|e| format!("{} {e}", e.code())),
            "sf-set" => sf::set_generic_password(SVC, "quick", b"key2")
                .map(|_| "set".into())
                .map_err(|e| format!("{} {e}", e.code())),
            "sf-del" => sf::delete_generic_password(SVC, "quick")
                .map(|_| "deleted".into())
                .map_err(|e| format!("{} {e}", e.code())),
            _ => Err("unknown op".into()),
        };
        let mark = if r.is_ok() { "OK  " } else { "FAIL" };
        println!("{mark} [{variant}] {op}: {r:?}");
    }
}
