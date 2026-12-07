//! `sandiq env …` and `sandiq run`: project environment variables kept in the
//! vault instead of `.env` files and HashiCorp Vault.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{anyhow, bail, Context, Result};
use clap::{Subcommand, ValueEnum};
use sandiq_core::{
    config::Paths,
    hashivault,
    keepass::Database,
    model,
    projects::{self, Changes, EnvRef, Format, Mode},
    Vault,
};
use zeroize::Zeroizing;

use crate::{after_change, prompt, Ctx};

/// The per-folder link: `env = "myapp/dev"` (or a list, merged in order).
pub const LINK_FILE: &str = ".sandiq.toml";

#[derive(Subcommand)]
pub enum EnvCommand {
    /// Список проектов и окружений
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Переменные окружения (значения скрыты без --reveal)
    Show {
        /// проект/окружение, например myapp/production
        env: Option<String>,
        #[arg(long)]
        reveal: bool,
    },
    /// Задать переменные: [ОКРУЖЕНИЕ] КЛЮЧ=значение …; КЛЮЧ=- спросит значение, не показывая его
    Set {
        #[arg(required = true, value_name = "[ОКРУЖЕНИЕ] КЛЮЧ=ЗНАЧЕНИЕ")]
        args: Vec<String>,
    },
    /// Удалить переменные: [ОКРУЖЕНИЕ] КЛЮЧ …
    Unset {
        #[arg(required = true, value_name = "[ОКРУЖЕНИЕ] КЛЮЧ")]
        args: Vec<String>,
    },
    /// Загрузить переменные из .env, из JSON или из HashiCorp Vault
    ///
    /// ИСТОЧНИК — файл .env (или JSON от `vault kv get -format=json`), либо
    /// vault:ПУТЬ — секрет в HashiCorp Vault (адрес и токен — из VAULT_ADDR и
    /// VAULT_TOKEN, как у программы vault). Путь с «/» на конце — вся папка:
    /// `sandiq env import vault:secret/myapp/ myapp` создаст окружение на
    /// каждый секрет в ней (secret/myapp/prod → myapp/prod).
    Import {
        source: String,
        /// Куда: проект/окружение (для папки Vault — проект)
        env: Option<String>,
        /// Заменить все переменные окружения (по умолчанию — добавить и обновить)
        #[arg(long)]
        replace: bool,
        /// Только показать, что изменится
        #[arg(long)]
        dry_run: bool,
    },
    /// Выгрузить переменные: в .env, для shell, JSON, Docker или GitHub Actions
    Export {
        env: Option<String>,
        #[arg(short, long, value_enum, default_value_t = ExportFormat::Dotenv)]
        format: ExportFormat,
        /// В файл (права 600) вместо stdout
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Запомнить окружение для этой папки: записывает .sandiq.toml (секретов в нём нет)
    Link {
        /// Одно или несколько окружений; следующее дополняет предыдущее
        #[arg(required = true)]
        envs: Vec<String>,
    },
    /// Удалить окружение (в корзину)
    Rm {
        env: String,
        #[arg(short, long)]
        yes: bool,
    },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ExportFormat {
    /// КЛЮЧ=значение, как в .env
    Dotenv,
    /// export КЛЮЧ='значение' — для eval "$(sandiq env export -f shell)"
    Shell,
    Json,
    /// docker run --env-file
    Docker,
    /// для >> "$GITHUB_ENV" в GitHub Actions
    Github,
}

impl From<ExportFormat> for Format {
    fn from(f: ExportFormat) -> Format {
        match f {
            ExportFormat::Dotenv => Format::Dotenv,
            ExportFormat::Shell => Format::Shell,
            ExportFormat::Json => Format::Json,
            ExportFormat::Docker => Format::Docker,
            ExportFormat::Github => Format::GithubEnv,
        }
    }
}

// ------------------------------------------------------------------ the folder link

/// `.sandiq.toml` in this folder or the nearest parent: its path and environments.
pub fn linked() -> Result<Option<(PathBuf, Vec<EnvRef>)>> {
    let mut dir = std::env::current_dir()?;
    loop {
        let file = dir.join(LINK_FILE);
        if file.is_file() {
            let text = std::fs::read_to_string(&file).with_context(|| file.display().to_string())?;
            let table: toml::Table = text.parse().map_err(|e| anyhow!("{}: {e}", file.display()))?;
            let names: Vec<String> = match table.get("env") {
                Some(toml::Value::String(s)) => vec![s.clone()],
                Some(toml::Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
                _ => bail!("{}: нет строки env = \"проект/окружение\"", file.display()),
            };
            let refs = names.iter().map(|n| EnvRef::parse(n)).collect::<Result<Vec<_>, _>>()?;
            if refs.is_empty() {
                bail!("{}: список env пуст", file.display());
            }
            return Ok(Some((file, refs)));
        }
        if !dir.pop() {
            return Ok(None);
        }
    }
}

fn no_env_hint() -> anyhow::Error {
    anyhow!(
        "укажите окружение (например myapp/dev) или запомните его для этой папки: sandiq env link myapp/dev"
    )
}

/// The environments to read: those given, else the folder's link.
fn refs_to_read(given: &[String]) -> Result<Vec<EnvRef>> {
    if !given.is_empty() {
        return Ok(given.iter().map(|g| EnvRef::parse(g)).collect::<Result<_, _>>()?);
    }
    linked()?.map(|(_, refs)| refs).ok_or_else(no_env_hint)
}

/// The one environment to change: the one given, else the folder's link
/// (which must name exactly one).
fn ref_to_change(given: Option<&str>) -> Result<EnvRef> {
    if let Some(g) = given {
        return Ok(EnvRef::parse(g)?);
    }
    match linked()? {
        Some((_, mut refs)) if refs.len() == 1 => Ok(refs.remove(0)),
        Some((file, _)) => bail!("в {} несколько окружений — укажите, какое менять", file.display()),
        None => Err(no_env_hint()),
    }
}

/// Variable arguments may start with the environment: it has a «/» and no «=».
fn split_ref(args: &[String]) -> (Option<&str>, &[String]) {
    match args.first() {
        Some(a) if a.contains('/') && !a.contains('=') => (Some(a.as_str()), &args[1..]),
        _ => (None, args),
    }
}

fn merged(db: &Database, refs: &[EnvRef]) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for r in refs {
        out.extend(projects::vars(db, r)?);
    }
    Ok(out)
}

// ------------------------------------------------------------------ commands

pub fn run_env(ctx: &mut Ctx, paths: &Paths, command: Option<EnvCommand>) -> Result<()> {
    match command.unwrap_or(EnvCommand::Ls { json: false }) {
        EnvCommand::Ls { json } => {
            let db = ctx.read_db(paths)?;
            let list = projects::list(&db);
            if json {
                println!("{}", serde_json::to_string_pretty(&list)?);
                return Ok(());
            }
            if list.is_empty() {
                println!("Окружений пока нет. Перенесите .env: sandiq env import .env myapp/dev");
                return Ok(());
            }
            let width = list.iter().map(|e| e.project.chars().count() + e.env.chars().count() + 1).max().unwrap_or(0);
            for e in &list {
                let name = format!("{}/{}", e.project, e.env);
                println!("{name:<width$}  {}", vars_ru(e.vars));
            }
            Ok(())
        }
        EnvCommand::Show { env, reveal } => {
            let refs = refs_to_read(env.as_slice())?;
            let db = ctx.read_db(paths)?;
            let vars = merged(&db, &refs)?;
            drop(db);
            let names: Vec<String> = refs.iter().map(|r| r.to_string()).collect();
            eprintln!("{} — {}", names.join(" + "), vars_ru(vars.len()));
            for (k, v) in &vars {
                if reveal {
                    println!("{k}={v}");
                } else if v.is_empty() {
                    println!("{k}=");
                } else {
                    println!("{k}=••••••");
                }
            }
            if !reveal && !vars.is_empty() {
                eprintln!("Значения: --reveal");
            }
            Ok(())
        }
        EnvCommand::Set { args } => {
            let (given, pairs) = split_ref(&args);
            let r = ref_to_change(given)?;
            if pairs.is_empty() {
                bail!("укажите переменные: КЛЮЧ=значение (или КЛЮЧ=-, чтобы ввести значение скрыто)");
            }
            // the master password comes first on stdin, then the values
            let mut vault = ctx.unlock(paths)?;
            let mut vars: Vec<(String, String)> = Vec::new();
            for p in pairs {
                let Some((k, v)) = p.split_once('=') else {
                    bail!("«{p}»: нужно КЛЮЧ=значение");
                };
                let k = k.trim().to_string();
                let v = if v == "-" {
                    ctx.read_value(&format!("{k}: "))?
                } else {
                    Zeroizing::new(v.to_string())
                };
                vars.push((k, v.to_string()));
            }
            commit(&mut vault, &r, |db| projects::set(db, &r, &vars, Mode::Merge))
        }
        EnvCommand::Unset { args } => {
            let (given, names) = split_ref(&args);
            let r = ref_to_change(given)?;
            if names.is_empty() {
                bail!("укажите, какие переменные удалить");
            }
            let names = names.to_vec();
            write(ctx, paths, &r, false, |db| projects::unset(db, &r, &names))
        }
        EnvCommand::Import {
            source,
            env,
            replace,
            dry_run,
        } => import(ctx, paths, &source, env.as_deref(), replace, dry_run),
        EnvCommand::Export { env, format, output } => {
            let refs = refs_to_read(env.as_slice())?;
            let db = ctx.read_db(paths)?;
            let vars: Vec<(String, String)> = merged(&db, &refs)?.into_iter().collect();
            drop(db);
            let text = Zeroizing::new(projects::render(&vars, format.into())?);
            match output {
                Some(file) => {
                    sandiq_core::store::write_atomic(&file, text.as_bytes())?;
                    eprintln!("Записано в {} ({}). Не добавляйте этот файл в git.", file.display(), vars_ru(vars.len()));
                }
                None => {
                    use std::io::Write;
                    let mut out = std::io::stdout().lock();
                    out.write_all(text.as_bytes())?;
                    out.flush()?;
                }
            }
            Ok(())
        }
        EnvCommand::Link { envs } => {
            let refs = envs.iter().map(|e| EnvRef::parse(e)).collect::<Result<Vec<_>, _>>()?;
            let file = std::env::current_dir()?.join(LINK_FILE);
            let value = if refs.len() == 1 {
                toml::Value::String(refs[0].to_string())
            } else {
                toml::Value::Array(refs.iter().map(|r| toml::Value::String(r.to_string())).collect())
            };
            let text = format!(
                "# Окружение Sandiq для этой папки: `sandiq run -- <команда>` запустит команду\n\
                 # с его переменными. Секретов здесь нет — файл можно хранить в git.\n\
                 env = {value}\n"
            );
            std::fs::write(&file, text).with_context(|| file.display().to_string())?;
            let names: Vec<String> = refs.iter().map(|r| r.to_string()).collect();
            println!("{}: {}", file.display(), names.join(" + "));
            println!("Теперь в этой папке: sandiq run -- <команда>");
            Ok(())
        }
        EnvCommand::Rm { env, yes } => {
            let r = EnvRef::parse(&env)?;
            let mut vault = ctx.unlock(paths)?;
            let id = projects::find(vault.db(), &r).ok_or_else(|| anyhow!(sandiq_core::Error::NotFound(format!("окружение {r}"))))?;
            if !yes && !prompt::confirm(&format!("Удалить окружение {r} (в корзину)?"))? {
                return Ok(());
            }
            vault.modify(|db| model::delete_entry(db, id))?;
            vault.save()?;
            println!("Окружение {r} в корзине. Вернуть: sandiq restore {}", id.uuid());
            after_change(&mut vault)
        }
    }
}

/// Applies a change to one environment, prints it, saves and syncs.
fn write(
    ctx: &mut Ctx,
    paths: &Paths,
    r: &EnvRef,
    dry_run: bool,
    change: impl FnOnce(&mut Database) -> sandiq_core::Result<Changes>,
) -> Result<()> {
    if dry_run {
        let mut db = ctx.read_db(paths)?;
        let c = change(&mut db)?;
        print_changes(r, &c, true);
        return Ok(());
    }
    let mut vault = ctx.unlock(paths)?;
    commit(&mut vault, r, change)
}

fn commit(vault: &mut Vault, r: &EnvRef, change: impl FnOnce(&mut Database) -> sandiq_core::Result<Changes>) -> Result<()> {
    let c = vault.modify(change)?;
    print_changes(r, &c, false);
    if c.is_empty() {
        return Ok(());
    }
    vault.save()?;
    after_change(vault)
}

fn import(ctx: &mut Ctx, paths: &Paths, source: &str, env: Option<&str>, replace: bool, dry_run: bool) -> Result<()> {
    let mode = if replace { Mode::Replace } else { Mode::Merge };
    if let Some(path) = source.strip_prefix("vault:") {
        let client = hashivault::Client::from_env()?;
        if path.ends_with('/') {
            // a folder: an environment per secret, below the project
            let project = match env {
                Some(p) => p.trim().trim_matches('/').to_string(),
                None => path
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .filter(|p| !p.is_empty())
                    .ok_or_else(|| anyhow!("укажите проект: sandiq env import {source} myapp"))?
                    .to_string(),
            };
            let secrets = client.read_tree(path)?;
            let targets = secrets
                .into_iter()
                .map(|(rel, vars)| Ok((EnvRef::parse(&format!("{project}/{rel}"))?, vars)))
                .collect::<Result<Vec<_>>>()?;
            return import_many(ctx, paths, &targets, mode, dry_run);
        }
        let r = match env {
            Some(e) => EnvRef::parse(e)?,
            None => default_ref_for_vault_path(path).or_else(|_| ref_to_change(None))?,
        };
        let vars = client.read(path)?;
        return write(ctx, paths, &r, dry_run, |db| projects::set(db, &r, &vars, mode));
    }

    let file = Path::new(source);
    let r = ref_to_change(env).map_err(|_| anyhow!("укажите, куда загрузить: sandiq env import {source} myapp/dev"))?;
    let bytes = Zeroizing::new(std::fs::read(file).with_context(|| file.display().to_string())?);
    if bytes.len() > 4 << 20 {
        bail!("{}: файл больше 4 МБ — это не похоже на .env", file.display());
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| anyhow!("{}: файл не в UTF-8", file.display()))?;
    let json = text.trim_start_matches('\u{feff}').trim_start().starts_with('{');
    let vars = if json {
        projects::vars_from_json(text)?
    } else {
        projects::parse_dotenv(text)?
    };
    if vars.is_empty() {
        bail!("{}: переменных не найдено", file.display());
    }
    write(ctx, paths, &r, dry_run, |db| projects::set(db, &r, &vars, mode))?;
    if !dry_run && file.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".env")) {
        eprintln!(
            "Теперь {} можно удалить и запускать так: sandiq run {r} -- <команда>",
            file.display()
        );
    }
    Ok(())
}

