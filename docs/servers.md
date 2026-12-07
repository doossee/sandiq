# Секреты на серверах и в CI

На сервер, в Docker-образ или в GitHub Actions не нужно отдавать ни мастер-пароль, ни всю
базу. Туда попадает одно окружение — в отдельном зашифрованном файле со своим ключом:

```text
ваш компьютер                              сервер / CI
─────────────                              ───────────
sandiq env seal myapp/production    ──►    myapp-production.kdbx   (в git проекта)
sandiq env key  myapp/production    ──►    SANDIQ_KEY              (секрет CI, переменная, файл)

                                           sandiq run --file myapp-production.kdbx -- ./server
```

* **Файл** — обычная база KeePass (KDBX 4: ChaCha20, Argon2id) с одним окружением.
  Без ключа он бесполезен, поэтому его можно хранить в репозитории проекта рядом с кодом
  — тогда версия секретов едет вместе с версией кода.
* **Ключ** — 256 случайных бит (`sandiq_…`). Он создаётся при первом `seal` и хранится в
  записи окружения в вашей базе (поле «Ключ для серверов»), поэтому следующие `seal` его
  не меняют и на серверах ничего обновлять не надо. KeePassXC откроет файл, если ввести
  ключ как пароль.
* Сервер получает только переменные этого окружения. Ваши пароли, другие проекты и
  мастер-пароль остаются у вас.

С версии 0.5.0. Для серверов есть статическая сборка CLI для Linux
(`sandiq-cli_<версия>_linux-x64-musl.tar.gz`, `…linux-arm64-musl…`): один файл без
зависимостей, работает в Alpine, distroless, `scratch` и на старых дистрибутивах. Поставить
её (с проверкой контрольной суммы) — одной строкой:

```bash
curl -fsSL https://github.com/doossee/sandiq/releases/latest/download/install.sh | sh
```

`sandiq run` добавляет к запуску около трети секунды (расшифровка, 64 МБ памяти на это время)
и дальше памяти не занимает: Sandiq заменяет себя командой.

## Запечатать

```bash
sandiq env seal myapp/production
```

Создаст `myapp-production.kdbx` в текущей папке (`-o путь` — в другом месте). Несколько
окружений складываются: `sandiq env seal myapp/common myapp/production` — общие переменные
и поверх них production (ключ — у последнего).

```bash
sandiq env key myapp/production --copy
```

скопирует ключ (без `--copy` — напечатает). Изменили переменные — снова `seal` и
закоммитьте файл; ключ тот же.

**Сменить ключ** (уволился сотрудник, ключ попал в лог): `sandiq env seal myapp/production
--new-key`, затем замените `SANDIQ_KEY` везде, где он задан. Старый ключ не откроет новый
файл — но откроет старые копии файла, например в истории git; поэтому при утечке ключа
меняйте и сами секреты (пароли БД, токены API).

## На сервере

Ключ Sandiq берёт из переменной `SANDIQ_KEY` или из файла, путь к которому в
`SANDIQ_KEY_FILE` (так удобнее с секретами Docker, Kubernetes и systemd). Файл — `--file`
или переменная `SANDIQ_FILE`.

```bash
SANDIQ_KEY=sandiq_… sandiq run --file myapp-production.kdbx -- ./server
```

* В саму команду `SANDIQ_KEY` и `SANDIQ_KEY_FILE` не передаются — только переменные окружения.
* Папка данных Sandiq, `HOME` и мастер-пароль серверу не нужны.
* Посмотреть, что в файле: `sandiq env show --file … [--reveal]`; выгрузить:
  `sandiq env export --file … -f dotenv|shell|json|docker|github`.

## GitHub Actions

1. В репозитории: Settings → Secrets and variables → Actions → New repository secret,
   имя `SANDIQ_KEY`, значение — из `sandiq env key myapp/production --copy`.
2. Закоммитьте `myapp-production.kdbx` (например, в `deploy/`).
3. В workflow:

```yaml
- uses: doossee/sandiq@v0.5.0
  with:
    file: deploy/myapp-production.kdbx
    key: ${{ secrets.SANDIQ_KEY }}
- run: ./deploy.sh   # переменные окружения уже заданы
```

Действие ставит `sandiq` из выпуска той же версии (проверяя контрольную сумму из
`SHA256SUMS.txt`), скрывает значения в журнале (`::add-mask::`; строки короче 4 символов —
порты, флаги — не скрываются, иначе пропал бы каждый «1» в журнале) и добавляет переменные
в `$GITHUB_ENV` для следующих шагов. `sandiq` остаётся в `PATH`.

Без действия — то же вручную:

```bash
sandiq env export --file deploy/myapp-production.kdbx -f github -o "$GITHUB_ENV"
```

## Docker

```dockerfile
FROM alpine:3.21
ARG SANDIQ_VERSION=0.5.0
RUN wget -qO- "https://github.com/doossee/sandiq/releases/download/v${SANDIQ_VERSION}/install.sh" | sh
COPY deploy/myapp-production.kdbx /app/secrets.kdbx
ENV SANDIQ_FILE=/app/secrets.kdbx
ENTRYPOINT ["sandiq", "run", "--"]
CMD ["/app/server"]
```

```bash
docker run -e SANDIQ_KEY="$SANDIQ_KEY" myapp
```

Ключа в образе нет — только зашифрованный файл. С секретами Docker Compose ключ не попадёт
даже в `docker inspect`:

```yaml
services:
  app:
    image: myapp
    environment:
      SANDIQ_KEY_FILE: /run/secrets/sandiq_key
    secrets: [sandiq_key]
secrets:
  sandiq_key:
    file: ./sandiq.key   # не в git
```

## Kubernetes

Ключ — в Secret, файл — в образе (как выше) или в ConfigMap:

```bash
kubectl create secret generic myapp-sandiq --from-literal=key="$(sandiq env key myapp/production)"
```

```yaml
containers:
  - name: app
    image: myapp
    env:
      - name: SANDIQ_KEY
        valueFrom:
          secretKeyRef: { name: myapp-sandiq, key: key }
```

Если приложению удобнее обычный Secret с переменными — его можно собрать прямо из базы на
своём компьютере, без файла:

```bash
kubectl create secret generic myapp-env --from-env-file=<(sandiq env export myapp/production -f docker)
```

## VPS и systemd

```ini
# /etc/systemd/system/myapp.service
[Service]
LoadCredential=sandiq-key:/etc/myapp/sandiq.key
Environment=SANDIQ_KEY_FILE=%d/sandiq-key
ExecStart=/usr/local/bin/sandiq run --file /opt/myapp/myapp-production.kdbx -- /opt/myapp/server
```

`/etc/myapp/sandiq.key` — права 600, владелец root; systemd сам передаст его службе
(`LoadCredential`), и ключ не будет виден в `systemctl show`. Обновить секреты на сервере —
скопировать (или `git pull`) новый `.kdbx` и перезапустить службу.

## Другие CI (GitLab, Bitbucket, Woodpecker, …)

Поставьте статическую сборку, задайте `SANDIQ_KEY` в защищённых переменных CI и
запускайте шаги через `sandiq run --file … -- команда` или выгрузите переменные в оболочку:

```bash
eval "$(sandiq env export --file deploy/myapp-production.kdbx -f shell)"
```

(в журнал CI значения при этом не печатаются, но маскировать их в журнале GitLab и других
CI нужно их собственными средствами).
