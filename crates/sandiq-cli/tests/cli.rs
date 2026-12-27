//! End-to-end tests of the `sandiq` binary, including compatibility with
//! KeePassXC (acceptance criteria 1, 2 and 6). The KeePassXC tests are skipped
//! when `keepassxc-cli` is not installed.

use std::{
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    time::Duration,
};

use assert_cmd::cargo::CommandCargoExt;
use std::io::Write;

const PW: &str = "correct horse battery staple tavern";

fn vault(home: &Path, args: &[&str], stdin: &str) -> Output {
    let mut cmd = Command::cargo_bin("sandiq").unwrap();
    cmd.env("SANDIQ_HOME", home)
        .env("SANDIQ_TEST_FAST_KDF", "1")
        .env_remove("SANDIQ_GITHUB_TOKEN")
        .env_remove("SANDIQ_VAULT")
        .arg("--password-stdin")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn ok(home: &Path, args: &[&str]) -> String {
    let out = vault(home, args, &format!("{PW}\n{PW}\n"));
    assert!(
        out.status.success(),
        "vault {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn keepassxc() -> Option<PathBuf> {
    let out = Command::new("keepassxc-cli").arg("--version").output().ok()?;
    out.status.success().then(|| PathBuf::from("keepassxc-cli"))
}

fn kpxc(args: &[&str], stdin: &str) -> String {
    let mut child = Command::new("keepassxc-cli")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "keepassxc-cli {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

struct Env {
    tmp: tempfile::TempDir,
}

impl Env {
    fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        git2::Repository::init_bare(tmp.path().join("remote.git")).unwrap();
        Env { tmp }
    }
    fn home(&self, name: &str) -> PathBuf {
        self.tmp.path().join(name)
    }
    fn remote(&self) -> String {
        self.tmp.path().join("remote.git").to_string_lossy().to_string()
    }
    fn db(&self, name: &str) -> PathBuf {
        self.home(name).join("repo").join("vault.kdbx")
    }
}

fn init_with_github_entry(env: &Env) -> PathBuf {
    let home = env.home("mac1");
    ok(&home, &["init", "--remote", &env.remote(), "--device", "Mac 1"]);
    ok(
        &home,
        &[
            "add",
            "GitHub",
            "-u",
            "octo",
            "--url",
            "https://github.com/login",
            "--url",
            "api.github.com",
            "--tag",
            "dev",
            "--otp",
            "otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP&issuer=GitHub",
            "--secret-field",
            "Recovery=1111 2222",
            "--field",
            "Account=42",
            "--notes",
            "заметка",
            "--group",
            "Work",
        ],
    );
    let file = env.tmp.path().join("key.env");
    std::fs::write(&file, "TOKEN=123\n").unwrap();
    ok(&home, &["attach", "github", file.to_str().unwrap()]);
    home
}

#[test]
fn get_add_edit_history_and_trash() {
    let env = Env::new();
    let home = init_with_github_entry(&env);
    let pw1 = ok(&home, &["get", "github"]);
    assert_eq!(pw1.len(), 20);
    assert_eq!(ok(&home, &["get", "github", "-f", "username"]), "octo");
    assert_eq!(ok(&home, &["get", "github", "-f", "Recovery"]), "1111 2222");
    // typo and wrong keyboard layout
    assert_eq!(ok(&home, &["get", "githbu"]), pw1);
    assert_eq!(ok(&home, &["get", "пшерги"]), pw1);
    let code = ok(&home, &["totp", "github"]);
    assert_eq!(code.len(), 6);
    assert!(code.chars().all(|c| c.is_ascii_digit()));

    // edit → old password in history → restore
    ok(&home, &["edit", "github", "--generate", "--words", "5"]);
    let pw2 = ok(&home, &["get", "github"]);
    assert_eq!(pw2.split('-').count(), 5);
    let hist = ok(&home, &["history", "github", "--reveal"]);
    assert!(hist.contains(&pw1), "{hist}");
    ok(&home, &["history", "github", "--restore", "0"]);
    assert_eq!(ok(&home, &["get", "github"]), pw1);

    // trash
    ok(&home, &["rm", "github"]);
    let out = vault(&home, &["get", "github"], &format!("{PW}\n"));
    assert_eq!(out.status.code(), Some(4), "not found after rm");
    ok(&home, &["restore", "github"]);
    assert_eq!(ok(&home, &["get", "github"]), pw1);

    // wrong password
    let out = vault(&home, &["ls"], "wrong password here\n");
    assert_eq!(out.status.code(), Some(3));
}

#[test]
fn second_computer_clones_and_syncs() {
    let env = Env::new();
    let mac1 = init_with_github_entry(&env);
    let mac2 = env.home("mac2");
    ok(&mac2, &["clone", &env.remote(), "--device", "Mac 2"]);
    let pw = ok(&mac1, &["get", "github"]);
    assert_eq!(ok(&mac2, &["get", "github"]), pw);
    ok(&mac2, &["add", "Google", "-u", "me", "--url", "google.com"]);
    ok(&mac1, &["sync"]);
    assert!(ok(&mac1, &["ls"]).contains("Google"));
    assert!(ok(&mac1, &["status"]).contains("Синхронизировано"));
}

#[test]
fn file_from_vault_opens_in_keepassxc() {
    if keepassxc().is_none() {
        eprintln!("keepassxc-cli not installed, skipping");
        return;
    }
    let env = Env::new();
    let home = init_with_github_entry(&env);
    let db = env.db("mac1");
    let db = db.to_str().unwrap();
    let pw = ok(&home, &["get", "github"]);
    let show = kpxc(
        &[
            "show", "-q", "-s", "-a", "Title", "-a", "UserName", "-a", "Password", "-a", "URL", "-a", "KP2A_URL_1",
            "-a", "Recovery", "-a", "Account", "-a", "Notes", "-a", "Tags", db, "Work/GitHub",
        ],
        &format!("{PW}\n"),
    );
    let lines: Vec<&str> = show.lines().collect();
    assert_eq!(
        lines,
        vec![
            "GitHub",
            "octo",
            pw.as_str(),
            "https://github.com/login",
            "api.github.com",
            "1111 2222",
            "42",
            "заметка",
            "dev"
        ]
    );
    // TOTP: KeePassXC computes the same code as Sandiq (retry across a 30 s boundary)
    let mut same = false;
    for _ in 0..3 {
        let theirs = kpxc(&["show", "-q", "-t", db, "Work/GitHub"], &format!("{PW}\n"));
        let ours = ok(&home, &["totp", "github"]);
        if theirs.trim() == ours.trim() {
            same = true;
            break;
        }
    }
    assert!(same, "TOTP codes differ");
    let att = kpxc(
        &["attachment-export", "-q", "--stdout", db, "Work/GitHub", "key.env"],
        &format!("{PW}\n"),
    );
    assert_eq!(att, "TOKEN=123\n");
    let info = kpxc(&["db-info", "-q", db], &format!("{PW}\n"));
    assert!(info.contains("KDF: Argon2id"), "{info}");
}

#[test]
fn keepassxc_database_imports_without_loss() {
    if keepassxc().is_none() {
        eprintln!("keepassxc-cli not installed, skipping");
        return;
    }
    let env = Env::new();
    let src = env.tmp.path().join("kpxc.kdbx");
    let src_s = src.to_str().unwrap();
    // a database made by KeePassXC itself
    kpxc(&["db-create", "-q", "-p", src_s], &format!("{PW}\n{PW}\n"));
    kpxc(&["mkdir", "-q", src_s, "Bank"], &format!("{PW}\n"));
    kpxc(
        &["add", "-q", "-u", "ivan", "--url", "https://online.sberbank.ru", "-p", "--notes", "из KeePassXC", src_s, "Bank/Сбербанк"],
        &format!("{PW}\nbank-secret-1\n"),
    );
    let blob = env.tmp.path().join("codes.txt");
    std::fs::write(&blob, "recovery codes").unwrap();
    kpxc(
        &["attachment-import", "-q", src_s, "Bank/Сбербанк", "codes.txt", blob.to_str().unwrap()],
        &format!("{PW}\n"),
    );
    // change the password once so there is history
    kpxc(&["edit", "-q", "-p", src_s, "Bank/Сбербанк"], &format!("{PW}\nbank-secret-2\n"));
    let before = kpxc(&["export", "-q", "-f", "xml", src_s], &format!("{PW}\n"));

    let home = env.home("mac1");
    ok(&home, &["init", "--import", src_s, "--remote", &env.remote()]);
    assert_eq!(ok(&home, &["get", "сбербанк"]), "bank-secret-2");
    let hist = ok(&home, &["history", "сбербанк", "--reveal"]);
    assert!(hist.contains("bank-secret-1"), "{hist}");
    let codes = ok(&home, &["attachment", "сбербанк", "codes.txt"]);
    assert_eq!(codes, "recovery codes");

    // and the file Sandiq keeps still opens in KeePassXC with the same contents
    let db = env.db("mac1");
    let after = kpxc(&["export", "-q", "-f", "xml", db.to_str().unwrap()], &format!("{PW}\n"));
    // KDBX 3.1 (what keepassxc-cli creates) and KDBX 4 (what Sandiq writes after
    // upgrading the KDF to Argon2id) export times and binaries differently;
    // compare values, not representation.
    let normalize = |s: &str| -> Vec<String> {
        // Sandiq adds its save counter to Meta/CustomData ("Sandiq.Generation"),
        // and KeePassXC then exports the block with its own timestamp item. The
        // export showing it also proves KeePassXC keeps the counter.
        let mut lines: Vec<&str> = s.lines().map(str::trim).collect();
        if lines.contains(&"<Key>Sandiq.Generation</Key>") {
            let meta_end = lines.iter().position(|l| *l == "</Meta>").unwrap_or(lines.len());
            if let Some(open) = lines[..meta_end].iter().position(|l| *l == "<CustomData>") {
                if let Some(close) = lines[open..meta_end].iter().position(|l| *l == "</CustomData>") {
                    lines.drain(open..=open + close);
                }
            }
        }
        lines
            .into_iter()
            .map(normalize_time)
            .filter(|l| {
                !l.starts_with("<Generator>")
                    && !l.starts_with("<SettingsChanged>")
                    && !l.contains("Binaries>")
                    && !l.starts_with("<Binary ID=")
                    && !l.contains("_LAST_MODIFIED")
                    && !l.contains(" GMT<")
            })
            .collect()
    };
    let (mut b, mut a) = (normalize(&before), normalize(&after));
    b.sort();
    a.sort();
    assert_eq!(b, a, "KeePassXC sees a different database after import");
}

#[test]
fn killed_while_saving_never_corrupts_or_pushes_garbage() {
    let env = Env::new();
    let home = env.home("mac1");
    ok(&home, &["init", "--remote", &env.remote()]);
    ok(&home, &["add", "Keep me", "-u", "u"]);
    // a big attachment makes each save take long enough to be interrupted
    let big = env.tmp.path().join("big.bin");
    let mut data = vec![0u8; 24 * 1024 * 1024];
    for (i, b) in data.iter_mut().enumerate() {
        *b = (i.wrapping_mul(2654435761) >> 13) as u8;
    }
    std::fs::write(&big, &data).unwrap();
    for (i, delay_ms) in [50u64, 150, 300, 600, 900, 1300].iter().enumerate() {
        let mut cmd = Command::cargo_bin("sandiq").unwrap();
        cmd.env("SANDIQ_HOME", &home)
            .env("SANDIQ_TEST_FAST_KDF", "1")
            .args(["--password-stdin", "attach", "keep me", big.to_str().unwrap(), "--name", &format!("big{i}.bin")])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().unwrap();
        child.stdin.take().unwrap().write_all(format!("{PW}\n").as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(*delay_ms));
        let _ = child.kill(); // SIGKILL
        let _ = child.wait();
        // the database still opens and has the entry
        let ls = ok(&home, &["ls"]);
        assert!(ls.contains("Keep me"), "after kill at {delay_ms} ms: {ls}");
        // every commit on the remote opens
        let remote = git2::Repository::open_bare(env.remote()).unwrap();
        let head = remote.refname_to_id("refs/heads/main").unwrap();
        let mut walk = remote.revwalk().unwrap();
        walk.push(head).unwrap();
        for oid in walk {
            let commit = remote.find_commit(oid.unwrap()).unwrap();
            let tree = commit.tree().unwrap();
            let blob = remote.find_blob(tree.get_name("vault.kdbx").unwrap().id()).unwrap();
            sandiq_core::store::decrypt(blob.content(), &sandiq_core::MasterKey::from_password(PW))
                .expect("every pushed version opens");
        }
    }
    // no temp files left in the repository after the next run
    let leftovers: Vec<_> = std::fs::read_dir(home.join("repo"))
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().contains(".tmp-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn generator_command() {
    let env = Env::new();
    let home = env.home("x");
    let out = vault(&home, &["gen", "-l", "32"], "");
    let pw = String::from_utf8(out.stdout).unwrap();
    assert_eq!(pw.trim_end().chars().count(), 32);
    let out = vault(&home, &["gen", "--words", "6"], "");
    assert_eq!(String::from_utf8(out.stdout).unwrap().trim_end().split('-').count(), 6);
}

/// `<X>base64 of 8-byte seconds since 0001-01-01</X>` → `<X>2026-01-01T00:00:00Z</X>`.
fn normalize_time(line: &str) -> String {
    use base64::Engine;
    let Some(start) = line.find('>') else { return line.to_string() };
    let Some(end) = line.rfind("</") else { return line.to_string() };
    if end <= start {
        return line.to_string();
    }
    let tag = &line[1..start];
    if !(tag.ends_with("Time") || tag.ends_with("Changed")) {
        return line.to_string();
    }
    let value = &line[start + 1..end];
    if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(value) {
        if bytes.len() == 8 {
            let secs = i64::from_le_bytes(bytes.try_into().unwrap()) - 62_135_596_800;
            let t = chrono::DateTime::from_timestamp(secs, 0).unwrap();
            return format!("<{tag}>{}</{tag}>", t.format("%Y-%m-%dT%H:%M:%SZ"));
        }
    }
    line.to_string()
}

/// Audit L1: secrets can be given on stdin instead of the command line.
#[test]
fn secrets_from_stdin_not_arguments() {
    let env = Env::new();
    let home = env.home("stdin");
    ok(&home, &["init", "--remote", &env.remote(), "--device", "Mac"]);
    let out = vault(
        &home,
        &["add", "Bank", "-u", "me", "--otp", "-", "--secret-field", "PIN", "--secret-field", "Card=-"],
        &format!("{PW}\notpauth://totp/Bank:me?secret=JBSWY3DPEHPK3PXP\n4321\n5555 6666\n"),
    );
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("Внимание"), "no warning for stdin values");
    assert_eq!(ok(&home, &["get", "bank", "-f", "PIN"]), "4321");
    assert_eq!(ok(&home, &["get", "bank", "-f", "Card"]), "5555 6666");
    assert_eq!(ok(&home, &["totp", "bank"]).len(), 6);
    // a secret in the arguments still works, with a warning
    let out = vault(&home, &["edit", "bank", "--secret-field", "PIN=1111"], &format!("{PW}\n"));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stderr).contains("Внимание"));
    assert_eq!(ok(&home, &["get", "bank", "-f", "PIN"]), "1111");
}

