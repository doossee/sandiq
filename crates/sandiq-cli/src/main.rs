//! `sandiq` — the command-line client.
//!
//! ```text
//! sandiq init --repo you/vault        создать базу и подключить репозиторий
//! sandiq clone you/vault              первый запуск на новом компьютере
//! sandiq get github                   пароль в stdout (для скриптов)
//! sandiq get github -c                пароль в буфер обмена на 30 с
//! sandiq add GitHub -u me --url github.com --generate
//! sandiq sync                         синхронизировать с GitHub
//! sandiq import bitwarden.json        перенести пароли из другой программы
//! sandiq env import .env myapp/dev    переменные проекта вместо .env
//! sandiq run myapp/dev -- npm start   запустить команду с ними
//! ```

// Freed memory is zeroed: decrypted data must not outlive its buffers.
#[global_allocator]
static ALLOC: sandiq_core::alloc::WipingAllocator = sandiq_core::alloc::WipingAllocator;

mod agent;
mod clipboard;
mod env;
mod prompt;
mod vaults;
mod watch;
mod servers;

use std::{
    io::{IsTerminal, Write},
    path::PathBuf,
    time::Duration,
};

use anyhow::{anyhow, bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use keepass::db::EntryId;
use sandiq_core::{
    config::{Paths, RemoteConfig, Settings},
    generator::{self, PassphraseSpec, PasswordSpec},
    github::{self, TokenStore},
    keepass::{self, Database},
    model::{self, CustomField, EntryData},
    search,
    store::{self, KdfParams},
    totp, Error, MasterKey, SyncOutcome, Vault,
};
use zeroize::Zeroizing;

#[derive(Parser)]
#[command(name = "sandiq", version, about = "Менеджер паролей: база KDBX 4, синхронизация через GitHub")]
struct Cli {
    /// Read the master password from the first line of stdin (for scripts and tests).
    #[arg(long, global = true)]
    password_stdin: bool,

    /// Работать с другой базой (sandiq vault — список); или переменная SANDIQ_VAULT
    #[arg(long, global = true, env = "SANDIQ_VAULT", value_name = "БАЗА")]
    vault: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Создать новую базу (или взять существующий файл KeePass) на этом компьютере
    Init {
        /// Репозиторий GitHub: owner/vault
        #[arg(long)]
        repo: Option<String>,
        /// Любой git-адрес вместо GitHub (file://, https://...)
        #[arg(long, conflicts_with = "repo")]
        remote: Option<String>,
        /// Начать с существующего файла .kdbx (например, из KeePassXC)
        #[arg(long)]
        import: Option<PathBuf>,
        /// Имя компьютера для сообщений коммитов
        #[arg(long)]
        device: Option<String>,
    },
    /// Первый запуск на новом компьютере: скачать базу из репозитория
    Clone {
        /// owner/vault или git-адрес
        repo: String,
        #[arg(long)]
        device: Option<String>,
    },
    /// Войти в GitHub (код на github.com/login/device) или сохранить токен
    Login {
        /// Ввести fine-grained токен вместо входа через браузер
        #[arg(long)]
        token: bool,
        /// Client ID своего приложения GitHub (по умолчанию — общее приложение Sandiq Sync)
        #[arg(long)]
        client_id: Option<String>,
    },
    /// Удалить токен GitHub с этого компьютера
    Logout,
    /// Подключить или сменить репозиторий для синхронизации
    Remote {
        /// owner/vault или git-адрес
        repo: String,
    },
    /// Список записей (или поиск)
    Ls {
        query: Option<String>,
        /// Показать и корзину
        #[arg(long)]
        trash: bool,
        #[arg(long)]
        json: bool,
    },
    /// Пароль (или другое поле) записи в stdout или в буфер обмена
    Get {
        query: String,
        /// password, username, url, notes, totp или имя своего поля
        #[arg(short, long, default_value = "password")]
        field: String,
        /// Скопировать в буфер обмена (очистится через 30 с)
        #[arg(short, long)]
        copy: bool,
    },
    /// Показать запись
    Show {
        query: String,
        /// Показать пароль и скрытые поля
        #[arg(long)]
        reveal: bool,
        #[arg(long)]
        json: bool,
    },
    /// Добавить запись
    Add {
        title: String,
        #[command(flatten)]
        fields: EntryArgs,
        /// Группа, например Work/Servers
        #[arg(long)]
        group: Option<String>,
    },
    /// Изменить запись
    Edit {
        query: String,
        #[arg(long)]
        title: Option<String>,
        #[command(flatten)]
        fields: EntryArgs,
        /// Убрать все адреса перед добавлением новых
        #[arg(long)]
        replace_urls: bool,
    },
    /// Удалить запись в корзину (повторно — насовсем)
    Rm {
        query: String,
        /// Не спрашивать подтверждение при удалении насовсем
        #[arg(short, long)]
        yes: bool,
    },
    /// Вернуть запись из корзины
    Restore { query: String },
    /// История изменений записи; --restore N возвращает версию N
    History {
        query: String,
        #[arg(long)]
        restore: Option<usize>,
        #[arg(long)]
        reveal: bool,
    },
    /// Приложить файл к записи
    Attach {
        query: String,
        file: PathBuf,
        #[arg(long)]
        name: Option<String>,
    },
    /// Сохранить вложение в файл (или в stdout)
    Attachment {
        query: String,
        name: String,
        #[arg(short, long)]
        output: Option<PathBuf>,
    },
    /// Удалить вложение из записи
    Detach { query: String, name: String },
    /// Сгенерировать пароль
    Gen {
        #[command(flatten)]
        spec: GenArgs,
        #[arg(short, long)]
        copy: bool,
    },
    /// Код 2FA записи
    Totp {
        query: String,
        #[arg(short, long)]
        copy: bool,
    },
    /// Синхронизировать с GitHub
    Sync,
    /// Состояние синхронизации
    Status,
    /// Перенести пароли из другой программы: CSV, JSON, .1pux, .zip или .kdbx
    ///
    /// Понимает выгрузки Apple Passwords, Chrome / Edge / Brave / Opera / Яндекс,
    /// Firefox, Bitwarden, 1Password, LastPass, Dashlane, Proton Pass, KeePassXC,
    /// KeePass, NordPass, RoboForm, Enpass и Keeper. То, что уже есть в базе,
    /// пропускается. С --password-stdin: первая строка — мастер-пароль, вторая —
    /// пароль от файла .kdbx.
    Import {
        /// Файл выгрузки
        file: PathBuf,
        /// Положить всё в эту группу (папки из файла сохранятся внутри неё)
        #[arg(long)]
        group: Option<String>,
        /// Только показать, что будет добавлено
        #[arg(long)]
        dry_run: bool,
        /// После импорта затереть и удалить файл (выгрузка не зашифрована)
        #[arg(long)]
        remove: bool,
    },
    /// Переменные окружения проектов — вместо .env и HashiCorp Vault
    ///
    /// Без подкоманды — список окружений. ОКРУЖЕНИЕ пишется как
    /// «проект/окружение», например myapp/production. В папке проекта его можно
    /// не указывать, если один раз выполнить `sandiq env link myapp/dev`.
    Env {
        #[command(subcommand)]
        command: Option<env::EnvCommand>,
    },
    /// Запустить команду с переменными проекта: sandiq run myapp/dev -- npm start
    ///
    /// Переменные добавляются к текущим (и заменяют одноимённые); файлов на
    /// диске не остаётся. Без ОКРУЖЕНИЯ — то, что записано в .sandiq.toml.
    Run {
        /// Окружения; если их несколько, следующее дополняет предыдущее
        #[arg(value_name = "ОКРУЖЕНИЕ")]
        envs: Vec<String>,
        /// Запечатанный файл (sandiq env seal) вместо базы; ключ — в SANDIQ_KEY.
        /// Можно задать и переменной SANDIQ_FILE
        #[arg(long, value_name = "ФАЙЛ", conflicts_with = "envs")]
        file: Option<PathBuf>,
        /// Следить за файлом и перезапускать команду, когда переменные в нём
        /// меняются (их присылает sandiq server с вашего компьютера)
        #[arg(long)]
        watch: bool,
        /// Команда и её аргументы — после --
        #[arg(last = true, value_name = "КОМАНДА")]
        command: Vec<String>,
    },
    /// Открыть базу на время, чтобы команды не спрашивали мастер-пароль
    ///
    /// База и так остаётся открытой после ввода пароля — на время из настройки
    /// «Блокировать после бездействия» (по умолчанию 10 минут без использования,
    /// не дольше 12 часов). SANDIQ_NO_AGENT=1 — спрашивать пароль каждый раз.
    Unlock {
        /// Сколько минут без использования держать открытой
        #[arg(long)]
        minutes: Option<u64>,
    },
    /// Закрыть базу сразу: следующая команда спросит мастер-пароль
    Lock {
        /// Все базы на этом компьютере
        #[arg(long)]
        all: bool,
    },
    /// Серверы: переменные окружения уходят на них сами, при каждом изменении
    Server {
        #[command(subcommand)]
        command: Option<servers::ServerCommand>,
    },
    /// Несколько баз: список, переключение, новая база (sandiq vault --help)
    Vault {
        #[command(subcommand)]
        command: Option<vaults::VaultCommand>,
    },
    /// Копия базы для телефона: её открывает и меняет приложение KeePass (KeePassium)
    ///
    /// Без ПАПКИ — где она лежит и когда обновлялась. Правки идут в обе стороны:
    /// при каждой синхронизации и каждом изменении базы. Папка должна быть видна
    /// с телефона, например в iCloud Drive.
    Phone {
        #[arg(value_name = "ПАПКА")]
        dir: Option<PathBuf>,
        /// Больше не обновлять копию (сам файл остаётся)
        #[arg(long, conflicts_with = "dir")]
        off: bool,
    },
    /// Сохранить копию базы (например, на флешку) и проверить, что она открывается
    Backup { dir: PathBuf },
    /// Сменить мастер-пароль
    Passwd,
    /// Зарегистрировать sandiq-native-host в Chrome / Edge / Chromium / Brave
    BrowserHost {
        /// Путь к sandiq-native-host (по умолчанию ищется рядом с vault и в /usr/local/bin)
        #[arg(long)]
        host: Option<PathBuf>,
        /// ID расширения, если оно собрано со своим ключом
        #[arg(long)]
        extension_id: Option<String>,
    },
    /// Служебная: держит буфер обмена и очищает его (запускается самим vault)
    #[command(name = "__clipboard", hide = true)]
    ClipboardHelper { seconds: u64 },
    /// Служебная: держит базу открытой (запускается самим sandiq)
    #[command(name = "__agent", hide = true)]
    Agent,
}

#[derive(Args, Default)]
struct EntryArgs {
    #[arg(short, long)]
    username: Option<String>,
    /// Адрес сайта (можно несколько раз)
    #[arg(long = "url")]
    urls: Vec<String>,
    /// Метка (можно несколько раз)
    #[arg(long = "tag")]
    tags: Vec<String>,
    /// Заметка; «-» — прочитать из stdin
    #[arg(long)]
    notes: Option<String>,
    /// Ссылка otpauth://totp/... или секрет base32; «-» — спросить скрыто / прочитать из stdin
    #[arg(long)]
    otp: Option<String>,
    /// Своё поле NAME=VALUE (можно несколько раз)
    #[arg(long = "field")]
    fields: Vec<String>,
    /// Скрытое своё поле: NAME (спросит значение скрыто), NAME=- (из stdin) или NAME=VALUE
    #[arg(long = "secret-field")]
    secret_fields: Vec<String>,
    /// Сгенерировать пароль
    #[arg(short, long)]
    generate: bool,
    /// Ввести пароль (спросит дважды)
    #[arg(short = 'p', long)]
    ask_password: bool,
    #[command(flatten)]
    gen: GenArgs,
}

#[derive(Args, Default, Clone)]
struct GenArgs {
    /// Длина пароля
    #[arg(short, long, default_value_t = 20)]
    length: usize,
    /// Без спецсимволов
    #[arg(long)]
    no_symbols: bool,
    /// Пароль из слов через дефис (число слов)
    #[arg(long)]
    words: Option<usize>,
}

impl GenArgs {
    fn generate(&self) -> Result<Zeroizing<String>> {
        Ok(match self.words {
            Some(words) => generator::generate_passphrase(&PassphraseSpec {
                words,
                ..Default::default()
            })?,
            None => generator::generate_password(&PasswordSpec {
                length: self.length,
                symbols: !self.no_symbols,
                ..Default::default()
            })?,
        })
    }
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("Ошибка: {e:#}");
        std::process::exit(match e.downcast_ref::<Error>() {
            Some(Error::WrongKeyOrCorrupt) => 3,
            Some(Error::NotFound(_)) => 4,
            Some(Error::Ambiguous(_)) => 5,
            Some(Error::Offline(_)) => 6,
            _ => 1,
        });
    }
}

