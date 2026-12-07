//! `sandiq vault …`: several vaults on one computer (sandiq_core::vaults) and
//! which one a command uses: `--vault` / `SANDIQ_VAULT`, then `vault = "…"` in
//! the folder's `.sandiq.toml`, then the current one (`sandiq vault use`).

use std::path::PathBuf;

use anyhow::{anyhow, bail, Result};
use clap::Subcommand;
use serde_json::json;
use sandiq_core::{
    config::{Paths, RemoteConfig, Settings},
    github::{self, TokenStore},
    model,
    repo::Repo,
    vaults::{self, Registry, VaultInfo, MAIN},
    Vault,
};

use crate::{agent, env, Ctx};

#[derive(Subcommand)]
pub(crate) enum VaultCommand {
    /// Базы на этом компьютере
    Ls {
        #[arg(long)]
        json: bool,
    },
    /// Сделать базу текущей: её будут открывать команды sandiq и приложение
    Use { vault: String },
    /// Создать ещё одну базу — со своим файлом и своим мастер-паролем
    ///
    /// По умолчанию она синхронизируется через тот же репозиторий, что и
    /// текущая, в своей ветке (например, work): на GitHub ничего настраивать
    /// не нужно. Для базы, которую вы дадите команде, укажите отдельный
    /// репозиторий (--repo): доступ к нему не откроет ваши другие базы.
    New {
        /// Название: «Работа», «Семья», «Client ACME»
        name: String,
        /// Короткое имя для --vault и ветки git (по умолчанию — из названия)
        #[arg(long)]
        id: Option<String>,
        /// Отдельный репозиторий GitHub: owner/repo
        #[arg(long)]
        repo: Option<String>,
        /// Любой git-адрес вместо GitHub (file://, https://…)
        #[arg(long, conflicts_with = "repo")]
        remote: Option<String>,
        /// Без синхронизации: база только на этом компьютере
        #[arg(long, conflicts_with_all = ["repo", "remote"])]
        local: bool,
        /// Начать с существующего файла .kdbx
        #[arg(long)]
        import: Option<PathBuf>,
    },
    /// Подключить базу, созданную на другом компьютере
    ///
    /// Без имени — показать, какие базы есть в репозитории.
    Clone {
        /// Короткое имя базы (ветка в репозитории), например work
        id: Option<String>,
        /// Репозиторий GitHub (по умолчанию — тот же, что у текущей базы)
        #[arg(long)]
        repo: Option<String>,
        /// Любой git-адрес вместо GitHub
        #[arg(long, conflicts_with = "repo")]
        remote: Option<String>,
        /// Название на этом компьютере (по умолчанию — записанное в самой базе)
        #[arg(long)]
        name: Option<String>,
    },
    /// Переименовать базу
    Rename { vault: String, name: String },
    /// Убрать базу с этого компьютера (копия на GitHub остаётся)
    Rm {
        vault: String,
        #[arg(long)]
        yes: bool,
    },
}

/// The vault a command works with.
pub(crate) struct Chosen {
    pub registry: Registry,
    pub info: VaultInfo,
    pub paths: Paths,
}

/// `--vault` / `SANDIQ_VAULT`, else `vault = "…"` in `.sandiq.toml` (when
/// `use_folder`), else the current vault.
pub(crate) fn choose(flag: Option<&str>, use_folder: bool) -> Result<Chosen> {
    let registry = Registry::from_env()?;
    let wanted = match flag.map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => Some(f.to_string()),
        None if use_folder => env::linked_vault()?,
        None => None,
    };
    let info = match wanted {
        Some(w) => registry.find(&w)?.clone(),
        None => registry.current().clone(),
    };
    let paths = registry.paths(&info.id);
    Ok(Chosen { registry, info, paths })
}

