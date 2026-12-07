//! Terminal prompts. Secrets are read from the terminal without echo.

use std::io::{BufRead, IsTerminal, Write};

use anyhow::Result;
use zeroize::Zeroizing;

pub fn secret(prompt: &str) -> Result<Zeroizing<String>> {
    match rpassword::prompt_password(prompt) {
        Ok(s) => Ok(Zeroizing::new(s)),
        // no terminal to ask on (ENXIO): a script, cron, CI
        Err(e) if e.raw_os_error() == Some(6) || e.kind() == std::io::ErrorKind::NotFound => anyhow::bail!(
            "некому ввести пароль: нет терминала. Откройте базу заранее (sandiq unlock) \
             или передайте мастер-пароль через --password-stdin"
        ),
        Err(e) => Err(e.into()),
    }
}

/// Yes/no question; "no" when there is no terminal.
pub fn confirm(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        return Ok(false);
    }
    eprint!("{question} [y/N] ");
    std::io::stderr().flush()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line)?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes" | "д" | "да"))
}