pub(crate) struct Ctx {
    password_stdin: bool,
    stdin_used: bool,
    /// The vault may stay open between commands ([agent]).
    agent: bool,
    /// «Работа» when there are several vaults (messages say which one).
    vault_name: Option<String>,
    /// What `sandiq env link` writes as `vault = …` (vaults::vault_for_link).
    link_vault: Option<String>,
}

impl Ctx {
    fn read_secret(&mut self, prompt_text: &str) -> Result<Zeroizing<String>> {
        if self.password_stdin {
            if self.stdin_used {
                bail!("--password-stdin: пароль уже прочитан");
            }
            self.stdin_used = true;
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            let s = Zeroizing::new(line.trim_end_matches(['\r', '\n']).to_string());
            line.zeroize_now();
            return Ok(s);
        }
        prompt::secret(prompt_text)
    }

    /// A secret value given as `-`: a hidden prompt on a terminal, otherwise
    /// the next line of stdin (after the master password with
    /// --password-stdin). Secrets in arguments are visible to other programs
    /// (`ps`) and end up in the shell history.
    fn read_value(&mut self, prompt_text: &str) -> Result<Zeroizing<String>> {
        use std::io::IsTerminal;
        if std::io::stdin().is_terminal() {
            return prompt::secret(prompt_text);
        }
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        let s = Zeroizing::new(line.trim_end_matches(['\r', '\n']).to_string());
        line.zeroize_now();
        Ok(s)
    }