pub(crate) fn run(ctx: &mut Ctx, chosen: Chosen, command: Option<VaultCommand>) -> Result<()> {
    let Chosen { mut registry, info, paths } = chosen;
    match command.unwrap_or(VaultCommand::Ls { json: false }) {
        VaultCommand::Ls { json } => list(&registry, json),
        VaultCommand::Use { vault } => {
            registry.set_current(&vault)?;
            registry.save()?;
            let now = registry.current();
            println!("Текущая база: {}", label(now));
            if !registry.paths(&now.id).is_initialized() {
                println!("Её ещё нет на этом компьютере: sandiq init или sandiq vault clone {}", now.id);
            }
            Ok(())
        }
        VaultCommand::New { name, id, repo, remote, local, import } => {
            let base = Settings::load(&paths)?;
            let explicit = repo.or(remote).map(|r| RemoteConfig::parse(&r)).transpose()?;
            let new = registry.add(&name, id.as_deref())?;
            // by default: the current vault's repository, a branch of its own
            let remote = if local { None } else { explicit.or_else(|| vaults::default_remote(&base, &new.id)) };
            let new_paths = registry.paths(&new.id);
            let made = create(ctx, &new, &new_paths, vaults::settings_for_new(&base, remote), import);
            let mut vault = match made {
                Ok(v) => v,
                Err(e) => {
                    let _ = registry.remove(&new.id);
                    return Err(e);
                }
            };
            registry.set_current(&new.id)?;
            registry.save()?;
            println!("База «{}» создана и стала текущей: {}", new.name, new_paths.db_file().display());
            match &vault.settings().remote {
                Some(r) => println!("Синхронизация: {}", where_synced(r)),
                None => println!("Синхронизации нет (подключить: sandiq remote owner/repo)."),
            }
            println!("Вернуться к прежней: sandiq vault use {}", info.id);
            crate::print_recovery_notice();
            if vault.settings().remote.is_some() {
                crate::cmd_sync(ctx, &mut vault)?;
            }
            Ok(())
        }
        VaultCommand::Clone { id, repo, remote, name } => {
            let url = match repo.or(remote) {
                Some(r) => RemoteConfig::parse(&r)?.url,
                None => Settings::load(&paths)?
                    .remote
                    .map(|r| r.url)
                    .ok_or_else(|| anyhow!("у текущей базы нет репозитория: укажите --repo owner/repo"))?,
            };
            let shown = RemoteConfig { url: url.clone(), branch: MAIN.into() }.github_slug().unwrap_or(url.clone());
            let Some(id) = id else {
                let found = vaults::remote_vaults(&url)?;
                if found.is_empty() {
                    println!("В {shown} баз нет.");
                    return Ok(());
                }
                println!("Базы в {shown}:");
                for b in &found {
                    let here = registry.list().iter().find(|v| connected_to(&registry, v, &url, b));
                    match here {
                        Some(v) => println!("  {b:<20} подключена: {}", v.name),
                        None => println!("  {b}"),
                    }
                }
                println!("Подключить: sandiq vault clone <имя>");
                return Ok(());
            };
            let id = id.trim().to_string();
            if !vaults::valid_id(&id) {
                bail!("имя базы — латинские буквы, цифры и «-», например work");
            }
            if let Some(v) = registry.list().iter().find(|v| connected_to(&registry, v, &url, &id)) {
                bail!("эта база уже подключена: {}", label(v));
            }
            let on_github = url.starts_with("https://github.com/");
            if on_github && TokenStore::load().is_none() {
                bail!("сначала войдите: sandiq login");
            }
            // the main branch of a repository becomes main here, if main is free
            let local_id = if registry.get(&id).is_some() || id == MAIN { None } else { Some(id.as_str()) };
            let new = registry.add(name.as_deref().unwrap_or(&id), local_id)?;
            let new_paths = registry.paths(&new.id);
            let mut settings = vaults::settings_for_new(&Settings::load(&paths)?, None);
            settings.remote = Some(RemoteConfig { url, branch: id.clone() });
            let pw = ctx.read_secret(&format!("Мастер-пароль базы {id}: "))?;
            let vault = match Vault::clone_remote(new_paths.clone(), settings, &github::git_auth(), &pw) {
                Ok(v) => v,
                Err(e) => {
                    let _ = registry.remove(&new.id);
                    return Err(e.into());
                }
            };
            if name.is_none() {
                if let Some(n) = vault.name_in_file() {
                    let _ = registry.rename(&new.id, n);
                }
            }
            registry.set_current(&new.id)?;
            registry.save()?;
            let now = registry.current();
            println!(
                "Готово: «{}», {}. Она стала текущей; вернуться: sandiq vault use {}",
                now.name,
                entries_ru(model::list_entries(vault.db(), false).len()),
                info.id
            );
            Ok(())
        }
        VaultCommand::Rename { vault, name } => {
            let target = registry.find(&vault)?.clone();
            registry.rename(&target.id, &name)?;
            registry.save()?;
            let now = registry.get(&target.id).expect("renamed").clone();
            println!("Теперь: {}", label(&now));
            Ok(())
        }
        VaultCommand::Rm { vault, yes } => {
            let target = registry.find(&vault)?.clone();
            if target.id == MAIN {
                bail!("основную базу убрать нельзя — только переименовать");
            }
            let target_paths = registry.paths(&target.id);
            let settings = Settings::load(&target_paths)?;
            let pending = settings.remote.as_ref().and_then(|r| {
                Repo::open(&target_paths.repo_dir(), &r.branch).ok().map(|repo| repo.pending_commits())
            });
            let only_here = target_paths.is_initialized() && (settings.remote.is_none() || pending.unwrap_or(0) > 0);
            if !yes {
                if only_here {
                    bail!(
                        "в «{}» есть изменения, которых нет на GitHub, — они пропадут. Сначала sandiq --vault {} sync; убрать всё равно: --yes",
                        target.name,
                        target.id
                    );
                }
                let question = format!(
                    "Убрать «{}» с этого компьютера? Копия на GitHub останется. [y/N] ",
                    target.name
                );
                if !crate::prompt::confirm(&question)? {
                    println!("Отменено.");
                    return Ok(());
                }
            }
            agent::stop(&target_paths);
            registry.remove(&target.id)?;
            registry.save()?;
            println!("База «{}» убрана с этого компьютера. Текущая: {}", target.name, label(registry.current()));
            if let Some(r) = settings.remote.as_ref().filter(|_| !only_here) {
                println!("Подключить снова: sandiq vault clone {} --repo {}", r.branch, shown_repo(r));
            }
            Ok(())
        }
    }
}

