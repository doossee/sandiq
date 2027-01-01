# Sandiq

*Sandiq* (узб. «сундук») — менеджер паролей. База — один зашифрованный файл KeePass (KDBX 4, Argon2id),
синхронизируется через ваш приватный репозиторий GitHub и открывается мастер-паролем
на любом компьютере. GitHub видит только зашифрованный файл. Тот же файл открывают
KeePassXC (Mac, Windows, Linux), KeePassDX (Android) и KeePassium (iPhone) —
[как пользоваться на телефоне](docs/phone.md).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/main-dark.webp">
  <img alt="Главное окно Sandiq: разделы и группы слева, список записей, запись GitHub с логином, скрытым паролем и кодом 2FA" src="docs/screenshots/main-light.webp">
</picture>

Приложение для macOS в духе Apple Passwords: разделы и группы слева, записи с буквенными
аватарками, поля в карточках, быстрый поиск по ⌥Space из любого приложения, Touch ID.

| | |
|---|---|
| <img alt="Быстрый поиск: запрос git, найдена запись GitHub, внизу клавиши: пароль ↵, логин ⌘↵, код 2FA ⌘T" src="docs/screenshots/quick-search.webp"> | <img alt="Экран блокировки: поле мастер-пароля со стрелкой и кнопка Touch ID" src="docs/screenshots/unlock.webp"> |
| **Быстрый поиск** (⌥Space): ввод → Enter, пароль в буфере на 30 секунд | **Блокировка**: мастер-пароль или Touch ID; видно, почему база закрыта |
| <img alt="Изменение записи GitHub: поля в карточках, кнопки Отмена и Сохранить" src="docs/screenshots/edit.webp"> | <img alt="Контекстное меню записи Hetzner: скопировать пароль, логин, код 2FA, адрес, изменить, удалить" src="docs/screenshots/context-menu.webp"> |
| **Изменение** прямо в карточках; новый пароль придуман заранее | **Контекстное меню** и меню приложения со всеми командами и клавишами |
| <img alt="Настройки в тёмной теме: вкладки Основные, Синхронизация, Мастер-пароль, Браузеры, Копии, Импорт" src="docs/screenshots/settings.webp"> | <img alt="Первый запуск: создать новую базу, скачать базу с GitHub, открыть файл KeePass" src="docs/screenshots/welcome.webp"> |
| **Настройки**: блокировка, синхронизация, мастер-пароль, браузеры, копии, импорт | **Первый запуск**: новая база, база с GitHub или файл KeePass |

Снимки сделаны в превью интерфейса в браузере (`cd app && npm run screens:readme`); в самом
приложении на macOS боковая панель и окно поиска полупрозрачные, шрифт — системный SF Pro.

## Установка

