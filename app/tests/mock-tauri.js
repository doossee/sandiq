// Fake Tauri IPC for looking at the UI in a plain browser (tests and design review only).
// URL parameters:
//   state=welcome|locked|main|quick   window=main|quick
//   data=long|empty   status=offline|error|auth|none   backup=0   bin=1 (two entries already in the bin)
//   keys=taken (another program holds ⌥Space and ⇧⌥Space)
//   reason=inactivity|sleep|screen-locked|manual   touch=none|expired|ok (ok: Touch ID unlocks; default: prompt is cancelled)
//   touch=stale (the stored key no longer opens the vault)   away=1 (the screen is locked until window.__mockAway = false)
//   status=repo (repository not found)   copyfail=1 (copying fails)   backupfail=1 (backup fails)
//   GitHub sign-in: gh=none (a build without the built-in app)   ghown=1 (own GitHub App saved)
//   ghinstall=1 (the app is not installed on the repository yet; installed after two checks)
//   ghinstall=hold (never installed)   ghexp=1 (own app with expiring tokens)   ghwait=ms (time to confirm)
//   Updates: upd=new (0.5.0 is out)   upd=source|unsigned|package (this copy cannot update itself)   updfail=1 (install fails)
//   Import: file=kdbx (the picked file is a KeePass database; password "secret")   importfail=1 (unreadable file)
//   Vaults: vaults=3 (Основная, Работа, Семья; the one in use survives the reload a switch makes)
//   Passwords: weak=1 (one short password, two entries with the same one)
//   Servers: servers=1 (environment myapp/production sent to two servers)   servers=fail (the second one is down)
//            servers=new (not sent from this computer yet)   servers=bad (the list in the entry does not read)
//   Typing (quick window opened by ⇧⌥Space): type=1 (into Claude, page github.com)   type=title (no page address,
//            the window title fits nothing)   type=perm (no Accessibility permission)   type=noapp (Sandiq was in front)
//            type=unsupported (Linux)   type=fail (focus moved away while typing)
(() => {
  window.__SANDIQ_PREVIEW__ = true; // keep opaque colours: there is no native window material here
  const params = new URLSearchParams(location.search);
  const state = {
    initialized: params.get("state") !== "welcome",
    unlocked: params.get("state") === "main" || params.get("state") === "quick",
    snoozed: params.get("backup") === "0",
    remote: params.get("status") === "none" ? null : "owner/vault",
    settings: { autolock_minutes: 10, lock_with_screen: true, clipboard_seconds: 30, sync_interval_minutes: 5 },
    device: "MacBook Pro",
    github: params.get("github") !== "0",
    accessChecks: 0,
  };
  const wait = (ms, v) => new Promise((r) => setTimeout(() => r(v), ms));
  const vaults = params.get("vaults") === "3"
    ? [
        { id: "main", name: "Основная", initialized: true, touch_id: true, repo: "owner/vault", branch: "main", only_here: false },
        { id: "rabota", name: "Работа", initialized: true, touch_id: false, repo: "owner/vault", branch: "rabota", only_here: false },
        { id: "semya", name: "Семья", initialized: true, touch_id: false, repo: null, branch: null, only_here: true },
      ]
    : [{ id: "main", name: "Основная", initialized: true, touch_id: true, repo: "owner/vault", branch: "main", only_here: false }];
  const currentVault = () => {
    const id = sessionStorage.getItem("mock-vault") || "main";
    return vaults.find((v) => v.id === id) || vaults[0];
  };
  const day = (d) => `2026-11-${String(d).padStart(2, "0")}T10:00:00`;
  const entries = [
    { id: "a1", title: "GitHub", username: "octo", urls: ["https://github.com/login"], tags: ["dev"], group: ["Work"], has_password: true, has_otp: true, attachments: [{ name: "recovery-codes.txt", size: 312 }], in_trash: false, trashed_at: null, modified: "2026-11-28T09:12:00" },
    { id: "a2", title: "Google", username: "me@gmail.com", urls: ["https://accounts.google.com"], tags: [], group: [], has_password: true, has_otp: false, attachments: [], in_trash: false, trashed_at: null, modified: "2026-11-20T18:01:00" },
    { id: "a3", title: "Example admin", username: "admin", urls: ["https://app.example.uz"], tags: ["work"], group: ["Work"], has_password: true, has_otp: false, attachments: [{ name: ".env", size: 1840 }], in_trash: false, trashed_at: null, modified: "2026-11-25T10:00:00" },
    { id: "a4", title: "Hetzner", username: "root", urls: ["https://console.hetzner.cloud"], tags: ["servers"], group: ["Work", "Servers"], has_password: true, has_otp: true, attachments: [], in_trash: false, trashed_at: null, modified: "2026-10-02T08:00:00" },
    { id: "a5", title: "Сбербанк", username: "ivan", urls: ["https://online.sberbank.ru"], tags: ["банк"], group: [], has_password: true, has_otp: false, attachments: [], in_trash: false, trashed_at: null, modified: "2026-09-11T12:00:00" },
  ];
  if (params.get("bin") === "1") {
    entries.push(
      { id: "t1", title: "Old forum", username: "ivan_1999", urls: ["https://forum.example.org"], tags: [], group: [], has_password: true, has_otp: false, attachments: [], in_trash: true, trashed_at: day(20), modified: day(20) },
      { id: "t2", title: "Dropbox", username: "me@gmail.com", urls: ["https://dropbox.com"], tags: [], group: [], has_password: true, has_otp: true, attachments: [], in_trash: true, trashed_at: day(3), modified: day(3) },
    );
  }
  // worst-case and empty data
  if (params.get("data") === "long") {
    entries.unshift({ id: "l1", title: "Корпоративный портал отдела закупок и логистики — тестовый стенд", username: "very.long.username+billing-notifications@example-company.example", urls: ["https://procurement-portal.internal.example-company.example/auth/sso/login?redirect=dashboard"], tags: ["работа", "закупки", "стенд"], group: ["Работа", "Отдел закупок", "Стенды"], has_password: true, has_otp: true, attachments: [{ name: "очень-длинное-имя-файла-с-ключами-восстановления-доступа.txt", size: 48213 }], in_trash: false, trashed_at: null, modified: "2026-11-27T21:40:00" });
    for (let i = 0; i < 40; i++) entries.push({ id: "g" + i, title: "Сервис " + (i + 1), username: "user" + i + "@example.com", urls: ["https://service" + i + ".example.com"], tags: [], group: [], has_password: true, has_otp: i % 5 === 0, attachments: [], in_trash: false, trashed_at: null, modified: "2026-10-01T10:00:00" });
  }
  if (params.get("data") === "empty") entries.length = 0;
  const serversParam = params.get("servers");
  if (serversParam) entries.unshift({ id: "p1", title: "production", username: "", urls: [], tags: [], group: ["Проекты", "myapp"], has_password: false, has_otp: false, attachments: [], in_trash: false, trashed_at: null, modified: "2026-12-08T16:20:00" });
  const pushedAt = serversParam === "new" ? null : "2026-12-08T16:20:04Z";
  const serverList = [
    { label: "deploy@203.0.113.10", dir: "/home/deploy/.sandiq/myapp-production", compose: "/srv/myapp", at: pushedAt, error: null },
    { label: "root@app.example.uz:2222", dir: "/etc/sandiq/myapp-production", compose: null, at: pushedAt,
      error: serversParam === "fail" ? "не удалось подключиться к root@app.example.uz:2222: Connection timed out" : null },
  ];

  const statusParam = params.get("status");
  const status =
    statusParam === "offline" ? { text: "Нет сети — 3 изменения ждут", pending: 3, offline: true, error: null, error_kind: "offline", remote: true }
    : statusParam === "error" ? { text: "Ошибка синхронизации", pending: 1, offline: false, error: "сервер GitHub ответил 502, попробуйте позже", error_kind: "other", remote: true }
    : statusParam === "auth" ? { text: "Ошибка синхронизации", pending: 2, offline: false, error: "GitHub: нет доступа к репозиторию owner/vault — войдите заново", error_kind: "auth", remote: true }
    : statusParam === "repo" ? { text: "Ошибка синхронизации", pending: 1, offline: false, error: "репозиторий не найден или у входа в GitHub нет к нему доступа", error_kind: "repo", remote: true }
    : statusParam === "none" ? { text: "Синхронизация не настроена", pending: 0, offline: false, error: null, error_kind: null, remote: false }
    : { text: "Синхронизировано 2 мин назад", pending: 0, offline: false, error: null, error_kind: null, remote: true, last_sync: "2026-11-29T09:58:00" };

  // like the app: a new sign-in drops the old "GitHub refused" from the status
  const signedIn = () => {
    if (status.error_kind !== "auth") return;
    Object.assign(status, { text: "Синхронизирую…", error: null, error_kind: null });
    emit("vault://status", { ...status });
  };

  const base = {
    p1: { password: "", fields: [
      { name: "DATABASE_URL", value: "postgres://app:s3cret@db:5432/app", protected: true },
      { name: "REDIS_URL", value: "redis://redis:6379/0", protected: true },
      { name: "PORT", value: "3000", protected: false },
      { name: "Ключ для серверов", value: "sandiq_k7Rq", protected: true },
      { name: "Серверы", value: serverList.map((s) => s.label + ":" + s.dir + (s.compose ? " compose=" + s.compose : "")).join("\n"), protected: false },
    ] },
    a1: { password: "x$$9%[r_?[rHa#Q8@[%w", urls: ["https://github.com/login", "api.github.com"], notes: "Аккаунт для работы.\nКоды восстановления — во вложении.", fields: [{ name: "Recovery", value: "1111 2222", protected: true }, { name: "Account id", value: "42", protected: false }], otp: "otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP" },
  };
  const dataOf = (e) => {
    const b = base[e.id] || {};
    return { title: e.title, username: e.username, password: b.password || "Tr0ub4dor&3-" + e.id, urls: b.urls || e.urls, notes: b.notes || "", tags: e.tags, fields: b.fields || [], otp: e.has_otp ? b.otp || base.a1.otp : "" };
  };
  const importReport = (kdbx) => kdbx
    ? { source: "kee_pass", source_name: "KeePass", total: 41, added: 38, duplicates: 3, changed: 0, attachments: 2, folders: ["Банк", "Работа"], notices: [], plaintext: false }
    : { source: "bitwarden", source_name: "Bitwarden", total: 312, added: 298, duplicates: 14, changed: 5, attachments: 0, folders: ["Work", "Personal", "Финансы"],
        notices: ["Ключи входа (passkey) не переносятся: они есть у 3 записей — вход по паролю в этих записях сохранится, ключ создайте заново на сайте.", "Записи из корзины не переносятся (их 2)."], plaintext: true };
  const touch = params.get("touch");
  const match = (e, q) => (e.title + " " + e.username + " " + e.urls.join(" ") + " " + e.tags.join(" ")).toLowerCase().includes(q.toLowerCase());

  const listeners = {};
  const callbacks = {};
  let nextCb = 1;
  const emit = (event, payload) => (listeners[event] || []).forEach((id) => callbacks[id] && callbacks[id]({ event, payload, id }));
  const handlers = {
    app_info: () => ({
      version: "0.5.14", check_updates: state.settings.check_updates ?? true,
      updates_unsupported: ["source", "unsigned", "package"].includes(params.get("upd")) ? params.get("upd") : null,
      initialized: state.initialized, unlocked: state.unlocked,
      touch_id_available: touch !== "none", can_type: true, biometry_name: /Windows/.test(navigator.userAgent) ? "Windows Hello" : "Touch ID",
      shortcuts: { quick: params.get("keys") !== "taken", type: params.get("keys") !== "taken" }, quick_unlock: touch !== "none", quick_unlock_usable: touch !== "expired" && touch !== "none" && !state.touchGone,
      away: window.__mockAway ?? params.get("away") === "1",
      quick_unlock_mode: touch === "none" ? null : touch === "weak" ? "touch-id-gate" : "keychain-biometry",
      device_name: state.device, remote: state.remote, github_connected: state.github, github_client_id: params.get("ghown") ? "Iv23liExample" : null,
      github_app: params.get("gh") === "none" ? null : { slug: "sandiq-sync", name: "Sandiq Sync" },
      backup_due: !state.snoozed, last_backup: "2026-10-12T10:00:00", last_backup_path: null,
      lock_reason: params.get("reason") || "inactivity", trash_days: 30, status,
      settings: state.settings,
      db_file: "/Users/me/Library/Application Support/Sandiq/repo/vault.kdbx",
      vault: { id: currentVault().id, name: currentVault().name }, several_vaults: vaults.length > 1,
    }),
    // ?searchdelay=150: a slow backend, to see how the UI copes with late answers
    entries: (a) => {
      const found = entries.filter((e) => e.in_trash === !!a.trash && (!a.query || match(e, a.query)));
      const delay = Number(params.get("searchdelay") || 0);
      return delay ? wait(delay).then(() => found) : found;
    },
    recent: () => entries.filter((e) => !e.in_trash).slice(0, 3),
    counts: () => ({ all: entries.filter((e) => !e.in_trash).length, trash: entries.filter((e) => e.in_trash).length }),
    // like the app: secrets only through reveal_field / entry_for_edit
    entry: (a) => {
      const summary = entries.find((e) => e.id === a.id);
      const data = dataOf(summary);
      return {
        summary,
        data: { ...data, password: "", otp: "", fields: data.fields.map((f) => (f.protected ? { ...f, value: "" } : f)) },
      };
    },
    entry_for_edit: (a) => {
      const summary = entries.find((e) => e.id === a.id);
      return { summary, data: dataOf(summary) };
    },
    reveal_field: (a) => {
      const data = dataOf(entries.find((e) => e.id === a.id));
      if (a.field === "password") return data.password;
      const name = a.field.replace(/^field:/, "");
      const f = data.fields.find((x) => x.name === name);
      if (!f) throw "не найдено: " + name;
      return f.value;
    },
    reveal_history_password: () => "old-Passw0rd-2025",
    sync_keep_local: () => new Promise((r) => setTimeout(() => r(null), 600)),
    set_quick_unlock: (a) => {
      if (a.enabled && a.password !== "correct horse battery staple tavern") throw "Мастер-пароль неверный";
      return null;
    },
    save_entry: (a) => {
      // ?savefail=otp|disk: the backend refuses the save
      if (params.get("savefail") === "otp") throw "секрет 2FA не в формате base32";
      if (params.get("savefail")) throw "не удалось записать файл: на диске нет места";
      const id = a.id || "n" + Date.now();
      const e = entries.find((x) => x.id === id);
      const s = { title: a.data.title, username: a.data.username, urls: a.data.urls, tags: a.data.tags, has_otp: !!a.data.otp, has_password: !!a.data.password, modified: new Date().toISOString().slice(0, 19) };
      (state.fixed ||= []).push(id);
      if (e) Object.assign(e, s);
      else entries.unshift({ id, group: [], attachments: [], in_trash: false, trashed_at: null, ...s });
      emit("vault://changed", {});
      return id;
    },
    delete_entry: (a) => {
      const i = entries.findIndex((x) => x.id === a.id);
      if (i < 0) return null;
      if (entries[i].in_trash) entries.splice(i, 1);
      else Object.assign(entries[i], { in_trash: true, trashed_at: new Date().toISOString().slice(0, 19) });
      return null;
    },
    restore_entry: (a) => {
      const e = entries.find((x) => x.id === a.id);
      if (e) Object.assign(e, { in_trash: false, trashed_at: null });
      return null;
    },
    unlock: (a) => {
      if (a.password !== "correct horse battery staple tavern") throw "неверный мастер-пароль или файл повреждён";
      state.unlocked = true;
      return null;
    },
    unlock_touch_id: () => {
      window.__touchAsked = (window.__touchAsked || 0) + 1;
      if (touch === "stale") {
        state.touchGone = true;
        throw "Ключ Touch ID не подошёл к базе — возможно, мастер-пароль сменили. Введите его";
      }
      if (touch !== "ok") throw "Touch ID отменён";
      state.unlocked = true;
      return null;
    },
    lock: () => { state.unlocked = false; emit("vault://locked", { reason: "manual" }); return null; },
    copy_field: () => { if (params.get("copyfail")) throw "буфер обмена занят другим приложением"; return 30; },
    copy_text: () => { if (params.get("copyfail")) throw "буфер обмена занят другим приложением"; return 30; },
    password_problems: () => params.get("weak") !== "1" ? [] : [
      { id: "a2", weak: null, same_as: ["a4"] },
      { id: "a4", weak: null, same_as: ["a2"] },
      { id: "a5", weak: "short", same_as: [] },
    ].filter((p) => !(state.fixed ||= []).includes(p.id)),
    "plugin:dialog|open": (a) => (a.options?.directory ? "/Volumes/USB" : params.get("file") === "kdbx" ? "/Users/me/Documents/old.kdbx" : "/Users/me/Downloads/bitwarden_export_20261207.json"),
    import_preview: (a) => wait(400).then(() => {
      if (params.get("importfail")) throw "файл Bitwarden зашифрован. Выгрузите заново: «Инструменты → Экспорт хранилища», формат «.json» (без «зашифрованного»)";
      if (params.get("file") === "kdbx" && a.password == null) return { needs_password: true };
      if (params.get("file") === "kdbx" && a.password !== "secret") throw "неверный мастер-пароль или файл повреждён";
      return { needs_password: false, report: importReport(params.get("file") === "kdbx") };
    }),
    import_apply: (a) => wait(700).then(() => { const r = importReport(params.get("file") === "kdbx"); entries.push({ id: "i1", title: "Imported", username: "me", urls: [], tags: [], group: a.group ? [a.group] : [], has_password: true, has_otp: false, attachments: [], in_trash: false, trashed_at: null, modified: day(29) }); emit("vault://changed", {}); return r; }),
    import_remove_file: () => wait(200, null),
    backup: () => wait(1200).then(() => { if (params.get("backupfail")) throw "на флешке нет места"; return "/Volumes/USB/vault-2026-11-29.kdbx"; }),
    install_browser_host: () => ["Chrome", "Edge"],
    update_settings: (a) => {
      const { device_name, ...rest } = a.patch;
      if (device_name) state.device = device_name;
      Object.assign(state.settings, rest);
      return null;
    },
    set_remote: (a) => { state.remote = a.repo; return null; },
    github_logout: () => { state.github = false; return null; },
    github_device_start: () => wait(300, { user_code: "WDJB-MJHT", verification_uri: "https://github.com/login/device", expires_in: 900, copied: true, opened: true }),
    github_device_wait: () => wait(Number(params.get("ghwait") || 1500)).then(() => {
      state.github = true;
      signedIn();
      return { access: params.get("ghinstall") ? "install" : "ready", expires_in: params.get("ghexp") ? 28800 : null };
    }),
    github_device_cancel: () => null,
    update_check: () => wait(600, { supported: true, update: params.get("upd") === "new" ? { version: "0.5.0", date: null } : null }),
    update_install: async () => {
      for (let p = 0; p <= 100; p += 20) { emit("update://progress", p); await wait(300); }
      if (params.get("updfail")) throw "подпись обновления не сошлась — оно не установлено. Скачайте версию с GitHub и сообщите автору";
      state.unlocked = false;
      emit("vault://locked", { reason: "update" });
      return null;
    },
    github_access: () => (params.get("ghinstall") !== "hold" && ++state.accessChecks >= 2 ? "ready" : "install"),
    github_open: (a) => { (window.__opened ||= []).push(a.page); return null; },
    github_set_token: () => wait(300).then(() => { state.github = true; signedIn(); return null; }),
    totp_code: () => ({ code: "426339", remaining: 17, period: 30 }),
    generate: (a) => a.req.kind === "passphrase" ? { password: "plank-oxidize-sushi-rumble-tavern", bits: 64.6 } : { password: "k7#Rq!vZ2m@Tn9$xWp4L", bits: 129 },
    check_master_password: (a) => (a.password.length >= 16 ? null : "Слишком короткий: нужно не меньше 5 случайных слов или 16 символов."),
    status: () => status,
    sync_now: () => new Promise((r) => setTimeout(() => r(null), 600)),
    snooze_backup: () => { state.snoozed = true; return null; },
    history: () => [
      { index: 0, modified: "2026-11-20T10:00:00", title: "GitHub", username: "octo", password_differs: true },
      { index: 1, modified: "2026-08-01T10:00:00", title: "GitHub", username: "octo", password_differs: true },
    ],
    history_version: () => ({ ...dataOf(entries[0]), password: "", otp: "" }),
    pairings: () => [{ client_id: "c1", name: "Chrome на MacBook", created: "1764400000" }],
    pairing_requests: () => [],
    page_ready: () => null,
    main_dirty: () => null,
    github_repos: () => ["owner/vault", "owner/dotfiles"],
    cli_status: () => ({ supported: true, path: "/usr/local/bin/sandiq", state: state.cli || params.get("cli") || "no", on_path: true }),
    cli_install: () => wait(400).then(() => { state.cli = "yes"; return handlers.cli_status(); }),
    cli_remove: () => { state.cli = "no"; return handlers.cli_status(); },
    env_servers: (a) => a.id !== "p1" ? null
      : serversParam === "bad" ? { env: "myapp/production", servers: [], problem: "строка 2: «root@app.example.uz» — нет папки, нужно хост:/папка" }
      : { env: "myapp/production", servers: serverList, problem: null },
    env_push: (a) => wait(1500).then(() => {
      const at = new Date().toISOString().replace(/\.\d+Z$/, "Z");
      serverList.forEach((s) => (s.at = at));
      const results = serverList.map((s) => ({ label: s.label, ok: !s.error, error: s.error }));
      const out = { env: "myapp/production", id: a.id, results };
      emit("servers://pushed", out);
      return out;
    }),
    vaults_list: () => ({ current: currentVault().id, vaults }),
    vault_switch: (a) => { sessionStorage.setItem("mock-vault", a.id); state.unlocked = false; emit("vault://switched", { id: a.id }); return null; },
    vault_create: (a) => wait(1200).then(() => {
      const id = a.name.toLowerCase().replace(/[^a-zа-я0-9]+/g, "-");
      vaults.push({ id, name: a.name, initialized: true, touch_id: false, repo: a.local ? null : a.repo || "owner/vault", branch: a.local ? null : a.repo ? "main" : id, only_here: !!a.local });
      sessionStorage.setItem("mock-vault", id);
      emit("vault://switched", { id });
      return { id, name: a.name };
    }),
    vault_remote_list: (a) => wait(500).then(() => {
      if (a.repo && a.repo !== "owner/vault" && a.repo !== "owner/team-vault") throw "репозиторий owner/nope не найден или у входа в GitHub нет к нему доступа";
      const ids = a.repo === "owner/team-vault" ? ["main"] : ["main", "rabota", "dacha"];
      return { repo: a.repo || "owner/vault", vaults: ids.map((id) => ({ id, connected: vaults.find((v) => v.id === id && v.repo === (a.repo || "owner/vault"))?.name ?? null })) };
    }),
    vault_connect: (a) => wait(800).then(() => {
      if (a.password !== "correct horse battery staple tavern") throw "неверный мастер-пароль или файл повреждён";
      const name = a.id === "dacha" ? "Дача" : a.id;
      vaults.push({ id: a.id, name, initialized: true, touch_id: false, repo: a.repo || "owner/vault", branch: a.id, only_here: false });
      sessionStorage.setItem("mock-vault", a.id);
      emit("vault://switched", { id: a.id });
      return { id: a.id, name };
    }),
    vault_rename: (a) => { const v = vaults.find((x) => x.id === a.id); if (v) v.name = a.name; emit("vault://vaults", {}); return null; },
    vault_remove: (a) => {
      const i = vaults.findIndex((x) => x.id === a.id);
      const wasCurrent = currentVault().id === a.id;
      if (i > 0) vaults.splice(i, 1);
      if (wasCurrent) { sessionStorage.setItem("mock-vault", "main"); emit("vault://switched", { id: "main" }); }
      else emit("vault://vaults", {});
      return null;
    },
    type_target: async () => {
      await wait(Number(params.get("typedelay") || 0));
      const t = params.get("type");
      if (t === "unsupported") return { supported: false, permitted: false, app: null, site: null, suggestions: [] };
      if (t === "noapp") return { supported: true, permitted: true, app: null, site: null, suggestions: [] };
      const github = entries.filter((e) => e.id === "a1");
      return { supported: true, permitted: t !== "perm", app: "Claude", site: t === "title" ? null : "github.com", suggestions: t === "title" ? [] : github };
    },
    type_permission: () => false,
    type_entry: (a) => wait(600).then(() => {
      if (params.get("type") === "fail") throw "на переднем плане уже не Claude — ничего не введено";
      state.typed = (state.typed || []).concat([a.id + ":" + a.what]);
      return null;
    }),
    "plugin:event|listen": (a) => {
      (listeners[a.event] ||= []).push(a.handler);
      // the quick window opened by ⇧⌥Space
      if (a.event === "vault://quick-open" && params.get("type")) setTimeout(() => emit("vault://quick-open", { mode: "type" }), 50);
      return a.handler;
    },
    "plugin:event|unlisten": () => null,
  };
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: params.get("window") || "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback(cb) { const id = nextCb++; callbacks[id] = cb; return id; },
    unregisterCallback(id) { delete callbacks[id]; },
    async invoke(cmd, args) {
      const h = handlers[cmd];
      if (!h) return null;
      return h(args || {});
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__mockEmit = emit;
  window.__mockState = state;
})();
