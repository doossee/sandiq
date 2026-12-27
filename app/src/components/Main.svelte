<script lang="ts">
  import { onMount, tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, on, errorText, type AppInfo, type EntrySummary, type PasswordProblem, type Status } from "../lib/api";
  import { plural, highlight, layoutFix, dateDayMonth, parseUtc, breakable, purgeText, purgeShort, problemShort } from "../lib/format";
  import { keys } from "../lib/platform";
  import Icon from "./Icon.svelte";
  import Avatar from "./Avatar.svelte";
  import EntryView from "./EntryView.svelte";
  import EntryEdit from "./EntryEdit.svelte";
  import Settings from "./Settings.svelte";
  import Generator from "./Generator.svelte";
  import Dialog from "./Dialog.svelte";
  import { showMenu, showMenuAbove, type MenuEntry } from "../lib/contextmenu.svelte";
  import { draft } from "../lib/draft";
  import { vaultMenuItems, vaultTile, vaultLetter } from "../lib/vaults";
  import { toast as notify } from "../lib/toast.svelte";
  import AddVault from "./AddVault.svelte";
  import { updates, updateActions, scheduleChecks, installUpdate, checkUpdates } from "../lib/update.svelte";

  let { info, onChanged }: { info: AppInfo; onChanged: () => void } = $props();

  type View = "entry" | "edit" | "new";
  // sidebar categories; groups are "g:Work/Servers"
  type Category = "all" | "otp" | "files" | "weak" | "bin" | `g:${string}`;

  let query = $state("");
  let category = $state<Category>("all");
  let everything = $state<EntrySummary[]>([]); // all entries outside the bin
  let found = $state<EntrySummary[]>([]); // search results in the current scope
  let other = $state<EntrySummary[]>([]); // matches in the other scope (bin or not)
  let binCount = $state(0);
  let problems = $state<Record<string, PasswordProblem>>({}); // by entry id
  // saved while «Слабые и повторы» is open: stays in the list though it is
  // fixed, because its new password is about to be copied to the site
  let justSaved = $state<string | null>(null);
  let selected = $state<string | null>(null);
  let view = $state<View>("entry");
  let status = $state<Status | null>(null);
  let syncing = $state(false);
  let backupDue = $state(false);
  let backupSaved = $state<string | null>(null);
  let backupBusy = $state(false);
  let backupError = $state<string | null>(null);
  let editDirty = $state(false);
  let editBusy = $state(false);
  let pendingNav = $state<(() => void) | null>(null);
  let loaded = $state(false);
  let showSettings = $state(false);
  let showGenerator = $state(false);
  let settingsFocus = $state<"github" | "repo" | "import" | "vaults" | null>(null);
  let showAddVault = $state(false);
  let menuBtn = $state<HTMLButtonElement>();
  let narrow = $state(false);
  let sidebarOpen = $state(true);
  let listFocused = $state(false);
  let retryFailedAt = $state<Date | null>(null);
  let purging = $state<EntrySummary | null>(null);
  let afterSave: (() => void) | null = null;
  let backupBtn = $state<HTMLButtonElement>();
  let sidebarEl = $state<HTMLElement>();

  let clip = $state<{ text: string; left: number } | null>(null);
  let toast = $state<{ text: string; icon: string; undo?: () => Promise<void>; alert?: boolean } | null>(null);
  let copied = $state<string | null>(null);
  let clipTimer: ReturnType<typeof setInterval> | undefined;
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  let searchInput = $state<HTMLInputElement>();
  let listbox = $state<HTMLUListElement>();
  let editor = $state<{ submit: () => void; cancel: () => void }>();

  const inBin = $derived(category === "bin");
  const searching = $derived(!!query.trim());

  // ---------- categories
  const groups = $derived.by(() => {
    const m = new Map<string, number>();
    for (const e of everything) {
      for (let d = 1; d <= e.group.length; d++) {
        const p = e.group.slice(0, d).join("/");
        m.set(p, (m.get(p) ?? 0) + 1);
      }
    }
    return [...m.entries()].sort((a, b) => a[0].localeCompare(b[0], "ru")).map(([path, n]) => ({ path, n, depth: path.split("/").length - 1 }));
  });

  function inCategory(e: EntrySummary, c: Category): boolean {
    if (c === "all" || c === "bin") return true;
    if (c === "otp") return e.has_otp;
    if (c === "files") return e.attachments.length > 0;
    if (c === "weak") return !!problems[e.id] || e.id === justSaved;
    const path = c.slice(2);
    const g = e.group.join("/");
    return g === path || g.startsWith(path + "/");
  }

  const counts = $derived({
    all: everything.length,
    otp: everything.filter((e) => e.has_otp).length,
    files: everything.filter((e) => e.attachments.length > 0).length,
    weak: Object.keys(problems).length,
    bin: binCount,
  });

  const categoryName = $derived(
    category === "all" ? "Все" : category === "otp" ? "Коды 2FA" : category === "files" ? "С вложениями" : category === "weak" ? "Слабые и повторы" : category === "bin" ? "Удалённые" : category.slice(2).split("/").pop()!,
  );

  // search looks through every entry outside the bin (or through the bin), like Spotlight
  const list = $derived(searching ? found : inBin ? found : everything.filter((e) => inCategory(e, category)));
  const fixedQuery = $derived(layoutFix(query, list));
  const markQuery = $derived(fixedQuery ?? query.trim());
  const current = $derived(list.find((e) => e.id === selected) ?? null);
  const showsEntry = $derived(view === "entry" || view === "edit");
  // what the floating sidebar hides: shown as a dot on its button
  // the line under the vault's name at the bottom of the sidebar
  const syncLine = $derived(
    syncing
      ? "Синхронизация…"
      : status?.error
        ? "Ошибка синхронизации"
        : status?.offline
          ? `Нет сети · ${status.pending} ${plural(status.pending, "изменение ждёт", "изменения ждут", "изменений ждут")}`
          : status && status.remote === false
            ? "Синхронизация не настроена"
            : (status?.text ?? ""),
  );
  const syncTone = $derived(status?.error && !syncing ? "is-danger" : status?.offline && !syncing ? "is-warning" : "");
  const syncIcon = $derived(status?.error ? "alert" : status?.offline ? "offline" : status && status.remote === false ? "sync" : "checkCircle");

  const sidebarAlert = $derived(
    status?.error ? "ошибка синхронизации" : status?.offline ? "нет сети" : backupDue && counts.all > 0 ? "пора сделать копию" : null,
  );

  $effect(() => {
    status = info.status;
    backupDue = info.backup_due;
  });

  async function load() {
    try {
      const q = query.trim() || null;
      const [all, c, found_problems] = await Promise.all([api.entries(null, false), api.counts(), api.passwordProblems()]);
      everything = all;
      problems = Object.fromEntries(found_problems.map((p) => [p.id, p]));
      binCount = c.trash;
      found = q || inBin ? await api.entries(q, inBin) : [];
      other = q && !found.length ? await api.entries(q, !inBin) : [];
      if (!list.some((e) => e.id === selected) && view === "entry") selected = list[0]?.id ?? null;
      loaded = true;
    } catch (e) {
      showToast(errorText(e), "alert", undefined, true);
    }
  }

  $effect(() => {
    void query;
    void category;
    load();
  });

  // the app shell needs to know about unsaved edits when the vault locks; the
  // app, when the window is closed (with unsaved edits it is only hidden)
  $effect(() => {
    const dirty = (view === "edit" || view === "new") && editDirty;
    draft.dirty = dirty;
    api.mainDirty(dirty).catch(() => {});
  });

  /** Locking is a way out of the editor too: ask about unsaved changes first. */
  function lockVault() {
    navigate(() => {
      editDirty = false;
      draft.dirty = false;
      api.lock();
    });
  }

  // ---------- navigation that respects unsaved edits (ui-rules ACT-9)
  function navigate(fn: () => void) {
    if ((view === "edit" || view === "new") && editDirty) {
      pendingNav = fn;
      return;
    }
    fn();
  }

  function select(id: string | null) {
    navigate(() => {
      if (id !== selected) copied = null;
      selected = id;
      view = "entry";
      editDirty = false;
    });
  }

  function openView(v: View) {
    navigate(() => {
      view = v;
      editDirty = false;
    });
  }

  function setCategory(c: Category, thenFocusList = false) {
    navigate(async () => {
      category = c;
      justSaved = null;
      view = "entry";
      selected = null;
      if (narrow) {
        sidebarOpen = false;
        thenFocusList = true;
      }
      if (thenFocusList) {
        await load();
        focusList();
      }
    });
  }

  async function focusList() {
    await tick();
    if (listbox) listbox.focus({ preventScroll: true });
    else searchInput?.focus();
    scrollSelected();
  }

  async function scrollSelected() {
    await tick();
    document.getElementById("opt-" + selected)?.scrollIntoView({ block: "nearest" });
  }

  function move(d: number) {
    if (!list.length) return;
    const i = list.findIndex((x) => x.id === selected);
    const j = i < 0 ? 0 : Math.max(0, Math.min(list.length - 1, i + d));
    select(list[j].id);
    scrollSelected();
  }

  // ---------- messages
  function showToast(text: string, icon: string, undo?: () => Promise<void>, alert = false) {
    clip = null;
    toast = { text, icon, undo, alert };
    armToast();
  }

  // the message stays while the pointer or keyboard focus is on it
  let toastHeld = false;
  function armToast() {
    clearTimeout(toastTimer);
    if (!toast || toastHeld) return;
    toastTimer = setTimeout(() => (toast = null), toast.undo || toast.alert ? 8000 : 5000);
  }
  function holdToast(hold: boolean) {
    toastHeld = hold;
    if (hold) clearTimeout(toastTimer);
    else armToast();
  }

  const SUBJECT: Record<string, [string, string]> = {
    password: ["Пароль", "скопирован"],
    username: ["Логин", "скопирован"],
    totp: ["Код 2FA", "скопирован"],
    url: ["Адрес", "скопирован"],
  };

  async function copy(field: string, entry: EntrySummary | null = current, text?: string) {
    if (!entry) return;
    if (field === "totp" && !entry.has_otp) {
      showToast(`У «${entry.title}» нет кода 2FA — ↵ скопирует пароль`, "alert", undefined, true);
      return;
    }
    try {
      const seconds = text !== undefined ? await api.copyText(text) : await api.copyField(entry.id, field);
      const [subject, verb] = SUBJECT[field.startsWith("url:") ? "url" : field] ?? [`Поле «${field.replace(/^field:/, "")}»`, "скопировано"];
      showClip(`${subject} «${entry.title}» ${verb}`, seconds);
      copied = field;
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied = null), 1600);
    } catch (e) {
      showToast(errorText(e), "alert", undefined, true);
    }
  }

  // "copied" note with the seconds left until the clipboard is cleared
  function showClip(text: string, seconds: number) {
    toast = null;
    clip = { text, left: seconds };
    clearInterval(clipTimer);
    clipTimer = setInterval(() => {
      if (!clip) return clearInterval(clipTimer);
      clip.left -= 1;
      if (clip.left < -2) {
        clip = null;
        clearInterval(clipTimer);
      }
    }, 1000);
  }

  // the generator opened from the toolbar exists to hand over a password:
  // its main button copies it, closes the sheet and shows the same note as any copy
  let generator = $state<{ copyResult: () => Promise<number | null> }>();
  async function copyGenerated() {
    const seconds = await generator?.copyResult();
    if (seconds == null) return;
    showGenerator = false;
    showClip("Новый пароль скопирован", seconds);
  }

  async function moveToBin() {
    const e = current;
    if (!e || e.in_trash) return;
    const i = list.findIndex((x) => x.id === e.id);
    const next = list[i + 1] ?? list[i - 1] ?? null;
    try {
      await api.deleteEntry(e.id);
      selected = next?.id ?? null;
      await load();
      showToast(`«${e.title}» в удалённых — ${purgeText(new Date().toISOString(), info.trash_days)}`, "trash", async () => {
        await api.restoreEntry(e.id);
        selected = e.id;
        await load();
      });
    } catch (err) {
      showToast(errorText(err), "alert", undefined, true);
    }
  }

  async function undo() {
    const u = toast?.undo;
    toast = null;
    if (u) await u().catch((e) => showToast(errorText(e), "alert", undefined, true));
  }

  // ---------- sync and backup
  async function syncNow() {
    if (syncing) return;
    syncing = true;
    const hadError = !!status?.error;
    try {
      await api.syncNow();
    } catch {
      /* the status line shows the error */
    } finally {
      syncing = false;
      status = await api.status();
      retryFailedAt = hadError && status?.error ? new Date() : null;
    }
  }

  // a rollback was refused: put this Mac's version back on the server
  let keeping = $state(false);
  async function keepLocal() {
    if (keeping) return;
    keeping = true;
    try {
      await api.syncKeepLocal();
      showToast("Ваша версия снова на сервере", "checkCircle");
    } catch (e) {
      showToast(errorText(e), "alert", undefined, true);
    } finally {
      keeping = false;
      status = await api.status();
    }
  }

  async function backupNow() {
    if (backupBusy) return;
    const dir = await open({ directory: true, title: "Куда сохранить копию (флешка)" });
    if (typeof dir !== "string") return;
    backupBusy = true;
    backupError = null;
    try {
      backupSaved = await api.backup(dir);
      backupDue = false;
      focusList();
    } catch (e) {
      backupError = errorText(e);
    } finally {
      backupBusy = false;
      if (backupError) tick().then(() => backupBtn?.focus());
    }
  }

  async function backupLater() {
    backupDue = false;
    backupError = null;
    searchInput?.focus();
    await api.snoozeBackup(7).catch(() => {});
  }

  // ---------- context menu of a list row and menu-bar commands
  function rowMenuItems(e: EntrySummary): MenuEntry[] {
    if (e.in_trash) {
      return [
        { text: "Восстановить", action: () => restoreFromBin(e) },
        { separator: true },
        { text: "Удалить насовсем…", danger: true, action: () => (purging = e) },
      ];
    }
    const items: MenuEntry[] = [
      { text: "Скопировать пароль", keys: "↵", enabled: e.has_password, action: () => copy("password", e) },
      { text: "Скопировать логин", keys: "⌘↵", accelerator: "CmdOrCtrl+Enter", enabled: !!e.username, action: () => copy("username", e) },
    ];
    if (e.has_otp) items.push({ text: "Скопировать код 2FA", keys: "⌘T", accelerator: "CmdOrCtrl+T", action: () => copy("totp", e) });
    if (e.urls[0]) items.push({ text: "Скопировать адрес сайта", action: () => copy("url:0", e, e.urls[0]) });
    items.push(
      { separator: true },
      { text: "Изменить", keys: "⌘E", accelerator: "CmdOrCtrl+E", action: () => openView("edit") },
      { separator: true },
      { text: "Удалить", keys: "⌘⌫", danger: true, action: () => moveToBin() },
    );
    return items;
  }

  function openRowMenu(e: EntrySummary, x: number, y: number) {
    if ((view === "edit" || view === "new") && editDirty) {
      select(e.id); // asks about unsaved changes first
      return;
    }
    select(e.id);
    showMenu(x, y, rowMenuItems(e));
  }

  function rowMenuFromKeyboard() {
    if (!current) return;
    const r = document.getElementById("opt-" + current.id)?.getBoundingClientRect();
    if (r) openRowMenu(current, r.left + 40, r.bottom - 4);
  }

  async function restoreFromBin(e: EntrySummary) {
    try {
      await api.restoreEntry(e.id);
      showToast(`«${e.title}» восстановлена — она снова во «Все»`, "restore");
      await restored(e.id);
    } catch (err) {
      showToast(errorText(err), "alert", undefined, true);
    }
  }

  async function purgeNow() {
    const e = purging;
    purging = null;
    if (!e) return;
    try {
      await api.deleteEntry(e.id);
      showToast(`«${e.title}» удалена насовсем`, "trash");
      selected = null;
      await load();
      focusList();
    } catch (err) {
      showToast(errorText(err), "alert", undefined, true);
    }
  }

  const CATS: Record<string, Category> = { "cat-all": "all", "cat-otp": "otp", "cat-files": "files", "cat-bin": "bin" };

  function toggleSidebar() {
    if (sidebarOpen) sidebarOpen = false;
    else openSidebar();
  }

  function menuAction(action: string) {
    const onEntry = view === "entry" && !!current;
    switch (action) {
      case "settings":
        return openSettings();
      case "new":
        return openView("new");
      case "generator":
        return (showGenerator = true);
      case "backup":
        return backupNow();
      case "find":
        searchInput?.focus();
        return searchInput?.select();
      case "sidebar":
        return toggleSidebar();
      case "copy-password":
      case "copy-username":
      case "copy-totp":
        if (onEntry && !current!.in_trash) copy(action.slice(5));
        return;
      case "edit":
        if (current && !current.in_trash && view === "entry") openView("edit");
        return;
      case "delete":
        if (!onEntry) return;
        if (current!.in_trash) purging = current;
        else moveToBin();
        return;
      default:
        if (CATS[action]) {
          query = "";
          setCategory(CATS[action], true);
        }
    }
  }

  async function restored(id: string) {
    category = "all";
    selected = id;
    view = "entry";
    await load();
    focusList();
  }

  async function openSidebar() {
    sidebarOpen = true;
    await tick();
    (sidebarEl?.querySelector<HTMLElement>('.s-item[aria-current="page"]') ?? sidebarEl?.querySelector<HTMLElement>(".s-item"))?.focus();
  }

  // the sidebar is one Tab stop; arrows move between sections (as in macOS)
  function sidebarKey(e: KeyboardEvent) {
    const items = Array.from(sidebarEl?.querySelectorAll<HTMLElement>(".s-item") ?? []);
    const i = items.indexOf(document.activeElement as HTMLElement);
    if (i < 0) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      items[Math.max(0, Math.min(items.length - 1, i + (e.key === "ArrowDown" ? 1 : -1)))].focus();
    } else if (e.key === "Escape" && narrow) {
      e.preventDefault();
      sidebarOpen = false;
      tick().then(() => document.querySelector<HTMLElement>("[data-sidebar-toggle]")?.focus());
    }
  }

  function openSettings(focus: "github" | "repo" | "import" | "vaults" | null = null) {
    settingsFocus = focus;
    showSettings = true;
  }

  // ---------- the menu at the bottom of the sidebar: everything about the app
  // rather than one entry (several vaults: switching locks this one and reloads)
  async function appMenu() {
    if (!menuBtn) return;
    const anchor = menuBtn;
    let items: MenuEntry[] = [];
    if (info.several_vaults) {
      const vaults = await vaultMenuItems({
        add: () => (showAddVault = true),
        manage: () => openSettings("vaults"),
        canSwitch: () => {
          if (draft.dirty) {
            notify("Сначала сохраните или отмените правки записи", "error");
            return false;
          }
          return true;
        },
      });
      if (vaults) items = [...vaults, { separator: true }];
    }
    items.push(
      { text: "Синхронизировать сейчас", enabled: status?.remote !== false && !syncing, action: syncNow },
      { separator: true },
      { text: "Генератор паролей", action: () => (showGenerator = true) },
      { text: "Импорт паролей…", action: () => openSettings("import") },
      { text: "Сохранить копию на флешку…", enabled: !backupBusy, action: backupNow },
      { text: "Настройки", keys: "⌘,", accelerator: "CmdOrCtrl+,", action: () => openSettings() },
    );
    if (!info.updates_unsupported) {
      items.push(
        updates.available
          ? { text: `Обновить до ${updates.available}`, enabled: !updates.installing, action: updateNow }
          : { text: "Проверить обновления", enabled: !updates.checking && !updates.installing, action: checkUpdatesNow },
      );
    }
    items.push({ separator: true }, { text: "Заблокировать", keys: "⌘L", accelerator: "CmdOrCtrl+L", action: lockVault });
    await showMenuAbove(anchor, items);
  }

  async function checkUpdatesNow() {
    await checkUpdates();
    if (updates.error) showToast(`Не удалось проверить обновления: ${updates.error}`, "alert", undefined, true);
    else if (updates.available) updates.dismissed = false; // the card in the sidebar offers it
    else showToast(`Установлена последняя версия — ${info.version}`, "checkCircle");
  }

  // ---------- keyboard: the same keys as the quick search
  function onKey(e: KeyboardEvent) {
    if (pendingNav || e.defaultPrevented) return;
    if (document.querySelector("[aria-modal=true]")) return;
    const mod = e.metaKey || e.ctrlKey;
    const t = e.target as HTMLElement;
    const inSearch = t === searchInput;
    const inList = !!t.closest?.("[role=listbox]");
    const typing = !inSearch && !!t.closest?.("input, textarea, select, [contenteditable=true]");
    const onControl = !!t.closest?.("button, a[href], summary");
    // keys printed on the buttons work wherever the entry is open, except while typing
    const entryKeys = view === "entry" && !!current && !typing;
    if (mod && e.code === "KeyZ" && toast?.undo && !typing) {
      e.preventDefault();
      undo();
      return;
    }
    if (e.key === "Escape" && inSearch && query) {
      query = "";
      return;
    }
    if (mod && e.code === "KeyF") {
      e.preventDefault();
      searchInput?.focus();
      searchInput?.select();
      return;
    }
    if (mod && e.code === "KeyN") {
      e.preventDefault();
      openView("new");
      return;
    }
    if (mod && e.code === "KeyL") {
      e.preventDefault();
      lockVault();
      return;
    }
    if (mod && e.code === "Comma") {
      e.preventDefault();
      openSettings();
      return;
    }
    if (e.ctrlKey && e.metaKey && e.code === "KeyS") {
      e.preventDefault();
      toggleSidebar();
      return;
    }
    if (mod && /^Digit[1-4]$/.test(e.code) && !typing) {
      e.preventDefault();
      menuAction(["cat-all", "cat-otp", "cat-files", "cat-bin"][Number(e.code.slice(5)) - 1]);
      return;
    }
    if (mod && e.code === "KeyE" && !typing) {
      e.preventDefault();
      menuAction("edit");
      return;
    }
    if ((e.key === "ContextMenu" || (e.shiftKey && e.key === "F10")) && (inList || inSearch) && current) {
      e.preventDefault();
      rowMenuFromKeyboard();
      return;
    }
    if (mod && e.code === "KeyS" && (view === "edit" || view === "new")) {
      e.preventDefault();
      editor?.submit();
      return;
    }
    if ((inSearch || inList) && e.key === "ArrowDown") {
      e.preventDefault();
      move(1);
    } else if ((inSearch || inList) && e.key === "ArrowUp") {
      e.preventDefault();
      move(-1);
    } else if (e.key === "Enter" && entryKeys && (mod || !onControl) && !current?.in_trash) {
      e.preventDefault();
      copy(mod ? "username" : "password");
    } else if (mod && e.code === "KeyT" && entryKeys) {
      e.preventDefault();
      copy("totp");
    } else if (mod && e.key === "Backspace" && entryKeys && !inSearch && !inBin) {
      e.preventDefault();
      moveToBin();
    }
  }

  // «Обновить» saves and locks the vault: unsaved edits get the usual question first
  function updateNow() {
    showSettings = false;
    navigate(() => {
      editDirty = false;
      draft.dirty = false;
      installUpdate();
    });
  }

  onMount(() => {
    draft.requestLock = lockVault;
    updateActions.requestInstall = updateNow;
    const stopChecks = info.updates_unsupported ? () => {} : scheduleChecks(() => info.check_updates);
    const subs = [
      on("vault://changed", () => load()),
      on("vault://status", (s: Status) => (status = s)),
      on("vault://menu", (p: { action: string }) => menuAction(p.action)),
      on("vault://search", (p: { query: string }) => {
        navigate(() => {
          view = "entry";
          if (inBin) category = "all";
          query = p.query;
          searchInput?.focus();
        });
      }),
    ];
    window.addEventListener("keydown", onKey);
    const mq = window.matchMedia("(max-width: 860px)");
    const applyWidth = () => {
      narrow = mq.matches;
      sidebarOpen = !mq.matches;
    };
    applyWidth();
    mq.addEventListener("change", applyWidth);
    // the window opens ready to type a search
    tick().then(() => {
      searchInput?.focus();
      searchInput?.select();
    });
    return () => {
      subs.forEach((s) => s.then((u) => u()));
      window.removeEventListener("keydown", onKey);
      mq.removeEventListener("change", applyWidth);
      clearInterval(clipTimer);
      stopChecks();
      updateActions.requestInstall = null;
    };
  });

  const lastBackup = $derived(parseUtc(info.last_backup));