/// `secret/myapp/prod` → `myapp/prod`: the path below the mount (its first
/// part), the same names a folder import gives.
fn default_ref_for_vault_path(path: &str) -> Result<EnvRef> {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    if parts.len() < 3 {
        bail!("укажите, куда загрузить: sandiq env import vault:{path} myapp/prod");
    }
    Ok(EnvRef::parse(&parts[1..].join("/"))?)
}

fn import_many(ctx: &mut Ctx, paths: &Paths, targets: &[(EnvRef, Vec<(String, String)>)], mode: Mode, dry_run: bool) -> Result<()> {
    if dry_run {
        let mut db = ctx.read_db(paths)?;
        for (r, vars) in targets {
            print_changes(r, &projects::set(&mut db, r, vars, mode)?, true);
        }
        return Ok(());
    }
    let mut vault = ctx.unlock(paths)?;
    let changes = vault.modify(|db| {
        targets
            .iter()
            .map(|(r, vars)| projects::set(db, r, vars, mode))
            .collect::<sandiq_core::Result<Vec<_>>>()
    })?;
    for ((r, _), c) in targets.iter().zip(&changes) {
        print_changes(r, c, false);
    }
    if changes.iter().all(Changes::is_empty) {
        return Ok(());
    }
    vault.save()?;
    after_change(&mut vault)
}

