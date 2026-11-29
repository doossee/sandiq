# Vault

Личный менеджер паролей. База — один зашифрованный файл KeePass (KDBX 4, Argon2id),
синхронизируется через ваш приватный репозиторий GitHub и открывается мастер-паролем
на любом компьютере. GitHub видит только зашифрованный файл. Тот же файл открывают
KeePassXC (Mac, Windows, Linux), KeePassDX (Android) и KeePassium (iPhone).

## Восстановление доступа — прочитайте до переноса паролей

1. **Мастер-пароль на бумаге, дома.** Его потеря — единственное, что нельзя исправить.
2. **Копии `vault.kdbx`:** этот Mac, GitHub, флешка (`vault backup /Volumes/ФЛЕШКА` или
   «Настройки → Резервная копия»; приложение напоминает раз в неделю).
3. **Если Vault не запускается** — откройте `vault.kdbx` в KeePassXC тем же мастер-паролем.
   Файл лежит в `~/Library/Application Support/Vault/repo/vault.kdbx` и в репозитории на GitHub.
4. **Если потерян доступ к GitHub** — база есть на Mac и на флешке.

Перед переносом настоящих ключей: 2–3 недели ведите базу параллельно с KeePassXC (тот же
файл — Vault подхватывает правки KeePassXC сам) и проверяйте, что ничего не теряется.
Самые важные ключи (ключи резервных копий, файлы `.env`) переносите последними.

## Что внутри

| Часть | Где | Состояние |
|---|---|---|
| Ядро: KDBX 4, записи, история, корзина, поиск, генератор, TOTP, слияние, синхронизация | `crates/vault-core` | готово, покрыто тестами |
| CLI `vault` | `crates/vault-cli` | готово, покрыто тестами |
| Приложение (Tauri 2: Rust + Svelte/TypeScript) | `app/` | собирается и запускается на Linux; на Mac не запускалось (см. ниже) |
| Touch ID, блокировка при сне и блокировке экрана | `crates/vault-macos` | написано, проверено компилятором под `aarch64-apple-darwin`, на Mac не запускалось |
| Связь с расширением (спаривание, шифрование, Native Messaging) | `crates/vault-bridge`, [протокол](docs/browser-protocol.md) | готово, покрыто тестами |
| Расширение Chrome / Edge (Manifest V3) | `extension/` | готово: 47 юнит-тестов и 16 e2e-тестов в Chromium с настоящим хостом; см. [extension/README.md](extension/README.md) |
| Библиотека KDBX | `third_party/keepass` | keepass-rs 0.17.0 с небольшими правками, см. [VAULT_PATCHES.md](third_party/keepass/VAULT_PATCHES.md) |

## Сборка на Mac

Нужны Xcode Command Line Tools (`xcode-select --install`), Rust (`rustup`, 1.89+) и Node.js 20.19+.

```bash
git clone <этот репозиторий> vault-app && cd vault-app
```

CLI:

```bash
cargo build --release -p vault-cli
```

```bash
sudo cp target/release/vault /usr/local/bin/
```

Приложение (`app/src-tauri/target/…` → `Vault.app` и `.dmg`):

```bash
cd app && npm ci && npm run tauri build
```

Хост для расширения браузера:

```bash
cargo build --release -p vault-bridge --bin vault-native-host
```

**Touch ID и подпись.** Ключ для Touch ID хранится в Связке ключей с доступом «только по
биометрии и только на этом Mac». Для этого macOS требует, чтобы приложение было подписано
сертификатом разработчика (Team ID). Неподписанная сборка тоже работает, но слабее: ключ
лежит в обычной связке ключей (доступен только этому приложению), а перед чтением Vault
сам спрашивает Touch ID. Подпись: `APPLE_SIGNING_IDENTITY="Developer ID Application: …" npm run tauri build`.

## GitHub

1. Создайте **приватный** репозиторий, например `you/vault` (можно пустой или с README).
2. Дайте Vault доступ — один из двух способов:
   * **Токен (проще).** github.com → Settings → Developer settings → Personal access tokens →
     Fine-grained tokens → Generate. Repository access: *Only select repositories* → `vault`.
     Permissions → Repository → *Contents: Read and write*. Затем `vault login --token`
     или «Настройки → GitHub → Токен доступа».
   * **«Войти через GitHub» (код на github.com/login/device).** Один раз создайте своё
     *GitHub App* (не OAuth App: только GitHub App ограничивается одним репозиторием):
     Settings → Developer settings → GitHub Apps → New. Callback URL не нужен; включите
     *Enable Device Flow*; Webhook выключите; Permissions → Repository → *Contents: Read and
     write*; снимите *Expire user authorization tokens* (иначе вход придётся повторять каждые
     8 часов). Установите приложение (Install App) **только на репозиторий `vault`**.
     Скопируйте *Client ID* и введите его в Vault (`vault login --client-id Iv23…`).
3. Токен хранится в Связке ключей macOS. Vault ходит только на `github.com` и `api.github.com`.

## Первый запуск

