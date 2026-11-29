<script lang="ts">
  import { onMount, tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, on, errorText, type AppInfo, type EntrySummary, type Status } from "../lib/api";
  import { plural, highlight, layoutFix, dateDayMonth, parseUtc, breakable, purgeText } from "../lib/format";
  import Icon from "./Icon.svelte";
  import EntryView from "./EntryView.svelte";
  import EntryEdit from "./EntryEdit.svelte";
  import Settings from "./Settings.svelte";
  import Generator from "./Generator.svelte";
  import Dialog from "./Dialog.svelte";

  let { info, onChanged }: { info: AppInfo; onChanged: () => void } = $props();

  type View = "entry" | "edit" | "new" | "settings" | "generator";

  let query = $state("");
  let trash = $state(false);
  let list = $state<EntrySummary[]>([]);
  let other = $state<EntrySummary[]>([]);
  let counts = $state({ all: 0, trash: 0 });
  let selected = $state<string | null>(null);
  let view = $state<View>("entry");
  let status = $state<Status | null>(null);
  let syncing = $state(false);
  let backupDue = $state(false);
  let backupSaved = $state<string | null>(null);
  let editDirty = $state(false);
  let backupBusy = $state(false);
  let backupError = $state<string | null>(null);
  let settingsFocus = $state<"github" | "repo" | null>(null);
  let pendingNav = $state<(() => void) | null>(null);
  let loaded = $state(false);

  let clip = $state<{ text: string; left: number } | null>(null);
  let toast = $state<{ text: string; icon: string; undo?: () => Promise<void>; alert?: boolean } | null>(null);
  let copied = $state<string | null>(null);
  let clipTimer: ReturnType<typeof setInterval> | undefined;
  let toastTimer: ReturnType<typeof setTimeout> | undefined;
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  let searchInput = $state<HTMLInputElement>();
  let listbox = $state<HTMLUListElement>();

  const fixedQuery = $derived(layoutFix(query, list));
  const markQuery = $derived(fixedQuery ?? query.trim());
  const current = $derived(list.find((e) => e.id === selected) ?? null);
  const showsEntry = $derived(view === "entry" || view === "edit");

  $effect(() => {
    status = info.status;
    backupDue = info.backup_due;
  });

  async function load() {
    try {
      const q = query.trim() || null;
      const [items, c] = await Promise.all([api.entries(q, trash), api.counts()]);
      list = items;
      counts = c;
      other = q && !items.length ? await api.entries(q, !trash) : [];
      if (!list.some((e) => e.id === selected) && view === "entry") selected = list[0]?.id ?? null;
      loaded = true;
    } catch (e) {
      showToast(errorText(e), "alert", undefined, true);
    }
  }

  $effect(() => {
    void query;
    void trash;
    load();
  });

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

  function setTab(isTrash: boolean, thenFocusList = false) {
    navigate(async () => {
      trash = isTrash;
      view = "entry";
      selected = null;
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
      const [subject, verb] = SUBJECT[field] ?? [`Поле «${field}»`, "скопировано"];
      toast = null;
      clip = { text: `${subject} «${entry.title}» ${verb}`, left: seconds };
      copied = field;
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied = null), 1600);
      clearInterval(clipTimer);
      clipTimer = setInterval(() => {
        if (!clip) return clearInterval(clipTimer);
        clip.left -= 1;
        if (clip.left < -2) {
          clip = null;
          clearInterval(clipTimer);
        }
      }, 1000);
    } catch (e) {
      showToast(errorText(e), "alert", undefined, true);
    }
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
      showToast(`«${e.title}» в корзине — ${purgeText(new Date().toISOString(), info.trash_days)}`, "trash", async () => {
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
    try {
      await api.syncNow();
    } catch {
      /* the status line shows the error */
    } finally {
      syncing = false;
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
    }
  }

  async function backupLater() {
    backupDue = false;
    backupError = null;
    searchInput?.focus();
    await api.snoozeBackup(7).catch(() => {});
  }

  function openSettings(focus: "github" | "repo" | null = null) {
    navigate(() => {
      settingsFocus = focus;
      view = "settings";
      editDirty = false;
    });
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
      api.lock();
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
    } else if (mod && e.key === "Backspace" && entryKeys && !inSearch && !trash) {
      e.preventDefault();
      moveToBin();
    }
  }

  onMount(() => {
    const subs = [
      on("vault://changed", () => load()),
      on("vault://status", (s: Status) => (status = s)),
      on("vault://search", (p: { query: string }) => {
        navigate(() => {
          view = "entry";
          trash = false;
          query = p.query;
          searchInput?.focus();
        });
      }),
    ];
    window.addEventListener("keydown", onKey);
    // the window opens ready to type a search
    tick().then(() => {
      searchInput?.focus();
      searchInput?.select();
    });
    return () => {
      subs.forEach((s) => s.then((u) => u()));
      window.removeEventListener("keydown", onKey);
      clearInterval(clipTimer);
    };
  });

  const pendingWord = (n: number) => `${n} ${plural(n, "изменение ждёт", "изменения ждут", "изменений ждут")}`;
  const lastBackup = $derived(parseUtc(info.last_backup));