fn print_changes(r: &EnvRef, c: &Changes, dry_run: bool) {
    if c.is_empty() {
        println!("{r}: без изменений");
        return;
    }
    let mut parts = Vec::new();
    for (names, verb) in [(&c.added, "добавлены"), (&c.changed, "изменены"), (&c.removed, "удалены")] {
        if !names.is_empty() {
            parts.push(format!("{verb} {}", names.join(", ")));
        }
    }
    if c.unchanged > 0 {
        parts.push(format!("без изменений {}", c.unchanged));
    }
    let head = match (c.created, dry_run) {
        (true, true) => format!("Будет создано окружение {r}"),
        (true, false) => format!("Новое окружение {r}"),
        (false, true) => format!("{r} (будет)"),
        (false, false) => r.to_string(),
    };
    println!("{head}: {}.", parts.join("; "));
}

pub fn vars_ru(n: usize) -> String {
    let word = match (n % 10, n % 100) {
        (1, m) if m != 11 => "переменная",
        (2..=4, m) if !(12..=14).contains(&m) => "переменные",
        _ => "переменных",
    };
    format!("{n} {word}")
}

/// `sandiq run [ОКРУЖЕНИЕ…] -- команда`: the command with the variables added
/// to the current environment (they win over variables already set).
pub fn run_command(ctx: &mut Ctx, paths: &Paths, envs: &[String], command: &[String]) -> Result<()> {
    let Some((program, args)) = command.split_first() else {
        bail!("укажите команду после --: sandiq run myapp/dev -- npm start");
    };
    let refs = refs_to_read(envs)?;
    let db = ctx.read_db(paths)?;
    let vars = merged(&db, &refs)?;
    drop(db);
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).envs(&vars);
    drop(vars);
    let not_found = |e: std::io::Error| {
        if e.kind() == std::io::ErrorKind::NotFound {
            anyhow!("команда «{program}» не найдена")
        } else {
            anyhow!("не удалось запустить «{program}»: {e}")
        }
    };
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // replaces this process: signals and the exit code are the command's own
        Err(not_found(cmd.exec()))
    }
    #[cfg(not(unix))]
    {
        let status = cmd.status().map_err(not_found)?;
        std::process::exit(status.code().unwrap_or(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        let args: Vec<String> = ["myapp/dev", "A=1", "B=x/y"].iter().map(|s| s.to_string()).collect();
        let (r, rest) = split_ref(&args);
        assert_eq!(r, Some("myapp/dev"));
        assert_eq!(rest.len(), 2);
        let args: Vec<String> = ["URL=https://x/y"].iter().map(|s| s.to_string()).collect();
        assert_eq!(split_ref(&args).0, None);
        assert_eq!(default_ref_for_vault_path("secret/myapp/prod").unwrap().to_string(), "myapp/prod");
        assert_eq!(default_ref_for_vault_path("secret/shop/api/prod").unwrap().to_string(), "shop/api/prod");
        assert!(default_ref_for_vault_path("secret/prod").is_err());
        assert_eq!(vars_ru(1), "1 переменная");
        assert_eq!(vars_ru(3), "3 переменные");
        assert_eq!(vars_ru(11), "11 переменных");
        assert_eq!(vars_ru(22), "22 переменные");
    }
}