    /// The rest of stdin (multi-line notes), or one hidden line on a terminal.
    fn read_text(&mut self, prompt_text: &str) -> Result<Zeroizing<String>> {
        use std::io::{IsTerminal, Read};
        if std::io::stdin().is_terminal() {
            return prompt::secret(prompt_text);
        }
        let mut all = String::new();
        std::io::stdin().read_to_string(&mut all)?;
        let s = Zeroizing::new(all.trim_end_matches(['\r', '\n']).to_string());
        all.zeroize_now();
        Ok(s)
    }

    /// A second password (e.g. of a file being imported): the next line of
    /// stdin with --password-stdin, otherwise a hidden prompt.
    fn read_another_secret(&mut self, prompt_text: &str) -> Result<Zeroizing<String>> {
        if self.password_stdin {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            let s = Zeroizing::new(line.trim_end_matches(['\r', '\n']).to_string());
            line.zeroize_now();
            return Ok(s);
        }
        prompt::secret(prompt_text)
    }

    /// «Мастер-пароль: », or «Мастер-пароль («Работа»): » with several vaults.
    fn password_prompt(&self) -> String {
        match &self.vault_name {
            Some(n) => format!("Мастер-пароль («{n}»): "),
            None => "Мастер-пароль: ".into(),
        }
    }

    /// The key of an open vault, if any.
    fn agent_key(&self, paths: &Paths) -> Option<MasterKey> {
        if self.agent {
            agent::key(paths)
        } else {
            None
        }
    }

    /// Keeps the vault open for the next commands.
    fn remember(&self, paths: &Paths, key: &MasterKey, settings: &Settings) {
        if !self.agent {
            return;
        }
        let idle = agent::idle_for(settings.autolock_minutes);
        if let Ok(true) = agent::start(paths, key, idle) {
            let which = self.vault_name.as_ref().map(|n| format!(" «{n}»")).unwrap_or_default();
            eprintln!(
                "База{which} открыта, пока вы ей пользуетесь: закроется после {} без дела (sandiq lock — сразу).",
                agent::minutes_ru(idle)
            );
        }
    }

    pub(crate) fn unlock(&mut self, paths: &Paths) -> Result<Vault> {
        if let Some(key) = self.agent_key(paths) {
            match Vault::open(paths.clone(), key) {
                Err(Error::WrongKeyOrCorrupt) => {
                    // the password was changed elsewhere
                    agent::stop(paths);
                }
                r => return Ok(r?),
            }
        }
        let vault = self.unlock_asking(paths)?;
        self.remember(paths, vault.key(), vault.settings());
        Ok(vault)
    }

    /// Always asks for the master password (to change it, say).
    fn unlock_asking(&mut self, paths: &Paths) -> Result<Vault> {
        let pw = self.read_secret(&self.password_prompt())?;
        Ok(Vault::unlock(paths.clone(), &pw)?)
    }

    /// The database for reading only: no lock, no git, one key derivation —
    /// what `sandiq run` needs to start quickly.
    pub(crate) fn read_db(&mut self, paths: &Paths) -> Result<Database> {
        if !paths.is_initialized() {
            return Err(Error::NotFound(format!(
                "база не найдена в {} — выполните init или clone",
                paths.home.display()
            ))
            .into());
        }
        if let Some(key) = self.agent_key(paths) {
            match store::read_file(&paths.db_file(), &key) {
                Err(Error::WrongKeyOrCorrupt) => {
                    agent::stop(paths);
                }
                r => return Ok(r?),
            }
        }
        let key = {
            let pw = self.read_secret(&self.password_prompt())?;
            MasterKey::from_password(&pw)
        };
        let db = store::read_file(&paths.db_file(), &key)?;
        self.remember(paths, &key, &Settings::load(paths)?);
        Ok(db)
    }
}

trait ZeroizeNow {
    fn zeroize_now(&mut self);
}
impl ZeroizeNow for String {
    fn zeroize_now(&mut self) {
        use zeroize::Zeroize;
        self.zeroize();
    }
}

fn remote_from(repo: &str) -> Result<RemoteConfig> {
    Ok(RemoteConfig::parse(repo)?)
}

/// Reads only a sealed file: a server needs no data folder of its own.
fn sealed_only(command: &Command) -> bool {
    let named = |file: &Option<PathBuf>| file.is_some() || std::env::var_os(env::SEALED_FILE_VAR).is_some_and(|f| !f.is_empty());
    match command {
        Command::Run { file, .. } => named(file),
        Command::Env {
            command: Some(env::EnvCommand::Show { file, .. } | env::EnvCommand::Export { file, .. }),
        } => named(file),
        _ => false,
    }
}

