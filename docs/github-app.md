# Приложение GitHub «Sandiq Sync»

Кнопка «Войти через GitHub» работает через публичное приложение GitHub (GitHub App)
[Sandiq Sync](https://github.com/apps/sandiq-sync).
Его Client ID и имя встроены в сборку: `APP_CLIENT_ID` и `APP_SLUG` в
`crates/sandiq-core/src/github.rs`. Своя сборка может подставить своё приложение
переменными окружения при сборке:

```bash
SANDIQ_GITHUB_APP_CLIENT_ID=Iv23… SANDIQ_GITHUB_APP_SLUG=my-sandiq cargo build --release
```

Без них и без встроенных значений кнопки нет: Sandiq предлагает своё приложение или токен.

## Как зарегистрировать приложение

github.com → Settings → Developer settings → GitHub Apps → **New GitHub App**.

| Поле | Значение |
|---|---|
| GitHub App name | `Sandiq Sync` (имя «Sandiq» занято аккаунтом; имя станет адресом `github.com/apps/<имя>`) |
| Homepage URL | `https://github.com/doossee/sandiq` |
| Callback URL | пусто |
| Expire user authorization tokens | **снять** (Sandiq не продлевает токены — иначе вход слетает через 8 часов) |
| Request user authorization (OAuth) during installation | снять |
| Enable Device Flow | **включить** |
| Setup URL | пусто |
| Webhook → Active | **снять** |
| Repository permissions | **Contents: Read and write**; остальное — No access (Metadata: Read-only GitHub ставит сам) |
| Organization и Account permissions | No access |
| Where can this GitHub App be installed? | **Any account** |

После «Create GitHub App»:

1. *Client ID* (`Iv23…`) — со страницы приложения; имя для адреса — из `github.com/apps/<имя>`.
2. Закрытый ключ (Private keys) Sandiq не использует: вход идёт по коду (device flow), без
   секретов. GitHub требует создать ключ, чтобы приложение можно было устанавливать, —
   создайте и сразу удалите скачанный `.pem` (GitHub хранит только открытую часть). С этим
   файлом можно выпустить токен для любого репозитория, на который установлено приложение;
   понадобится — создадите новый.
3. Client secret не создавайте: device flow его не требует.

## Что видит приложение

* Токен входа (user access token) действует только там, куда приложение установлено **и**
  к чему есть доступ у самого человека; право одно — содержимое репозитория.
* Владелец приложения с закрытым ключом может выпустить токен установки для этих
  репозиториев. Файл `vault.kdbx` зашифрован мастер-паролем (KDBX 4, Argon2), откат на старую
  версию Sandiq обнаруживает, а история в git сохраняет прежние версии файла. Кто не хочет
  этого доверия — входит через своё приложение или по токену (README, раздел «GitHub»).
