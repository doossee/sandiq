//! `sandiq server`: servers that get an environment's variables whenever it
//! changes on this computer — over your own SSH, no visits to the server.

use anyhow::{anyhow, bail, Result};
use clap::Subcommand;
use sandiq_core::{
    config::Paths,
    projects::{self, EnvRef},
    servers::{self, Server, Ssh, ENV_FILE, KEY_FILE},
    Vault,
};

use crate::{env, Ctx};

#[derive(Subcommand, Debug)]
pub enum ServerCommand {
    /// Подключить сервер: поставить на него Sandiq, ключ и переменные окружения
    ///
    /// Заходит на сервер по вашему SSH (ключи, ~/.ssh/config). Дальше каждое
    /// изменение окружения — sandiq env set, импорт, правка в приложении — само
    /// уходит на сервер, а sandiq run --watch там перезапускает программу.
    Add {
        /// проект/окружение, например myapp/production
        #[arg(value_name = "ОКРУЖЕНИЕ")]
        env: String,
        /// user@host или имя из ~/.ssh/config
        #[arg(value_name = "СЕРВЕР")]
        host: String,
        /// Порт SSH
        #[arg(long, short)]
        port: Option<u16>,
        /// Папка на сервере (по умолчанию /etc/sandiq/ПРОЕКТ-ОКРУЖЕНИЕ, не у root — ~/.sandiq/…)
        #[arg(long, value_name = "ПАПКА")]
        dir: Option<String>,
        /// Папка с docker-compose.yml: после каждого изменения там выполнится docker compose up -d
        #[arg(long, value_name = "ПАПКА")]
        compose: Option<String>,
        /// Не ставить и не обновлять Sandiq на сервере
        #[arg(long)]
        no_install: bool,
    },
    /// Серверы окружений и последняя отправка на них
    Ls {
        #[arg(value_name = "ОКРУЖЕНИЕ")]
        env: Option<String>,
    },
    /// Отправить переменные на серверы сейчас (без окружения — все)
    Push {
        #[arg(value_name = "ОКРУЖЕНИЕ")]
        env: Option<String>,
    },
    /// Перестать отправлять на сервер (файлы на нём остаются)
    Rm {
        #[arg(value_name = "ОКРУЖЕНИЕ")]
        env: String,
        #[arg(value_name = "СЕРВЕР")]
        host: String,
    },
}