#[test]
fn import_from_other_managers() {
    let env = Env::new();
    let home = env.home("mac1");
    ok(&home, &["init"]);
    let csv = env.tmp.path().join("bitwarden_export.csv");
    std::fs::write(
        &csv,
        "folder,favorite,type,name,notes,fields,reprompt,login_uri,login_username,login_password,login_totp\n\
         Work,,login,GitHub,,PIN: 1234,0,https://github.com,octo,gh-secret,JBSWY3DPEHPK3PXP\n\
         ,,login,Mail,,,0,https://mail.example.org,me,mail-secret,\n",
    )
    .unwrap();
    let csv_s = csv.to_str().unwrap();

    let dry = ok(&home, &["import", csv_s, "--dry-run"]);
    assert!(dry.contains("Bitwarden"), "{dry}");
    assert!(dry.contains("Будет добавлено: 2"), "{dry}");
    let out = vault(&home, &["get", "github"], &format!("{PW}\n"));
    assert_eq!(out.status.code(), Some(4), "dry run adds nothing");

    let first = ok(&home, &["import", csv_s]);
    assert!(first.contains("Добавлено: 2; уже есть в базе: 0"), "{first}");
    assert!(first.contains("не зашифрован"), "{first}");
    assert_eq!(ok(&home, &["get", "github"]), "gh-secret");
    assert_eq!(ok(&home, &["get", "github", "-f", "PIN"]), "1234");
    assert_eq!(ok(&home, &["totp", "github"]).len(), 6);
    assert!(ok(&home, &["show", "github"]).contains("Work"));

    let again = ok(&home, &["import", csv_s, "--remove"]);
    assert!(again.contains("Добавлено: 0; уже есть в базе: 2"), "{again}");
    assert!(!csv.exists(), "--remove deletes the export");

    // another Sandiq / KeePass database, with its own password on the second line
    let other = env.home("other");
    ok(&other, &["init"]);
    ok(&other, &["add", "Bank", "-u", "ivan", "--group", "Финансы"]);
    let other_db = env.db("other");
    let out = vault(&home, &["import", other_db.to_str().unwrap()], &format!("{PW}\n{PW}\n"));
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("KeePass") && text.contains("Добавлено: 1"), "{text}");
    assert!(!text.contains("не зашифрован"), "{text}");
    assert!(ok(&home, &["show", "bank"]).contains("Финансы"));

    let out = vault(&home, &["import", other_db.to_str().unwrap()], &format!("{PW}\nwrong\n"));
    assert!(!out.status.success());
}