Готовые сборки — на странице [Releases](https://github.com/doossee/sandiq/releases/latest):

| Система | Приложение | Командная строка |
|---|---|---|
| macOS, Apple Silicon (M1 и новее) | `Sandiq_<версия>_macos-arm64.dmg` | `sandiq-cli_<версия>_macos-arm64.tar.gz` |
| macOS, Intel | `Sandiq_<версия>_macos-x64.dmg` | `sandiq-cli_<версия>_macos-x64.tar.gz` |
| Linux x64 | `.AppImage`, `.deb` или `.rpm` (`linux-x64`) | `sandiq-cli_<версия>_linux-x64.tar.gz` |
| Linux ARM64 | `.AppImage`, `.deb` или `.rpm` (`linux-arm64`) | `sandiq-cli_<версия>_linux-arm64.tar.gz` |
| Windows x64 | `.msi` или `setup.exe` (`windows-x64`) | `sandiq-cli_<версия>_windows-x64.zip` |
| Windows ARM64 | `setup.exe` (`windows-arm64`) | `sandiq-cli_<версия>_windows-arm64.zip` |
| Chrome / Edge | `sandiq-extension_<версия>.zip` (см. «Расширение браузера») | |

**Команда `sandiq`** — для терминала, скриптов и [секретов проектов](docs/projects.md). С версии
0.5.0 она входит в приложение (на Windows — с 0.5.11): «Настройки → Терминал → Установить», и
дальше обновляется вместе с ним (на Mac система один раз спросит пароль администратора: команда
ставится в общую папку `/usr/local/bin`; на Windows она кладётся в
`%LOCALAPPDATA%\Programs\Sandiq\bin`, а эта папка добавляется в PATH). Без приложения — на сервере, в Docker, в CI — одной
строкой:

```bash
curl -fsSL https://github.com/doossee/sandiq/releases/latest/download/install.sh | sh
```

Скрипт ([scripts/install.sh](scripts/install.sh)) берёт сборку для вашей системы (на Linux —
статическую: она работает в любом дистрибутиве, в Alpine и `scratch`), сверяет контрольную
сумму с `SHA256SUMS.txt` выпуска и кладёт `sandiq` в `/usr/local/bin` (если туда можно писать,
например под root в Docker) или в `~/.local/bin`. Версия — `SANDIQ_VERSION=0.5.0`, папка —
`SANDIQ_INSTALL_DIR`. На Windows без приложения — архив из таблицы.

**macOS.** Сборки до 0.5.14 включительно не подписаны сертификатом Apple Developer. Следующие
подписываются и проверяются Apple, как только в секретах проекта есть сертификат
([docs/apple.md](docs/apple.md)), — они открываются без предупреждений. При первом запуске
неподписанной сборки macOS скажет, что не может проверить разработчика. Перетащите Sandiq в «Программы»
и снимите карантин:

```bash
xattr -dr com.apple.quarantine /Applications/Sandiq.app
```

или откройте «Системные настройки → Конфиденциальность и безопасность → Всё равно открыть».
Touch ID пока работает в упрощённом режиме (см. «Сборка из исходников на Mac»).

**Windows** — сборки тоже без подписи: SmartScreen попросит «Подробнее → Выполнить в любом случае».
Расширение браузера работает и на Windows (с 0.5.8): «Настройки → Браузеры → Зарегистрировать
в браузерах» записывает Sandiq в реестр для Chrome, Edge, Chromium и Brave. Сочетания показаны как на клавиатуре Windows: Alt+Space —
поиск, Shift+Alt+Space — ввод; если Alt+Space занят другой программой (часто PowerToys Run),
Sandiq об этом скажет. Windows и Linux проверяются в CI сборкой и тестами (тесты — на x64,
ARM64 только собирается); на настоящих машинах приложение не запускалось.

**Обновления.** С версии 0.4.0 Sandiq обновляется сам: раз в сутки проверяет, есть ли новая
версия, и по кнопке «Обновить» скачивает её, проверяет подпись, блокирует базу и
перезапускается. Вручную один раз ставится только сама 0.4.0. Как это устроено и почему
подменённое обновление не установится — [docs/updates.md](docs/updates.md).

**Проверка файлов.** У каждой версии есть `SHA256SUMS.txt` и подписанное GitHub свидетельство
о сборке (build provenance): файл собран из этого репозитория этим workflow, а не подменён.

```bash
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

```bash
gh attestation verify Sandiq_0.3.0_macos-arm64.dmg --repo doossee/sandiq
```

Как выпустить новую версию: поднять версию везде, где она записана (`Cargo.toml`,
`app/src-tauri/Cargo.toml`, `app/src-tauri/tauri.conf.json`, `app/package.json`,
`extension/package.json`, `extension/static/manifest.json` и lock-файлы), описать изменения в
`docs/releases/v<версия>.md` и отправить в `main`. `.github/workflows/release.yml` увидит версию
без тега, соберёт все платформы, подпишет обновления ключом из секретов репозитория (как
создать ключ — [docs/updates.md](docs/updates.md)), опубликует релиз и поставит тег
`v<версия>` на этот commit — через ~25 минут установленные копии смогут обновиться. Если версии
в файлах расходятся, сборка остановится сразу. Отправка в `main` без новой версии ничего не
собирает. Можно и по-старому: на github.com «Releases → Draft a new release», тег `v<версия>`,
«Publish release» — сборка приложит файлы к этому релизу.

## Восстановление доступа — прочитайте до переноса паролей

1. **Мастер-пароль на бумаге, дома.** Его потеря — единственное, что нельзя исправить.
2. **Копии `vault.kdbx`:** этот Mac, GitHub, флешка (`sandiq backup /Volumes/ФЛЕШКА` или
   «Настройки → Копии»; приложение напоминает раз в неделю).
3. **Если Sandiq не запускается** — откройте `vault.kdbx` в KeePassXC тем же мастер-паролем.
   Файл лежит в `~/Library/Application Support/Sandiq/repo/vault.kdbx` и в репозитории на GitHub.
4. **Если потерян доступ к GitHub** — база есть на Mac и на флешке.

Перед переносом настоящих ключей: 2–3 недели ведите базу параллельно с KeePassXC (тот же
файл — Sandiq подхватывает правки KeePassXC сам) и проверяйте, что ничего не теряется.
Самые важные ключи (ключи резервных копий, файлы `.env`) переносите последними.

## Что внутри

| Часть | Где | Состояние |
|---|---|---|
| Ядро: KDBX 4, записи, история, корзина, поиск, генератор, TOTP, слияние, синхронизация | `crates/sandiq-core` | готово, покрыто тестами |
| CLI `sandiq` | `crates/sandiq-cli` | готово, покрыто тестами |
| Приложение (Tauri 2: Rust + Svelte/TypeScript) | `app/` | собирается и запускается на Linux; на Mac не запускалось (см. ниже) |
| Дизайн: профиль, визуальная система, прототипы | `design/`, `.claude/design-profile.md` | см. «Интерфейс» ниже |
| Touch ID, блокировка при сне и блокировке экрана | `crates/sandiq-macos` | написано, проверено компилятором под `aarch64-apple-darwin`, на Mac не запускалось |
| Связь с расширением (спаривание, шифрование, Native Messaging) | `crates/sandiq-bridge`, [протокол](docs/browser-protocol.md) | готово, покрыто тестами |
| Расширение Chrome / Edge (Manifest V3) | `extension/` | готово: 47 юнит-тестов и 16 e2e-тестов в Chromium с настоящим хостом; см. [extension/README.md](extension/README.md) |
| Библиотека KDBX | `third_party/keepass` | keepass-rs 0.17.0 с небольшими правками, см. [SANDIQ_PATCHES.md](third_party/keepass/SANDIQ_PATCHES.md) |

## Сборка из исходников на Mac

Нужны Xcode Command Line Tools (`xcode-select --install`), Rust (`rustup`, 1.89+) и Node.js 20.19+.

```bash
git clone <этот репозиторий> sandiq-app && cd sandiq-app
```

CLI:

```bash
cargo build --release -p sandiq-cli
```

```bash
sudo cp target/release/sandiq /usr/local/bin/
```

Приложение (`app/src-tauri/target/…` → `Sandiq.app` и `.dmg`):

```bash
cd app && npm ci && npm run tauri build
```

Хост для расширения браузера:

```bash
cargo build --release -p sandiq-bridge --bin sandiq-native-host
```

**Touch ID и подпись.** Ключ для Touch ID хранится в Связке ключей с доступом «только по
биометрии и только на этом Mac». Для этого macOS требует подпись сертификатом разработчика
(Team ID) и вложенный профиль Apple с доступом к связке ключей. Без профиля (в сборках проекта
его пока нет) Touch ID тоже работает, но слабее: ключ лежит в обычной связке
ключей (доступен только этому приложению), а перед чтением Sandiq сам спрашивает Touch ID. Подпись: `APPLE_SIGNING_IDENTITY="Developer ID Application: …" npm run tauri build`.

Собранная так копия сама не обновляется — иначе обновление заменило бы её сборкой проекта
(без вашей подписи); новую версию соберите так же ([docs/updates.md](docs/updates.md)).

## GitHub

1. Создайте **приватный** репозиторий, например `you/vault` (можно пустой или с README).
2. Войдите в GitHub — один из трёх способов:
   * **«Войти через GitHub» (по умолчанию).** Кнопка в Sandiq или `sandiq login`. Откроется
     github.com/login/device, код уже скопирован: вставьте его и подтвердите вход. Затем
     установите приложение [*Sandiq Sync*](https://github.com/apps/sandiq-sync) на репозиторий с базой (*Only select repositories* →
     `vault`): Sandiq сам откроет эту страницу и дождётся доступа. У приложения одно право —
     *Contents: Read and write* — и вход видит только выбранные репозитории.

     Кому вы при этом доверяете: владелец общего приложения технически может выпустить
     токен для репозиториев, на которые оно установлено. Файл базы зашифрован мастер-паролем
     и без пароля не читается, но если не хотите доверять и этому — выберите один из двух
     способов ниже.
   * **Своё приложение GitHub.** Доступ к репозиторию не получит никто, кроме вас. Один раз
     создайте своё *GitHub App* (не OAuth App: только GitHub App ограничивается одним
     репозиторием): Settings → Developer settings → GitHub Apps → New. Callback URL не нужен;
     включите *Enable Device Flow*; Webhook выключите; Permissions → Repository → *Contents:
     Read and write*; снимите *Expire user authorization tokens* (иначе вход придётся повторять
     каждые 8 часов). Установите приложение (Install App) **только на репозиторий `vault`**.
     В Sandiq: «Другие способы входа → Своё приложение» и *Client ID* приложения, или
     `sandiq login --client-id Iv23…`.
   * **Токен.** github.com → Settings → Developer settings → Personal access tokens →
     Fine-grained tokens → Generate. Repository access: *Only select repositories* → `vault`.
     Permissions → Repository → *Contents: Read and write*. В Sandiq: «Другие способы входа →
     Токен доступа», или `sandiq login --token`.
3. Токен хранится в системном хранилище паролей: в Связке ключей на macOS, в диспетчере учётных
   данных на Windows, в GNOME Keyring или KWallet (Secret Service) на Linux. Где их нет (сервер,
   контейнер) — в ключах ядра Linux, до перезагрузки; для CI — переменная `SANDIQ_GITHUB_TOKEN`.
   Sandiq ходит только на `github.com` и `api.github.com`
   (плюс проверка обновлений раз в сутки: `github.com`, файлы релизов — `*.githubusercontent.com`).

Своя сборка со своим общим приложением: `SANDIQ_GITHUB_APP_CLIENT_ID` и
`SANDIQ_GITHUB_APP_SLUG` при сборке — см. [docs/github-app.md](docs/github-app.md).

## Первый запуск

Новая база:

```bash
sandiq init --repo you/vault
```

Новый Mac, база уже на GitHub:

```bash
sandiq login --token
```

```bash
sandiq clone you/vault
```

Уже есть база в KeePassXC:

```bash
sandiq init --import ~/Passwords.kdbx --repo you/vault
```

То же самое в приложении: экран приветствия → «Создать новую базу» / «Скачать базу с GitHub» /
«Открыть файл KeePass».

Пароли из браузера или другого менеджера паролей — Пароли Apple, Chrome, Edge, Brave, Opera,
Яндекс, Firefox, Bitwarden, 1Password, LastPass, Dashlane, Proton Pass, KeePass(XC), NordPass,
RoboForm, Enpass, Keeper или любой CSV — переносятся в уже созданную базу: выгрузите их там
в файл и

```bash
sandiq import ~/Downloads/export.csv --dry-run
```

(покажет, что добавится), затем

```bash
sandiq import ~/Downloads/export.csv --remove
```

(добавит и затрёт файл — выгрузка не зашифрована). В приложении — «Настройки → Импорт». Папки
и коды 2FA сохраняются, то, что уже есть в базе, пропускается. Где в каждой программе
выгрузка и что переносится — [docs/import.md](docs/import.md).

## Несколько баз

Личная, рабочая, семейная — у каждой свой файл и свой мастер-пароль, открыта одна. В
приложении: «Настройки → Основные → Базы → Добавить базу…». Потом базы переключаются
в меню внизу боковой панели и на экране блокировки; переключение закрывает открытую базу.

Новая база по умолчанию синхронизируется через тот же репозиторий, в своей ветке (`rabota`,
`semya`): на GitHub ничего настраивать не нужно. Базу, которой вы поделитесь с командой,
положите в отдельный репозиторий — доступ к нему не откроет остальные. На другом компьютере
базу подключают там же, «Добавить базу → С другого компьютера», или `sandiq vault clone`.

```bash
sandiq vault new Работа
```

```text
sandiq vault                     базы на этом компьютере (* — текущая)
sandiq vault use Работа          сделать текущей — для команд sandiq и приложения
sandiq --vault rabota get github одна команда с другой базой; или SANDIQ_VAULT=rabota
sandiq vault new Клиент --repo owner/client-vault   в отдельном репозитории
sandiq vault clone [rabota]      подключить на другом компьютере; без имени — что есть в репозитории
sandiq vault rename rabota "Работа ООО"
sandiq vault rm rabota           убрать с этого компьютера (в репозитории она остаётся)
```

Папку проекта можно привязать к базе: когда баз несколько, `sandiq env link` записывает в
`.sandiq.toml` и её (`vault = "rabota"`), и `sandiq run` в этой папке берёт переменные из
неё, какая бы база ни была текущей.

## Секреты проектов

Переменные окружения проектов — вместо файлов `.env` и своего сервера HashiCorp Vault. Они
лежат в той же зашифрованной базе, синхронизируются с ней и попадают только в окружение
запущенной команды:

```bash
sandiq env import .env myapp/dev
```

```bash
sandiq run myapp/dev -- npm start
```

Из HashiCorp Vault — один секрет или целая папка (адрес и токен берутся из `VAULT_ADDR` и
`VAULT_TOKEN`, как у программы `vault`):

```bash
sandiq env import vault:secret/myapp/ myapp
```

`sandiq env link myapp/dev` запоминает окружение для папки проекта — дальше просто
`sandiq run -- npm start`. Выгрузка для shell, Docker, GitHub Actions, несколько окружений
сразу, сравнение с `.env` и Vault — [docs/projects.md](docs/projects.md).

**На серверы и в CI** не нужно отдавать ни мастер-пароль, ни базу: `sandiq env seal
myapp/production` делает отдельный зашифрованный файл с одним окружением и его собственным
ключом. Файл лежит в git проекта, ключ — в секретах CI:

```yaml
- uses: doossee/sandiq@v0.5.0
  with:
    file: deploy/myapp-production.kdbx
    key: ${{ secrets.SANDIQ_KEY }}
```

На сервере — `SANDIQ_KEY=… sandiq run --file myapp-production.kdbx -- ./server`; для Linux есть
статическая сборка в один файл. Docker, Compose, Kubernetes, systemd —
[docs/servers.md](docs/servers.md).

**Свой сервер по SSH** — переменные можно менять у себя, а на сервер они придут сами:

```bash
sandiq server add myapp/production deploy@203.0.113.10
```

Sandiq поставит на сервер CLI и положит туда окружение. После этого каждое `sandiq env set`
и каждая правка записи в приложении отправляются на сервер, а программа, запущенная через
`sandiq run --watch`, перезапускается с новыми значениями. Для Compose — `--compose /srv/myapp`:
после изменения выполнится `docker compose up -d`. Подробнее —
[docs/servers.md](docs/servers.md#сразу-на-серверы-sandiq-server).

## CLI

```text
sandiq get github                пароль в stdout (для скриптов: $(sandiq get github))
sandiq get github -c             в буфер обмена, очистится через 30 с (если там всё ещё он)
sandiq get github -f username    другое поле: username, url, notes, totp, своё поле
sandiq totp github -c            код 2FA
sandiq ls [запрос]               список / поиск (опечатки и раскладка: «пшерги» найдёт GitHub)
sandiq show github [--reveal]    запись целиком
sandiq add GitHub -u me --url github.com --generate [--words 5] [--otp -]
                                 --otp - и --secret-field ИМЯ спрашивают значение скрыто
                                 (или читают из stdin): в аргументах его видно в ps и истории
sandiq edit github --generate    новый пароль; прежний — в истории
sandiq history github [--reveal] [--restore N]
sandiq attach github ~/.ssh/id_ed25519      вложение;  sandiq attachment github id_ed25519 -o файл
sandiq rm github                 в корзину (30 дней);  sandiq restore github
sandiq gen [-l 24] [--words 5]   генератор
sandiq sync / sandiq status       синхронизация и её состояние
sandiq phone [ПАПКА] [--off]     копия для телефона, правки в обе стороны (docs/phone.md)
sandiq backup /Volumes/USB       копия с проверкой, что она открывается
sandiq import export.csv [--dry-run] [--group G] [--remove]
                                 перенести пароли из другой программы (docs/import.md)
sandiq env [show|set|unset|import|export|link|seal|key|rm]
                                 переменные окружения проектов (docs/projects.md)
sandiq run myapp/dev -- npm start   команда с этими переменными
sandiq run --file app.kdbx -- ./server   на сервере, ключ в SANDIQ_KEY (docs/servers.md)
sandiq server [add|ls|push|rm]   свои серверы по SSH: изменения окружения уходят туда сами
sandiq run --watch --file … -- ./server  перезапускать команду, когда пришли новые переменные
sandiq unlock / sandiq lock      открыть базу заранее / закрыть сразу (lock --all — все базы)
sandiq vault [ls|use|new|clone|rename|rm]   несколько баз; --vault БАЗА — одна команда с другой
sandiq passwd                    сменить мастер-пароль
```

Мастер-пароль вводится без эха. После этого база остаётся открытой, пока ей пользуются
(закрывается через «Блокировать после бездействия», по умолчанию 10 минут без дела, и не
позже чем через 12 часов; `sandiq lock` — сразу); `SANDIQ_NO_AGENT=1` — спрашивать каждый
раз. Для автоматизации — `--password-stdin`.

## Приложение

* **⌥Space** из любого приложения — строка поиска. Enter копирует пароль, ⌘Enter — логин,
  ⌘T — код 2FA, ⌘O — открыть запрос в главном окне. Буфер обмена очищается через 30 секунд,
  только если там всё ещё скопированное Sandiq, и помечается как «не сохранять в истории буфера».
* **⇧⌥Space — ввести логин в другое приложение** (macOS, Windows и Linux с X11). Поставьте курсор в поле
  входа где угодно — в Claude Desktop и его встроенном браузере, в приложении, в окне
  терминала — и нажмите ⇧⌥Space. Откроется та же строка поиска с пометкой, куда пойдёт ввод;
  Enter — Sandiq сам наберёт логин, Tab, пароль и Enter, как с клавиатуры. ⌘Enter — только
  логин, ⇧Enter — только пароль (для входа в два шага), ⌘T — код 2FA. Если окно знает адрес
  страницы (Safari, Chrome), подходящие записи будут первыми. Если база закрыта, Sandiq
  сначала спросит мастер-пароль или Touch ID, а потом сам откроет окно ввода — нажимать
  ⇧⌥Space второй раз не нужно (так же и с ⌥Space).
  Пароль не проходит через буфер обмена, и его не нужно писать Claude в чат: Sandiq сам
  печатает его в поле. Перед каждым символом он проверяет, что впереди всё ещё то же
  приложение, — если фокус ушёл (уведомление, другое окно), ввод останавливается.
  На macOS нужно один раз разрешить: Системные настройки → Конфиденциальность и безопасность →
  Универсальный доступ → Sandiq (Sandiq подскажет и откроет это место сам). После
  обновления неподписанной сборки macOS иногда забывает разрешение — тогда
  уберите Sandiq из списка кнопкой «−» и добавьте снова.
  На Linux ввод работает в сеансе X11 (через XTest, разрешение не нужно) и набирает любые
  буквы, какая бы раскладка ни была включена. В сеансе Wayland программам не дают нажимать
  клавиши в чужих окнах, поэтому там ⇧⌥Space нет — копируйте через ⌥Space или войдите в
  сеанс «GNOME на Xorg» / «Plasma (X11)».
* **Главное окно**: слева разделы (Все, Коды 2FA, С вложениями, Удалённые) и группы KeePass,
  в середине список, справа запись. Пароль и код 2FA скрыты, пока не нажать «Показать»;
  копировать можно и не показывая. Удалённые записи хранятся 30 дней, у пароля есть история
  прежних версий.
* **Клавиши**: ⌘F поиск, ↑↓ выбор, Enter — пароль, ⌘Enter — логин, ⌘T — код 2FA,
  ⌘E изменить, ⌘S сохранить, ⌘N новая запись, ⌘⌫ удалить (⌘Z вернуть), ⌘1–⌘4 разделы,
  ⌃⌘S боковая панель, ⌘, настройки, ⌘L заблокировать. Все команды есть в меню «Файл», «Запись»
  и «Вид»; правый щелчок по записи (или Shift+F10) открывает её контекстное меню.
* **Синхронизация**: статус внизу боковой панели («Синхронизировано 2 мин назад», «Нет сети —
  3 изменения ждут»); ошибка показывается над записью вместе с кнопкой, которая её исправляет
  («Войти в GitHub заново», «Проверить репозиторий»).
* Иконка в строке меню: последние записи (клик копирует пароль), «Синхронизировать»,
  «Заблокировать».
* **Закрытое окно не держит память.** Закройте главное окно — Sandiq останется в строке меню
  (на Windows и Linux — в трее), база при этом не закрывается, а окно вместе со своим
  веб-движком уходит из памяти. Открытое снова, оно встаёт на прежнее место. Окно с несохранёнными правками только прячется — правки на месте. Окно
  поиска ⌥Space создаётся при первом нажатии (около четверти секунды) и закрывается после
  10 минут без дела.
* Блокировка: через 10 минут бездействия (настраивается; бездействие — когда не трогают
  клавиатуру и мышь, в любом приложении; на Linux так в GNOME и KDE, на других рабочих столах —
  когда не пользуются Sandiq), при сне компьютера и при блокировке экрана (Mac, Win+L, экран
  блокировки GNOME и KDE); это можно выключить: «Настройки → Основные → Блокировать вместе с
  экраном». На экране входа написано, почему база
  закрылась. Ключ и расшифрованные данные стираются из памяти.
* Touch ID на Mac, Windows Hello на Windows (лицо, отпечаток или PIN): «Настройки → Основные →
  Открывать по …». После перезагрузки компьютера и раз в 7 дней — снова мастер-пароль.
* Светлая и тёмная тема — как в системе; ⌘+ / ⌘− увеличивают текст.

## Интерфейс

Интерфейс сделан по процессу дизайн-плагина fntasy-studio: профиль проекта
(`.claude/design-profile.md`: кто пользуется, задачи, пороги), визуальная система
(`design/system.md`: цвета, шрифты, отступы, компоненты), прототипы вариантов (`design/`),
слепое сравнение вариантов и независимое ревью готовых экранов по правилам доступности
(контраст WCAG AA в обеих темах, клавиатура, фокус, подсказки).

Посмотреть интерфейс без Mac и без базы — превью с поддельными данными:

```bash
cd app && npm ci && npm run preview:design
```

Затем откройте `http://127.0.0.1:4173/index.html?state=main` (другие состояния — в начале
`app/tests/mock-tauri.js`: `?state=locked`, `?state=welcome`, `/quick.html?state=quick&window=quick`,
`&status=offline`, `&bin=1` и т. д.).

