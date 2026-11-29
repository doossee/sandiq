<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, on, errorText, type AppInfo, type EntrySummary, type Status } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import EntryView from "./EntryView.svelte";
  import EntryEdit from "./EntryEdit.svelte";
  import Settings from "./Settings.svelte";
  import Generator from "./Generator.svelte";

  let { info, onChanged }: { info: AppInfo; onChanged: () => void } = $props();

  let query = $state("");
  let trash = $state(false);
  let list = $state<EntrySummary[]>([]);
  let selected = $state<string | null>(null);
  let view = $state<"entry" | "edit" | "new" | "settings" | "generator">("entry");
  let status = $state<Status | null>(null);
  let syncing = $state(false);
  let backupHidden = $state(false);
  let searchInput = $state<HTMLInputElement>();

  $effect(() => {
    status = info.status;
  });

  async function load() {
    try {
      list = await api.entries(query || null, trash);
      if (selected && !list.some((e) => e.id === selected) && view === "entry") selected = null;
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  $effect(() => {
    void query;
    void trash;
    load();
  });

  onMount(() => {
    const subs = [
      on("vault://changed", () => load()),
      on("vault://status", (s: Status) => (status = s)),
    ];
    const keys = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key === "f") {
        e.preventDefault();
        searchInput?.focus();
      } else if (mod && e.key === "n") {
        e.preventDefault();
        newEntry();
      } else if (mod && e.key === "l") {
        e.preventDefault();
        api.lock();
      }
    };
    window.addEventListener("keydown", keys);
    return () => {
      subs.forEach((s) => s.then((u) => u()));
      window.removeEventListener("keydown", keys);
    };
  });

  function newEntry() {
    selected = null;
    view = "new";
  }

  async function syncNow() {
    syncing = true;
    try {
      await api.syncNow();
    } catch (e) {
      toast(errorText(e), "error", 8000);
    } finally {
      syncing = false;
      status = await api.status();
    }
  }

  async function backupNow() {
    const dir = await open({ directory: true, title: "Куда сохранить копию (флешка)" });
    if (typeof dir !== "string") return;
    try {
      const path = await api.backup(dir);
      toast(`Копия сохранена и проверена: ${path}`);
      backupHidden = true;
    } catch (e) {
      toast(errorText(e), "error", 8000);
    }
  }

  function onListKey(e: KeyboardEvent) {
    if (!list.length) return;
    const i = list.findIndex((x) => x.id === selected);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      selected = list[Math.min(i + 1, list.length - 1)].id;
      view = "entry";
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      selected = list[Math.max(i - 1, 0)].id;
      view = "entry";
    } else if (e.key === "Enter" && selected) {
      api.copyField(selected, "password").then((s) => toast(`Пароль скопирован, очистится через ${s} с`));
    }
  }
</script>