pub fn run(ctx: &mut Ctx, paths: &Paths, command: Option<ServerCommand>) -> Result<()> {
    match command.unwrap_or(ServerCommand::Ls { env: None }) {
        ServerCommand::Add {
            env,
            host,
            port,
            dir,
            compose,
            no_install,
        } => add(ctx, paths, &env, &host, port, dir, compose, no_install),
        ServerCommand::Ls { env } => ls(ctx, paths, env.as_deref()),
        ServerCommand::Push { env } => {
            let vault = ctx.unlock(paths)?;
            let refs = match env {
                Some(e) => vec![EnvRef::parse(&e)?],
                None => servers::all(vault.db()).into_iter().map(|(r, _)| r).collect(),
            };
            if refs.is_empty() {
                println!("Серверов пока нет. Подключить: sandiq server add myapp/production root@203.0.113.5");
                return Ok(());
            }
            for r in &refs {
                if servers::servers(vault.db(), r)?.is_empty() {
                    bail!("у {r} нет серверов. Подключить: sandiq server add {r} root@203.0.113.5");
                }
            }
            push(&vault, &refs)
        }
        ServerCommand::Rm { env, host } => {
            let r = EnvRef::parse(&env)?;
            let mut vault = ctx.unlock(paths)?;
            let list = servers::servers(vault.db(), &r)?;
            let (gone, kept): (Vec<Server>, Vec<Server>) = list.into_iter().partition(|s| s.host == host || s.label() == host);
            let Some(s) = gone.first() else {
                bail!("у {r} нет сервера {host}. Список: sandiq server ls {r}");
            };
            vault.modify(|db| servers::set_servers(db, &r, &kept))?;
            vault.save()?;
            println!("{} больше не получает {r}.", s.label());
            println!(
                "Файлы на сервере остались ({}) — программа там работает с последними переменными. Удалить: ssh {}{} rm -r {}",
                s.dir,
                s.port.map(|p| format!("-p {p} ")).unwrap_or_default(),
                s.host,
                s.dir
            );
            crate::after_change(&mut vault)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn add(
    ctx: &mut Ctx,
    paths: &Paths,
    env: &str,
    host: &str,
    port: Option<u16>,
    dir: Option<String>,
    compose: Option<String>,
    no_install: bool,
) -> Result<()> {
    let r = EnvRef::parse(env)?;
    let mut vault = ctx.unlock(paths)?;
    if projects::find(vault.db(), &r).is_none() {
        bail!("окружения {r} нет. Сначала задайте переменные: sandiq env set {r} КЛЮЧ=значение (или sandiq env import .env {r})");
    }
    let mut list = servers::servers(vault.db(), &r)?;
    if list.iter().any(|s| s.host == host && s.port == port) {
        bail!("{host} уже получает {r}. Отправить сейчас: sandiq server push {r}");
    }
    // checked before connecting: a mistyped path should not reach the server
    let check = |p: &Option<String>| -> Result<()> {
        if let Some(p) = p {
            Server::new(host, p)?;
        }
        Ok(())
    };
    check(&dir)?;
    check(&compose)?;

    let ssh = Ssh { batch: false };
    eprintln!("Подключаюсь к {host}…");
    let probe = ssh.probe(host, port)?;
    let mine = env!("CARGO_PKG_VERSION");
    let bin = match probe.bin.clone() {
        Some(b) if probe.version.as_deref().is_some_and(|v| servers::version_at_least(v, mine)) => b,
        found if no_install => match found {
            Some(b) => {
                eprintln!(
                    "Внимание: на сервере sandiq {} — старее этого ({mine}); --watch там может не быть.",
                    probe.version.as_deref().unwrap_or("?")
                );
                b
            }
            None => bail!("на {host} нет команды sandiq. Уберите --no-install — Sandiq поставит её сам"),
        },
        found => {
            eprintln!(
                "{} sandiq {mine} на {host} ({})…",
                if found.is_some() { "Обновляю" } else { "Ставлю" },
                probe.os
            );
            ssh.install(host, port)?
        }
    };

    let dir = dir.unwrap_or_else(|| servers::default_dir(&r, probe.uid, &probe.home));
    let mut s = Server::new(host, &dir)?;
    s.port = port;
    s.compose = compose.map(|c| c.trim_end_matches('/').to_string());
    if !matches!(bin.as_str(), "/usr/local/bin/sandiq" | "/usr/bin/sandiq") {
        s.bin = Some(bin.clone());
    }

    let key = match projects::server_key(vault.db(), &r) {
        Some(k) => k,
        None => {
            let k = projects::new_server_key();
            vault.modify(|db| projects::set_server_key(db, &r, &k))?;
            k
        }
    };
    let sealed = servers::sealed(vault.db(), &r)?;
    let key_line = zeroize::Zeroizing::new(format!("{}\n", key.as_str()));
    ssh.upload(&s, KEY_FILE, key_line.as_bytes())?;
    ssh.upload(&s, ENV_FILE, &sealed)?;
    ssh.install_compose_script(&s)?;
    let names = ssh.verify(&s)?;

    list.push(s.clone());
    vault.modify(|db| servers::set_servers(db, &r, &list))?;
    vault.save()?;
    servers::note_push(vault.paths(), &r, &s, &Ok(String::new()));

    println!("Готово: {} получает {r} — {} на сервере, проверено.", s.label(), env::vars_ru(names.len()));
    println!("Папка на сервере: {} (только для владельца)", s.dir);
    println!();
    print_setup(&s, &bin, &names, probe.docker);
    crate::after_change(&mut vault)
}

/// How to start the program with the variables: once per server.
fn print_setup(s: &Server, bin: &str, names: &[String], docker: bool) {
    let file = format!("{}/{ENV_FILE}", s.dir);
    let key = format!("{}/{KEY_FILE}", s.dir);
    if let Some(dir) = &s.compose {
        println!("После каждого изменения Sandiq выполнит в {dir}: docker compose up -d —");
        println!("Compose пересоздаст контейнеры, у которых поменялись переменные. Осталось один раз");
        println!("перечислить их в docker-compose.yml у нужного сервиса:");
        println!();
        println!("    environment:");
        for n in names {
            println!("      - {n}");
        }
        println!();
        println!("Запускать Compose вручную — тоже с переменными: {}/compose up -d", s.dir);
        return;
    }
    println!("Осталось один раз запустить программу через Sandiq — тогда она сама перезапускается,");
    println!("когда вы меняете переменные:");
    println!();
    println!("  systemd (в [Service]):");
    println!("    Environment=SANDIQ_KEY_FILE={key}");
    println!("    ExecStart={bin} run --watch --file {file} -- <команда>");
    println!();
    println!("  pm2:");
    println!("    SANDIQ_KEY_FILE={key} pm2 start {bin} --name <имя> -- run --watch --file {file} -- <команда>");
    if docker {
        println!();
        println!("  Docker — в Dockerfile:");
        println!("    RUN wget -qO- https://github.com/doossee/sandiq/releases/latest/download/install.sh | sh");
        println!("    ENTRYPOINT [\"sandiq\", \"run\", \"--watch\", \"--file\", \"/run/sandiq/{ENV_FILE}\", \"--\"]");
        println!("  и у сервиса в docker-compose.yml (папку целиком, не файл):");
        println!("    volumes: [\"{}:/run/sandiq:ro\"]", s.dir);
        println!("    environment: [\"SANDIQ_KEY_FILE=/run/sandiq/{KEY_FILE}\"]");
        println!("  Или без изменений в образе: sandiq server add … --compose /папка/с/docker-compose.yml");
    }
    println!();
    println!("Подробнее: https://github.com/doossee/sandiq/blob/main/docs/servers.md");
}

fn ls(ctx: &mut Ctx, paths: &Paths, env: Option<&str>) -> Result<()> {
    let db = ctx.read_db(paths)?;
    let all = match env {
        Some(e) => {
            let r = EnvRef::parse(e)?;
            let list = servers::servers(&db, &r)?;
            vec![(r, list)]
        }
        None => servers::all(&db),
    };
    if all.iter().all(|(_, l)| l.is_empty()) {
        println!("Серверов пока нет. Подключить: sandiq server add myapp/production root@203.0.113.5");
        return Ok(());
    }
    let record = servers::record(paths);
    for (r, list) in &all {
        println!("{r}");
        for s in list {
            let last = record.get(&r.to_string()).and_then(|m| m.get(&s.label()));
            let when = match last {
                None => "ещё не отправлялось с этого компьютера".to_string(),
                Some(p) => {
                    let at = chrono::DateTime::parse_from_rfc3339(&p.at)
                        .map(|t| t.with_timezone(&chrono::Local).format("%d.%m %H:%M").to_string())
                        .unwrap_or_else(|_| p.at.clone());
                    match &p.error {
                        None => format!("отправлено {at}"),
                        Some(e) => format!("не отправлено {at}: {e}"),
                    }
                }
            };
            let mode = match &s.compose {
                Some(c) => format!(" · compose {c}"),
                None => String::new(),
            };
            println!("  {}  {}{mode} · {when}", s.label(), s.dir);
        }
    }
    Ok(())
}

/// Sends the environments to their servers; says how each went.
pub fn push(vault: &Vault, refs: &[EnvRef]) -> Result<()> {
    let ssh = Ssh { batch: false };
    let mut failed = Vec::new();
    for r in refs {
        let list = servers::servers(vault.db(), r)?;
        if list.is_empty() {
            continue;
        }
        let sealed = servers::sealed(vault.db(), r)?;
        for s in &list {
            let result = ssh.push(s, &sealed);
            servers::note_push(vault.paths(), r, s, &result);
            match &result {
                Ok(out) => {
                    eprintln!("→ {}: {r} отправлено{}", s.label(), if s.compose.is_some() { ", docker compose up -d" } else { "" });
                    for line in out.lines().filter(|l| !l.trim().is_empty()) {
                        eprintln!("  {line}");
                    }
                }
                Err(e) => {
                    eprintln!("→ {}: {r} не отправлено — {e}", s.label());
                    failed.push(r.to_string());
                }
            }
        }
    }
    if failed.is_empty() {
        return Ok(());
    }
    failed.dedup();
    Err(anyhow!(
        "изменения сохранены, но дошли не до всех серверов. Повторить: sandiq server push {}",
        failed.first().expect("one")
    ))
}

/// After a change of environments: their servers get the new variables.
pub fn push_after_change(vault: &Vault, refs: &[EnvRef]) -> Result<()> {
    let with_servers: Vec<EnvRef> = refs
        .iter()
        .filter(|r| servers::servers(vault.db(), r).is_ok_and(|l| !l.is_empty()))
        .cloned()
        .collect();
    if with_servers.is_empty() {
        return Ok(());
    }
    push(vault, &with_servers)
}

/// A new key: the servers get it first, then the file it opens.
pub fn rekey(vault: &Vault, r: &EnvRef) -> Result<()> {
    let list = servers::servers(vault.db(), r)?;
    if list.is_empty() {
        return Ok(());
    }
    let key = projects::server_key(vault.db(), r).ok_or_else(|| anyhow!("нет ключа {r}"))?;
    let line = zeroize::Zeroizing::new(format!("{}\n", key.as_str()));
    let ssh = Ssh { batch: false };
    let mut failed = 0;
    for s in &list {
        match ssh.upload(s, KEY_FILE, line.as_bytes()) {
            Ok(()) => eprintln!("→ {}: новый ключ на месте", s.label()),
            Err(e) => {
                eprintln!("→ {}: ключ не обновлён — {e}", s.label());
                failed += 1;
            }
        }
    }
    if failed > 0 {
        bail!("ключ дошёл не до всех серверов: там перестанут открываться новые файлы. Повторите: sandiq env seal {r} --new-key");
    }
    push(vault, std::slice::from_ref(r))
}