</script>

<div class="app">
  <header class="toolbar">
    <div class="sync" role="status">
      {#if syncing}
        <span class="sync-text is-ok"><Icon name="spinner" cls="spin" /><span>Синхронизация…</span></span>
      {:else if status?.error}
        <span class="sync-text is-danger"><Icon name="alert" /><span>Ошибка синхронизации</span></span>
      {:else if status?.offline}
        <span class="sync-text is-warning"
          ><Icon name="offline" /><span>Нет сети — {pendingWord(status.pending)}<span class="sync-more"> · сохранены на этом Mac</span></span></span
        >
      {:else if status && status.remote === false}
        <span class="sync-text is-ok"><Icon name="sync" /><span>Синхронизация не настроена</span></span>
      {:else}
        <span class="sync-text is-ok"><Icon name="checkCircle" /><span>{status?.text ?? ""}</span></span>
      {/if}
    </div>
    {#if status?.remote !== false}
      <button class="btn btn-icon" onclick={syncNow} aria-label="Синхронизировать сейчас" data-tip="Синхронизировать сейчас" aria-busy={syncing}>
        <Icon name="sync" cls={syncing ? "spin" : ""} />
      </button>
    {/if}
    <span class="grow"></span>
    <button class="btn btn-plain tb" aria-pressed={view === "generator"} onclick={() => openView("generator")}><Icon name="dice" /><span class="tb-label">Генератор</span></button>
    <button class="btn btn-plain tb" aria-pressed={view === "settings"} onclick={() => openSettings()}><Icon name="sliders" /><span class="tb-label">Настройки</span></button>
    <button class="btn btn-plain tb" onclick={() => api.lock()} data-tip="Заблокировать — ⌘L" data-tip-pos="left"><Icon name="lock" /><span class="tb-label">Заблокировать</span></button>
  </header>

  {#if status?.error}
    <div class="syncbar" role="alert">
      <Icon name="alert" />
      <p>
        <strong>Не удалось синхронизировать:</strong>
        {status.error}.
        {#if status.pending}
          {status.pending}
          {plural(status.pending, "изменение сохранено", "изменения сохранены", "изменений сохранено")} на этом Mac и {plural(status.pending, "ждёт", "ждут", "ждут")} отправки.
        {/if}
      </p>
      {#if status.error_kind === "auth"}
        <button class="btn" onclick={() => openSettings("github")}>Войти в GitHub заново</button>
      {:else if status.error_kind === "repo"}
        <button class="btn" onclick={() => openSettings("repo")}>Проверить репозиторий</button>
      {/if}
      <button class="btn btn-plain" onclick={syncNow} aria-busy={syncing}>Повторить</button>
    </div>
  {/if}

  <div class="main">
    <aside class="side" aria-label="Список записей">
      <div class="side-head">
        <div class="side-tools">
          <label class="field search">
            <Icon name="search" />
            <input
              type="search"
              placeholder="Поиск"
              aria-label="Поиск: название, логин, сайт или метка"
              autocomplete="off"
              spellcheck="false"
              aria-controls="entry-list"
              aria-activedescendant={current ? "opt-" + current.id : undefined}
              bind:value={query}
              bind:this={searchInput}
            />
            {#if !query}<span class="kbd" aria-hidden="true">⌘F</span>{/if}
          </label>
          <button class="btn btn-icon new" onclick={() => openView("new")} aria-label="Новая запись" data-tip="Новая запись — ⌘N" data-tip-pos="left">
            <Icon name="plus" />
          </button>
        </div>
        <div class="seg tabs" role="group" aria-label="Показать">
          <button aria-pressed={!trash} onclick={() => setTab(false)}>Все <span class="count">{counts.all}</span></button>
          <button aria-pressed={trash} onclick={() => setTab(true)}>Корзина <span class="count">{counts.trash}</span></button>
        </div>
      </div>

      <div class="results-host">
        {#if fixedQuery}
          <p class="layout-note caption" role="status">Похоже на другую раскладку — показываю «{fixedQuery}» вместо «{query.trim()}»</p>
        {/if}
        {#if !loaded}
          <p class="list-empty secondary">Загрузка…</p>
        {:else if !list.length && query.trim()}
          <div class="noresults" role="status">
            <p class="nr-title">Ничего не найдено по «{query.trim()}»</p>
            <p class="caption secondary">Ищу в названиях, логинах, сайтах и метках{trash ? " — среди записей в корзине" : ""}.</p>
            {#if other.length}
              <p class="caption">
                {trash ? "Есть среди обычных записей" : "Есть в корзине"}: <strong>{other[0].title}</strong>{other.length > 1 ? ` и ещё ${other.length - 1}` : ""}
              </p>
              <p><button class="btn" onclick={() => setTab(!trash, true)}>{trash ? "Показать во «Все»" : "Показать в корзине"}</button></p>
            {/if}
            <p><button class="link" onclick={() => { query = ""; searchInput?.focus(); }}>Очистить поиск</button></p>
          </div>
        {:else if !list.length}
          <div class="list-empty">
            {#if trash}
              <p>Корзина пуста</p>
              <p class="caption secondary">Удалённые записи лежат здесь {info.trash_days} дней, потом удаляются насовсем.</p>
            {:else}
              <p class="secondary">Записей пока нет</p>
            {/if}
          </div>
        {:else}
          {#if query.trim()}<p class="list-count caption secondary" role="status">Найдено: {list.length}</p>{/if}
          <ul
            class="results"
            id="entry-list"
            role="listbox"
            tabindex="0"
            aria-label={trash ? "Записи в корзине" : "Записи"}
            aria-activedescendant={current && showsEntry ? "opt-" + current.id : undefined}
            bind:this={listbox}
          >
            {#each list as e (e.id)}
              <li
                class="entry-row"
                id={"opt-" + e.id}
                role="option"
                aria-selected={selected === e.id && showsEntry}
                onclick={() => {
                  select(e.id);
                  listbox?.focus({ preventScroll: true });
                }}
                onkeydown={() => {}}
              >
                <span class="row-title">{@html highlight(e.title || "(без названия)", markQuery)}</span>
                <span class="row-sub">
                  {#if e.in_trash}{purgeText(e.trashed_at, info.trash_days)}{:else}{@html highlight(e.username, markQuery)}{/if}
                </span>
                <span class="row-marks" aria-hidden="true">
                  {#if e.attachments.length}<Icon name="clip" />{/if}
                  {#if e.has_otp}<span class="mark2fa">2FA</span>{/if}
                </span>
              </li>
            {/each}
          </ul>
        {/if}
      </div>

      {#if backupSaved}
        <div class="side-foot backup" role="status">
          <Icon name="checkCircle" cls="is-success" />
          <p class="caption">Копия сохранена и проверена:<br /><span class="mono">{@html breakable(backupSaved)}</span></p>
        </div>
      {:else if backupDue && counts.all > 0}
        <div class="side-foot backup">
          <Icon name="drive" />
          <div>
            <p class="backup-title">Пора сделать недельную копию</p>
            <p class="caption secondary backup-text">
              {lastBackup ? `Последняя копия — ${dateDayMonth(lastBackup)}.` : "Копий на флешке ещё не было."}
              <span class="backup-more">Копия проверяется после записи.</span>
            </p>
            {#if backupError}
              <p class="error caption" role="alert"><Icon name="alert" /><span>Копия не сохранена: {backupError}</span></p>
            {/if}
            <div class="backup-acts">
              <button class="btn" onclick={backupNow} aria-busy={backupBusy} disabled={backupBusy}>
                {#if backupBusy}<Icon name="spinner" cls="spin" />Сохраняю и проверяю…{:else if backupError}Попробовать ещё раз…{:else}Сохранить на флешку…{/if}
              </button>
              {#if !backupBusy}<button class="btn btn-plain" onclick={backupLater}>Позже</button>{/if}
            </div>
          </div>
        </div>
      {/if}
    </aside>

    <section class="detail-wrap" aria-label="Запись">
      <div class="detail">
        {#if view === "settings"}
          <div class="panel">
            <Settings
              {info}
              {status}
              focusOn={settingsFocus}
              onChanged={onChanged}
              onClose={() => {
                view = "entry";
                focusList();
              }}
            />
          </div>
        {:else if view === "generator"}
          <div class="panel">
            <Generator
              onClose={() => {
                view = "entry";
                focusList();
              }}
            />
          </div>
        {:else if view === "new"}
          <div class="panel">
            <EntryEdit
              id={null}
              onDirty={(d) => (editDirty = d)}
              onSaved={async (id) => {
                editDirty = false;
                selected = id;
                view = "entry";
                trash = false;
                await load();
                focusList();
              }}
              onCancel={() => {
                openView("entry");
                if (!editDirty) focusList();
              }}
            />
          </div>
        {:else if view === "edit" && selected}
          <div class="panel">
            <EntryEdit
              id={selected}
              onDirty={(d) => (editDirty = d)}
              onSaved={async () => {
                editDirty = false;
                view = "entry";
                await load();
                focusList();
              }}
              onCancel={() => {
                openView("entry");
                if (!editDirty) focusList();
              }}
            />
          </div>
        {:else if loaded && !counts.all && !counts.trash}
          <div class="empty-base">
            <h2 class="empty-title">В базе пока нет записей</h2>
            <p class="secondary">Добавьте первую вручную или войдите на сайт в браузере: расширение Sandiq предложит сохранить пароль.</p>
            <p><button class="btn btn-primary" onclick={() => openView("new")}><Icon name="plus" />Новая запись <span class="kbd">⌘N</span></button></p>
            <p class="caption secondary">Потом любую запись можно найти из любого приложения: <span class="kbd">⌥Space</span></p>
          </div>
        {:else if current}
          <EntryView
            entry={current}
            trashDays={info.trash_days}
            {copied}
            onEdit={() => openView("edit")}
            onCopy={(field, text) => copy(field, current, text)}
            onMoveToBin={moveToBin}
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
          <div class="detail-blank">
            <p class="secondary">{query.trim() ? "Здесь откроется запись, которую вы найдёте." : "Выберите запись в списке."}</p>
            <p class="caption secondary">Быстрый поиск из любого приложения: <span class="kbd">⌥Space</span></p>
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
            {#if toast.undo}<button class="btn btn-plain" onclick={undo}>Вернуть <span class="kbd">⌘Z</span></button>{/if}
            <button class="btn btn-icon" onclick={() => (toast = null)} aria-label="Закрыть сообщение"><Icon name="close" /></button>
          </div>
        {:else if clip}
          <div class="note" role="status">
            {#if clip.left > 0}
              <Icon name="checkCircle" />
              <span>{clip.text}</span>
              <span class="secondary num" aria-hidden="true">очистится через {clip.left} с</span>
            {:else}
              <Icon name="check" />
              <span>Буфер обмена очищен</span>
            {/if}
          </div>
        {/if}
      </div>
    </section>
  </div>
</div>

{#if pendingNav}
  <Dialog title="Изменения не сохранены" onClose={() => (pendingNav = null)}>
    <p>Если уйти сейчас, правки этой записи пропадут.</p>
    {#snippet actions()}
      <button
        class="btn btn-plain btn-danger"
        onclick={() => {
          const go = pendingNav;
          pendingNav = null;
          editDirty = false;
          go?.();
        }}>Не сохранять</button
      >
      <button class="btn btn-primary" data-autofocus onclick={() => (pendingNav = null)}>Продолжить правку</button>
    {/snippet}
  </Dialog>
{/if}

<style>
  .app {
    --side-w: clamp(240px, 28vw, 320px);
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: var(--toolbar-h) auto minmax(0, 1fr);
    height: 100vh;
    min-width: 0;
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    padding: 0 var(--space-2) 0 var(--space-4);
    background: var(--surface-side);
    border-bottom: 1px solid var(--line-divider);
    min-width: 0;
  }
  .sync {
    min-width: 0;
  }
  .sync-text {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    white-space: nowrap;
    min-width: 0;
  }
  .sync-text > span {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sync-more {
    display: none;
  }
  @media (min-width: 960px) {
    .sync-more {
      display: inline;
    }
  }
  .tb {
    padding: 0 var(--space-2);
    font-weight: var(--weight-regular);
  }
  .tb :global(.ico) {
    color: var(--text-secondary);
  }
  .tb[aria-pressed="true"] {
    background: var(--surface-hover);
  }
  .syncbar {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: var(--space-2) var(--space-4);
    background: var(--danger-soft);
    border-bottom: 1px solid var(--line-divider);
  }
  .syncbar > :global(.ico) {
    color: var(--danger);
  }
  .syncbar p {
    flex: 1;
    min-width: 0;
  }
  .syncbar .btn {
    flex: none;
  }
  .syncbar .btn:not(.btn-plain) {
    background: var(--surface-content);
  }
  .main {
    grid-row: 3;
    display: grid;
    grid-template-columns: var(--side-w) minmax(0, 1fr);
    min-height: 0;
  }
  .side {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
    background: var(--surface-side);
    border-right: 1px solid var(--line-divider);
  }
  .side-head {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-2);
    padding: var(--space-3) var(--space-3) var(--space-2);
  }
  .side-tools {
    display: flex;
    align-items: center;
    gap: var(--space-1);
    min-width: 0;
  }
  .side-tools .search {
    flex: 1;
    min-width: 0;
  }
  .side-tools .new {
    width: var(--field-h);
    height: var(--field-h);
  }
  .tabs {
    display: flex;
  }
  .tabs button {
    flex: 1;
    padding: 0 var(--space-2);
  }
  .results-host {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }
  .results {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 var(--space-2) var(--space-2);
  }
  .results:focus-visible {
    outline-offset: -2px;
    border-radius: var(--radius-control);
  }
  .entry-row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-areas: "t m" "s m";
    align-content: center;
    min-height: 44px;
    padding: var(--space-1) var(--space-3);
    border-radius: var(--radius-control);
    cursor: default;
  }
  .entry-row + .entry-row {
    margin-top: 1px;
  }
  .entry-row:hover {
    background: var(--surface-hover);
  }
  .row-title {
    grid-area: t;
    font-weight: var(--weight-strong);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row-sub {
    grid-area: s;
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .row-marks {
    grid-area: m;
    display: flex;
    align-items: center;
    gap: var(--space-1);
    padding-left: var(--space-2);
    color: var(--text-secondary);
  }
  .mark2fa {
    font-size: 11px;
    line-height: 14px;
    font-weight: var(--weight-medium);
  }
  .entry-row[aria-selected="true"] {
    background: var(--accent-fill);
    color: var(--on-accent);
  }
  .entry-row[aria-selected="true"] .row-sub,
  .entry-row[aria-selected="true"] .row-marks {
    color: var(--on-accent-secondary);
  }
  .entry-row[aria-selected="true"] :global(mark) {
    background: transparent;
    color: inherit;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .list-count {
    padding: var(--space-1) var(--space-3) var(--space-2);
  }
  .noresults {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-3);
  }
  .nr-title {
    font-weight: var(--weight-strong);
    overflow-wrap: anywhere;
  }
  .layout-note {
    margin: 0 var(--space-3) var(--space-2);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-control);
    background: var(--accent-soft);
  }
  .list-empty {
    padding: var(--space-3);
  }
  .side-foot {
    border-top: 1px solid var(--line-divider);
    padding: var(--space-3);
  }
  .backup {
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr);
    gap: var(--space-2);
    align-items: start;
  }
  .backup > :global(.ico) {
    margin-top: 2px;
    color: var(--text-secondary);
  }
  .backup > :global(.is-success) {
    color: var(--success);
  }
  .backup-title {
    font-weight: var(--weight-strong);
  }
  .backup-acts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }
  @media (max-height: 560px) {
    .backup-more {
      display: none;
    }
  }
  .backup .mono {
    overflow-wrap: anywhere;
  }
  .detail-wrap {
    position: relative;
    min-width: 0;
    min-height: 0;
    display: flex;
    flex-direction: column;
    background: var(--surface-content);
  }
  .detail {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }
  .panel {
    padding: var(--space-6) var(--space-8) 96px;
    max-width: 760px;
  }
  .live {
    position: absolute;
    left: 0;
    right: 0;
    bottom: var(--space-4);
    display: flex;
    justify-content: center;
    pointer-events: none;
    z-index: 30;
  }
  .live > :global(*) {
    pointer-events: auto;
  }
  .empty-base,
  .detail-blank {
    padding: var(--space-12) var(--space-8);
    max-width: 560px;
    display: grid;
    gap: var(--space-3);
    justify-items: start;
  }
  .empty-title {
    margin: 0;
  }
  @media (max-width: 860px) {
    .panel {
      padding: var(--space-5) var(--space-5) 96px;
    }
  }
  @media (max-width: 600px) {
    .app {
      height: auto;
      min-height: 100vh;
      grid-template-rows: auto auto auto;
    }
    .toolbar {
      flex-wrap: wrap;
      padding: var(--space-1) var(--space-2);
      min-height: var(--toolbar-h);
    }
    .main {
      display: block;
    }
    .side {
      border-right: 0;
      border-bottom: 1px solid var(--line-divider);
    }
    .results {
      max-height: 50vh;
    }
    .syncbar {
      flex-wrap: wrap;
    }
    .live {
      position: fixed;
    }
  }
</style>