<div class="layout">
  <header class="topbar">
    <strong class="brand">Sandiq</strong>
    <span class="status" class:err={!!status?.error} title={status?.error ?? ""}>{status?.text}</span>
    <span class="grow"></span>
    <button class="icon" onclick={syncNow} disabled={syncing}>{syncing ? "Синхронизация…" : "Синхронизировать"}</button>
    <button class="icon" onclick={() => (view = "generator")}>Генератор</button>
    <button class="icon" onclick={() => (view = "settings")}>Настройки</button>
    <button class="icon" onclick={() => api.lock()} title="⌘L">Заблокировать</button>
  </header>

  {#if info.backup_due && !backupHidden}
    <div class="banner">
      Раз в неделю: сохраните копию базы на флешку.
      <button class="link" onclick={backupNow}>Сохранить копию…</button>
      <button class="link" onclick={() => (backupHidden = true)}>Позже</button>
    </div>
  {/if}

  <aside class="sidebar">
    <div class="search">
      <input placeholder="Поиск (⌘F)" bind:value={query} bind:this={searchInput} onkeydown={onListKey} />
    </div>
    <div class="row filters">
      <button class:primary={!trash} class="icon" onclick={() => (trash = false)}>Все</button>
      <button class:primary={trash} class="icon" onclick={() => (trash = true)}>Корзина</button>
      <span class="grow"></span>
      <button class="icon" onclick={newEntry} title="⌘N">+ Запись</button>
    </div>
    <ul class="list" role="listbox" aria-label="Записи">
      {#each list as e (e.id)}
        <li>
          <button
            class="item"
            class:active={selected === e.id}
            role="option"
            aria-selected={selected === e.id}
            onclick={() => {
              selected = e.id;
              view = "entry";
            }}
          >
            <span class="title">{e.title || "(без названия)"}</span>
            <span class="sub muted">{e.username}{e.username && e.urls[0] ? " · " : ""}{e.urls[0] ?? ""}</span>
            {#if e.has_otp}<span class="badge">2FA</span>{/if}
          </button>
        </li>
      {:else}
        <li class="empty muted">{query ? "Ничего не найдено" : trash ? "Корзина пуста" : "Пока нет записей"}</li>
      {/each}
    </ul>
  </aside>

  <main class="content">
    {#if view === "settings"}
      <Settings {info} onChanged={onChanged} onClose={() => (view = "entry")} />
    {:else if view === "generator"}
      <Generator />
    {:else if view === "new"}
      <EntryEdit
        id={null}
        onSaved={(id) => {
          selected = id;
          view = "entry";
          load();
        }}
        onCancel={() => (view = "entry")}
      />
    {:else if view === "edit" && selected}
      <EntryEdit
        id={selected}
        onSaved={() => {
          view = "entry";
          load();
        }}
        onCancel={() => (view = "entry")}
      />
    {:else if selected}
      <EntryView id={selected} onEdit={() => (view = "edit")} onChanged={load} />
    {:else}
      <div class="placeholder muted">
        <p>Выберите запись слева или нажмите «+ Запись».</p>
        <p>Быстрый поиск из любого приложения: <span class="mono">⌥Space</span></p>
      </div>
    {/if}
  </main>
</div>

<style>
  .layout {
    display: grid;
    grid-template-columns: minmax(240px, 320px) 1fr;
    grid-template-rows: auto auto 1fr;
    grid-template-areas: "top top" "banner banner" "side main";
    height: 100%;
  }
  .topbar {
    grid-area: top;
    display: flex;
    gap: 8px;
    align-items: center;
    padding: 8px 12px;
    border-bottom: 1px solid var(--border);
    background: var(--panel);
  }
  .brand {
    font-size: 15px;
  }
  .status {
    color: var(--muted);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    max-width: 40ch;
  }
  .status.err {
    color: var(--danger);
  }
  .banner {
    grid-area: banner;
    background: var(--warn-soft);
    padding: 6px 12px;
    font-size: 13px;
  }
  .sidebar {
    grid-area: side;
    border-right: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--panel);
  }
  .search {
    padding: 10px 10px 6px;
  }
  .filters {
    padding: 0 10px 8px;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0 6px 10px;
    overflow: auto;
    flex: 1;
  }
  .item {
    width: 100%;
    text-align: left;
    border: none;
    background: none;
    padding: 7px 10px;
    border-radius: 6px;
    display: grid;
    grid-template-columns: 1fr auto;
    grid-template-areas: "t b" "s b";
    white-space: normal;
  }
  .item:hover {
    background: var(--panel-2);
  }
  .item.active {
    background: var(--accent-soft);
  }
  .title {
    grid-area: t;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .sub {
    grid-area: s;
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .badge {
    grid-area: b;
    align-self: center;
    font-size: 10px;
    padding: 1px 5px;
    border: 1px solid var(--border);
    border-radius: 4px;
    color: var(--muted);
  }
  .empty {
    padding: 16px 10px;
  }
  .content {
    grid-area: main;
    overflow: auto;
    padding: 20px 24px;
    min-width: 0;
  }
  .placeholder {
    margin-top: 80px;
    text-align: center;
  }
</style>