fn run(cli: Cli) -> Result<()> {
    match cli.command {
        // started by sandiq itself, for the folder in SANDIQ_HOME
        Command::Agent => return agent::serve(&Paths::from_env()?),
        Command::ClipboardHelper { seconds } => return clipboard::helper_main(seconds),
        _ => {}
    }
    // `sandiq vault …` names its vaults itself: a folder's .sandiq.toml does not apply
    let in_folder = !matches!(cli.command, Command::Vault { .. });
    let chosen = match vaults::choose(cli.vault.as_deref(), in_folder) {
        Ok(c) => Some(c),
        Err(_) if sealed_only(&cli.command) => None,
        Err(e) => return Err(e),
    };
    let paths = chosen.as_ref().map(|c| c.paths.clone()).unwrap_or_else(|| Paths::new(""));
    let mut ctx = Ctx {
        password_stdin: cli.password_stdin,
        stdin_used: false,
        agent: !cli.password_stdin && std::env::var_os("SANDIQ_NO_AGENT").is_none_or(|v| v.is_empty()),
        vault_name: chosen.as_ref().filter(|c| c.registry.several()).map(|c| c.info.name.clone()),
        link_vault: chosen.as_ref().and_then(|c| vaults::vault_for_link(&c.registry, &c.info)),
    };
    match cli.command {
        Command::Init {
            repo,
            remote,
            import,
            device,
        } => cmd_init(&mut ctx, &paths, repo.or(remote), import, device),
        Command::Clone { repo, device } => cmd_clone(&mut ctx, &paths, &repo, device),
        Command::Login { token, client_id } => cmd_login(&mut ctx, &paths, token, client_id),
        Command::Logout => {
            TokenStore::delete()?;
            println!("Токен GitHub удалён с этого компьютера.");
            Ok(())
        }
        Command::Remote { repo } => {
            let mut settings = Settings::load(&paths)?;
            settings.remote = Some(remote_from(&repo)?);
            settings.save(&paths)?;
            println!("Репозиторий: {}", settings.remote.unwrap().url);
            println!("Синхронизируйте: sandiq sync");
            Ok(())
        }
        Command::Ls { query, trash, json } => {
            let vault = ctx.unlock(&paths)?;
            cmd_ls(&vault, query.as_deref(), trash, json)
        }
        Command::Get { query, field, copy } => {
            let vault = ctx.unlock(&paths)?;
            let id = resolve(&vault, &query)?;
            let value = field_value(&vault, id, &field)?;
            output_secret(vault.settings(), &value, copy, &field)
        }
        Command::Show { query, reveal, json } => {
            let vault = ctx.unlock(&paths)?;
            let id = resolve(&vault, &query)?;
            cmd_show(&vault, id, reveal, json)
        }
        Command::Add { title, fields, group } => {
            let mut vault = ctx.unlock(&paths)?;
            let mut data = EntryData::default();
            data.title = title;
            apply_args(&mut ctx, &mut data, &fields, false)?;
            if data.password.is_empty() && !fields.ask_password {
                data.password = fields.gen.generate()?.to_string();
            }
            let id = vault.modify(|db| {
                let g = group.as_deref().map(|p| model::ensure_group_path(db, p));
                model::add_entry(db, g, &data)
            })?;
            vault.save()?;
            println!("Добавлено: {} ({})", data.title, id.uuid());
            after_change(&mut vault)
        }
        Command::Edit {
            query,
            title,
            fields,
            replace_urls,
        } => {
            let mut vault = ctx.unlock(&paths)?;
            let id = resolve(&vault, &query)?;
            let mut data = model::read_entry(&vault.db().entry(id).unwrap());
            if let Some(t) = title {
                data.title = t;
            }
            if replace_urls {
                data.urls.clear();
            }
            apply_args(&mut ctx, &mut data, &fields, true)?;
            let changed = vault.modify(|db| model::update_entry(db, id, &data))?;
            if !changed {
                println!("Ничего не изменилось.");
                return Ok(());
            }
            vault.save()?;
            println!("Сохранено: {}", data.title);
            after_change(&mut vault)
        }
        Command::Rm { query, yes } => {
            let mut vault = ctx.unlock(&paths)?;
            let id = resolve_any(&vault, &query, true)?;
            let title = title_of(&vault, id);
            let in_trash = model::entry_in_trash(vault.db(), id);
            if in_trash && !yes && !prompt::confirm(&format!("Удалить «{title}» насовсем?"))? {
                return Ok(());
            }
            vault.modify(|db| model::delete_entry(db, id))?;
            vault.save()?;
            if in_trash {
                println!("«{title}» удалена насовсем.");
            } else {
                println!("«{title}» в корзине (будет удалена через 30 дней). Вернуть: sandiq restore");
            }
            after_change(&mut vault)
        }
        Command::Restore { query } => {
            let mut vault = ctx.unlock(&paths)?;
            let id = resolve_any(&vault, &query, true)?;
            if !model::entry_in_trash(vault.db(), id) {
                bail!("запись не в корзине");
            }
            vault.modify(|db| model::restore_entry(db, id))?;
            vault.save()?;
            println!("«{}» восстановлена.", title_of(&vault, id));
            after_change(&mut vault)
        }
        Command::History { query, restore, reveal } => {
            let mut vault = ctx.unlock(&paths)?;
            let id = resolve(&vault, &query)?;
            match restore {
                Some(n) => {
                    vault.modify(|db| model::restore_history_version(db, id, n))?;
                    vault.save()?;
                    println!("Версия {n} снова текущая; прежняя — в истории.");
                    after_change(&mut vault)
                }
                None => {
                    let items = model::history_of(vault.db(), id)?;
                    if items.is_empty() {
                        println!("Истории нет.");
                    }
                    for item in items {
                        let when = item
                            .modified
                            .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
                            .unwrap_or_default();
                        let pw = if reveal {
                            model::history_version(vault.db(), id, item.index)?.password.clone()
                        } else if item.password_differs {
                            "другой пароль".into()
                        } else {
                            "тот же пароль".into()
                        };
                        println!("{:>3}  {when}  {}  {}  [{pw}]", item.index, item.title, item.username);
                    }
                    Ok(())
                }
            }
        }
        Command::Attach { query, file, name } => {
            let mut vault = ctx.unlock(&paths)?;
            let id = resolve(&vault, &query)?;
            let bytes = std::fs::read(&file).with_context(|| format!("не читается {}", file.display()))?;
            let name = name.unwrap_or_else(|| {
                file.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| "file".into())
            });
            vault.modify(|db| model::add_attachment(db, id, &name, bytes))?;
            vault.save()?;
            println!("Вложение «{name}» добавлено.");
            after_change(&mut vault)
        }
        Command::Attachment { query, name, output } => {
            let vault = ctx.unlock(&paths)?;
            let id = resolve(&vault, &query)?;
            let bytes = Zeroizing::new(model::attachment_bytes(vault.db(), id, &name)?);
            match output {
                Some(path) => {
                    sandiq_core::store::write_atomic(&path, &bytes)?;
                    eprintln!("Сохранено в {} (права 600)", path.display());
                }
                None => std::io::stdout().write_all(&bytes)?,
            }
            Ok(())
        }
        Command::Detach { query, name } => {
            let mut vault = ctx.unlock(&paths)?;
            let id = resolve(&vault, &query)?;
            vault.modify(|db| model::remove_attachment(db, id, &name))?;
            vault.save()?;
            println!("Вложение «{name}» удалено (осталось в истории записи).");
            after_change(&mut vault)
        }
        Command::Gen { spec, copy } => {
            let pw = spec.generate()?;
            if copy {
                clipboard::copy_with_timeout(&pw, Settings::load(&paths)?.clipboard_seconds)?;
                eprintln!("Скопировано.");
            } else {
                println!("{}", pw.as_str());
            }
            let bits = match spec.words {
                Some(words) => generator::passphrase_entropy_bits(&PassphraseSpec {
                    words,
                    ..Default::default()
                }),
                None => generator::password_entropy_bits(&PasswordSpec {
                    length: spec.length,
                    symbols: !spec.no_symbols,
                    ..Default::default()
                }),
            };
            if std::io::stderr().is_terminal() {
                eprintln!("Стойкость: {bits:.0} бит");
            }
            Ok(())
        }
        Command::Totp { query, copy } => {
            let vault = ctx.unlock(&paths)?;
            let id = resolve(&vault, &query)?;
            let value = field_value(&vault, id, "totp")?;
            output_secret(vault.settings(), &value, copy, "totp")
        }
        Command::Sync => {
            let mut vault = ctx.unlock(&paths)?;
            cmd_sync(&mut ctx, &mut vault)
        }
        Command::Status => {
            let vault = ctx.unlock(&paths)?;
            let status = vault.status();
            if let Some(c) = chosen.as_ref().filter(|c| c.registry.several()) {
                println!("База: {} (другие: sandiq vault)", vaults::label(&c.info));
            }
            println!("{}", status.describe(chrono::Utc::now()));
            if let Some(r) = &vault.settings().remote {
                println!("Репозиторий: {}", r.url);
            }
            println!("Файл: {}", paths.db_file().display());
            if let Some(left) = agent::status(&paths) {
                println!("Открыта без пароля ещё {} (sandiq lock — закрыть).", agent::minutes_ru(left));
            }
            if vault.backup_due() {
                println!("Пора сделать резервную копию: sandiq backup /Volumes/<флешка>");
            }
            Ok(())
        }
        Command::Import {
            file,
            group,
            dry_run,
            remove,
        } => {
            use sandiq_core::import;
            let size = std::fs::metadata(&file)
                .with_context(|| format!("не читается {}", file.display()))?
                .len();
            if size > import::MAX_FILE {
                bail!("файл больше 256 МБ");
            }
            let bytes = Zeroizing::new(std::fs::read(&file).with_context(|| format!("не читается {}", file.display()))?);
            // a broken or unknown file fails before the master password is asked
            let parsed = if import::needs_password(&bytes) {
                None
            } else {
                Some(import::read(&bytes, None)?)
            };
            let mut vault = ctx.unlock(&paths)?;
            let parsed = match parsed {
                Some(p) => p,
                None => {
                    let pw = ctx.read_another_secret(&format!("Пароль от {}: ", file.display()))?;
                    import::read(&bytes, Some(&pw))?
                }
            };
            let group = group.as_deref().map(str::trim).filter(|g| !g.is_empty());
            let report = if dry_run {
                import::preview(vault.db(), &parsed, group)
            } else {
                vault.modify(|db| import::apply(db, &parsed, group))?
            };
            print_import_report(&report, dry_run);
            if dry_run {
                return Ok(());
            }
            if report.added > 0 {
                vault.save()?;
            }
            if report.plaintext {
                if remove {
                    import::remove_file(&file)?;
                    println!("Файл {} затёрт и удалён.", file.display());
                } else {
                    println!(
                        "Файл {} не зашифрован: когда проверите, что всё на месте, удалите его (и из корзины) — или запустите импорт с --remove.",
                        file.display()
                    );
                }
            }
            if report.added > 0 {
                after_change(&mut vault)?;
            }
            Ok(())
        }
        Command::Env { command } => env::run_env(&mut ctx, &paths, command),
        Command::Run { envs, file, watch, command } => env::run_command(&mut ctx, &paths, &envs, file, watch, &command),
        Command::Unlock { minutes } => {
            let key = match ctx.agent_key(&paths) {
                Some(k) => k,
                None => {
                    let pw = ctx.read_secret("Мастер-пароль: ")?;
                    MasterKey::from_password(&pw)
                }
            };
            store::read_file(&paths.db_file(), &key)?;
            let idle = match minutes {
                Some(0) => bail!("укажите больше 0 минут"),
                Some(m) => Duration::from_secs(m.saturating_mul(60)).min(agent::MAX_LIFETIME),
                None => agent::idle_for(Settings::load(&paths)?.autolock_minutes),
            };
            if !agent::start(&paths, &key, idle)? {
                bail!("не получилось оставить базу открытой на этой системе");
            }
            println!(
                "База открыта: закроется после {} без дела (не позже чем через 12 ч). Закрыть сразу: sandiq lock",
                agent::minutes_ru(idle)
            );
            Ok(())
        }
        Command::Lock { all } => {
            let chosen = chosen.expect("data folder");
            if all {
                let closed: Vec<String> = chosen
                    .registry
                    .list()
                    .iter()
                    .filter(|v| agent::stop(&chosen.registry.paths(&v.id)))
                    .map(|v| v.name.clone())
                    .collect();
                if closed.is_empty() {
                    println!("Открытых баз нет.");
                } else {
                    println!("Закрыто: {}.", closed.join(", "));
                }
            } else if agent::stop(&paths) {
                println!("База закрыта.");
            } else {
                println!("База и так закрыта.");
            }
            Ok(())
        }
        Command::Vault { command } => vaults::run(&mut ctx, chosen.expect("data folder"), command),
        Command::Server { command } => servers::run(&mut ctx, &paths, command),
        Command::Agent | Command::ClipboardHelper { .. } => unreachable!("handled above"),
        Command::Phone { dir, off } => {
            let mut vault = ctx.unlock(&paths)?;
            if off {
                vault.set_phone_dir(None)?;
                println!("Копия для телефона выключена. Файл остался на месте.");
                return Ok(());
            }
            if let Some(dir) = dir {
                let dir = dir.canonicalize().with_context(|| format!("нет папки {}", dir.display()))?;
                vault.set_phone_dir(Some(&dir))?;
            } else {
                sync_phone(&mut vault);
            }
            match &vault.settings().phone_file {
                Some(file) => println!("Копия для телефона: {}", file.display()),
                None => println!("Копия для телефона выключена. Включить: sandiq phone ПАПКА"),
            }
            after_change(&mut vault)
        }
        Command::Backup { dir } => {
            let mut vault = ctx.unlock(&paths)?;
            let path = vault.backup_to(&dir)?;
            println!("Копия сохранена и проверена: {}", path.display());
            Ok(())
        }
        Command::Passwd => {
            let mut vault = ctx.unlock_asking(&paths)?;
            let new = ask_new_master_password(&mut ctx)?;
            // edits from the phone are still under the old password
            sync_phone(&mut vault);
            vault.change_master_password(&new)?;
            agent::stop(&paths);
            println!("Мастер-пароль изменён. На других компьютерах при синхронизации спросит новый.");
            after_change(&mut vault)
        }
        Command::BrowserHost { host, extension_id } => {
            use sandiq_bridge::install;
            let host = host
                .or_else(install::find_host_binary)
                .ok_or_else(|| anyhow!("не найден sandiq-native-host: укажите --host"))?;
            let host = host.canonicalize().unwrap_or(host);
            let mut ids = install::EXTENSION_IDS.to_vec();
            if let Some(id) = extension_id.as_deref() {
                ids.push(id);
            }
            let written = install::install(&host, &ids)?;
            if written.is_empty() {
                println!("Не найден ни один браузер (Chrome, Edge, Chromium, Brave).");
            }
            for f in written {
                println!("{}", f.display());
            }
            Ok(())
        }
    }
}

