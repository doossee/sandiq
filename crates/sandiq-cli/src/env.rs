//! `sandiq env …` and `sandiq run`: project environment variables kept in the
//! vault instead of `.env` files and HashiCorp Vault.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{anyhow, bail, Context, Result};
use clap::{Subcommand, ValueEnum};
use sandiq_core::{
    config::{Paths, Settings},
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
        /// Из запечатанного файла (ключ — в SANDIQ_KEY)
        #[arg(long, value_name = "ФАЙЛ", conflicts_with = "env")]
        file: Option<PathBuf>,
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
        /// В файл (права 600) вместо stdout; для -f github — дописать в файл
        /// ("$GITHUB_ENV") и скрыть значения в журнале Actions
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Из запечатанного файла (ключ — в SANDIQ_KEY)
        #[arg(long, value_name = "ФАЙЛ", conflicts_with = "env")]
        file: Option<PathBuf>,
    },
    /// Запечатать окружение для сервера или CI: отдельный файл со своим ключом
    ///
    /// Файл (по умолчанию проект-окружение.kdbx) зашифрован ключом окружения и
    /// без него бесполезен — его можно хранить в git проекта. Ключ создаётся
    /// при первом запечатывании и хранится в записи окружения; на сервере его
    /// передают в SANDIQ_KEY: `sandiq run --file myapp-production.kdbx -- ./server`.
    /// Мастер-пароль и остальная база на сервер не попадают.
    Seal {
        /// Окружения; если их несколько, следующее дополняет предыдущее, а ключ —
        /// у последнего
        #[arg(value_name = "ОКРУЖЕНИЕ")]
        envs: Vec<String>,
        /// Куда записать файл
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// Сменить ключ: прежний перестанет открывать новые файлы
        #[arg(long)]
        new_key: bool,
    },
    /// Ключ окружения для серверов (создаёт sandiq env seal)
    Key {
        env: Option<String>,
        /// В буфер обмена вместо stdout
        #[arg(short, long)]
        copy: bool,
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
/// The folder's `.sandiq.toml` (here or in a parent folder).
fn link_file() -> Result<Option<(PathBuf, toml::Table)>> {
    let mut dir = std::env::current_dir()?;
    loop {
        let file = dir.join(LINK_FILE);
        if file.is_file() {
            let text = std::fs::read_to_string(&file).with_context(|| file.display().to_string())?;
            let table: toml::Table = text.parse().map_err(|e| anyhow!("{}: {e}", file.display()))?;
            return Ok(Some((file, table)));
        }
        if !dir.pop() {
            return Ok(None);
        }
    }
}

pub fn linked() -> Result<Option<(PathBuf, Vec<EnvRef>)>> {
    let Some((file, table)) = link_file()? else { return Ok(None) };
    let names: Vec<String> = match table.get("env") {
        Some(toml::Value::String(s)) => vec![s.clone()],
        Some(toml::Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        None => return Ok(None),
        _ => bail!("{}: env = \"проект/окружение\" или список", file.display()),
    };
    let refs = names.iter().map(|n| EnvRef::parse(n)).collect::<Result<Vec<_>, _>>()?;
    if refs.is_empty() {
        bail!("{}: список env пуст", file.display());
    }
    Ok(Some((file, refs)))
}

/// `vault = "work"` in the folder's `.sandiq.toml`: the vault its commands use.
pub fn linked_vault() -> Result<Option<String>> {
    let Some((file, table)) = link_file()? else { return Ok(None) };
    match table.get("vault") {
        None => Ok(None),
        Some(toml::Value::String(v)) if !v.trim().is_empty() => Ok(Some(v.trim().to_string())),
        Some(_) => bail!("{}: vault = \"имя базы\"", file.display()),
    }
}

fn no_env_hint() -> anyhow::Error {
    anyhow!(
        "укажите окружение (например myapp/dev) или запомните его для этой папки: sandiq env link myapp/dev"
    )
}

/// The environments to read: those given, else the folder's link.
pub(crate) fn refs_to_read(given: &[String]) -> Result<Vec<EnvRef>> {
    if !given.is_empty() {
        return Ok(given.iter().map(|g| EnvRef::parse(g)).collect::<Result<_, _>>()?);
    }
    linked()?.map(|(_, refs)| refs).ok_or_else(no_env_hint)
}

/// The one environment to change: the one given, else the folder's link
/// (which must name exactly one).
pub(crate) fn ref_to_change(given: Option<&str>) -> Result<EnvRef> {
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

/// Where variables come from: the database, or a sealed file on a server.
enum Source<'a> {
    Vault(&'a [String]),
    File(PathBuf),
}

/// `--file`, else environments named explicitly, else `SANDIQ_FILE`, else
/// the folder's link.
fn source<'a>(envs: &'a [String], file: Option<PathBuf>) -> Source<'a> {
    match file {
        Some(f) => Source::File(f),
        None if !envs.is_empty() => Source::Vault(envs),
        None => match std::env::var_os(SEALED_FILE_VAR).filter(|f| !f.is_empty()) {
            Some(f) => Source::File(f.into()),
            None => Source::Vault(envs),
        },
    }
}

/// Environment variables a server passes the sealed file and its key in.
pub const SEALED_FILE_VAR: &str = "SANDIQ_FILE";
const KEY_VAR: &str = "SANDIQ_KEY";
const KEY_FILE_VAR: &str = "SANDIQ_KEY_FILE";

/// The key of a sealed file: `SANDIQ_KEY`, else the file named in
/// `SANDIQ_KEY_FILE` (Docker and Kubernetes secrets, systemd credentials),
/// else a hidden prompt on a terminal.
fn sealed_key() -> Result<Zeroizing<String>> {
    if let Some(k) = std::env::var_os(KEY_VAR).filter(|k| !k.is_empty()) {
        return Ok(Zeroizing::new(k.to_string_lossy().trim().to_string()));
    }
    if let Some(f) = std::env::var_os(KEY_FILE_VAR).filter(|f| !f.is_empty()) {
        let text = Zeroizing::new(std::fs::read_to_string(&f).with_context(|| format!("{KEY_FILE_VAR}: {}", Path::new(&f).display()))?);
        return Ok(Zeroizing::new(text.trim().to_string()));
    }
    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
        return prompt::secret("Ключ файла: ");
    }
    bail!("нет ключа: задайте {KEY_VAR} (или {KEY_FILE_VAR} — путь к файлу с ключом)")
}