Новая база:

```bash
vault init --repo you/vault
```

Новый Mac, база уже на GitHub:

```bash
vault login --token
```

```bash
vault clone you/vault
```

Уже есть база в KeePassXC:

```bash
vault init --import ~/Passwords.kdbx --repo you/vault
```

То же самое в приложении: экран приветствия → «Создать новую базу» / «Войти через GitHub» /
«Взять существующий файл KeePass».

## CLI

```text
vault get github                пароль в stdout (для скриптов: $(vault get github))
vault get github -c             в буфер обмена, очистится через 30 с (если там всё ещё он)
vault get github -f username    другое поле: username, url, notes, totp, своё поле
vault totp github -c            код 2FA
vault ls [запрос]               список / поиск (опечатки и раскладка: «пшерги» найдёт GitHub)
vault show github [--reveal]    запись целиком
vault add GitHub -u me --url github.com --generate [--words 5] [--otp otpauth://…]
vault edit github --generate    новый пароль; прежний — в истории
vault history github [--reveal] [--restore N]
vault attach github ~/.ssh/id_ed25519      вложение;  vault attachment github id_ed25519 -o файл
vault rm github                 в корзину (30 дней);  vault restore github
vault gen [-l 24] [--words 5]   генератор
vault sync / vault status       синхронизация и её состояние
vault backup /Volumes/USB       копия с проверкой, что она открывается
vault passwd                    сменить мастер-пароль
```

Мастер-пароль спрашивается каждый раз (без эха); для автоматизации — `--password-stdin`.

## Приложение

* **⌥Space** из любого приложения — строка поиска. Enter копирует пароль, ⌘Enter — логин,
  ⌘T — код 2FA. Буфер обмена очищается через 30 секунд, только если там всё ещё скопированное
  Vault, и помечается как «не сохранять в истории буфера».
* Иконка в строке меню: последние записи (клик копирует пароль), «Синхронизировать»,
  «Заблокировать».
* Блокировка: через 10 минут бездействия (настраивается), при сне Mac и при блокировке экрана.
  Ключ и расшифрованные данные стираются из памяти.
* Touch ID: «Настройки → Разблокировка по Touch ID». После перезагрузки Mac и раз в 7 дней —
  снова мастер-пароль.
* Вверху окна — статус: «Синхронизировано 2 мин назад», «Нет сети — 3 изменения ждут», «Ошибка: …».

## Расширение браузера

ID расширения: `bhlpibdigffbkniamnjlcohffbebnhfo`. Сборка и установка — в
[extension/README.md](extension/README.md). Коротко:

```bash
cd extension && npm ci && npm run build
```

Chrome → `chrome://extensions` → «Режим разработчика» → «Загрузить распакованное» → `extension/dist`.
Затем зарегистрируйте хост: в приложении «Настройки → Браузеры → Зарегистрировать в браузерах»
или `vault browser-host`. В расширении нажмите «Подключить», сверьте 6 цифр с окном Vault.

Расширение подставляет пароль только по вашему действию (значок в поле, ⌘⇧L, выбор в списке),
не подставляет во фрейм чужого сайта, на `http://` — только после подтверждения; после входа
с новым паролем предлагает «Сохранить пароль?»; ⌘⇧K — вставить код 2FA. Пароли в хранилище
браузера не попадают. Протокол: [docs/browser-protocol.md](docs/browser-protocol.md).

## Как работает синхронизация

* Каждое сохранение — атомарная запись файла и локальный commit «<имя Mac> <время>».
  Без сети commit'ы копятся и уходят при появлении связи.
* Синхронизация: после сохранения (через 3 секунды тишины), при разблокировке, раз в 5 минут,
  при пробуждении Mac и по кнопке. Fetch → если изменения только с одной стороны —
  fast-forward или push; если с обеих — **слияние по записям** и commit с двумя родителями → push.
* Правила слияния (по UUID записи, с общим предком из git):
  запись есть только с одной стороны — берём; изменена с обеих — побеждает более позднее
  изменение, другая версия уходит в историю записи; удалена с одной стороны и изменена
  с другой — остаётся изменённая, показывается предупреждение. Перемещение в корзину считается
  удалением. Без общего предка — по времени изменения и списку удалённых объектов (как
  «Объединить базы» в KeePassXC).
* Защита от порчи: файл пишется во временный файл, проверяется (открывается тем же ключом),
  `fsync`, затем `rename`. Файл, который не открывается текущим паролем (например, недописанный
  чужой программой), откладывается в сторону и никогда не отправляется.
* Если мастер-пароль сменили на другом компьютере, Vault спросит новый и сохранит ваши правки.

## Безопасность

* Своего шифрования нет: формат KDBX 4 (Argon2id, 64 МиБ, итерации подбираются на ~1 с, не меньше
  10; ChaCha20). Сам мастер-пароль нигде не хранится; в памяти и для Touch ID — только
  `SHA-256(пароль)`, из которого KeePass всё равно строит ключ.
