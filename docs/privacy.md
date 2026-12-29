# Политика конфиденциальности Sandiq

Действует с 11 декабря 2026 года. Относится к приложению Sandiq, команде `sandiq` и
расширению Sandiq для браузеров Chrome и Edge. [English version below](#sandiq-privacy-policy).

**Коротко.** Разработчики Sandiq не получают ваших данных. У проекта нет своих серверов,
аналитики, рекламы и отчётов об ошибках. Пароли хранятся в зашифрованном файле на вашем
компьютере и, если вы включите синхронизацию, в вашем собственном репозитории GitHub.

## Расширение браузера

**Что оно читает.** Адрес открытой страницы (и адреса страниц, внутри которых она открыта
фреймом) и поля форм входа на ней. Это нужно, чтобы найти поля логина, пароля и кода 2FA
и выбрать записи, сохранённые для этого сайта.

**Кому передаёт.** Только приложению Sandiq на этом же компьютере: через Native Messaging
браузера и программу `sandiq-native-host`, которая ставится вместе с приложением. Сообщения
зашифрованы (XChaCha20-Poly1305) ключом, который появляется при подключении расширения к
приложению по 6-значному коду. В интернет расширение ничего не отправляет.

**Логин и пароль из отправленной формы.** Когда вы входите на сайт, расширение передаёт
введённые логин и пароль приложению Sandiq, чтобы сравнить их с сохранёнными и, если они
новые или изменились, предложить «Сохранить пароль?». До вашего ответа они лежат только в
памяти расширения. В базу они попадают, только если вы нажмёте «Сохранить».

**Что хранит.** В хранилище браузера (`chrome.storage.local`) — только ключи подключения к
приложению: свою пару ключей X25519, открытый ключ приложения и номер подключения. Паролей,
кодов и истории посещений расширение не хранит.

**Чего не делает.** Не продаёт и не передаёт данные третьим лицам, не использует их для
рекламы, оценки кредитоспособности и чего-либо, кроме подстановки и сохранения паролей.
Не загружает и не выполняет код из интернета.

## Приложение и команда `sandiq`

* **База паролей** — файл KeePass (KDBX 4), зашифрованный мастер-паролем, на вашем
  компьютере.
* **Синхронизация** (если вы её включили) отправляет зашифрованный файл базы в ваш
  репозиторий на GitHub от имени вашего аккаунта GitHub. Мастер-пароль и расшифрованные
  записи никуда не отправляются. Токен доступа к GitHub хранится в системном хранилище
  паролей (Связка ключей на macOS, диспетчер учётных данных на Windows, GNOME Keyring или
  KWallet на Linux).
* **Обновления.** Приложение проверяет новые версии на GitHub (github.com). Проверку можно
  выключить: «Настройки → Основные → Обновления».
* **Служебный журнал** событий (без паролей и записей) хранится в папке Sandiq на вашем
  компьютере и никуда не отправляется.

На GitHub действуют правила GitHub: [GitHub Privacy Statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement).

## Вопросы

Задайте вопрос в [Issues](https://github.com/doossee/sandiq/issues) проекта. Изменения
этой политики видны в истории файла в репозитории.

---

# Sandiq privacy policy

Effective December 11, 2026. Covers the Sandiq app, the `sandiq` command and the Sandiq
extension for Chrome and Edge.

**In short.** The Sandiq developers receive none of your data. The project has no servers
of its own, no analytics, no ads and no crash reports. Passwords live in an encrypted file
on your computer and, if you turn on sync, in your own GitHub repository.

## Browser extension

**What it reads.** The address of the open page (and of the pages that frame it) and the
login form fields on it, to find the username, password and 2FA code fields and to pick
the entries saved for that site.

**Where it sends data.** Only to the Sandiq app on the same computer, through the
browser's Native Messaging and the `sandiq-native-host` program installed with the app.
Messages are encrypted (XChaCha20-Poly1305) with a key set up when you connect the
extension to the app with a 6-digit code. The extension sends nothing to the internet.

**Credentials from a submitted form.** When you sign in to a site, the extension passes
the username and password you typed to the Sandiq app, which compares them with the saved
ones and, if they are new or changed, offers "Save password?". Until you answer they are
kept only in the extension's memory. They are stored only if you click "Save".

**What it stores.** In the browser's storage (`chrome.storage.local`), only the keys of
its connection to the app: its own X25519 key pair, the app's public key and a connection
ID. It stores no passwords, codes or browsing history.

**What it does not do.** It does not sell or transfer data to third parties, and does not
use it for advertising, creditworthiness or anything other than filling in and saving
passwords. It does not download or run code from the internet.

## App and `sandiq` command

* **The password database** is a KeePass file (KDBX 4) encrypted with your master
  password, on your computer.
* **Sync** (if you turn it on) uploads the encrypted database file to your GitHub
  repository as your GitHub account. The master password and decrypted entries are never
  sent anywhere. The GitHub access token is kept in the system password store (Keychain on
  macOS, Credential Manager on Windows, GNOME Keyring or KWallet on Linux).
* **The copy for your phone** (if you turn it on) is the same encrypted file, written to the
  folder you choose. In iCloud Drive or another cloud folder, that service stores it.
* **The iPhone app** talks to GitHub only. The key behind Face ID stays in that iPhone's
  Keychain. For suggestions above the keyboard, iOS keeps a list of sites, user names and
  passkey names on the phone, without passwords.
* **The Android app** talks to GitHub only. The key behind the fingerprint, the GitHub token and
  a list of sites, user names and passkey names (without passwords) are encrypted with keys
  from the phone's Android Keystore. The app is excluded from Google backups. It collects no
  data and has no ads or analytics.
* **Updates.** The app checks GitHub (github.com) for new versions. You can turn this off
  in Settings → General → Updates.
* **An event log** (no passwords or entries) is kept in the Sandiq folder on your computer
  and is not sent anywhere.

GitHub's own terms apply on GitHub: [GitHub Privacy Statement](https://docs.github.com/site-policy/privacy-policies/github-general-privacy-statement).

## Questions

Ask in the project's [Issues](https://github.com/doossee/sandiq/issues). Changes to this
policy show in the file's history in the repository.