fn ask_new_master_password(ctx: &mut Ctx) -> Result<Zeroizing<String>> {
    if ctx.password_stdin {
        // second line of stdin
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        let pw = Zeroizing::new(line.trim_end_matches(['\r', '\n']).to_string());
        generator::check_master_password(&pw)?;
        return Ok(pw);
    }
    eprintln!("Мастер-пароль: не меньше 5 случайных слов или 16 символов.");
    eprintln!("Пример (сгенерирован сейчас): {}", generator::generate_passphrase(&PassphraseSpec::default())?.as_str());
    loop {
        let a = prompt::secret("Новый мастер-пароль: ")?;
        if let Err(e) = generator::check_master_password(&a) {
            eprintln!("{e}");
            continue;
        }
        let b = prompt::secret("Ещё раз: ")?;
        if *a != *b {
            eprintln!("Не совпадает, ещё раз.");
            continue;
        }
        return Ok(a);
    }
}

fn kdf_for_new() -> KdfParams {
    // tests only: a release build never creates a database with a weak KDF
    if cfg!(debug_assertions) && std::env::var_os("SANDIQ_TEST_FAST_KDF").is_some() {
        KdfParams::insecure_for_tests()
    } else {
        eprintln!("Подбираю параметры Argon2id (около секунды)...");
        KdfParams::calibrate(std::time::Duration::from_secs(1))
    }
}

