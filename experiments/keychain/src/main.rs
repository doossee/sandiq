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
    if std::env::args().nth(1).as_deref() == Some(sandiq_macos::ADOPT_ARG) {
        std::process::exit(sandiq_macos::adopt());
    }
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
            // read our own items, delete them, let the other build re-create them
            o if o.starts_with("handoff:") => (|| -> Result<String, String> {
                let other = &o["handoff:".len()..];
                let tok = kr().get_password().map_err(|e| format!("read token {e:?}"))?;
                let key = sf::get_generic_password(SVC, "quick").map_err(|e| format!("read key {}", e.code()))?;
                sf::delete_generic_password(SVC, "quick").map_err(|e| format!("del key {}", e.code()))?;
                kr().delete_credential().map_err(|e| format!("del token {e:?}"))?;
                use std::io::Write;
                let mut child = std::process::Command::new(other)
                    .arg("adopt")
                    .stdin(std::process::Stdio::piped())
                    .stdout(std::process::Stdio::piped())
                    .spawn()
                    .map_err(|e| e.to_string())?;
                let mut stdin = child.stdin.take().unwrap();
                writeln!(stdin, "{tok}").unwrap();
                writeln!(stdin, "{}", String::from_utf8_lossy(&key)).unwrap();
                drop(stdin);
                let out = child.wait_with_output().map_err(|e| e.to_string())?;
                Ok(format!("child said: {}", String::from_utf8_lossy(&out.stdout).trim()))
            })(),
            "adopt" => (|| -> Result<String, String> {
                let mut lines = std::io::stdin().lines();
                let tok = lines.next().unwrap().unwrap();
                let key = lines.next().unwrap().unwrap();
                kr().set_password(&tok).map_err(|e| format!("token {e:?}"))?;
                sf::set_generic_password(SVC, "quick", key.as_bytes()).map_err(|e| format!("key {}", e.code()))?;
                Ok("adopted".into())
            })(),
            // the real thing: Sandiq's own items and sandiq_macos::hand_over
            "real-add" => (|| -> Result<String, String> {
                let _ = sf::delete_generic_password("Sandiq", "github-token");
                let _ = sf::delete_generic_password("Sandiq", "quick-unlock");
                keyring::Entry::new("Sandiq", "github-token").unwrap().set_password("ghu_real").map_err(|e| format!("{e:?}"))?;
                sf::set_generic_password("Sandiq", "quick-unlock", &(0u8..32).collect::<Vec<u8>>()).map_err(|e| format!("{}", e.code()))?;
                Ok("added".into())
            })(),
            o if o.starts_with("real-handoff:") => {
                let other = std::path::Path::new(&o["real-handoff:".len()..]);
                let accounts = ["github-token", "quick-unlock", "quick-unlock:work"].map(String::from);
                sandiq_macos::hand_over(other, &accounts).map(|n| format!("{n} handed over")).map_err(|e| e.to_string())
            }
            "real-get" => (|| -> Result<String, String> {
                let t = keyring::Entry::new("Sandiq", "github-token").unwrap().get_password().map_err(|e| format!("token {e:?}"))?;
                let k = sf::get_generic_password("Sandiq", "quick-unlock").map_err(|e| format!("key {}", e.code()))?;
                Ok(format!("token {t}, key {} bytes, intact {}", k.len(), k == (0u8..32).collect::<Vec<u8>>()))
            })(),
            _ => Err("unknown op".into()),
        };
        let mark = if r.is_ok() { "OK  " } else { "FAIL" };
        println!("{mark} [{variant}] {op}: {r:?}");
    }
}