</script>

{#snippet catItem(c: Category, label: string, tile: string, icon: string, n: number)}
  <li>
    <button
      class="s-item"
      aria-current={category === c && (!searching || c === "bin") ? "page" : undefined}
      tabindex={category === c ? 0 : -1}
      onclick={() => ((query = ""), setCategory(c))}
    >
      <span class="tile {tile}"><Icon name={icon} /></span>
      <span class="s-name">{label}</span>
      <span class="s-count num">{n}</span>
    </button>
  </li>
{/snippet}

<div class="app" class:sb-hidden={!sidebarOpen} class:sb-overlay={narrow && sidebarOpen} class:has-banner={!!status?.error}>
  <!-- ============ sidebar ============ -->
  <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
  <nav class="sidebar" aria-label="Разделы" bind:this={sidebarEl} onkeydown={sidebarKey}>
    <div class="sb-top" data-tauri-drag-region>
      {#if narrow}
        <button class="btn btn-icon" onclick={() => (sidebarOpen = false)} aria-label="Скрыть боковую панель" data-tip="Скрыть боковую панель"><Icon name="sidebar" /></button>
      {/if}
    </div>
    <div class="sb-scroll">
      <ul class="s-list">
        {@render catItem("all", "Все", "t-blue", "key", counts.all)}
        {@render catItem("otp", "Коды 2FA", "t-orange", "clock", counts.otp)}
        {@render catItem("files", "С вложениями", "t-indigo", "clip", counts.files)}
        {#if counts.weak || category === "weak"}
          {@render catItem("weak", "Слабые и повторы", "t-purple", "shield", counts.weak)}
        {/if}
        {@render catItem("bin", "Удалённые", "t-gray", "trash", counts.bin)}
      </ul>
      {#if groups.length}
        <h3 class="s-head" id="sb-groups">Группы</h3>
        <ul class="s-list" aria-labelledby="sb-groups">
          {#each groups as g (g.path)}
            <li>
              <button
                class="s-item"
                style="padding-left:{8 + g.depth * 16}px"
                aria-current={category === "g:" + g.path && !searching ? "page" : undefined}
                tabindex={category === "g:" + g.path ? 0 : -1}
                onclick={() => ((query = ""), setCategory(`g:${g.path}`))}
              >
                <Icon name="folder" cls="s-folder" />
                <span class="s-name">{g.path.split("/").pop()}</span>
                <span class="s-count num">{g.n}</span>
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>

    <div class="sb-foot">
      {#if backupSaved}
        <div class="b-card" role="status">
          <p class="b-title"><Icon name="checkCircle" cls="is-success" />Копия сохранена и проверена</p>
          <p class="caption secondary mono b-path">{@html breakable(backupSaved)}</p>
        </div>
      {:else if backupDue && counts.all > 0}
        <div class="b-card">
          <p class="b-title"><Icon name="drive" />Пора сделать копию</p>
          <p class="caption secondary">
            {lastBackup ? `Последняя — ${dateDayMonth(lastBackup)}.` : "Копий на флешке ещё не было."}
            <span class="b-more">Копия проверяется после записи.</span>
          </p>
          {#if backupError}
            <p class="error caption" role="alert"><Icon name="alert" /><span>Копия не сохранена: {backupError}</span></p>
          {/if}
          <div class="b-acts">
            <button class="btn" bind:this={backupBtn} onclick={backupNow} aria-busy={backupBusy} disabled={backupBusy}>
              {#if backupBusy}<Icon name="spinner" cls="spin" />Сохраняю и проверяю…{:else if backupError}Ещё раз…{:else}Сохранить на флешку…{/if}
            </button>
            {#if !backupBusy}<button class="btn btn-plain" onclick={backupLater}>Позже</button>{/if}
          </div>
        </div>
      {:else if updates.available && !updates.dismissed}
        <div class="b-card">
          <p class="b-title"><Icon name="arrowDown" />Новая версия {updates.available}</p>
          <p class="caption secondary">
            Sandiq сохранит базу и перезапустится.
            <button class="link" onclick={() => api.githubOpen("releases").catch(() => {})}>Что нового<Icon name="external" /></button>
          </p>
          {#if updates.error}
            <p class="error caption" role="alert"><Icon name="alert" /><span>Не обновилось: {updates.error}</span></p>
          {/if}
          <div class="b-acts">
            <button class="btn" onclick={updateNow} aria-busy={updates.installing} disabled={updates.installing}>
              {#if updates.installing}<Icon name="spinner" cls="spin" />Скачиваю{updates.progress != null ? ` ${updates.progress}%` : "…"}{:else if updates.error}Ещё раз{:else}Обновить{/if}
            </button>
            {#if !updates.installing}<button class="btn btn-plain" onclick={() => (updates.dismissed = true)}>Позже</button>{/if}
          </div>
        </div>
      {/if}
      <button
        class="acct-btn"
        bind:this={menuBtn}
        onclick={appMenu}
        aria-haspopup="menu"
        aria-label={`${info.vault.name}: ${syncLine}. Меню`}
        data-tip="Синхронизация, генератор, импорт, настройки, блокировка"
        data-tip-pos="up"
      >
        <span class="tile {vaultTile(info.vault.id)}" aria-hidden="true">{vaultLetter(info.vault.name)}</span>
        <span class="acct-text">
          <span class="acct-name">{info.vault.name}</span>
          <span class="acct-sync {syncTone}" role="status">
            <Icon name={syncing ? "spinner" : syncIcon} cls={syncing ? "spin" : ""} />
            <span class="acct-sync-text">{syncLine}</span>
          </span>
        </span>
        <Icon name="chevronUpDown" cls="acct-chev" />
      </button>
    </div>
  </nav>
  {#if narrow && sidebarOpen}
    <button class="sb-scrim" aria-label="Скрыть боковую панель" onclick={() => (sidebarOpen = false)}></button>
  {/if}

  <!-- ============ list column ============ -->
  <section class="col-list" aria-label="Список записей">
    <header class="tb tb-list" data-tauri-drag-region>
      {#if !sidebarOpen}
        <button
          class="btn btn-icon sb-toggle"
          data-sidebar-toggle
          onclick={openSidebar}
          aria-label={"Показать разделы" + (sidebarAlert ? " — " + sidebarAlert : "")}
          data-tip={"Показать разделы" + (sidebarAlert ? " — " + sidebarAlert : "")}
        >
          <Icon name="sidebar" />
          {#if sidebarAlert}<span class="dot" class:danger={!!status?.error} aria-hidden="true"></span>{/if}
        </button>
      {/if}
      <h1 class="l-title" data-tauri-drag-region>{searching ? (inBin ? "Поиск в удалённых" : "Поиск") : categoryName}</h1>
      <button class="btn btn-icon" onclick={() => openView("new")} aria-label="Новая запись" data-tip={"Новая запись — " + keys("⌘N")} data-tip-pos="left">
        <Icon name="plus" />
      </button>
    </header>
    <div class="l-search">
      <label class="field search">
        <Icon name="search" />
        <input
          type="search"
          placeholder={inBin ? "Поиск в удалённых" : "Поиск"}
          aria-label="Поиск: название, логин, сайт или метка"
          autocomplete="off"
          spellcheck="false"
          aria-controls="entry-list"
          aria-activedescendant={current && showsEntry ? "opt-" + current.id : undefined}
          bind:value={query}
          bind:this={searchInput}
        />
        {#if query}
          <button class="clear" onclick={() => ((query = ""), searchInput?.focus())} aria-label="Очистить поиск"><Icon name="close" /></button>
        {:else}
          <span class="kbd" aria-hidden="true">{keys("⌘F")}</span>
        {/if}
      </label>
    </div>

    <div class="l-body">
      {#if fixedQuery}
        <p class="layout-note caption" role="status">Похоже на другую раскладку — показываю «{fixedQuery}» вместо «{query.trim()}»</p>
      {/if}
      {#if !loaded}
        <p class="l-empty secondary">Загрузка…</p>
      {:else if !list.length && searching}
        <div class="l-empty" role="status">
          <Icon name="search" cls="l-empty-ico" />
          <p class="l-empty-title">Ничего не найдено по «{query.trim()}»</p>
          <p class="caption secondary">Ищу в названиях, логинах, сайтах и метках{inBin ? " — среди удалённых" : ""}.</p>
          {#if other.length}
            <p class="caption">
              {inBin ? "Есть среди обычных записей" : "Есть среди удалённых"}: <strong>{other[0].title}</strong>{other.length > 1 ? ` и ещё ${other.length - 1}` : ""}
            </p>
            <button class="btn" onclick={() => setCategory(inBin ? "all" : "bin", true)}>{inBin ? "Показать во «Все»" : "Показать в удалённых"}</button>
          {/if}
        </div>
      {:else if !list.length}
        <div class="l-empty">
          {#if inBin}
            <Icon name="trash" cls="l-empty-ico" />
            <p class="l-empty-title">Удалённых нет</p>
            <p class="caption secondary">Удалённые записи хранятся здесь {info.trash_days} дней, потом исчезают насовсем.</p>
          {:else if category !== "all"}
            <p class="l-empty-title">Здесь пусто</p>
            <p class="caption secondary">{category === "otp" ? "Ни у одной записи нет кода 2FA." : category === "files" ? "Ни к одной записи не приложены файлы." : category === "weak" ? "Слабых и повторяющихся паролей больше нет." : "В этой группе нет записей."}</p>
          {:else}
            <p class="l-empty-title">Записей пока нет</p>
          {/if}
        </div>
      {:else}
        {#if searching}<p class="l-count caption secondary" role="status">Найдено: {list.length}</p>{/if}
        <ul
          class="results"
          class:focused={listFocused}
          id="entry-list"
          role="listbox"
          tabindex="0"
          aria-label={inBin ? "Удалённые записи" : "Записи"}
          aria-activedescendant={current && showsEntry ? "opt-" + current.id : undefined}
          bind:this={listbox}
          onfocus={() => (listFocused = true)}
          onblur={() => (listFocused = false)}
        >
          {#each list as e (e.id)}
            <li
              class="l-row"
              id={"opt-" + e.id}
              role="option"
              aria-selected={selected === e.id && showsEntry}
              onclick={() => {
                select(e.id);
                listbox?.focus({ preventScroll: true });
              }}
              oncontextmenu={(ev) => {
                ev.preventDefault();
                listbox?.focus({ preventScroll: true });
                openRowMenu(e, ev.clientX, ev.clientY);
              }}
              onkeydown={() => {}}
            >
              <Avatar title={e.title} urls={e.urls} size={30} />
              <span class="l-text">
                <span class="l-name">{@html highlight(e.title || "(без названия)", markQuery)}</span>
                <span class="l-sub">
                  {#if e.in_trash}{purgeShort(e.trashed_at, info.trash_days)}{:else if category === "weak" && !searching}{problems[e.id] ? problemShort(problems[e.id]) : "Исправлено"}{:else}{@html highlight(e.username || "без логина", markQuery)}{/if}
                </span>
              </span>
              <span class="l-marks">
                {#if e.attachments.length}<Icon name="clip" /><span class="sr-only">, есть вложения</span>{/if}
                {#if e.has_otp}<Icon name="clock" /><span class="sr-only">, есть код 2FA</span>{/if}
              </span>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  </section>

  <!-- ============ detail column ============ -->
  <section class="col-detail" aria-label="Запись">
    <header class="tb tb-detail" data-tauri-drag-region>
      {#if view === "edit" || view === "new"}
        <span class="tb-title" data-tauri-drag-region>{view === "new" ? "Новая запись" : "Изменение записи"}</span>
        <span class="grow" data-tauri-drag-region></span>
        <div class="capsule">
          <button class="btn btn-plain" onclick={() => editor?.cancel()} data-tip="Отмена — Esc">Отмена</button>
          <button class="btn btn-primary" onclick={() => editor?.submit()} aria-busy={editBusy} data-tip={"Сохранить — " + keys("⌘S")} data-tip-pos="left">
            {#if editBusy}<Icon name="spinner" cls="spin" />Сохраняю…{:else}Сохранить{/if}
          </button>
        </div>
      {:else}
        <span class="grow" data-tauri-drag-region></span>
        {#if current && !current.in_trash}
          <div class="capsule">
            <button class="btn btn-plain" onclick={() => openView("edit")} data-tip={"Изменить — " + keys("⌘E")}><Icon name="edit" />Изменить</button>
          </div>
        {/if}
      {/if}
    </header>

    {#if status?.error}
      <div class="banner" role="alert">
        <Icon name="alert" />
        <p>
          <strong>Не удалось синхронизировать:</strong>
          {status.error}.
          {#if status.pending}
            {status.pending}
            {plural(status.pending, "изменение сохранено", "изменения сохранены", "изменений сохранено")} на этом Mac и {plural(status.pending, "ждёт", "ждут", "ждут")} отправки.
          {/if}
          {#if retryFailedAt}<span class="retry-note">Повтор в {retryFailedAt.toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" })} тоже не удался.</span>{/if}
        </p>
        <span class="banner-acts">
          {#if status.error_kind === "rollback"}
            <button class="btn" onclick={keepLocal} aria-busy={keeping} disabled={keeping}>
              {#if keeping}<Icon name="spinner" cls="spin" />Отправляю…{:else}Оставить мою версию{/if}
            </button>
          {:else if status.error_kind === "auth"}
            <button class="btn" onclick={() => openSettings("github")}>Войти в GitHub заново</button>
          {:else if status.error_kind === "repo"}
            <button class="btn" onclick={() => openSettings("repo")}>Проверить репозиторий</button>
          {/if}
          <button class="btn btn-plain" onclick={syncNow} aria-busy={syncing} disabled={syncing}>
            {#if syncing}<Icon name="spinner" cls="spin" />Повторяю…{:else}Повторить{/if}
          </button>
        </span>
      </div>
    {/if}

    <div class="detail">
      {#if view === "new"}
        <EntryEdit
          bind:this={editor}
          id={null}
          groups={groups.map((g) => g.path)}
          onDirty={(d) => (editDirty = d)}
          onBusy={(b) => (editBusy = b)}
          onSaved={async (id) => {
            editDirty = false;
            selected = id;
            view = "entry";
            if (inBin) category = "all";
            await load();
            focusList();
            const next = afterSave;
            afterSave = null;
            next?.();
          }}
          onCancel={() => {
            openView("entry");
            if (!editDirty) focusList();
          }}
        />
      {:else if view === "edit" && selected}
        <EntryEdit
          bind:this={editor}
          id={selected}
          groups={groups.map((g) => g.path)}
          onDirty={(d) => (editDirty = d)}
          onBusy={(b) => (editBusy = b)}
          onSaved={async () => {
            editDirty = false;
            justSaved = selected;
            view = "entry";
            await load();
            focusList();
            const next = afterSave;
            afterSave = null;
            next?.();
          }}
          onCancel={() => {
            openView("entry");
            if (!editDirty) focusList();
          }}
        />
      {:else if loaded && !counts.all && !counts.bin}
        <div class="d-empty">
          <div class="appmark" style="--mark:72px" aria-hidden="true">
            <svg viewBox="0 0 16 16"><circle cx="8" cy="6.6" r="2.3" /><path d="M6.9 8.3 6.2 12.4h3.6L9.1 8.3z" /></svg>
          </div>
          <h2>В базе пока нет записей</h2>
          <p class="secondary">Перенесите пароли из браузера или другого менеджера паролей, добавьте первую запись вручную или войдите на сайт в браузере: расширение Sandiq предложит сохранить пароль.</p>
          <div class="d-empty-acts">
            <button class="btn btn-primary btn-lg btn-pill" onclick={() => openView("new")}><Icon name="plus" />Новая запись</button>
            <button class="btn btn-lg btn-pill" onclick={() => openSettings("import")}><Icon name="import" />Перенести из другой программы…</button>
          </div>
          <p class="caption secondary">Потом любую запись можно найти из любого приложения: <span class="kbd">{keys("⌥Space")}</span></p>
        </div>
      {:else if current}
        <EntryView
          entry={current}
          trashDays={info.trash_days}
          problem={problems[current.id] ?? null}
          sameAs={(problems[current.id]?.same_as ?? []).map((id) => everything.find((e) => e.id === id)).filter((e) => !!e)}
          onOpen={(id) => {
            query = "";
            if (!inCategory(everything.find((e) => e.id === id)!, category)) category = "all";
            select(id);
            scrollSelected();
          }}
          {copied}
          onCopy={(field, text) => copy(field, current, text)}
          onMoveToBin={moveToBin}
          onRestored={restored}
          onToast={showToast}
          onChanged={async (nextId) => {
            if (nextId !== undefined) selected = nextId;
            await load();
            onChanged();
            // the entry left this list (restored or deleted for good)
            if (nextId !== undefined) focusList();
          }}
        />
      {:else}
        <div class="d-empty">
          <Icon name="key" cls="d-empty-ico" />
          <p class="secondary">{searching ? "Здесь откроется запись, которую вы найдёте." : "Выберите запись в списке."}</p>
          <p class="caption secondary">Быстрый поиск из любого приложения: <span class="kbd">{keys("⌥Space")}</span></p>
          {#if info.can_type}
            <p class="caption secondary">Ввести логин и пароль в другое приложение: <span class="kbd">{keys("⇧⌥Space")}</span></p>
          {/if}
        </div>
      {/if}
    </div>

    <div class="live" aria-live="polite">
      {#if toast}
        <div
          class="note"
          class:is-alert={toast.alert}
          role={toast.alert ? "alert" : "status"}
          onmouseenter={() => holdToast(true)}
          onmouseleave={() => holdToast(false)}
          onfocusin={() => holdToast(true)}
          onfocusout={() => holdToast(false)}
        >
          <Icon name={toast.icon} />
          <span>{toast.text}</span>
          {#if toast.undo}<button class="btn btn-plain" onclick={undo}>Вернуть <span class="kbd">{keys("⌘Z")}</span></button>{/if}
          <button class="btn btn-icon btn-pill" onclick={() => (toast = null)} aria-label="Закрыть сообщение"><Icon name="close" /></button>
        </div>
      {:else if clip}
        <div class="note" role="status">
          {#if clip.left > 0}
            <Icon name="checkCircle" />
            <span>{clip.text}</span>
            <span class="secondary num nowrap" aria-hidden="true">очистится через {clip.left} с</span>
          {:else}
            <Icon name="check" />
            <span>Буфер обмена очищен</span>
          {/if}
          <span class="note-pad"></span>
        </div>
      {/if}
    </div>
  </section>
</div>

{#if pendingNav}
  <Dialog title="Изменения не сохранены" onClose={() => (pendingNav = null)}>
    <p>Если уйти сейчас, правки в этой записи пропадут.</p>
    {#snippet actions()}
      <button
        class="btn btn-primary"
        data-autofocus
        onclick={() => {
          afterSave = pendingNav;
          pendingNav = null;
          editor?.submit();
        }}>Сохранить</button
      >
      <button
        class="btn"
        onclick={() => {
          const fn = pendingNav;
          pendingNav = null;
          editDirty = false;
          view = "entry";
          fn?.();
        }}>Не сохранять</button
      >
      <button class="btn" onclick={() => (pendingNav = null)}>Править дальше</button>
    {/snippet}
  </Dialog>
{/if}

{#if purging}
  <Dialog title="Удалить «{purging.title}» насовсем?" onClose={() => (purging = null)}>
    <p>Запись и её история исчезнут из базы на всех устройствах. Отменить это нельзя.</p>
    {#snippet actions()}
      <button class="btn" data-autofocus onclick={() => (purging = null)}>Оставить</button>
      <button class="btn btn-danger" onclick={purgeNow}>Удалить</button>
    {/snippet}
  </Dialog>
{/if}

{#if showSettings}
  <Dialog title="Настройки" kind="sheet" width={680} onClose={() => ((showSettings = false), focusList())}>
    <Settings {info} {status} focusOn={settingsFocus} {onChanged} />
    {#snippet actions()}
      <button class="btn btn-primary" onclick={() => ((showSettings = false), focusList())}>Готово</button>
    {/snippet}
  </Dialog>
{/if}

{#if showAddVault}
  <AddVault {info} onClose={() => ((showAddVault = false), focusList())} />
{/if}

{#if showGenerator}
  <Dialog title="Генератор паролей" kind="sheet" width={500} onClose={() => (showGenerator = false)}>
    <Generator bind:this={generator} />
    {#snippet actions()}
      <button class="btn" onclick={() => (showGenerator = false)}>Закрыть</button>
      <button class="btn btn-primary" data-autofocus onclick={copyGenerated}>Копировать и закрыть</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .app {
    --sb-w: 220px;
    --list-w: clamp(260px, 30vw, 320px);
    position: relative;
    display: grid;
    grid-template-columns: var(--sb-w) var(--list-w) minmax(0, 1fr);
    height: 100vh;
    min-width: 0;
  }
  .app.sb-hidden,
  .app.sb-overlay {
    grid-template-columns: 0 var(--list-w) minmax(0, 1fr);
  }

  /* ---------- sidebar ---------- */
  .sidebar {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    background: var(--sidebar);
    border-right: 1px solid var(--separator);
    overflow: hidden;
  }
  .sb-hidden .sidebar {
    visibility: hidden;
  }
  .sb-overlay .sidebar {
    visibility: visible;
    position: absolute;
    z-index: 30;
    top: 0;
    bottom: 0;
    left: 0;
    width: 240px;
    background: var(--glass);
    -webkit-backdrop-filter: blur(30px) saturate(180%);
    backdrop-filter: blur(30px) saturate(180%);
    box-shadow: var(--shadow-sheet);
  }
  .sb-scrim {
    position: absolute;
    inset: 0;
    z-index: 25;
    border: 0;
    background: transparent;
  }
  .sb-toggle {
    position: relative;
  }
  .dot {
    position: absolute;
    top: 4px;
    right: 3px;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--warning);
    box-shadow: 0 0 0 1.5px var(--window);
  }
  .dot.danger {
    background: var(--danger);
  }
  .sb-top {
    flex: none;
    height: var(--h-toolbar);
    display: flex;
    align-items: center;
    justify-content: flex-end;
    padding: 0 var(--s-2);
  }
  .sb-scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 var(--s-2) var(--s-3);
  }
  .s-list {
    display: grid;
    gap: 1px;
  }
  .s-head {
    margin: var(--s-4) var(--s-2) var(--s-1);
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
    font-weight: var(--w-semibold);
    color: var(--label-2);
  }
  .s-item {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    width: 100%;
    min-height: 30px;
    padding: 0 var(--s-2);
    border: 0;
    border-radius: 7px;
    background: transparent;
    color: var(--label);
    text-align: left;
  }
  .s-item:hover {
    background: var(--fill-1);
  }
  .s-item[aria-current="page"] {
    background: var(--fill-2);
    font-weight: var(--w-semibold);
  }
  .s-name {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .s-count {
    color: var(--label-2);
    font-weight: var(--w-regular);
  }
  .s-item :global(.s-folder) {
    color: var(--accent-text);
  }
  .sb-foot {
    flex: none;
    display: grid;
    gap: var(--s-2);
    padding: var(--s-2);
  }
  .b-card {
    display: grid;
    gap: var(--s-1);
    padding: var(--s-3);
    border-radius: var(--r-l);
    background: var(--window);
    box-shadow: 0 0 0 0.5px var(--separator), 0 1px 3px rgba(0, 0, 0, 0.06);
  }
  .b-title {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    font-weight: var(--w-semibold);
  }
  .b-path {
    overflow-wrap: anywhere;
  }
  .b-acts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-1);
    margin-top: var(--s-1);
  }
  .b-acts .btn {
    white-space: normal;
    height: auto;
    min-height: var(--h-control);
  }
  @media (max-height: 560px) {
    .b-more {
      display: none;
    }
  }
  /* the vault, its sync state and the app menu */
  .acct-btn {
    width: 100%;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-height: 44px;
    padding: var(--s-1) var(--s-2);
    border: 0;
    border-radius: 10px;
    background: transparent;
    color: var(--label);
    text-align: left;
  }
  .acct-btn:hover {
    background: var(--fill-2);
  }
  .acct-btn .tile {
    flex: none;
    font-size: 12px;
    font-weight: var(--w-bold);
  }
  .acct-text {
    flex: 1;
    min-width: 0;
    display: grid;
  }
  .acct-name {
    font-weight: var(--w-semibold);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .acct-sync {
    display: flex;
    align-items: flex-start;
    gap: 4px;
    min-width: 0;
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
    color: var(--label-2);
  }
  /* the global tones lose to the colour above */
  .acct-sync.is-danger {
    color: var(--danger);
  }
  .acct-sync.is-warning {
    color: var(--warning);
  }
  .acct-sync :global(.ico) {
    flex: none;
    width: 12px;
    height: 12px;
    margin-top: 2px;
  }
  /* «Синхронизировано 2 мин назад» takes two lines of a narrow sidebar */
  .acct-sync-text {
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    overflow: hidden;
  }
  .acct-btn :global(.acct-chev) {
    flex: none;
    color: var(--label-2);
  }

  /* ---------- toolbars ---------- */
  .tb {
    flex: none;
    height: var(--h-toolbar);
    display: flex;
    align-items: center;
    gap: var(--s-2);
    padding: 0 var(--s-3);
  }
  :global(html.vibrant) .sb-hidden .tb-list {
    padding-left: 84px; /* room for the window buttons */
  }
  .l-title {
    flex: 1;
    min-width: 0;
    font: var(--w-bold) var(--t-title3) / var(--lh-title3) var(--font-display);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .tb-title {
    font-weight: var(--w-semibold);
  }

  /* ---------- list column ---------- */
  /* explicit columns: the sidebar leaves the grid when it floats over a narrow window */
  .sidebar {
    grid-column: 1;
  }
  .col-list {
    grid-column: 2;
  }
  .col-detail {
    grid-column: 3;
  }
  .col-list {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--window);
    border-right: 1px solid var(--separator);
  }
  .l-search {
    padding: 0 var(--s-3) var(--s-2);
  }
  .l-search .field {
    height: 30px;
  }
  .clear {
    display: grid;
    place-items: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: var(--fill-3);
    color: var(--label);
  }
  .clear :global(.ico) {
    width: 10px;
    height: 10px;
    stroke-width: 2;
  }
  .l-body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 var(--s-2) var(--s-3);
  }
  .layout-note {
    margin: 0 var(--s-1) var(--s-2);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-m);
    background: var(--accent-soft);
  }
  .l-count {
    padding: var(--s-1) var(--s-2);
  }
  .results:focus-visible {
    outline: none;
  }
  .l-row {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 48px;
    padding: 6px var(--s-2);
    border-radius: var(--r-m);
  }
  .l-row:hover {
    background: var(--fill-1);
  }
  .l-row[aria-selected="true"] {
    background: var(--fill-2);
  }
  /* the focused list shows its selection in the accent, as in macOS */
  .results.focused .l-row[aria-selected="true"] {
    background: var(--accent);
    color: var(--on-accent);
  }
  .results.focused .l-row[aria-selected="true"] .l-sub,
  .results.focused .l-row[aria-selected="true"] .l-marks {
    color: var(--on-accent-2);
  }
  .results.focused .l-row[aria-selected="true"] :global(mark) {
    background: transparent;
    color: inherit;
    text-decoration: underline;
  }
  .l-text {
    flex: 1;
    min-width: 0;
    display: grid;
  }
  .l-name {
    font-weight: var(--w-semibold);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .l-sub {
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
    color: var(--label-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .l-marks {
    display: flex;
    gap: 4px;
    color: var(--label-2);
  }
  .l-marks :global(.ico) {
    width: 13px;
    height: 13px;
  }
  .l-empty {
    display: grid;
    justify-items: center;
    gap: var(--s-2);
    padding: var(--s-10) var(--s-4);
    text-align: center;
  }
  .l-empty :global(.l-empty-ico) {
    width: 28px;
    height: 28px;
    color: var(--label-2);
    stroke-width: 1.3;
  }
  .l-empty-title {
    font-weight: var(--w-semibold);
    overflow-wrap: anywhere;
  }

  /* ---------- detail column ---------- */
  .col-detail {
    position: relative;
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--window);
  }
  .detail {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .banner {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--s-2) var(--s-3);
    margin: 0 var(--s-4) var(--s-2);
    padding: var(--s-3) var(--s-3) var(--s-3) var(--s-4);
    border-radius: var(--r-l);
    background: var(--danger-soft);
  }
  .banner > :global(.ico) {
    color: var(--danger);
    margin-top: 2px;
  }
  .banner p {
    flex: 1;
    min-width: 0;
  }
  .retry-note {
    display: block;
    margin-top: var(--s-1);
    font-weight: var(--w-medium);
  }
  /* the actions get their own line, so the message is never squeezed */
  .banner-acts {
    flex-basis: 100%;
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-1);
    padding-left: 28px;
  }
  .d-empty {
    display: grid;
    justify-items: center;
    gap: var(--s-3);
    max-width: 420px;
    margin: 0 auto;
    padding: var(--s-12) var(--s-6);
    text-align: center;
  }
  .d-empty-acts {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--s-2);
  }
  .d-empty :global(.d-empty-ico) {
    width: 36px;
    height: 36px;
    color: var(--label-2);
    stroke-width: 1.2;
  }
  .live {
    position: absolute;
    left: 0;
    right: 0;
    bottom: var(--s-4);
    display: flex;
    justify-content: center;
    pointer-events: none;
    z-index: 30;
  }
  .live > :global(*) {
    pointer-events: auto;
  }
  .note-pad {
    width: var(--s-2);
  }

  /* ---------- narrow and zoomed windows ---------- */
  @media (max-width: 640px) {
    .app,
    .app.sb-hidden,
    .app.sb-overlay {
      grid-template-columns: minmax(0, 1fr);
      grid-template-rows: auto auto;
      height: auto;
      min-height: 100vh;
    }
    .sidebar {
      position: absolute;
    }
    .sb-hidden .sidebar {
      display: none;
    }
    .col-list,
    .col-detail {
      grid-column: 1;
    }
    .col-list {
      border-right: 0;
      border-bottom: 1px solid var(--separator);
    }
    .l-body {
      max-height: 50vh;
    }
    .tb-detail {
      flex-wrap: wrap;
      height: auto;
      min-height: var(--h-toolbar);
    }
    .live {
      position: fixed;
    }
  }
</style>