fn print_recovery_notice() {
    eprintln!();
    eprintln!("ВАЖНО — восстановление доступа:");
    eprintln!("  1. Запишите мастер-пароль на бумаге и храните дома. Его потерю исправить нельзя.");
    eprintln!("  2. Копии vault.kdbx: этот компьютер, GitHub, флешка (sandiq backup <папка>).");
    eprintln!("  3. Если Sandiq не запускается — откройте vault.kdbx в KeePassXC тем же паролем.");
    eprintln!("  4. Если потерян доступ к GitHub — база есть на компьютере и на флешке.");
    eprintln!();
}

fn cmd_init(ctx: &mut Ctx, paths: &Paths, repo: Option<String>, import: Option<PathBuf>, device: Option<String>) -> Result<()> {
    let mut settings = Settings::load(paths)?;
    if let Some(d) = device {
        settings.device_name = d;
    }
    settings.remote = repo.as_deref().map(remote_from).transpose()?;
    let kdf = kdf_for_new();
    let mut vault = match import {
        Some(file) => {
            let pw = ctx.read_secret("Мастер-пароль файла: ")?;
            Vault::import_file(paths.clone(), settings, &file, &pw, kdf)?
        }
        None => {
            let pw = ask_new_master_password(ctx)?;
            Vault::create(paths.clone(), settings, &pw, kdf)?
        }
    };
    println!("База создана: {}", paths.db_file().display());
    print_recovery_notice();
    if vault.settings().remote.is_some() {
        cmd_sync(ctx, &mut vault)?;
    }
    Ok(())
}

fn cmd_clone(ctx: &mut Ctx, paths: &Paths, repo: &str, device: Option<String>) -> Result<()> {
    let mut settings = Settings::load(paths)?;
    if let Some(d) = device {
        settings.device_name = d;
    }
    let remote = remote_from(repo)?;
    if let Some(slug) = remote.github_slug() {
        let token = TokenStore::load().ok_or_else(|| anyhow!("сначала войдите: sandiq login"))?;
        github::check_repo(&token, &slug)?;
    }
    settings.remote = Some(remote);
    let pw = ctx.read_secret("Мастер-пароль: ")?;
    let vault = Vault::clone_remote(paths.clone(), settings, &github::git_auth(), &pw)?;
    println!(
        "Готово: {} записей. Файл: {}",
        model::list_entries(vault.db(), false).len(),
        paths.db_file().display()
    );
    Ok(())
}

fn cmd_login(ctx: &mut Ctx, paths: &Paths, use_token: bool, client_id: Option<String>) -> Result<()> {
    let mut settings = Settings::load(paths)?;
    let slug = settings.remote.as_ref().and_then(|r| r.github_slug());
    if use_token {
        eprintln!("Fine-grained токен: {}", github::NEW_TOKEN_URL);
        eprintln!("Repository access: Only select repositories → ваш vault;");
        eprintln!("Permissions → Contents: Read and write.");
        let token = ctx.read_secret("Токен: ")?;
        if let Some(slug) = &slug {
            github::check_repo(&token, slug)?;
            eprintln!("Доступ к {slug} есть.");
        }
        TokenStore::save(&token)?;
        println!("Токен сохранён в связке ключей.");
        return Ok(());
    }

    // own GitHub App: --client-id or the one saved earlier; otherwise the built-in one
    let own = client_id.or(settings.github_client_id.clone());
    let app = github::builtin_app();
    let id = match (&own, app) {
        (Some(c), _) => c.clone(),
        (None, Some(a)) => a.client_id.to_string(),
        (None, None) => bail!("в этой сборке нет общего приложения GitHub: --client-id вашего приложения GitHub (см. README) или sandiq login --token"),
    };
    let code = github::start_device_flow(&id)?;
    eprintln!("Откройте {} и введите код: {}", github::DEVICE_URL, code.user_code);
    let got = github::wait_for_device_token(&id, &code, &|| false)?;
    TokenStore::save(&got.token)?;
    settings.github_client_id = own.clone();
    settings.save(paths)?;
    println!("Вход выполнен, токен сохранён в связке ключей.");
    if got.expires_in.is_some() {
        eprintln!("Внимание: GitHub отключит этот вход через несколько часов. В настройках вашего приложения GitHub");
        eprintln!("снимите «Expire user authorization tokens» и войдите заново: {}", github::APPS_URL);
    }
    let Some(slug) = slug else { return Ok(()) };
    if let github::Access::Ready(_) = github::repo_access(&got.token, &slug)? {
        eprintln!("Доступ к {slug} есть.");
        return Ok(());
    }
    let page = match (&own, app) {
        (None, Some(a)) => a.install_url(),
        _ => github::APPS_URL.to_string(),
    };
    eprintln!("Осталось разрешить доступ к {slug}: откройте {page}");
    let name = match (&own, app) {
        (None, Some(a)) => a.name(),
        _ => "ваше приложение GitHub".to_string(),
    };
    eprintln!("и установите {name} только на этот репозиторий (Only select repositories). Жду… (Ctrl+C — прервать)");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15 * 60);
    while std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_secs(5));
        if let github::Access::Ready(_) = github::repo_access(&got.token, &slug)? {
            eprintln!("Доступ к {slug} есть.");
            return Ok(());
        }
    }
    bail!("доступ к {slug} так и не появился; вход сохранён — установите приложение и запустите sandiq sync")
}