/// `sandiq` with --password-stdin, run in `dir` (where .sandiq.toml is looked up).
fn vault_in(home: &Path, dir: &Path, args: &[&str], stdin: &str) -> Output {
    let mut cmd = Command::cargo_bin("sandiq").unwrap();
    cmd.current_dir(dir)
        .env("SANDIQ_HOME", home)
        .env("SANDIQ_TEST_FAST_KDF", "1")
        .env_remove("SANDIQ_VAULT")
        .arg("--password-stdin")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
    child.wait_with_output().unwrap()
}

fn text(out: &Output) -> String {
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8(out.stdout.clone()).unwrap()
}

#[test]
fn project_environments() {
    let env = Env::new();
    let home = env.home("dev");
    ok(&home, &["init"]);
    let proj = env.tmp.path().join("proj");
    std::fs::create_dir(&proj).unwrap();
    let dotenv = proj.join(".env");
    std::fs::write(
        &dotenv,
        "# local\nDATABASE_URL=postgres://localhost/db\nexport API_KEY=\"a b\"\nURL=https://x\n",
    )
    .unwrap();
    let dotenv = dotenv.to_str().unwrap();

    let out = ok(&home, &["env", "import", dotenv, "myapp/dev", "--dry-run"]);
    assert!(out.contains("Будет создано окружение myapp/dev"), "{out}");
    assert!(ok(&home, &["env"]).contains("Окружений пока нет"));

    let out = ok(&home, &["env", "import", dotenv, "myapp/dev"]);
    assert!(out.contains("добавлены API_KEY, DATABASE_URL, URL"), "{out}");
    assert!(ok(&home, &["env"]).contains("myapp/dev  3 переменные"));
    assert!(ok(&home, &["env", "import", dotenv, "myapp/dev"]).contains("без изменений"));
    // an ordinary entry in the group Проекты/myapp; URL is not the entry's address
    let shown = ok(&home, &["show", "dev", "--reveal"]);
    assert!(shown.contains("Группа:    Проекты/myapp"), "{shown}");
    assert!(shown.contains("env:URL: https://x"), "{shown}");

    assert_eq!(
        ok(&home, &["env", "export", "myapp/dev"]),
        "API_KEY='a b'\nDATABASE_URL=postgres://localhost/db\nURL=https://x\n"
    );
    let shown = ok(&home, &["env", "show", "myapp/dev"]);
    assert!(shown.contains("DATABASE_URL=••••••") && !shown.contains("postgres"), "{shown}");
    assert!(ok(&home, &["env", "show", "myapp/dev", "--reveal"]).contains("DATABASE_URL=postgres://localhost/db"));

    // KEY=- reads the value from the next stdin line
    let out = ok_with(&home, &["env", "set", "myapp/dev", "TOKEN=-", "PORT=3000"], &format!("{PW}\ns3cr3t\n"));
    assert!(out.contains("добавлены PORT, TOKEN"), "{out}");
    ok(&home, &["env", "unset", "myapp/dev", "URL"]);
    assert!(vault(&home, &["env", "set", "myapp/dev", "BAD-NAME=1"], &format!("{PW}\n")).status.code() != Some(0));

    // a second environment on top of the first; the later one wins
    ok(&home, &["env", "set", "myapp/local", "PORT=4000", "DEBUG=1"]);
    let json = ok(&home, &["env", "export", "myapp/dev", "-f", "json"]);
    assert!(json.contains("\"TOKEN\": \"s3cr3t\""), "{json}");

    #[cfg(unix)]
    {
        let out = vault(
            &home,
            &["run", "myapp/dev", "myapp/local", "--", "sh", "-c", "echo \"$API_KEY|$PORT|$TOKEN|$DEBUG|${URL:-none}\""],
            &format!("{PW}\n"),
        );
        assert_eq!(text(&out), "a b|4000|s3cr3t|1|none\n");
        let out = vault(&home, &["run", "myapp/dev", "--", "sh", "-c", "exit 7"], &format!("{PW}\n"));
        assert_eq!(out.status.code(), Some(7));
    }
    let out = vault(&home, &["run", "myapp/dev", "--", "no-such-command-here"], &format!("{PW}\n"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("не найдена"));
    let out = vault(&home, &["run", "myapp/none", "--", "true"], &format!("{PW}\n"));
    assert_eq!(out.status.code(), Some(4));

    // the folder link
    let out = vault_in(&home, &proj, &["env", "show"], &format!("{PW}\n"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("sandiq env link"));
    text(&vault_in(&home, &proj, &["env", "link", "myapp/dev"], ""));
    let sub = proj.join("src");
    std::fs::create_dir(&sub).unwrap();
    let out = vault_in(&home, &sub, &["env", "export", "-f", "shell"], &format!("{PW}\n"));
    assert!(text(&out).contains("export TOKEN='s3cr3t'"));
    text(&vault_in(&home, &sub, &["env", "set", "LOG=debug"], &format!("{PW}\n")));
    assert!(ok(&home, &["env", "export", "myapp/dev"]).contains("LOG=debug"));

    // --replace leaves exactly the file's variables
    let out = ok(&home, &["env", "import", dotenv, "myapp/dev", "--replace"]);
    assert!(out.contains("удалены LOG, PORT, TOKEN"), "{out}");

    // to a file, mode 600
    let file = env.tmp.path().join("out.env");
    ok(&home, &["env", "export", "myapp/dev", "-o", file.to_str().unwrap()]);
    assert!(std::fs::read_to_string(&file).unwrap().contains("API_KEY='a b'"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }

    ok(&home, &["env", "rm", "myapp/local", "--yes"]);
    assert!(!ok(&home, &["env"]).contains("myapp/local"));
}

fn ok_with(home: &Path, args: &[&str], stdin: &str) -> String {
    text(&vault(home, args, stdin))
}

/// After `unlock`, commands work without the password until `lock`.
#[cfg(unix)]
#[test]
fn unlock_keeps_the_vault_open() {
    use std::os::unix::process::CommandExt;
    let env = Env::new();
    let home = env.home("u");
    ok(&home, &["init"]);
    ok(&home, &["env", "set", "app/dev", "A=1"]);

    // no terminal to ask on (a new session without a controlling terminal)
    let plain = |args: &[&str]| -> Output {
        let mut cmd = Command::cargo_bin("sandiq").unwrap();
        cmd.env("SANDIQ_HOME", &home)
            .env("SANDIQ_TEST_FAST_KDF", "1")
            .env_remove("SANDIQ_NO_AGENT")
            .args(args)
            .stdin(Stdio::null());
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        cmd.output().unwrap()
    };

    let out = plain(&["env", "export", "app/dev"]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("нет терминала"));

    let out = vault(&home, &["unlock", "--minutes", "5"], &format!("{PW}\n"));
    assert!(text(&out).contains("закроется после 5 мин"));
    assert_eq!(text(&plain(&["env", "export", "app/dev"])), "A=1\n");
    assert!(text(&plain(&["status"])).contains("Открыта без пароля ещё 5 мин"));
    text(&plain(&["env", "set", "app/dev", "B=2"]));
    assert!(text(&plain(&["run", "app/dev", "--", "sh", "-c", "echo $A$B"])) == "12\n");

    // a wrong password does not open it
    text(&plain(&["lock"]));
    let out = vault(&home, &["unlock"], "wrong\n");
    assert!(!out.status.success());
    assert!(text(&plain(&["lock"])).contains("и так закрыта"));
    assert!(!plain(&["env"]).status.success());

    // the password change closes it
    ok(&home, &["unlock"]);
    assert!(plain(&["env"]).status.success());
    let out = vault(&home, &["passwd"], &format!("{PW}\nnew horse battery staple tavern\nnew horse battery staple tavern\n"));
    text(&out);
    assert!(!plain(&["env"]).status.success());
}

/// Windows: `sandiq unlock` keeps the vault open over a named pipe, as the
/// socket does elsewhere.
#[cfg(windows)]
#[test]
fn unlock_keeps_the_vault_open_on_windows() {
    use std::os::windows::process::CommandExt;
    // no console: nobody to type the master password
    const DETACHED_PROCESS: u32 = 0x0000_0008;
    let env = Env::new();
    let home = env.home("u");
    ok(&home, &["init"]);
    ok(&home, &["env", "set", "app/dev", "A=1"]);
    let plain = |args: &[&str]| -> Output {
        Command::cargo_bin("sandiq")
            .unwrap()
            .env("SANDIQ_HOME", &home)
            .env("SANDIQ_TEST_FAST_KDF", "1")
            .env_remove("SANDIQ_NO_AGENT")
            .env_remove("SANDIQ_VAULT")
            .args(args)
            .stdin(Stdio::null())
            .creation_flags(DETACHED_PROCESS)
            .output()
            .unwrap()
    };

    assert!(!plain(&["env", "export", "app/dev"]).status.success(), "closed: there is no password to read");
    let out = vault(&home, &["unlock", "--minutes", "5"], &format!("{PW}\n"));
    assert!(text(&out).contains("закроется после 5 мин"));
    assert_eq!(text(&plain(&["env", "export", "app/dev"])).trim(), "A=1");
    assert!(text(&plain(&["status"])).contains("Открыта без пароля ещё 5 мин"));
    text(&plain(&["env", "set", "app/dev", "B=2"]));
    assert_eq!(text(&plain(&["run", "app/dev", "--", "cmd", "/d", "/c", "echo %A%%B%"])).trim(), "12");

    text(&plain(&["lock"]));
    assert!(text(&plain(&["lock"])).contains("и так закрыта"));
    assert!(!plain(&["env"]).status.success());

    // a second unlock replaces the agent; the password change closes it
    ok(&home, &["unlock"]);
    ok(&home, &["unlock"]);
    assert!(plain(&["env"]).status.success());
    text(&vault(&home, &["passwd"], &format!("{PW}\nnew horse battery staple tavern\nnew horse battery staple tavern\n")));
    assert!(!plain(&["env"]).status.success());
}

/// A server gets one environment in a file of its own and a key — not the
/// master password, not the database.
#[test]
fn sealed_environment_for_servers() {
    let env = Env::new();
    let home = env.home("dev");
    ok(&home, &["init"]);
    ok(&home, &["env", "set", "shop/common", "LOG=info", "PORT=80"]);
    ok(&home, &["env", "set", "shop/production", "DB_URL=postgres://prod", "PORT=8080"]);
    let dir = env.tmp.path().join("deploy");
    std::fs::create_dir(&dir).unwrap();

    let out = text(&vault_in(&home, &dir, &["env", "seal", "shop/common", "shop/production"], &format!("{PW}\n")));
    assert!(out.contains("shop-production.kdbx: 3 переменные"), "{out}");
    assert!(out.contains("sandiq env key shop/production"), "{out}");
    let file = dir.join("shop-production.kdbx");
    let key = ok(&home, &["env", "key", "shop/production"]).trim().to_string();
    assert!(key.starts_with("sandiq_"), "{key}");
    // sealing again keeps the key
    let out = text(&vault_in(&home, &dir, &["env", "seal", "shop/common", "shop/production"], &format!("{PW}\n")));
    assert!(out.contains("Ключ прежний"), "{out}");
    assert_eq!(ok(&home, &["env", "key", "shop/production"]).trim(), key);
    // the key is not a variable
    assert!(!ok(&home, &["env", "export", "shop/production"]).contains("sandiq_"));

    // the server: no data folder, no master password
    let server = |envs: &[(&str, &str)], args: &[&str]| -> Output {
        let mut cmd = Command::cargo_bin("sandiq").unwrap();
        cmd.current_dir(&dir).env_clear().env("PATH", std::env::var_os("PATH").unwrap());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        cmd.args(args).stdin(Stdio::null()).output().unwrap()
    };
    let f = file.to_str().unwrap();
    let out = server(&[("SANDIQ_KEY", &key)], &["env", "export", "--file", f]);
    assert_eq!(text(&out), "DB_URL=postgres://prod\nLOG=info\nPORT=8080\n");
    #[cfg(unix)]
    {
        let out = server(
            &[("SANDIQ_KEY", &key), ("SANDIQ_FILE", f)],
            &["run", "--", "sh", "-c", "echo \"$DB_URL|$PORT|${SANDIQ_KEY:-no key}\""],
        );
        assert_eq!(text(&out), "postgres://prod|8080|no key\n");
    }
    let key_file = dir.join("key");
    std::fs::write(&key_file, format!("{key}\n")).unwrap();
    let out = server(&[("SANDIQ_KEY_FILE", key_file.to_str().unwrap())], &["env", "show", "--file", f, "--reveal"]);
    assert!(text(&out).contains("DB_URL=postgres://prod"));

    // GitHub Actions: masks in the log, variables appended to $GITHUB_ENV
    let gh = dir.join("github_env");
    std::fs::write(&gh, "EARLIER=1\n").unwrap();
    let out = server(&[("SANDIQ_KEY", &key)], &["env", "export", "--file", f, "-f", "github", "-o", gh.to_str().unwrap()]);
    let log = text(&out);
    assert!(log.contains("::add-mask::postgres://prod") && log.contains("::add-mask::8080"), "{log}");
    assert!(!log.contains("DB_URL"), "{log}");
    assert_eq!(std::fs::read_to_string(&gh).unwrap(), "EARLIER=1\nDB_URL=postgres://prod\nLOG=info\nPORT=8080\n");

    let out = server(&[("SANDIQ_KEY", "sandiq_wrong")], &["env", "export", "--file", f]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("ключ не подходит"));
    let out = server(&[], &["env", "export", "--file", f]);
    assert!(String::from_utf8_lossy(&out.stderr).contains("SANDIQ_KEY"));

    // a new key: the old one no longer opens the new file
    let out = text(&vault_in(&home, &dir, &["env", "seal", "shop/production", "--new-key", "-o", "p.kdbx"], &format!("{PW}\n")));
    assert!(out.contains("Ключ сменён"), "{out}");
    let p = dir.join("p.kdbx");
    assert!(!server(&[("SANDIQ_KEY", &key)], &["env", "export", "--file", p.to_str().unwrap()]).status.success());
    let new_key = ok(&home, &["env", "key", "shop/production"]).trim().to_string();
    assert_ne!(new_key, key);
    let out = server(&[("SANDIQ_KEY", &new_key)], &["env", "export", "--file", p.to_str().unwrap()]);
    assert_eq!(text(&out), "DB_URL=postgres://prod\nPORT=8080\n");

    // KeePassXC opens it with the key as the password
    if keepassxc().is_some() {
        let v = kpxc(&["show", "-s", "-a", "DB_URL", p.to_str().unwrap(), "Проекты/shop/production"], &format!("{new_key}\n"));
        assert_eq!(v.trim(), "postgres://prod");
    }
}

/// Several vaults: each its own password and branch in the same repository,
/// chosen with `--vault`, `sandiq vault use` or the folder's `.sandiq.toml`.
#[test]
fn several_vaults() {
    const WORK: &str = "other battery horse staple wheel";
    let env = Env::new();
    let mac1 = env.home("mac1");
    let remote = env.remote();
    ok(&mac1, &["init", "--remote", &remote]);
    ok(&mac1, &["add", "Mail", "--username", "me"]);

    let out = ok_with(&mac1, &["vault", "new", "Работа"], &format!("{WORK}\n"));
    assert!(out.contains("База «Работа» создана и стала текущей"), "{out}");
    assert!(out.contains("ветка rabota"), "{out}");
    // the new vault is current: its own password, none of main's entries
    ok_with(&mac1, &["add", "Jira", "--username", "dev"], &format!("{WORK}\n"));
    let ls = ok_with(&mac1, &["ls"], &format!("{WORK}\n"));
    assert!(ls.contains("Jira") && !ls.contains("Mail"), "{ls}");
    assert!(!vault(&mac1, &["ls"], &format!("{PW}\n")).status.success(), "main's password");
    // one command in another vault
    let ls = ok_with(&mac1, &["--vault", "main", "ls"], &format!("{PW}\n"));
    assert!(ls.contains("Mail") && !ls.contains("Jira"), "{ls}");

    let list: serde_json::Value = serde_json::from_str(&ok(&mac1, &["vault", "ls", "--json"])).unwrap();
    assert_eq!(list[0]["id"], "main");
    assert_eq!(list[1]["name"], "Работа");
    assert_eq!(list[1]["current"], true);
    assert_eq!(list[1]["branch"], "rabota");
    ok(&mac1, &["vault", "use", "основная"]);
    assert!(text(&vault(&mac1, &["vault"], "")).contains("* Основная (main)"));
    let bad = vault(&mac1, &["--vault", "nope", "ls"], "");
    assert!(String::from_utf8_lossy(&bad.stderr).contains("есть: main, rabota"));

    // another computer: main first, then the work vault from the same repository
    let mac2 = env.home("mac2");
    ok(&mac2, &["clone", &remote]);
    let found = ok(&mac2, &["vault", "clone"]);
    assert!(found.contains("main") && found.contains("подключена: Основная") && found.contains("rabota"), "{found}");
    let out = ok_with(&mac2, &["vault", "clone", "rabota"], &format!("{WORK}\n"));
    assert!(out.contains("«Работа»"), "name from the file: {out}");
    assert!(ok_with(&mac2, &["ls"], &format!("{WORK}\n")).contains("Jira"));
    assert!(!vault(&mac2, &["vault", "clone", "rabota"], &format!("{WORK}\n")).status.success(), "twice");

    // a project folder bound to the work vault while main is current
    ok(&mac2, &["vault", "use", "main"]);
    let proj = env.tmp.path().join("proj");
    std::fs::create_dir(&proj).unwrap();
    text(&vault_in(&mac2, &proj, &["--vault", "rabota", "env", "set", "shop/dev", "TOKEN=abc"], &format!("{WORK}\n")));
    text(&vault_in(&mac2, &proj, &["--vault", "rabota", "env", "link", "shop/dev"], ""));
    let link = std::fs::read_to_string(proj.join(".sandiq.toml")).unwrap();
    assert!(link.contains("vault = \"rabota\"\nenv = \"shop/dev\""), "{link}");
    let out = text(&vault_in(&mac2, &proj, &["run", "--", "sh", "-c", "echo $TOKEN"], &format!("{WORK}\n")));
    assert_eq!(out, "abc\n");
    // mac1 gets it through the work branch, main untouched
    ok_with(&mac1, &["--vault", "rabota", "sync"], &format!("{WORK}\n"));
    assert!(ok_with(&mac1, &["--vault", "rabota", "env"], &format!("{WORK}\n")).contains("shop/dev"));
    assert!(ok(&mac1, &["env"]).contains("Окружений пока нет"));

    // removing: only this computer's copy
    ok(&mac2, &["vault", "rename", "rabota", "Работа и проекты"]);
    assert!(ok(&mac2, &["vault"]).contains("Работа и проекты (rabota)"));
    let out = ok(&mac2, &["vault", "rm", "rabota", "--yes"]);
    assert!(out.contains("Подключить снова: sandiq vault clone rabota"), "{out}");
    assert!(!mac2.join("vaults/rabota").exists());
    assert!(!vault(&mac2, &["vault", "rm", "main", "--yes"], "").status.success());
    let branches: Vec<String> = git2::Repository::open_bare(&remote)
        .unwrap()
        .branches(None)
        .unwrap()
        .map(|b| b.unwrap().0.name().unwrap().unwrap().to_string())
        .collect();
    assert_eq!(branches, ["main", "rabota"]);
}

/// A stand-in for ssh: runs the command on this computer. `FAKE_SSH_DOWN`
/// names a host that does not answer.
#[cfg(unix)]
fn fake_tools(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let ssh = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  case "$1" in
    -o|-p|-i|-F|-l) shift 2 ;;
    -*) shift ;;
    *) break ;;
  esac
done
host="$1"; shift
if [ "$host" = "$FAKE_SSH_DOWN" ]; then echo "ssh: connect to host $host port 22: Connection refused" >&2; exit 255; fi
exec sh -c "$*"
"#;
    let docker = "#!/bin/sh\necho \"docker $* A=$A\" >> \"$DOCKER_LOG\"\necho 'Container shop-web-1  Recreated'\n";
    for (name, text) in [("ssh", ssh), ("docker", docker)] {
        std::fs::write(bin.join(name), text).unwrap();
        std::fs::set_permissions(bin.join(name), std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    bin
}

/// `sandiq server`: an environment goes to its servers over SSH whenever it
/// changes; the server opens it with its own key.
#[cfg(unix)]
#[test]
fn servers_get_changes_over_ssh() {
    use std::os::unix::fs::PermissionsExt;
    let env = Env::new();
    let home = env.home("dev");
    let bin = fake_tools(env.tmp.path());
    let sandiq_dir = assert_cmd::cargo::cargo_bin("sandiq").parent().unwrap().to_path_buf();
    let path = std::env::join_paths([bin.clone(), sandiq_dir].into_iter().chain(std::env::split_paths(&std::env::var_os("PATH").unwrap()))).unwrap();
    let docker_log = env.tmp.path().join("docker.log");
    let run = |args: &[&str], down: &str| -> Output {
        let mut cmd = Command::cargo_bin("sandiq").unwrap();
        cmd.env("SANDIQ_HOME", &home)
            .env("SANDIQ_TEST_FAST_KDF", "1")
            .env("SANDIQ_NO_AGENT", "1")
            .env("SANDIQ_SSH", bin.join("ssh"))
            .env("FAKE_SSH_DOWN", down)
            .env("DOCKER_LOG", &docker_log)
            .env("PATH", &path)
            .env_remove("SANDIQ_VAULT")
            .env_remove("SANDIQ_KEY")
            .env_remove("SANDIQ_KEY_FILE")
            .arg("--password-stdin")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().unwrap();
        child.stdin.take().unwrap().write_all(format!("{PW}\n{PW}\n").as_bytes()).unwrap();
        child.wait_with_output().unwrap()
    };
    let both = |out: &Output| format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let opened = |dir: &Path| -> String {
        let out = Command::cargo_bin("sandiq")
            .unwrap()
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("SANDIQ_KEY_FILE", dir.join("key"))
            .args(["env", "export", "--file", dir.join("env.kdbx").to_str().unwrap()])
            .output()
            .unwrap();
        text(&out)
    };

    ok(&home, &["init"]);
    ok(&home, &["env", "set", "shop/production", "A=1", "B=two"]);
    let srv = env.tmp.path().join("server").join("shop");
    let out = run(&["server", "add", "shop/production", "root@vps", "--dir", srv.to_str().unwrap(), "--no-install"], "");
    let said = both(&out);
    assert!(out.status.success(), "{said}");
    assert!(said.contains("root@vps получает shop/production — 2 переменные на сервере, проверено"), "{said}");
    assert!(said.contains("run --watch --file"), "{said}");
    for f in ["key", "env.kdbx"] {
        assert_eq!(std::fs::metadata(srv.join(f)).unwrap().permissions().mode() & 0o777, 0o600, "{f}");
    }
    assert_eq!(opened(&srv), "A=1\nB=two\n");
    // the list lives in the entry, not among the variables
    assert_eq!(ok(&home, &["env", "export", "shop/production"]), "A=1\nB=two\n");
    let again = run(&["server", "add", "shop/production", "root@vps", "--dir", "/x", "--no-install"], "");
    assert!(both(&again).contains("уже получает"), "{}", both(&again));

    // a change goes to the server by itself
    let out = run(&["env", "set", "shop/production", "A=2"], "");
    assert!(out.status.success() && both(&out).contains("→ root@vps: shop/production отправлено"), "{}", both(&out));
    assert_eq!(opened(&srv), "A=2\nB=two\n");

    // Compose: the containers are recreated with the variables
    let app = env.tmp.path().join("app");
    std::fs::create_dir(&app).unwrap();
    let srv2 = env.tmp.path().join("server").join("shop2");
    let out = run(
        &["server", "add", "shop/production", "web", "--dir", srv2.to_str().unwrap(), "--compose", app.to_str().unwrap(), "--no-install"],
        "",
    );
    assert!(out.status.success() && both(&out).contains("      - A\n      - B"), "{}", both(&out));
    let dotenv = env.tmp.path().join("prod.env");
    std::fs::write(&dotenv, "A=3\n").unwrap();
    let out = run(&["env", "import", dotenv.to_str().unwrap(), "shop/production"], "");
    let said = both(&out);
    assert!(said.contains("→ web: shop/production отправлено, docker compose up -d") && said.contains("Recreated"), "{said}");
    assert_eq!(std::fs::read_to_string(&docker_log).unwrap(), "docker compose up -d A=3\n");

    // a server that does not answer: saved here, the failure said, exit code 1
    let out = run(&["env", "set", "shop/production", "A=4"], "web");
    let said = both(&out);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("→ root@vps: shop/production отправлено"), "{said}");
    assert!(said.contains("→ web: shop/production не отправлено — не удалось подключиться к web"), "{said}");
    assert!(said.contains("sandiq server push shop/production"), "{said}");
    let ls = text(&run(&["server", "ls"], ""));
    assert!(ls.contains("root@vps") && ls.contains("отправлено") && ls.contains("web") && ls.contains("не отправлено"), "{ls}");
    let out = run(&["server", "push"], "");
    assert!(out.status.success(), "{}", both(&out));
    assert_eq!(std::fs::read_to_string(&docker_log).unwrap().lines().last(), Some("docker compose up -d A=4"));

    // a new key reaches the servers before the file it opens
    let old_key = std::fs::read_to_string(srv.join("key")).unwrap();
    let out = run(&["env", "seal", "shop/production", "--new-key", "-o", env.tmp.path().join("p.kdbx").to_str().unwrap()], "");
    assert!(out.status.success() && both(&out).contains("новый ключ на месте"), "{}", both(&out));
    assert_ne!(std::fs::read_to_string(srv.join("key")).unwrap(), old_key);
    assert_eq!(opened(&srv), "A=4\nB=two\n");

    let out = run(&["server", "rm", "shop/production", "web"], "");
    assert!(both(&out).contains("web больше не получает shop/production"), "{}", both(&out));
    let ls = text(&run(&["server", "ls", "shop/production"], ""));
    assert!(ls.contains("root@vps") && !ls.contains("web"), "{ls}");
}

/// `sandiq run --watch`: new variables in the file restart the command; a
/// file the key does not open changes nothing; signals reach the command.
#[cfg(unix)]
#[test]
fn run_watch_restarts_with_new_variables() {
    use sandiq_core::projects::{self, EnvRef};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("env.kdbx");
    let r = EnvRef::parse("shop/production").unwrap();
    let key = projects::new_server_key();
    let put = |vars: &[(&str, &str)], key: &str| {
        let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let tmp = dir.path().join(".env.kdbx.new");
        std::fs::write(&tmp, projects::seal(&r, &vars, key).unwrap()).unwrap();
        std::fs::rename(&tmp, &file).unwrap();
    };
    put(&[("A", "1")], &key);
    let log = dir.path().join("out.log");
    let mut child = Command::cargo_bin("sandiq")
        .unwrap()
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("SANDIQ_KEY", key.as_str())
        .args(["run", "--watch", "--file", file.to_str().unwrap(), "--"])
        .args(["sh", "-c", "echo \"start A=$A key=${SANDIQ_KEY:-none}\"; trap 'echo stopping; exit 0' TERM; while true; do sleep 0.1; done"])
        .stdout(std::fs::File::create(&log).unwrap())
        .stderr(std::fs::File::create(dir.path().join("err.log")).unwrap())
        .spawn()
        .unwrap();
    let wait_for = |what: &str| {
        for _ in 0..100 {
            let out = std::fs::read_to_string(&log).unwrap() + &std::fs::read_to_string(dir.path().join("err.log")).unwrap();
            if out.contains(what) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!(
            "no «{what}» in:\n{}{}",
            std::fs::read_to_string(&log).unwrap(),
            std::fs::read_to_string(dir.path().join("err.log")).unwrap()
        );
    };
    wait_for("start A=1 key=none");
    std::thread::sleep(Duration::from_millis(300));
    put(&[("A", "2"), ("B", "secret")], &key);
    wait_for("переменные изменились (добавлены B; изменены A)");
    wait_for("start A=2");
    // a file sealed with another key: the command keeps running as it was
    put(&[("A", "3")], &projects::new_server_key());
    wait_for("новый файл не открылся");
    let err = std::fs::read_to_string(dir.path().join("err.log")).unwrap();
    assert!(!err.contains("secret"), "values never reach the log: {err}");
    // SAFETY: plain kill(2) of the child we started
    unsafe { libc::kill(child.id() as i32, libc::SIGTERM) };
    let mut status = None;
    for _ in 0..50 {
        if let Some(s) = child.try_wait().unwrap() {
            status = Some(s);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let status = status.expect("sandiq stops with its command");
    assert!(status.success(), "{status:?}");
    let out = std::fs::read_to_string(&log).unwrap();
    assert_eq!(out.matches("start").count(), 2, "{out}");
    assert!(out.ends_with("stopping\n"), "{out}");
}

/// Windows: `sandiq run --watch` restarts the command with new variables (it
/// is asked to stop with Ctrl+Break and ended if it does not).
#[cfg(windows)]
#[test]
fn run_watch_restarts_with_new_variables_on_windows() {
    use sandiq_core::projects::{self, EnvRef};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("env.kdbx");
    let r = EnvRef::parse("shop/production").unwrap();
    let key = projects::new_server_key();
    let put = |vars: &[(&str, &str)], key: &str| {
        let vars: Vec<(String, String)> = vars.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let tmp = dir.path().join(".env.kdbx.new");
        std::fs::write(&tmp, projects::seal(&r, &vars, key).unwrap()).unwrap();
        std::fs::rename(&tmp, &file).unwrap();
    };
    put(&[("A", "1")], &key);
    let log = dir.path().join("out.log");
    let err_log = dir.path().join("err.log");
    let mut child = Command::cargo_bin("sandiq")
        .unwrap()
        .env("SANDIQ_KEY", key.as_str())
        .args(["run", "--watch", "--file", file.to_str().unwrap(), "--"])
        .args([
            "powershell",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "Write-Output ('start A=' + $env:A + ' key=' + $(if ($env:SANDIQ_KEY) { 'set' } else { 'none' })); Start-Sleep -Seconds 120",
        ])
        .stdout(std::fs::File::create(&log).unwrap())
        .stderr(std::fs::File::create(&err_log).unwrap())
        .spawn()
        .unwrap();
    let read = |p: &Path| std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let wait_for = |what: &str| {
        // a command that ignores Ctrl+Break is ended after 10 s
        for _ in 0..300 {
            if (read(&log) + &read(&err_log)).contains(what) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        panic!("no «{what}» in:\n{}{}", read(&log), read(&err_log));
    };
    wait_for("start A=1 key=none");
    std::thread::sleep(Duration::from_millis(500));
    put(&[("A", "2"), ("B", "secret")], &key);
    wait_for("переменные изменились (добавлены B; изменены A)");
    wait_for("start A=2");
    put(&[("A", "3")], &projects::new_server_key());
    wait_for("новый файл не открылся");
    assert!(!read(&err_log).contains("secret"), "values never reach the log");
    assert_eq!(read(&log).matches("start").count(), 2, "{}", read(&log));
    let _ = child.kill();
    let _ = child.wait();
}

/// Another KeePass program on the phone's file (here KeePassXC): its edit
/// comes into the vault, and the vault's edit goes out.
#[test]
fn phone_copy_edited_by_keepassxc() {
    if keepassxc().is_none() {
        eprintln!("skipped: keepassxc-cli not installed");
        return;
    }
    let env = Env::new();
    let home = init_with_github_entry(&env);
    let dir = env.home("icloud");
    std::fs::create_dir(&dir).unwrap();
    ok(&home, &["phone", dir.to_str().unwrap()]);
    let file = dir.join("Sandiq.kdbx");
    let f = file.to_str().unwrap();
    kpxc(&["add", "-q", "-u", "me", "-p", f, "FromPhone"], &format!("{PW}\nphone-pw\nphone-pw\n"));
    ok(&home, &["add", "FromMac", "-u", "me", "--generate"]);
    assert_eq!(ok(&home, &["get", "FromPhone"]).trim(), "phone-pw");
    let list = kpxc(&["ls", "-q", "-R", f], &format!("{PW}\n"));
    for title in ["FromPhone", "FromMac", "GitHub"] {
        assert!(list.contains(title), "{title} in {list}");
    }
    ok(&home, &["phone", "--off"]);
    assert!(file.exists());
}
