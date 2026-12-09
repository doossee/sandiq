use thiserror::Error;

/// Errors from the Sandiq core. Messages never contain secrets or entry contents.
#[derive(Debug, Error)]
pub enum Error {
    #[error("неверный мастер-пароль или файл повреждён")]
    WrongKeyOrCorrupt,
    #[error("файл базы повреждён: {0}")]
    Corrupt(String),
    #[error("ошибка записи файла: {0}")]
    Io(#[from] std::io::Error),
    #[error("не удалось зашифровать базу: {0}")]
    Save(String),
    #[error("проверка после сохранения не прошла: файл не открывается тем же ключом")]
    VerifyFailed,
    #[error("запись не найдена: {0}")]
    NotFound(String),
    #[error("несколько записей подходят под «{0}», уточните запрос")]
    Ambiguous(String),
    #[error("слабый мастер-пароль: {0}")]
    WeakPassword(String),
    #[error("неверные данные: {0}")]
    Invalid(String),
    /// a server reached over SSH: the message says which and what happened
    #[error("{0}")]
    Server(String),
    #[error("TOTP: {0}")]
    Totp(String),
    #[error("git: {0}")]
    Git(String),
    #[error("GitHub: {0}")]
    GitHub(String),
    #[error("репозиторий не найден или у входа в GitHub нет к нему доступа")]
    RepoNotFound,
    #[error("нет сети: {0}")]
    Offline(String),
    #[error("не удалось проверить сертификат сервера — возможно, соединение перехватывают: {0}")]
    Tls(String),
    #[error("копия базы на сервере старее той, что уже была на этом Mac (версия {remote} < {seen}) — возможно, её подменили. Синхронизация остановлена")]
    Rollback { remote: u64, seen: u64 },
    #[error("база на сервере зашифрована другим мастер-паролем; введите пароль от неё")]
    RemoteKeyMismatch,
    #[error("настройки: {0}")]
    Config(String),
    #[error("база занята другим процессом Sandiq")]
    Locked,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

impl From<git2::Error> for Error {
    fn from(e: git2::Error) -> Self {
        use git2::ErrorClass;
        match e.class() {
            ErrorClass::Net | ErrorClass::Ssl | ErrorClass::Os if e.code() != git2::ErrorCode::Auth => {
                Error::Offline(e.message().to_string())
            }
            _ => Error::Git(e.message().to_string()),
        }
    }
}