pub(crate) fn open_file(file: &Path) -> Result<(Vec<String>, BTreeMap<String, String>)> {
    let meta = std::fs::metadata(file).with_context(|| file.display().to_string())?;
    if meta.len() > 16 << 20 {
        bail!("{}: больше 16 МБ — это не запечатанное окружение", file.display());
    }
    let bytes = std::fs::read(file).with_context(|| file.display().to_string())?;
    let key = sealed_key()?;
    projects::open_sealed(&bytes, &key).with_context(|| file.display().to_string())
}

/// The variables to use and the names of their environments.
fn load(ctx: &mut Ctx, paths: &Paths, from: Source) -> Result<(Vec<String>, BTreeMap<String, String>)> {
    match from {
        Source::File(f) => open_file(&f),
        Source::Vault(envs) => {
            let refs = refs_to_read(envs)?;
            let db = ctx.read_db(paths)?;
            let vars = merged(&db, &refs)?;
            Ok((refs.iter().map(|r| r.to_string()).collect(), vars))
        }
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
        EnvCommand::Show { env, reveal, file } => {
            let (names, vars) = load(ctx, paths, source(env.as_slice(), file))?;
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
        EnvCommand::Export {
            env,
            format,
            output,
            file,
        } => {
            let (_, vars) = load(ctx, paths, source(env.as_slice(), file))?;
            let vars: Vec<(String, String)> = vars.into_iter().collect();
            let text = Zeroizing::new(projects::render(&vars, format.into())?);
            match output {
                Some(file) if matches!(format, ExportFormat::Github) => {
                    // $GITHUB_ENV collects the whole step: append, and hide the
                    // values in the job's log first
                    use std::io::Write;
                    let mut out = std::io::stdout().lock();
                    for line in github_masks(&vars) {
                        writeln!(out, "{line}")?;
                    }
                    out.flush()?;
                    append_private(&file, text.as_bytes())?;
                    eprintln!("Переменные добавлены в {}: {}.", file.display(), vars_ru(vars.len()));
                }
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
            let vault = match &ctx.link_vault {
                Some(v) => format!("vault = {}\n", toml::Value::String(v.clone())),
                None => String::new(),
            };
            let text = format!(
                "# Окружение Sandiq для этой папки: `sandiq run -- <команда>` запустит команду\n\
                 # с его переменными. Секретов здесь нет — файл можно хранить в git.\n\
                 {vault}env = {value}\n"
            );
            std::fs::write(&file, text).with_context(|| file.display().to_string())?;
            let names: Vec<String> = refs.iter().map(|r| r.to_string()).collect();
            match &ctx.link_vault {
                Some(v) => println!("{}: {} (база {v})", file.display(), names.join(" + ")),
                None => println!("{}: {}", file.display(), names.join(" + ")),
            }
            println!("Теперь в этой папке: sandiq run -- <команда>");
            Ok(())
        }
        EnvCommand::Seal { envs, output, new_key } => seal(ctx, paths, &envs, output, new_key),
        EnvCommand::Key { env, copy } => {
            let r = ref_to_change(env.as_deref())?;
            let db = ctx.read_db(paths)?;
            if projects::find(&db, &r).is_none() {
                return Err(sandiq_core::Error::NotFound(format!("окружение {r}")).into());
            }
            let key = projects::server_key(&db, &r)
                .ok_or_else(|| anyhow!("у {r} ещё нет ключа — его создаст sandiq env seal {r}"))?;
            drop(db);
            crate::output_secret(&Settings::load(paths)?, &key, copy, "ключ для серверов")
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
    after_change(vault)?;
    crate::servers::push_after_change(vault, std::slice::from_ref(r))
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
    after_change(&mut vault)?;
    let changed: Vec<EnvRef> = targets
        .iter()
        .zip(&changes)
        .filter(|(_, c)| !c.is_empty())
        .map(|((r, _), _)| r.clone())
        .collect();
    crate::servers::push_after_change(&vault, &changed)
}

fn seal(ctx: &mut Ctx, paths: &Paths, envs: &[String], output: Option<PathBuf>, new_key: bool) -> Result<()> {
    let refs = refs_to_read(envs)?;
    let last = refs.last().expect("at least one").clone();
    let mut vault = ctx.unlock(paths)?;
    let vars: Vec<(String, String)> = merged(vault.db(), &refs)?.into_iter().collect();
    let (key, created) = match projects::server_key(vault.db(), &last) {
        Some(k) if !new_key => (k, false),
        _ => {
            let k = projects::new_server_key();
            vault.modify(|db| projects::set_server_key(db, &last, &k))?;
            vault.save()?;
            (k, true)
        }
    };
    let file = output.unwrap_or_else(|| PathBuf::from(format!("{}-{}.kdbx", last.project.replace('/', "-"), last.env)));
    let bytes = projects::seal(&last, &vars, &key)?;
    sandiq_core::store::write_atomic(&file, &bytes).with_context(|| file.display().to_string())?;
    let names: Vec<String> = refs.iter().map(|r| r.to_string()).collect();
    println!("{}: {} из {}.", file.display(), vars_ru(vars.len()), names.join(" + "));
    println!("Файл зашифрован ключом {last} — без ключа он бесполезен, его можно хранить в git проекта.");
    if created {
        let servers = sandiq_core::servers::servers(vault.db(), &last)?;
        if new_key && servers.is_empty() {
            println!("Ключ сменён: прежний не откроет этот файл. Замените SANDIQ_KEY на серверах и в CI.");
        } else if new_key {
            println!("Ключ сменён: прежний не откроет этот файл. Серверы из sandiq server получат новый сами;");
            println!("в CI и на остальных серверах замените SANDIQ_KEY.");
        }
        println!("Ключ для сервера: sandiq env key {last} --copy — передайте его как SANDIQ_KEY.");
        after_change(&mut vault)?;
        if new_key {
            crate::servers::rekey(&vault, &last)?;
        }
    } else {
        println!("Ключ прежний: на серверах ничего менять не нужно.");
    }
    println!("На сервере: sandiq run --file {} -- <команда>", file.display());
    Ok(())
}

/// `::add-mask::` commands hiding the values in a GitHub Actions log. Lines
/// shorter than 4 characters (ports, flags) are left visible: masking them
/// would hide every "1" in the log.
fn github_masks(vars: &[(String, String)]) -> Vec<String> {
    let mut out = Vec::new();
    for (_, v) in vars {
        for line in v.lines() {
            let line = line.trim();
            if line.chars().count() >= 4 {
                let escaped = line.replace('%', "%25").replace('\r', "%0D").replace('\n', "%0A");
                out.push(format!("::add-mask::{escaped}"));
            }
        }
    }
    out
}

/// Appends to a file, creating it with mode 600.
fn append_private(path: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(path).with_context(|| path.display().to_string())?;
    f.write_all(bytes)?;
    f.flush()?;
    Ok(())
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
pub fn run_command(ctx: &mut Ctx, paths: &Paths, envs: &[String], file: Option<PathBuf>, watch: bool, command: &[String]) -> Result<()> {
    let Some((program, args)) = command.split_first() else {
        bail!("укажите команду после --: sandiq run myapp/dev -- npm start");
    };
    if watch {
        return match source(envs, file) {
            Source::File(f) => crate::watch::supervise(&f, program, args),
            Source::Vault(_) => bail!("--watch следит за запечатанным файлом: sandiq run --watch --file env.kdbx -- <команда>"),
        };
    }
    let (_, vars) = load(ctx, paths, source(envs, file))?;
    let mut cmd = std::process::Command::new(program);
    // the key opens the file, the command does not need it
    cmd.args(args).env_remove(KEY_VAR).env_remove(KEY_FILE_VAR).envs(&vars);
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
        let masks = github_masks(&[
            ("PORT".into(), "3000".into()),
            ("DEBUG".into(), "1".into()),
            ("KEY".into(), "-----BEGIN KEY-----\nabc%def\n-----END KEY-----\n".into()),
        ]);
        assert_eq!(
            masks,
            vec![
                "::add-mask::3000",
                "::add-mask::-----BEGIN KEY-----",
                "::add-mask::abc%25def",
                "::add-mask::-----END KEY-----"
            ]
        );
    }
}
