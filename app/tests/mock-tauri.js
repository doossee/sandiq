// Fake Tauri IPC for looking at the UI in a plain browser (tests only).
(() => {
  const params = new URLSearchParams(location.search);
  const state = {
    initialized: params.get("state") !== "welcome",
    unlocked: params.get("state") === "main" || params.get("state") === "quick",
  };
  const entries = [
    { id: "a1", title: "GitHub", username: "octo", urls: ["https://github.com/login"], tags: ["dev"], group: ["Work"], has_password: true, has_otp: true, attachments: [{ name: "recovery-codes.txt", size: 312 }], in_trash: false, modified: "2026-11-28T09:12:00" },
    { id: "a2", title: "Google", username: "me@gmail.com", urls: ["https://accounts.google.com"], tags: [], group: [], has_password: true, has_otp: false, attachments: [], in_trash: false, modified: "2026-11-20T18:01:00" },
    { id: "a3", title: "Example admin", username: "admin", urls: ["https://app.example.uz"], tags: ["work"], group: ["Work"], has_password: true, has_otp: false, attachments: [{ name: ".env", size: 1840 }], in_trash: false, modified: "2026-11-25T10:00:00" },
    { id: "a4", title: "Hetzner", username: "root", urls: ["https://console.hetzner.cloud"], tags: ["servers"], group: ["Work", "Servers"], has_password: true, has_otp: true, attachments: [], in_trash: false, modified: "2026-10-02T08:00:00" },
    { id: "a5", title: "Сбербанк", username: "ivan", urls: ["https://online.sberbank.ru"], tags: ["банк"], group: [], has_password: true, has_otp: false, attachments: [], in_trash: false, modified: "2026-09-11T12:00:00" },
  ];
  // worst-case and empty data: ?data=long | ?data=empty
  if (params.get("data") === "long") {
    entries.unshift(
      { id: "l1", title: "Корпоративный портал отдела закупок и логистики — тестовый стенд", username: "very.long.username+billing-notifications@example-company.example", urls: ["https://procurement-portal.internal.example-company.example/auth/sso/login?redirect=dashboard"], tags: ["работа", "закупки", "стенд"], group: ["Работа", "Отдел закупок", "Стенды"], has_password: true, has_otp: true, attachments: [{ name: "очень-длинное-имя-файла-с-ключами-восстановления-доступа.txt", size: 48213 }], in_trash: false, modified: "2026-11-27T21:40:00" },
    );
    for (let i = 0; i < 40; i++) entries.push({ id: "g" + i, title: "Сервис " + (i + 1), username: "user" + i + "@example.com", urls: ["https://service" + i + ".example.com"], tags: [], group: [], has_password: true, has_otp: i % 5 === 0, attachments: [], in_trash: false, modified: "2026-10-01T10:00:00" });
  }
  if (params.get("data") === "empty") entries.length = 0;
  const statusParam = params.get("status");
  const status =
    statusParam === "offline" ? { text: "Нет сети — 3 изменения ждут", pending: 3, offline: true, error: null }
    : statusParam === "error" ? { text: "Ошибка: нет доступа к репозиторию: войдите в GitHub заново", pending: 1, offline: false, error: "нет доступа к репозиторию: войдите в GitHub заново" }
    : { text: "Синхронизировано 2 мин назад", pending: 0, offline: false, error: null };
  const data = {
    a1: { title: "GitHub", username: "octo", password: "x$$9%[r_?[rHa#Q8@[%w", urls: ["https://github.com/login", "api.github.com"], notes: "Аккаунт для работы.\nКоды восстановления — во вложении.", tags: ["dev"], fields: [{ name: "Recovery", value: "1111 2222", protected: true }, { name: "Account id", value: "42", protected: false }], otp: "otpauth://totp/GitHub:octo?secret=JBSWY3DPEHPK3PXP" },
  };
  const listeners = {};
  const callbacks = {};
  let nextCb = 1;
  const handlers = {
    app_info: () => ({
      initialized: state.initialized, unlocked: state.unlocked, touch_id_available: true, quick_unlock: true, quick_unlock_usable: true,
      device_name: "MacBook Pro", remote: "owner/vault", github_connected: true, github_client_id: "Iv23liExample",
      backup_due: params.get("backup") !== "0", status,
      settings: { autolock_minutes: 10, clipboard_seconds: 30, sync_interval_minutes: 5 },
      db_file: "/Users/me/Library/Application Support/Sandiq/repo/vault.kdbx",
    }),
    entries: (a) => a.query ? entries.filter((e) => (e.title + e.username + e.urls.join()).toLowerCase().includes(a.query.toLowerCase())) : entries,
    recent: () => entries.slice(0, 3),
    entry: (a) => {
      const summary = entries.find((e) => e.id === a.id);
      return { summary, data: data[a.id] || { ...data.a1, title: summary.title, username: summary.username, urls: summary.urls, tags: summary.tags, otp: summary.has_otp ? data.a1.otp : "" } };
    },
    unlock: (a) => { if (a.password !== "correct horse battery staple tavern") throw "неверный мастер-пароль или файл повреждён"; state.unlocked = true; return null; },
    totp_code: () => ({ code: "426339", remaining: 17, period: 30 }),
    generate: (a) => a.req.kind === "passphrase" ? { password: "plank-oxidize-sushi-rumble-tavern", bits: 64.6 } : { password: "k7#Rq!vZ2m@Tn9$xWp4L", bits: 129 },
    check_master_password: (a) => (a.password.length >= 16 ? null : "слабый мастер-пароль: нужно не меньше 5 случайных слов или 16 символов"),
    status: () => status,
    history: () => [
      { index: 0, modified: "2026-11-20T10:00:00", title: "GitHub", username: "octo", password_differs: true },
      { index: 1, modified: "2026-08-01T10:00:00", title: "GitHub", username: "octo", password_differs: true },
    ],
    pairings: () => [{ client_id: "c1", name: "Chrome на MacBook", created: "1764400000" }],
    "plugin:event|listen": (a) => { (listeners[a.event] ||= []).push(a.handler); return a.handler; },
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
  window.__mockEmit = (event, payload) => (listeners[event] || []).forEach((id) => callbacks[id] && callbacks[id]({ event, payload, id }));
})();