## Расширение браузера

ID расширения: `bhlpibdigffbkniamnjlcohffbebnhfo` (у копии из Chrome Web Store —
`kclejbiihamgljojkfmoghpddhgjkjke`; приложение пускает обе). Готовое расширение — `sandiq-extension_<версия>.zip`
в [Releases](https://github.com/doossee/sandiq/releases/latest): распакуйте в постоянную папку, затем
Chrome → `chrome://extensions` → «Режим разработчика» → «Загрузить распакованное» → эта папка.
Файл `…_chrome-web-store.zip` — только для загрузки в магазин: распакованный, он получает
другой ID, и приложение его не пустит. Копию из папки Chrome не обновляет — новую версию
ставьте так же; расширение из Chrome Web Store обновляется само.
Собрать самому (подробности — в [extension/README.md](extension/README.md)):

```bash
cd extension && npm ci && npm run build
```

и загрузите `extension/dist` тем же способом. Публикация в Chrome Web Store готовится:
[extension/store/README.md](extension/store/README.md); политика конфиденциальности —
[docs/privacy.md](docs/privacy.md).
Затем зарегистрируйте хост: в приложении «Настройки → Браузеры → Зарегистрировать в браузерах»
или `sandiq browser-host`. В расширении нажмите «Подключить», сверьте 6 цифр с окном Sandiq.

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
* Если мастер-пароль сменили на другом компьютере, Sandiq спросит новый и сохранит ваши правки.

## Безопасность

* Своего шифрования нет: формат KDBX 4 (Argon2id, 64 МиБ, итерации подбираются на ~1 с, не меньше
  10; ChaCha20). Сам мастер-пароль нигде не хранится; в памяти и для Touch ID — только
  `SHA-256(пароль)`, из которого KeePass всё равно строит ключ.
* После блокировки в памяти процесса нет ни ключа, ни расшифрованных данных: освобождаемая
  память обнуляется (свой аллокатор во всех программах), а тест ищет в памяти мастер-пароль,
  его хэш, составной ключ, заголовок, пароль, заметку и секрет 2FA записи, вложение и
  расшифрованный XML (`crates/sandiq-core/tests/memory.rs`; без обнуления он падает).
* Файл с GitHub недоверенный: до расшифровки проверяются пределы параметров KDF, принимается
  только KDBX 4, а более старый файл (откат) или файл под прежним паролем не принимается молча.
  Токен GitHub уходит только на `https://github.com`.
* Интерфейс получает секрет записи только по «Показать» / «Копировать», а не при выборе записи.
* На диск в открытом виде ничего не пишется: ни временных файлов, ни кэша поиска; журнал
  `sandiq.log` — только события («sync ok», «sync error: github access»). Файлы — права 600,
  папка — 700.
* Нет аналитики и телеметрии; сеть — только `github.com` и `api.github.com`, плюс проверка
  обновлений раз в сутки (без версии и идентификаторов; выключается в настройках).
* Обновление ставится только с подписью ключа проекта, привязанной к его версии: файл с чужой
  подписью или старая версия под видом новой не установятся ([docs/updates.md](docs/updates.md)).
* Версии зависимостей закреплены (`Cargo.lock`, `package-lock.json`).
* Мастер-пароль при создании: не меньше 5 случайных слов или 16 символов, без повторов и
  последовательностей.
* CLI держит базу открытой между командами в отдельном процессе: ключ (не пароль) отдаётся
  через Unix-сокет только процессам того же пользователя, отладчик и дампы памяти к этому
  процессу не подключаются, он завершается по таймеру, `sandiq lock` и смене пароля
  ([docs/projects.md](docs/projects.md#мастер-пароль-не-на-каждую-команду)).
* Не защищает (как и любой менеджер паролей): вредоносная программа под вашим же пользователем,
  пока база открыта; кейлоггер.
* Аудит безопасности 0.3.0 — что проверено, что найдено и исправлено, что остаётся:
  [docs/security-audit.md](docs/security-audit.md).

## Проверка готовности (раздел 7 спецификации)

| # | Критерий | Как проверено | Итог |
|---|---|---|---|
| 1 | Файл Sandiq открывает KeePassXC, поля, вложения, TOTP на месте | `crates/sandiq-cli/tests/cli.rs::file_from_vault_opens_in_keepassxc` с настоящим `keepassxc-cli` (2.7.6) | ✅ |
| 2 | Файл KeePassXC открывается в Sandiq без потерь | `…::keepassxc_database_imports_without_loss`: экспорт KeePassXC в XML до и после совпадает | ✅ |
| 3 | Правка на Mac 1 видна на Mac 2 | `crates/sandiq-core/tests/sync.rs::change_on_mac1_appears_on_mac2` (два «Mac» и общий репозиторий) | ✅ (локальный git вместо GitHub) |
| 4 | Одновременные правки: разные записи — обе; одна запись — поздняя, другая в истории | `tests/sync.rs` и 17 тестов `tests/merge.rs` | ✅ |
| 5 | 5 правок без сети → все 5 на сервере | `tests/sync.rs::offline_changes_queue_up_and_go_out_later` | ✅ |
| 6 | Обрыв записи не портит базу и не отправляет битый файл | `tests/cli.rs::killed_while_saving_…` (SIGKILL в 6 моментах) и `tests/sync.rs::interrupted_write_…` | ✅ |
| 7 | Автозаполнение на github.com, google.com, app.example.uz; не на `example.uz.evil.com` и не в чужом iframe | e2e в Chromium: расширение + `sandiq-native-host` + тестовое приложение (`extension/test/e2e`); проверки на стороне приложения — `crates/sandiq-bridge/tests/protocol.rs`, `urlmatch` | ✅ (Chromium на Linux) |
| 8 | После автоблокировки ключа нет в памяти, буфер очищен | `tests/memory.rs` (скан памяти процесса), `app/src-tauri/src/core.rs` тесты буфера и автоблокировки | ✅ на Linux; на Mac дамп не снимался |
| 9 | Тесты: KDBX 4, слияние, разбор адресов | `cargo test --workspace` | ✅ |

Не проверено здесь (нужен Mac): запуск `Sandiq.app`, Touch ID, реакция на сон и блокировку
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
cargo build -p sandiq-bridge --bins && cd extension && npm ci && npm test && npm run e2e
```

Интерфейс приложения (проверка типов, сборка, снимки всех состояний):

```bash
cd app && npm ci && npm run check && npm run build && node tests/screens.mjs /tmp/screens
```

Снимки для этого README (`docs/screenshots/`, WebP; нужен Python с Pillow):

```bash
cd app && npm run screens:readme
```

## Устройство

```text
crates/sandiq-core     ядро: store (файл), model (записи), merge, repo (git), vault (синхронизация),
                      search, generator, totp, urlmatch (автозаполнение), github, config, wipe,
                      import (выгрузки других программ), projects (окружения), hashivault (чтение Vault),
                      vaults (несколько баз: vaults.toml, у каждой своя папка и ветка git)
crates/sandiq-cli      CLI `sandiq`; agent — база открыта между командами
crates/sandiq-bridge   канал расширение ↔ приложение; sandiq-native-host; sandiq-bridge-dev (тестовый сервер)
crates/sandiq-macos    Touch ID (Связка ключей), события сна и блокировки
crates/sandiq-autotype ввод в другое приложение, как с клавиатуры (⇧⌥Space; macOS, Windows)
app/                  приложение: src-tauri (Rust; cli — установка команды sandiq), src (Svelte 5 + TypeScript)
extension/            расширение Chrome / Edge (Manifest V3)
third_party/keepass   keepass-rs 0.17.0 + правки Sandiq
design/               визуальная система и прототипы интерфейса
docs/                 протокол расширения, импорт, секреты проектов и серверов, снимки экранов
action.yml            GitHub Action: переменные запечатанного окружения для шагов job (docs/servers.md)
scripts/install.sh    установка команды sandiq одной строкой (curl … | sh)
```

Данные на Mac: `~/Library/Application Support/Sandiq/` (`repo/vault.kdbx`, `config.toml`,
`state.json`, `sandiq.log`, `browser/`, `agent.sock`, пока база открыта в CLI). Другие базы —
в `vaults/<имя>/` с тем же устройством, их список — `vaults.toml`. Другая папка — переменная
`SANDIQ_HOME`.

## Дальше

Firefox, Windows Hello вместо мастер-пароля на Windows,
выпуск приложения для iPhone в TestFlight ([docs/iphone.md](docs/iphone.md)). На Android базу открывает KeePassDX ([docs/phone.md](docs/phone.md)).

## Лицензия

MIT — см. [LICENSE](LICENSE). Сторонние материалы (keepass-rs, список слов EFF,
Public Suffix List) и их лицензии перечислены в [NOTICE.md](NOTICE.md).
