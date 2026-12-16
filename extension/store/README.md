# Sandiq в Chrome Web Store

Всё для карточки расширения: тексты, ответы для вкладки «Конфиденциальность», инструкция
для проверяющих и картинки. Картинки сделаны из настоящего расширения
(`node scripts/store-shots.ts`, см. начало скрипта); сайты на них вымышленные
(`example.com`, `example.net`).

## Порядок публикации

1. **Аккаунт разработчика.** [Панель разработчика](https://chrome.google.com/webstore/devconsole):
   взнос 5 $ один раз; в аккаунте Google должна быть включена двухэтапная проверка.
2. **Первая загрузка.** «Новый элемент» → файл `sandiq-extension_<версия>_chrome-web-store.zip`
   из [выпуска](https://github.com/doossee/sandiq/releases/latest). Это то же расширение, что
   и `sandiq-extension_<версия>.zip`, только без поля `key` в `manifest.json`: с ним магазин
   файл не принимает. ID элемента появится сразу, до проверки (адрес вида
   `.../devconsole/.../<ID>/edit`, 32 буквы a–p). У Sandiq это
   `kclejbiihamgljojkfmoghpddhgjkjke` (с версии 0.5.5 приложение его пускает).
3. **ID — в приложение.** Магазин выдаёт свой ID, а приложение пускает к себе только
   известные расширения. Добавьте ID в `EXTENSION_IDS` в
   [`crates/sandiq-bridge/src/install.rs`](../../crates/sandiq-bridge/src/install.rs) и в
   `EXTENSION_IDS=(…)` в [`extension/install-host.sh`](../install-host.sh) (тест следит, чтобы
   списки совпадали), выпустите новую версию. Обновлённое приложение само перепишет
   регистрацию в браузерах при запуске; ставить хост заново не нужно.
4. **Карточка, конфиденциальность, распространение** — тексты ниже.
5. **Отправить на проверку** — после выхода версии приложения из шага 3, иначе расширение из
   магазина не подключится. Из-за доступа ко всем сайтам проверка обычно занимает от
   нескольких дней.
6. **Обновления.** Каждый выпуск сам загружает новую версию в магазин и отправляет её на
   проверку, если в репозитории есть ключи (раздел «Новые версии в магазин — сами» ниже).
   Без ключей — вручную: «Пакет → Загрузить новый пакет» с `…_chrome-web-store.zip` из
   выпуска и снова на проверку. Версия в пакете должна быть больше прежней.

Edge ставит расширения из Chrome Web Store (кнопка «Разрешить расширения из других
магазинов»). Если публиковать и в [Edge Add-ons](https://partner.microsoft.com/dashboard/microsoftedge)
(бесплатно), там будет ещё один ID — его тоже в `EXTENSION_IDS`.

## Новые версии в магазин — сами

Chrome сам обновляет расширение, установленное из Chrome Web Store (проверяет раз в
несколько часов). Копию, загруженную из папки («Загрузить распакованное»), он не обновляет
никогда — поэтому, когда магазин одобрит Sandiq, поставьте его оттуда, а распакованную
копию удалите (и заново нажмите «Подключить»: для приложения это другое расширение).

Чтобы каждая версия попадала в магазин без ручной загрузки, выпуск (шаг «Chrome Web Store»
в `.github/workflows/release.yml`) загружает `…_chrome-web-store.zip` и отправляет его на
проверку. Нужны ключи; без них шаг пишет, что ключей нет, и выпуск идёт дальше. Один раз,
минут 10 (экраны Google иногда переименовывают — ищите по смыслу):

1. [console.cloud.google.com](https://console.cloud.google.com) — новый проект, имя любое
   (например `sandiq-store`).
2. «APIs & Services → Library» → **Chrome Web Store API** → **Enable**.
3. «Google Auth Platform» (экран согласия OAuth) → **Get started**: имя приложения любое,
   почта своя. Audience — **External** (у обычного Gmail «Internal» нет). Потом
   **Publish app**, чтобы статус стал «In production»: в режиме «Testing» ключ перестаёт
   работать через 7 дней.
4. «Clients» → **Create client** → тип **Desktop app**. Сохраните Client ID и Client secret.
5. На своём компьютере: `npx chrome-webstore-upload-keys` — введите Client ID и secret и
   разрешите доступ в окне Google. Предупреждение «Google hasn't verified this app»
   относится к вашему же приложению из шага 3: «Advanced → Go to …». Программа покажет
   Refresh token.
6. GitHub → репозиторий → Settings → Secrets and variables → Actions → **New repository
   secret**, четыре раза: `CWS_CLIENT_ID`, `CWS_CLIENT_SECRET`, `CWS_REFRESH_TOKEN` и
   `CWS_PUBLISHER_ID` — ID аккаунта разработчика, первая часть адреса панели:
   `…/devconsole/<CWS_PUBLISHER_ID>/<ID расширения>/edit`. (Он не секрет, но в секретах
   журналы Actions его скрывают, а журналы открытого репозитория видны всем.)
7. Проверка: Actions → **Chrome Web Store keys** → Run workflow. Шаг покажет состояние
   Sandiq в магазине или скажет, чего не хватает; ничего не загружается.

Загрузка новой версии — в журнале шага «Chrome Web Store» следующего выпуска. Пока прежняя версия на
проверке, магазин новую не принимает: шаг напишет причину, а загрузить можно позже — в
панели или `extension/scripts/cws-publish.sh <архив>` с теми же переменными окружения.

## Вкладка «Пакет»

Файл: `sandiq-extension_<версия>_chrome-web-store.zip`.

## Вкладка «Описание в магазине»

**Язык:** русский.

**Название** (из манифеста): Sandiq

**Краткое описание** (из манифеста, до 132 знаков):
Подстановка логинов, паролей и кодов 2FA из приложения Sandiq.

**Описание:**

```text
Sandiq — менеджер паролей без облака: база зашифрована и хранится на вашем компьютере, а синхронизируется через ваш собственный приватный репозиторий на GitHub. Это расширение подставляет на сайты логины, пароли и коды 2FA из приложения Sandiq.

Что умеет
• Значок Sandiq в полях логина и пароля: нажмите его и выберите запись — форма заполнится.
• Ctrl+Shift+L (⌘⇧L на Mac) — заполнить логин и пароль, Ctrl+Shift+K (⌘⇧K) — вставить код 2FA.
• Список записей сайта — по кнопке Sandiq на панели браузера.
• После входа с новым или изменённым паролем предлагает сохранить его в Sandiq.
• Подставляет запись только на том сайте, для которого она сохранена: на похожий адрес и во фрейм чужого сайта — нет. На страницах без https — только после подтверждения.

Как это устроено
• Расширение не хранит пароли и не ходит в интернет. Каждый раз оно спрашивает приложение Sandiq на этом компьютере (Native Messaging); сообщения зашифрованы.
• Подключение — по 6-значному коду, который показывают и расширение, и приложение. Подключайте, только если коды совпадают.
• В хранилище браузера лежат только ключи подключения к приложению.

Что нужно
• Приложение Sandiq для macOS, Windows или Linux — бесплатное, с открытым кодом: https://github.com/doossee/sandiq/releases/latest
• В приложении: «Настройки → Браузеры → Зарегистрировать в браузерах», затем «Подключить» в расширении.

Исходный код и описание протокола: https://github.com/doossee/sandiq
```

**Категория:** Инструменты (Tools).

**Значок магазина:** `icon-128.png` (128×128, рисунок 96×96).

**Скриншоты** (1280×800), в этом порядке:

| Файл | Что на нём |
|---|---|
| `screenshot-1.png` | Логин и пароль — в один клик: меню Sandiq в поле пароля |
| `screenshot-2.png` | Коды 2FA — без телефона: окно расширения со «Вставить код» |
| `screenshot-3.png` | Новые пароли сохраняются сами: «Сохранить пароль для …?» |
| `screenshot-4.png` | Поддельный сайт пароль не получит: «Нет записей для этого сайта» |
| `screenshot-5.png` | Подключение по коду: один и тот же код в расширении и в приложении |

**Маленькая промо-картинка** (440×280): `promo-small.png`.
**Большая промо-картинка** (1400×560, не обязательна): `promo-marquee.png`.

**Официальный URL (Official URL):** не заполнять. Сюда подходит только сайт, подтверждённый
в Google Search Console, а github.com подтвердить нельзя. Поле нужно лишь для отметки
«подтверждённый разработчик»; если она понадобится — страница на GitHub Pages
(`doossee.github.io`), подтверждённая в Search Console.
**Главная страница (Homepage URL):** https://github.com/doossee/sandiq
**URL поддержки (Support URL):** https://github.com/doossee/sandiq/issues

## Вкладка «Конфиденциальность»

**Единственное назначение:**

```text
Fill in logins, passwords and 2FA codes on websites from the Sandiq password manager app running on the same computer, and offer to save new or changed passwords to it.
```

**Обоснование разрешений:**

* `nativeMessaging`:
  ```text
  The extension keeps no passwords itself. It asks the Sandiq desktop app on the same computer for the entries of the current site through Native Messaging (the sandiq-native-host program installed with the app). Messages are end-to-end encrypted between the extension and the app.
  ```
* `storage`:
  ```text
  Stores only the keys of the connection to the Sandiq app in chrome.storage.local: the extension's X25519 key pair, the app's public key and the connection ID. No passwords, codes or browsing data are stored.
  ```
* Доступ к сайтам (`http://*/*`, `https://*/*`):
  ```text
  Users sign in on any website, so the content script must run on every page to find login, password and 2FA fields, show the Sandiq icon in them, fill in the entry the user picks, and notice a submitted login form to offer saving the password. Entries are filled only for the site they were saved for, only on the user's action, and never into a frame of another site.
  ```

**Удалённый код:** «Нет, я не использую удалённый код». Весь код — в пакете; модулей,
скриптов и `eval` из сети нет.

**Использование данных** — отметить:

* **Аутентификационная информация** (логины, пароли, коды 2FA): расширение передаёт их
  между сайтом и приложением Sandiq на этом же компьютере. Разработчику и в интернет они
  не попадают.

Остальное не отмечать. Поставить все три подтверждения: данные не продаются третьим
лицам, не используются для целей, не связанных с назначением расширения, и не
используются для оценки кредитоспособности.

**Политика конфиденциальности:** https://github.com/doossee/sandiq/blob/main/docs/privacy.md

## Вкладка «Распространение»

Бесплатно, общедоступно, все регионы.

## Инструкция для проверяющих

Поле «Инструкции по тестированию». По-английски — для проверяющих; интерфейс приложения
только на русском, поэтому названия кнопок даны по-русски с переводом.

```text
Sandiq is a password manager app; this extension fills in logins from it. The extension does nothing on its own: it needs the Sandiq app on the same computer (macOS, Windows or Linux). The app's interface is in Russian; button names are quoted below with a translation.

1. Download the app from https://github.com/doossee/sandiq/releases/latest
   macOS: Sandiq_<version>_macos-arm64.dmg (Apple Silicon) or _macos-x64.dmg (Intel). The build is not notarized: right-click Sandiq.app → Open → Open.
   Windows: Sandiq_<version>_windows-x64.setup.exe (not signed: SmartScreen → More info → Run anyway).
   Linux: Sandiq_<version>_linux-x64.AppImage (chmod +x, then run) or the .deb.
2. Click "Создать новую базу" (Create a new vault), enter any master password twice, click "Создать базу" (Create vault). GitHub sync is optional; leave the repository field empty.
3. Click "Новая запись" (New entry, the + button) and fill in: title "Test", "Логин" (Username) tomsmith, "Пароль" (Password) SuperSecretPassword!, "Сайты" (Websites) https://the-internet.herokuapp.com — then save.
4. Open "Настройки" (Settings, menu at the bottom left) → "Браузеры" (Browsers) → "Зарегистрировать в браузерах" (Register in browsers). Restart Chrome.
5. Click the Sandiq button in the Chrome toolbar → "Подключить" (Connect). The app shows the same 6-digit code: click "Коды совпадают — подключить" (The codes match — connect).
6. Open https://the-internet.herokuapp.com/login, click the Sandiq icon in the password field and pick "Test": both fields are filled. Ctrl+Shift+L does the same.
7. Saving: on any site, sign in or sign up with a username and password not in Sandiq; the extension offers "Сохранить пароль для …?" (Save password for …?).
```

`https://the-internet.herokuapp.com/login` — общедоступная учебная страница входа. Перед
отправкой проверьте, что она открывается; если нет — замените её в пунктах 3 и 6 любым
сайтом с формой входа.