* После блокировки ключа нет в памяти процесса: это проверяет тест, который ищет в памяти
  мастер-пароль, его хэш и составной ключ (`crates/vault-core/tests/memory.rs`).
* На диск в открытом виде ничего не пишется: ни временных файлов, ни кэша поиска; журнал
  `vault.log` — только события («sync ok», «sync error: github access»). Файлы — права 600,
  папка — 700.
* Нет аналитики и телеметрии; сеть — только `github.com` и `api.github.com`.
* Версии зависимостей закреплены (`Cargo.lock`, `package-lock.json`).
* Мастер-пароль при создании: не меньше 5 случайных слов или 16 символов, без повторов и
  последовательностей.
* Не защищает (как и любой менеджер паролей): вредоносная программа под вашим же пользователем,
  пока база открыта; кейлоггер.

## Проверка готовности (раздел 7 спецификации)

| # | Критерий | Как проверено | Итог |
|---|---|---|---|
| 1 | Файл Vault открывает KeePassXC, поля, вложения, TOTP на месте | `crates/vault-cli/tests/cli.rs::file_from_vault_opens_in_keepassxc` с настоящим `keepassxc-cli` (2.7.6) | ✅ |
| 2 | Файл KeePassXC открывается в Vault без потерь | `…::keepassxc_database_imports_without_loss`: экспорт KeePassXC в XML до и после совпадает | ✅ |
| 3 | Правка на Mac 1 видна на Mac 2 | `crates/vault-core/tests/sync.rs::change_on_mac1_appears_on_mac2` (два «Mac» и общий репозиторий) | ✅ (локальный git вместо GitHub) |
| 4 | Одновременные правки: разные записи — обе; одна запись — поздняя, другая в истории | `tests/sync.rs` и 17 тестов `tests/merge.rs` | ✅ |
| 5 | 5 правок без сети → все 5 на сервере | `tests/sync.rs::offline_changes_queue_up_and_go_out_later` | ✅ |
| 6 | Обрыв записи не портит базу и не отправляет битый файл | `tests/cli.rs::killed_while_saving_…` (SIGKILL в 6 моментах) и `tests/sync.rs::interrupted_write_…` | ✅ |
| 7 | Автозаполнение на github.com, google.com, app.example.uz; не на `example.uz.evil.com` и не в чужом iframe | e2e в Chromium: расширение + `vault-native-host` + тестовое приложение (`extension/test/e2e`); проверки на стороне приложения — `crates/vault-bridge/tests/protocol.rs`, `urlmatch` | ✅ (Chromium на Linux) |
| 8 | После автоблокировки ключа нет в памяти, буфер очищен | `tests/memory.rs` (скан памяти процесса), `app/src-tauri/src/core.rs` тесты буфера и автоблокировки | ✅ на Linux; на Mac дамп не снимался |
| 9 | Тесты: KDBX 4, слияние, разбор адресов | `cargo test --workspace` | ✅ |

Не проверено здесь (нужен Mac): запуск `Vault.app`, Touch ID, реакция на сон и блокировку
экрана, глобальная клавиша ⌥Space, иконка в строке меню на macOS, вход через настоящий GitHub,
расширение в Chrome/Edge на Mac (проверялся Chromium на Linux; сочетания клавиш расширения
headless-браузер не доставляет — в тестах вызывается тот же обработчик команды), настоящее
окно спаривания в приложении (в e2e его подтверждает тестовый сервер).

## Тесты

```bash
cargo test --workspace
```

С `keepassxc-cli` в PATH дополнительно выполняются тесты совместимости с KeePassXC
(без него они пропускаются). Расширение (e2e нужен Chromium с Playwright):

```bash
cargo build -p vault-bridge --bins && cd extension && npm ci && npm test && npm run e2e
```

Интерфейс приложения:

```bash
cd app && npm ci && npm run check && npm run build && node tests/screens.mjs /tmp/screens
```

## Устройство

```text
crates/vault-core     ядро: store (файл), model (записи), merge, repo (git), vault (синхронизация),
                      search, generator, totp, urlmatch (автозаполнение), github, config, wipe
crates/vault-cli      CLI `vault`
crates/vault-bridge   канал расширение ↔ приложение; vault-native-host; vault-bridge-dev (тестовый сервер)
crates/vault-macos    Touch ID (Связка ключей), события сна и блокировки
app/                  приложение: src-tauri (Rust), src (Svelte 5 + TypeScript)
extension/            расширение Chrome / Edge (Manifest V3)
third_party/keepass   keepass-rs 0.17.0 + правки Vault
docs/                 протокол расширения
```

Данные на Mac: `~/Library/Application Support/Vault/` (`repo/vault.kdbx`, `config.toml`,
`state.json`, `vault.log`, `browser/`). Другая папка — переменная `VAULT_HOME`.

## Дальше (v0.4)

Firefox, Windows (у Native Messaging на Windows нужен named pipe вместо Unix-сокета),
мобильного приложения в v1 нет — на телефоне базу открывают KeePassDX / KeePassium.