fn create(ctx: &mut Ctx, info: &VaultInfo, paths: &Paths, settings: Settings, import: Option<PathBuf>) -> Result<Vault> {
    let kdf = crate::kdf_for_new();
    let mut vault = match import {
        Some(file) => {
            let pw = ctx.read_secret("Мастер-пароль файла: ")?;
            Vault::import_file(paths.clone(), settings, &file, &pw, kdf)?
        }
        None => {
            eprintln!("У новой базы свой мастер-пароль — не повторяйте пароль другой базы.");
            let pw = crate::ask_new_master_password(ctx)?;
            Vault::create(paths.clone(), settings, &pw, kdf)?
        }
    };
    // the name travels with the file: another computer shows it too
    vault.set_name_in_file(&info.name)?;
    vault.save()?;
    Ok(vault)
}

fn connected_to(registry: &Registry, v: &VaultInfo, url: &str, branch: &str) -> bool {
    Settings::load(&registry.paths(&v.id))
        .ok()
        .and_then(|s| s.remote)
        .is_some_and(|r| r.url == url && r.branch == branch)
}

fn shown_repo(r: &RemoteConfig) -> String {
    r.github_slug().unwrap_or_else(|| r.url.clone())
}

fn where_synced(r: &RemoteConfig) -> String {
    if r.branch == "main" {
        shown_repo(r)
    } else {
        format!("{}, ветка {}", shown_repo(r), r.branch)
    }
}

/// "1 запись", "3 записи", "5 записей".
fn entries_ru(n: usize) -> String {
    let word = match (n % 10, n % 100) {
        (1, x) if x != 11 => "запись",
        (2..=4, x) if !(12..=14).contains(&x) => "записи",
        _ => "записей",
    };
    format!("{n} {word}")
}

pub(crate) fn label(v: &VaultInfo) -> String {
    if v.name == v.id {
        v.name.clone()
    } else {
        format!("{} ({})", v.name, v.id)
    }
}

fn list(registry: &Registry, as_json: bool) -> Result<()> {
    let current = registry.current().id.clone();
    let rows: Vec<_> = registry
        .list()
        .iter()
        .map(|v| {
            let paths = registry.paths(&v.id);
            let remote = Settings::load(&paths).ok().and_then(|s| s.remote);
            (v, paths.is_initialized(), remote, agent::status(&paths).is_some())
        })
        .collect();
    if as_json {
        let out: Vec<_> = rows
            .iter()
            .map(|(v, initialized, remote, open)| {
                json!({
                    "id": v.id,
                    "name": v.name,
                    "current": v.id == current,
                    "initialized": initialized,
                    "remote": remote.as_ref().map(|r| r.url.clone()),
                    "branch": remote.as_ref().map(|r| r.branch.clone()),
                    "open": open,
                })
            })
            .collect();
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    let width = rows.iter().map(|(v, ..)| label(v).chars().count()).max().unwrap_or(0);
    for (v, initialized, remote, open) in &rows {
        let mark = if v.id == current { "*" } else { " " };
        let mut info = match (initialized, remote) {
            (false, _) => "не создана на этом компьютере".to_string(),
            (true, Some(r)) => where_synced(r),
            (true, None) => "без синхронизации".to_string(),
        };
        if *open {
            info.push_str(" · открыта");
        }
        let l = label(v);
        let pad = width - l.chars().count();
        println!("{mark} {l}{}  {info}", " ".repeat(pad));
    }
    if registry.several() {
        println!("\nПереключиться: sandiq vault use <имя> · одна команда в другой базе: sandiq --vault <имя> …");
    } else {
        println!("\nЕщё одна база: sandiq vault new \"Работа\"");
    }
    Ok(())
}

/// Where `.sandiq.toml` should name the vault: when the folder's environments
/// live in a vault other than the one used by default.
pub(crate) fn vault_for_link(registry: &Registry, info: &VaultInfo) -> Option<String> {
    (registry.several() || info.id != MAIN).then(|| info.id.clone())
}