/// Never fails the command: the vault itself is saved.
fn sync_phone(vault: &mut Vault) {
    match vault.sync_phone() {
        Ok(Some(o)) if o.changed => eprintln!("Правки с телефона добавлены в базу."),
        Ok(_) => {}
        Err(e) => eprintln!("Копия для телефона не обновлена: {e}"),
    }
}

fn cmd_sync(ctx: &mut Ctx, vault: &mut Vault) -> Result<()> {
    sync_phone(vault);
    let auth = github::git_auth();
    let outcome = match vault.sync(&auth, None) {
        Err(Error::RemoteKeyMismatch) => {
            eprintln!("База на GitHub не открывается вашим мастер-паролем.");
            eprintln!("Обычно его сменили на другом вашем компьютере; если вы пароль не меняли, файл могли подменить — прервите (Ctrl+C) и проверьте репозиторий.");
            let pw = ctx.read_secret("Мастер-пароль базы на GitHub: ")?;
            vault.sync(&auth, Some(&MasterKey::from_password(&pw)))?
        }
        other => other?,
    };
    print_outcome(&outcome);
    if matches!(outcome, SyncOutcome::Pulled | SyncOutcome::Merged { .. }) {
        sync_phone(vault);
    }
    for w in vault.take_warnings() {
        eprintln!("Внимание: {w}");
    }
    Ok(())
}

fn print_outcome(outcome: &SyncOutcome) {
    match outcome {
        SyncOutcome::NoRemote => println!("Синхронизация не настроена (sandiq remote owner/vault)."),
        SyncOutcome::UpToDate => println!("Синхронизировано, изменений нет."),
        SyncOutcome::Pushed { commits } => println!("Отправлено изменений: {commits}."),
        SyncOutcome::Pulled => println!("Получены изменения с другого компьютера."),
        SyncOutcome::Merged { report } => {
            println!(
                "Слито с изменениями другого компьютера (взято записей: {}, правок с двух сторон: {}).",
                report.taken_from_remote, report.conflicts
            );
        }
        SyncOutcome::Offline { pending } => println!("Нет сети — изменений ждут отправки: {pending}."),
    }
}

/// After a change: try to sync quietly, never fail the command because of the network.
fn print_import_report(r: &sandiq_core::import::Report, dry_run: bool) {
    println!("{}: записей в файле — {}.", r.source_name, r.total);
    let verb = if dry_run { "Будет добавлено" } else { "Добавлено" };
    let mut line = format!("{verb}: {}; уже есть в базе: {}", r.added, r.duplicates);
    if r.attachments > 0 {
        line.push_str(&format!("; вложений: {}", r.attachments));
    }
    println!("{line}.");
    if !r.folders.is_empty() {
        println!("Группы: {}.", r.folders.join(", "));
    }
    if r.changed > 0 {
        println!(
            "У {} тот же сайт и логин, что у записи в базе, но другой пароль — сохранены обе, проверьте, какой верный.",
            records_ru(r.changed)
        );
    }
    for n in &r.notices {
        println!("{n}");
    }
}

/// "1 записи", "5 записей" (after «у»).
fn records_ru(n: usize) -> String {
    let word = if n % 10 == 1 && n % 100 != 11 { "записи" } else { "записей" };
    format!("{n} {word}")
}

pub(crate) fn after_change(vault: &mut Vault) -> Result<()> {
    sync_phone(vault);
    if vault.settings().remote.is_none() {
        return Ok(());
    }
    match vault.sync(&github::git_auth(), None) {
        Ok(SyncOutcome::Offline { pending }) => eprintln!("Нет сети — изменений ждут отправки: {pending}."),
        Ok(outcome) => {
            eprintln!("Синхронизировано.");
            if matches!(outcome, SyncOutcome::Pulled | SyncOutcome::Merged { .. }) {
                sync_phone(vault);
            }
        }
        Err(e) => eprintln!("Сохранено локально; синхронизация не удалась: {e}"),
    }
    for w in vault.take_warnings() {
        eprintln!("Внимание: {w}");
    }
    Ok(())
}

fn apply_args(ctx: &mut Ctx, data: &mut EntryData, a: &EntryArgs, editing: bool) -> Result<()> {
    if let Some(u) = &a.username {
        data.username = u.clone();
    }
    for u in &a.urls {
        if !data.urls.contains(u) {
            data.urls.push(u.clone());
        }
    }
    for t in &a.tags {
        if !data.tags.contains(t) {
            data.tags.push(t.clone());
        }
    }
    if let Some(n) = &a.notes {
        data.notes = if n == "-" { ctx.read_text("Заметка: ")?.to_string() } else { n.clone() };
    }
    if let Some(o) = &a.otp {
        let read;
        let o: &str = if o == "-" {
            read = ctx.read_value("Ссылка otpauth:// или секрет 2FA: ")?;
            &read
        } else {
            if !o.trim().is_empty() {
                eprintln!("Внимание: секрет 2FA в аргументах виден другим программам и попадёт в историю оболочки. В следующий раз: --otp -");
            }
            o
        };
        data.otp = if o.trim().is_empty() {
            String::new()
        } else {
            totp::uri_for(o, &data.title)?
        };
    }
    for (list, protected) in [(&a.fields, false), (&a.secret_fields, true)] {
        for f in list {
            let read;
            let (name, value): (&str, &str) = match f.split_once('=') {
                Some((name, "-")) if protected => {
                    read = ctx.read_value(&format!("{name}: "))?;
                    (name, &read)
                }
                Some((name, value)) => {
                    if protected && !value.is_empty() {
                        eprintln!("Внимание: значение «{name}» в аргументах видно другим программам и попадёт в историю оболочки. В следующий раз: --secret-field {name}");
                    }
                    (name, value)
                }
                None if protected => {
                    read = ctx.read_value(&format!("{f}: "))?;
                    (f.as_str(), &read)
                }
                None => bail!("поле должно быть в виде ИМЯ=ЗНАЧЕНИЕ: {f}"),
            };
            data.fields.retain(|x| x.name != name);
            if !value.is_empty() {
                data.fields.push(CustomField {
                    name: name.to_string(),
                    value: value.to_string(),
                    protected,
                });
            }
        }
    }
    if a.generate {
        data.password = a.gen.generate()?.to_string();
    } else if a.ask_password {
        let p1 = ctx.read_secret("Пароль записи: ")?;
        if !ctx.password_stdin {
            let p2 = prompt::secret("Ещё раз: ")?;
            if *p1 != *p2 {
                bail!("пароли не совпадают");
            }
        }
        data.password = p1.to_string();
    } else if editing {
        // keep the current password
    }
    Ok(())
}

fn title_of(vault: &Vault, id: EntryId) -> String {
    vault
        .db()
        .entry(id)
        .and_then(|e| e.get_title().map(String::from))
        .unwrap_or_default()
}

fn resolve(vault: &Vault, query: &str) -> Result<EntryId> {
    resolve_any(vault, query, false)
}

/// Finds one entry: by UUID, by exact title, or by search if the best hit is clear.
fn resolve_any(vault: &Vault, query: &str, include_trash: bool) -> Result<EntryId> {
    let db = vault.db();
    if let Some(id) = model::parse_entry_id(query) {
        if db.entry(id).is_some() {
            return Ok(id);
        }
    }
    let q = query.trim().to_lowercase();
    let exact: Vec<EntryId> = db
        .iter_all_entries()
        .filter(|e| include_trash || !model::entry_in_trash(db, e.id()))
        .filter(|e| e.get_title().map(|t| t.to_lowercase() == q).unwrap_or(false))
        .map(|e| e.id())
        .collect();
    if exact.len() == 1 {
        return Ok(exact[0]);
    }
    let candidates: Vec<EntryId> = if exact.len() > 1 {
        exact
    } else {
        let mut hits = search::search(db, query, 10);
        if include_trash && hits.is_empty() {
            // search skips the bin; look there by title
            hits = db
                .iter_all_entries()
                .filter(|e| model::entry_in_trash(db, e.id()))
                .filter(|e| e.get_title().map(|t| t.to_lowercase().contains(&q)).unwrap_or(false))
                .map(|e| search::Hit { id: e.id(), score: 1.0 })
                .collect();
        }
        match hits.as_slice() {
            [] => return Err(Error::NotFound(query.to_string()).into()),
            [one] => return Ok(one.id),
            [a, b, ..] if a.score >= b.score + 15.0 => return Ok(a.id),
            many => many.iter().map(|h| h.id).collect(),
        }
    };
    eprintln!("Подходят несколько записей:");
    for id in &candidates {
        if let Some(s) = model::summarize(db, *id) {
            eprintln!("  {}  {}  {}  {}", s.id, s.title, s.username, s.urls.first().cloned().unwrap_or_default());
        }
    }
    Err(Error::Ambiguous(query.to_string()).into())
}

fn field_value(vault: &Vault, id: EntryId, field: &str) -> Result<Zeroizing<String>> {
    let entry = vault.db().entry(id).ok_or_else(|| Error::NotFound(id.to_string()))?;
    let data = model::read_entry(&entry);
    let v = match field.to_lowercase().as_str() {
        "password" | "pass" | "p" => data.password.clone(),
        "username" | "user" | "login" | "u" => data.username.clone(),
        "url" => data.urls.first().cloned().unwrap_or_default(),
        "notes" => data.notes.clone(),
        "title" => data.title.clone(),
        "totp" | "otp" | "2fa" => {
            let t = totp::totp_of(&entry)?;
            t.code_now().code
        }
        _ => data
            .fields
            .iter()
            .find(|f| f.name.eq_ignore_ascii_case(field))
            .map(|f| f.value.clone())
            .ok_or_else(|| Error::NotFound(format!("поле «{field}»")))?,
    };
    Ok(Zeroizing::new(v))
}

pub(crate) fn output_secret(settings: &Settings, value: &str, copy: bool, field: &str) -> Result<()> {
    if copy {
        let secs = settings.clipboard_seconds;
        clipboard::copy_with_timeout(value, secs)?;
        eprintln!("Скопировано ({field}); буфер очистится через {secs} с.");
    } else {
        let mut out = std::io::stdout();
        out.write_all(value.as_bytes())?;
        if out.is_terminal() {
            out.write_all(b"\n")?;
        }
    }
    Ok(())
}

fn cmd_ls(vault: &Vault, query: Option<&str>, trash: bool, json: bool) -> Result<()> {
    let db = vault.db();
    let list: Vec<model::EntrySummary> = match query {
        Some(q) => search::search(db, q, 50)
            .into_iter()
            .filter_map(|h| model::summarize(db, h.id))
            .collect(),
        None => model::list_entries(db, trash),
    };
    if json {
        println!("{}", serde_json::to_string_pretty(&list)?);
        return Ok(());
    }
    for s in &list {
        let group = if s.group.is_empty() { String::new() } else { format!("{}/", s.group.join("/")) };
        let mut flags = String::new();
        if s.has_otp {
            flags.push_str(" [2FA]");
        }
        if !s.attachments.is_empty() {
            flags.push_str(&format!(" [{} влож.]", s.attachments.len()));
        }
        if s.in_trash {
            flags.push_str(" [корзина]");
        }
        println!(
            "{group}{}  {}  {}{flags}",
            s.title,
            s.username,
            s.urls.first().cloned().unwrap_or_default()
        );
    }
    if list.is_empty() {
        eprintln!("Ничего не найдено.");
    }
    Ok(())
}

fn cmd_show(vault: &Vault, id: EntryId, reveal: bool, json: bool) -> Result<()> {
    let db = vault.db();
    let entry = db.entry(id).unwrap();
    let mut data = model::read_entry(&entry);
    let summary = model::summarize(db, id).unwrap();
    if !reveal {
        if !data.password.is_empty() {
            data.password = "••••••••".into();
        }
        for f in data.fields.iter_mut().filter(|f| f.protected) {
            f.value = "••••••••".into();
        }
        if !data.otp.is_empty() {
            data.otp = "(есть)".into();
        }
    }
    if json {
        let v = serde_json::json!({ "summary": summary, "data": &data });
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    println!("Название:  {}", data.title);
    if !summary.group.is_empty() {
        println!("Группа:    {}", summary.group.join("/"));
    }
    println!("Логин:     {}", data.username);
    println!("Пароль:    {}", data.password);
    for (i, u) in data.urls.iter().enumerate() {
        println!("{}{u}", if i == 0 { "Адрес:     " } else { "           " });
    }
    if !data.tags.is_empty() {
        println!("Метки:     {}", data.tags.join(", "));
    }
    if !data.otp.is_empty() {
        println!("2FA:       {}", data.otp);
    }
    for f in &data.fields {
        println!("{}: {}", f.name, f.value);
    }
    for a in &summary.attachments {
        println!("Вложение:  {} ({} байт)", a.name, a.size);
    }
    if !data.notes.is_empty() {
        println!("Заметка:\n{}", data.notes);
    }
    if let Some(m) = summary.modified {
        println!("Изменена:  {}", m.format("%Y-%m-%d %H:%M UTC"));
    }
    if summary.in_trash {
        println!("(в корзине)");
    }
    Ok(())
}
