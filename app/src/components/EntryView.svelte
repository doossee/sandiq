<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api, errorText, on, type EntryData, type EntrySummary, type EnvServers, type HistoryItem, type PasswordProblem, type PushResult } from "../lib/api";
  import { breakable, dateLong, dateTime, parseUtc, plural, problemText, purgeText, sizeText, splitUrl, esc } from "../lib/format";
  import { keys } from "../lib/platform";
  import Icon from "./Icon.svelte";
  import Avatar from "./Avatar.svelte";
  import Dialog from "./Dialog.svelte";

  let {
    entry,
    trashDays,
    problem = null,
    sameAs = [],
    onOpen,
    copied,
    onCopy,
    onMoveToBin,
    onRestored,
    onToast,
    onChanged,
  }: {
    entry: EntrySummary;
    trashDays: number;
    /** the password is worth changing, and why */
    problem?: PasswordProblem | null;
    /** the other accounts with the same password */
    sameAs?: EntrySummary[];
    onOpen?: (id: string) => void;
    copied: string | null;
    onCopy: (field: string, text?: string) => void;
    onMoveToBin: () => void;
    onRestored: (id: string) => void;
    onToast: (text: string, icon: string, undo?: () => Promise<void>, alert?: boolean) => void;
    onChanged: (nextId?: string | null) => Promise<void>;
  } = $props();

  let data = $state<EntryData | null>(null);
  let error = $state("");
  let reveal = $state<Record<string, boolean>>({});
  // shown secrets, fetched only when «Показать» is pressed and dropped on hide
  let secrets = $state<Record<string, string>>({});
  let hideTimer: ReturnType<typeof setTimeout> | undefined;
  let otp = $state<{ code: string; remaining: number; period: number } | null>(null);
  let history = $state<HistoryItem[]>([]);
  let showHistory = $state(false);
  let version = $state<{ index: number; data: EntryData } | null>(null);
  let confirmPurge = $state(false);
  // an environment under «Проекты»: the servers its variables go to
  let servers = $state<EnvServers | null>(null);
  let pushing = $state(false);
  let loadedFor = "";

  const SERVERS_FIELD = "Серверы";

  async function load(id: string) {
    error = "";
    try {
      const r = await api.entry(id);
      data = r.data;
      history = await api.history(id);
      await loadServers(id);
      await refreshOtp();
    } catch (e) {
      error = errorText(e);
    }
  }

  $effect(() => {
    const key = entry.id + "|" + entry.modified + "|" + entry.in_trash;
    if (key === loadedFor) return;
    const sameEntry = loadedFor.startsWith(entry.id + "|");
    loadedFor = key;
    if (!sameEntry) {
      hideAll();
      showHistory = false;
      version = null;
      confirmPurge = false;
    }
    load(entry.id);
  });

  async function loadServers(id: string) {
    servers = entry.group[0] === "Проекты" && !entry.in_trash ? await api.envServers(id).catch(() => null) : null;
  }

  // a server list that reads is shown as its own section, not as a text field
  let shownFields = $derived(
    data ? data.fields.filter((f) => !(f.name === SERVERS_FIELD && servers?.servers.length && !servers.problem)) : [],
  );

  async function pushNow() {
    pushing = true;
    try {
      await api.envPush(entry.id); // the result comes as a toast, for this and every other push
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    } finally {
      pushing = false;
      await loadServers(entry.id);
    }
  }

  // the code is asked from the vault only while it is shown; copying works without it
  async function refreshOtp() {
    otp = entry.has_otp && reveal.totp ? await api.totp(entry.id).catch(() => null) : null;
  }

  function toggleOtp() {
    reveal.totp = !reveal.totp;
    refreshOtp();
  }

  const timer = setInterval(() => {
    if (!otp) return;
    otp.remaining -= 1;
    if (otp.remaining <= 0) refreshOtp();
  }, 1000);
  onDestroy(() => clearInterval(timer));

  const DOTS = "••••••••••••";

  function hideAll() {
    clearTimeout(hideTimer);
    reveal = {};
    secrets = {};
  }

  /** key: "password", "f:<name>" or "h<index>"; asks the app for the secret only now. */
  async function toggleReveal(key: string) {
    if (reveal[key]) {
      reveal[key] = false;
      delete secrets[key];
      return;
    }
    try {
      if (key === "password") secrets[key] = await api.revealField(entry.id, "password");
      else if (key.startsWith("f:")) secrets[key] = await api.revealField(entry.id, "field:" + key.slice(2));
      else secrets[key] = await api.revealHistoryPassword(entry.id, Number(key.slice(1)));
      reveal[key] = true;
      // shown secrets do not stay on screen: hide after a minute
      clearTimeout(hideTimer);
      hideTimer = setTimeout(hideAll, 60_000);
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  onMount(() => {
    // leaving the window hides what was shown
    const onHide = () => hideAll();
    const onVisibility = () => document.hidden && hideAll();
    window.addEventListener("blur", onHide);
    document.addEventListener("visibilitychange", onVisibility);
    // a save sends the environment in the background; its marks change when that ends
    const pushed = on("servers://pushed", (p: PushResult) => {
      if (servers && p.id === entry.id) loadServers(entry.id);
    });
    return () => {
      pushed.then((u) => u());
      window.removeEventListener("blur", onHide);
      document.removeEventListener("visibilitychange", onVisibility);
      clearTimeout(hideTimer);
    };
  });

  /** A file name from the vault, reduced to a plain name for the Save dialog. */
  function plainName(name: string): string {
    const base = name.split(/[\\/]/).pop() ?? "";
    const clean = base.replace(/[\u0000-\u001f\u007f]/g, "").replace(/^\.+/, "").trim();
    return clean || "attachment";
  }

  async function restore() {
    try {
      await api.restoreEntry(entry.id);
      onToast(`«${entry.title}» восстановлена — она снова во «Все»`, "restore");
      onRestored(entry.id);
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  function askPurge() {
    confirmPurge = true;
  }

  async function purge() {
    try {
      await api.deleteEntry(entry.id);
      confirmPurge = false;
      onToast(`«${entry.title}» удалена насовсем`, "trash");
      await onChanged(null);
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  async function restoreVersion(index: number, when: Date | null) {
    try {
      await api.restoreVersion(entry.id, index);
      version = null;
      showHistory = false;
      hideAll();
      onToast(`Версия${when ? " от " + dateLong(when) : ""} снова текущая`, "restore", async () => {
        await api.restoreVersion(entry.id, 0);
        await onChanged();
      });
      await onChanged();
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  async function attach() {
    const f = await open({ multiple: false });
    if (typeof f !== "string") return;
    try {
      await api.addAttachment(entry.id, f);
      await onChanged();
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  async function exportAttachment(name: string) {
    // never let a name from the vault pick the folder (e.g. a login-items folder)
    const path = await save({ defaultPath: plainName(name) });
    if (!path) return;
    try {
      await api.saveAttachment(entry.id, name, path);
      onToast(`Сохранено: ${path}`, "checkCircle");
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  async function removeAttachment(name: string) {
    try {
      await api.removeAttachment(entry.id, name);
      onToast(`Файл «${name}» убран из записи`, "clip", async () => {
        await api.restoreVersion(entry.id, 0);
        await onChanged();
      });
      await onChanged();
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  /** The usual reason to open the history: a site wants the previous password. */
  async function copyOld(i: number) {
    try {
      const pw = secrets["h" + i] ?? (await api.revealHistoryPassword(entry.id, i));
      onCopy("password", pw);
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  /** What else «Сделать текущей» would change, besides login and password. */
  function versionDiffs(v: EntryData): string[] {
    if (!data) return [];
    const out: string[] = [];
    const same = (a: string[] = [], b: string[] = []) => a.join("\n") === b.join("\n");
    if (v.title !== data.title) out.push("название");
    if (!same(v.urls, data.urls)) out.push("сайты");
    if ((v.notes ?? "") !== (data.notes ?? "")) out.push("заметка");
    if (!same(v.tags, data.tags)) out.push("метки");
    const fieldKey = (fs: EntryData["fields"]) => fs.map((f) => f.name + (f.protected ? "" : "=" + f.value));
    if (!same(fieldKey(v.fields ?? []), fieldKey(data.fields ?? []))) out.push("свои поля");
    return out;
  }

  async function toggleVersion(i: number) {
    if (version?.index === i) {
      version = null;
      return;
    }
    version = { index: i, data: await api.historyVersion(entry.id, i) };
  }

  const modified = $derived(parseUtc(entry.modified));
</script>
{#snippet copyBtn(field: string, label: string, text?: string)}
  <button
    class="btn btn-icon c-btn"
    class:done={copied === field}
    onclick={() => onCopy(field, text)}
    aria-label={label}
    data-tip={copied === field ? "Скопировано" : label}
    data-tip-pos="side"
  >
    <Icon name={copied === field ? "check" : "copy"} />
  </button>
{/snippet}

{#if error}
  <div class="entry"><p class="error" role="alert"><Icon name="alert" />{error}</p></div>
{:else if data}
  <article class="entry">
    {#if entry.in_trash}
      <div class="bin">
        <Icon name="trash" />
        <p class="grow">Запись в удалённых — {purgeText(entry.trashed_at, trashDays)}.</p>
        <button class="btn btn-primary btn-pill" onclick={restore}><Icon name="restore" />Восстановить</button>
        <button class="btn btn-plain btn-danger btn-pill" onclick={askPurge}>Удалить насовсем…</button>
      </div>
    {/if}

    <header class="head">
      <Avatar title={data.title} urls={data.urls} size={64} />
      <div class="head-text">
        <h1 class="title selectable">{data.title || "(без названия)"}</h1>
        <p class="caption secondary">
          {#if entry.group.length}<span class="nowrap"><Icon name="folder" cls="inline" />{entry.group.join(" / ")}</span>&nbsp;·&nbsp;{/if}Изменена {modified ? dateTime(modified) : "—"}
        </p>
        {#if data.tags.length}
          <p class="tags">{#each data.tags as t, i (i)}<span class="chip">{t}</span>{/each}</p>
        {/if}
      </div>
    </header>

    <div class="group" role="group" aria-label="Для входа">
      <div class="g-row tall">
        <span class="g-label">Логин</span>
        <span class="g-value selectable">{#if data.username}{@html breakable(data.username)}{:else}<span class="secondary">нет</span>{/if}</span>
        {#if data.username}<span class="g-acts">{@render copyBtn("username", "Копировать логин")}</span>{/if}
      </div>
      <div class="g-row tall">
        <span class="g-label">Пароль</span>
        <span class="g-value">
          {#if !entry.has_password}
            <span class="secondary">нет</span>
          {:else if reveal.password}
            <span class="secret mono selectable">{@html breakable(secrets.password ?? "")}</span>
          {:else}
            <span class="secret masked" role="img" aria-label="скрыт">{DOTS}</span>
          {/if}
        </span>
        {#if entry.has_password}
          <span class="g-acts">
            <button
              class="btn btn-icon"
              aria-pressed={!!reveal.password}
              aria-label={reveal.password ? "Скрыть пароль" : "Показать пароль"}
              data-tip={reveal.password ? "Скрыть" : "Показать"}
              data-tip-pos="side"
              onclick={() => toggleReveal("password")}
            >
              <Icon name={reveal.password ? "eyeOff" : "eye"} />
            </button>
            {@render copyBtn("password", "Копировать пароль")}
          </span>
        {/if}
      </div>
      {#if entry.has_otp}
        <div class="g-row tall">
          <span class="g-label">Код 2FA</span>
          <span class="g-value otp">
            {#if otp && reveal.totp}
            <span class="otp-code mono num selectable">{otp.code.slice(0, 3)} {otp.code.slice(3)}</span>
            <svg class="ring" class:low={otp.remaining <= 5} width="18" height="18" viewBox="0 0 20 20" aria-hidden="true">
              <circle cx="10" cy="10" r="9" class="ring-track" />
              <circle
                cx="10"
                cy="10"
                r="3.25"
                class="ring-left"
                stroke-width="6.5"
                stroke-dasharray="20.42"
                stroke-dashoffset={(20.42 * (1 - otp.remaining / otp.period)).toFixed(2)}
                transform="rotate(-90 10 10) scale(1 -1) translate(0 -20)"
              />
            </svg>
            <span class="caption num nowrap" class:is-warning={otp.remaining <= 5} class:secondary={otp.remaining > 5}>{otp.remaining}&nbsp;с</span>
            {:else}
              <span class="secret masked" role="img" aria-label="скрыт">••• •••</span>
            {/if}
          </span>
          <span class="g-acts">
            <button
              class="btn btn-icon"
              aria-pressed={!!reveal.totp}
              aria-label={reveal.totp ? "Скрыть код 2FA" : "Показать код 2FA"}
              data-tip={reveal.totp ? "Скрыть" : "Показать"}
              data-tip-pos="side"
              onclick={toggleOtp}
            >
              <Icon name={reveal.totp ? "eyeOff" : "eye"} />
            </button>
            {@render copyBtn("totp", "Копировать код 2FA")}
          </span>
        </div>
      {/if}
    </div>
    {#if problem && !entry.in_trash}
      <div class="weak caption">
        <Icon name="shield" />
        <div>
          {#if problem.weak}<p>{problemText(problem.weak)}</p>{/if}
          {#if sameAs.length}
            <p>
              Такой же пароль: {#each sameAs.slice(0, 5) as e, i (e.id)}{i ? ", " : ""}<button class="link" onclick={() => onOpen?.(e.id)}>{e.title || "(без названия)"}</button>{/each}{sameAs.length > 5 ? ` и ещё ${sameAs.length - 5}` : ""}. Если он утечёт с одного сайта, откроет и остальные.
            </p>
          {/if}
          <p class="secondary">Смените пароль на сайте, потом сохраните новый здесь: «Изменить» → генератор.</p>
        </div>
      </div>
    {/if}
    {#if !entry.in_trash && entry.has_password}
      <p class="keys caption secondary" aria-hidden="true">
        <span><span class="kbd">↵</span> пароль</span>
        {#if data.username}<span><span class="kbd">{keys("⌘↵")}</span> логин</span>{/if}
        {#if entry.has_otp}<span><span class="kbd">{keys("⌘T")}</span> код 2FA</span>{/if}
      </p>
    {/if}

    {#if data.urls.length}
      <h2 class="g-head">{data.urls.length > 1 ? "Сайты" : "Сайт"}</h2>
      <div class="group">
        {#each data.urls as u, i (i)}
          {@const p = splitUrl(u)}
          <div class="g-row">
            <Icon name="globe" cls="row-ico" />
            <span class="g-value selectable"><span class="url-host">{@html breakable(p.host)}</span>{#if p.rest}<span class="secondary">{@html breakable(p.rest)}</span>{/if}</span>
            <span class="g-acts">{@render copyBtn("url:" + i, "Копировать адрес " + p.host, u)}</span>
          </div>
        {/each}
      </div>
    {/if}

    {#if servers && (servers.servers.length || servers.problem)}
      <h2 class="g-head">Серверы</h2>
      <div class="group">
        {#each servers.servers as s (s.label + s.dir)}
          {@const when = parseUtc(s.at ?? "")}
          <div class="g-row tall">
            <Icon name="server" cls="row-ico" />
            <span class="g-value srv">
              <span class="mono selectable">{@html breakable(s.label + ":" + s.dir)}</span>
              <span class="caption" class:is-danger={!!s.error} class:secondary={!s.error}>
                {#if s.error}Не отправлено{when ? " " + dateTime(when) : ""}: {s.error}{:else if when}Отправлено {dateTime(when)}{:else}С этого компьютера ещё не отправлялось{/if}{#if s.compose}&nbsp;· docker compose{/if}
              </span>
            </span>
          </div>
        {/each}
        {#if servers.problem}
          <div class="g-row"><Icon name="alert" cls="is-danger" /><span class="g-value is-danger">Поле «{SERVERS_FIELD}» не читается: {servers.problem}</span></div>
        {/if}
        {#if servers.servers.length && !entry.in_trash}
          <button class="g-row add" onclick={pushNow} disabled={pushing}>
            {#if pushing}<Icon name="spinner" cls="spin" />Отправляю…{:else}<Icon name="arrowUp" />Отправить сейчас{/if}
          </button>
        {/if}
      </div>
      {#if servers.problem}
        <p class="g-foot">Пока поле не исправлено, изменения на серверы не уходят. В поле — по строке на сервер: <span class="mono">хост:/папка</span>.</p>
      {:else}
        <p class="g-foot">Переменные уходят на эти серверы сами, когда вы сохраняете запись. Добавить сервер: <span class="mono">sandiq server add {servers.env} хост</span></p>
      {/if}
    {/if}

    {#if shownFields.length}
      <h2 class="g-head">Другие поля</h2>
      <div class="group">
        {#each shownFields as f (f.name)}
          <div class="g-row">
            <span class="g-label">{f.name}</span>
            <span class="g-value">
              {#if f.protected && !reveal["f:" + f.name]}
                <span class="secret masked" role="img" aria-label="скрыто">{DOTS}</span>
              {:else}
                <span class="selectable lines" class:mono={f.protected}>{@html breakable(f.protected ? (secrets["f:" + f.name] ?? "") : f.value)}</span>
              {/if}
            </span>
            <span class="g-acts">
              {#if f.protected}
                <button
                  class="btn btn-icon"
                  aria-pressed={!!reveal["f:" + f.name]}
                  aria-label={(reveal["f:" + f.name] ? "Скрыть " : "Показать ") + f.name}
                  data-tip={reveal["f:" + f.name] ? "Скрыть" : "Показать"}
                  data-tip-pos="side"
                  onclick={() => toggleReveal("f:" + f.name)}
                >
                  <Icon name={reveal["f:" + f.name] ? "eyeOff" : "eye"} />
                </button>
              {/if}
              {@render copyBtn("field:" + f.name, "Копировать «" + f.name + "»")}
            </span>
          </div>
        {/each}
      </div>
    {/if}

    {#if data.notes}
      <h2 class="g-head">Заметка</h2>
      <div class="group"><p class="g-row notes selectable">{data.notes}</p></div>
    {/if}

    <h2 class="g-head">Вложения</h2>
    <div class="group">
      {#each entry.attachments as a (a.name)}
        <div class="g-row">
          <Icon name="clip" cls="row-ico" />
          <span class="g-value">{@html breakable(a.name)} <span class="caption secondary num nowrap">{sizeText(a.size)}</span></span>
          <span class="g-acts">
            <button class="btn btn-plain" onclick={() => exportAttachment(a.name)} aria-label={"Сохранить файл " + a.name + "…"}>Сохранить…</button>
            {#if !entry.in_trash}<button class="btn btn-plain btn-danger" onclick={() => removeAttachment(a.name)} aria-label={"Убрать файл " + a.name}>Убрать</button>{/if}
          </span>
        </div>
      {:else}
        <div class="g-row"><span class="g-value secondary">Файлов нет</span></div>
      {/each}
      {#if !entry.in_trash}
        <button class="g-row add" onclick={attach}><Icon name="plus" />Приложить файл…</button>
      {/if}
    </div>

    <div class="group spaced">
      {#if history.length}
        <button class="g-row" onclick={() => ((showHistory = true), (version = null))}>
          <Icon name="restore" cls="row-ico" />
          <span class="g-value">История изменений</span>
          <span class="secondary">{history.length} {plural(history.length, "версия", "версии", "версий")}</span>
          <Icon name="chevronRight" cls="chev" />
        </button>
      {:else}
        <div class="g-row"><Icon name="restore" cls="row-ico" /><span class="g-value secondary">Прежних версий нет</span></div>
      {/if}
    </div>

    {#if !entry.in_trash}
      <p class="danger-row">
        <button class="btn btn-plain btn-danger" onclick={onMoveToBin}><Icon name="trash" />Удалить запись <span class="kbd">{keys("⌘⌫")}</span></button>
      </p>
    {/if}
  </article>

  {#if showHistory}
    <Dialog title="История изменений" kind="sheet" width={520} onClose={() => ((showHistory = false), (version = null))}>
      <p class="caption secondary hist-intro">Прежние версии записи «{data.title}». «Сделать текущей» возвращает всю запись — логин, пароль, сайты, заметку и поля; нынешняя версия не пропадёт — она уйдёт в историю.</p>
      <div class="group">
        {#each history as h (h.index)}
          {@const when = parseUtc(h.modified)}
          <div class="hv">
            <div class="g-row">
              <span class="g-value">
                <span class="num">{when ? dateTime(when) : "—"}</span>
                <span class="caption secondary"> · {h.password_differs ? "другой пароль" : "тот же пароль"}</span>
              </span>
              <span class="g-acts">
                <button class="btn btn-plain" aria-expanded={version?.index === h.index} onclick={() => toggleVersion(h.index)}>
                  {version?.index === h.index ? "Свернуть" : "Показать"}
                </button>
                {#if !entry.in_trash}<button class="btn" onclick={() => restoreVersion(h.index, when)}>Сделать текущей</button>{/if}
              </span>
            </div>
            {#if version?.index === h.index}
              <dl class="hv-body">
                <dt class="secondary">Логин</dt>
                <dd>{@html breakable(version.data.username) || esc("—")}</dd>
                <dt class="secondary">Пароль</dt>
                <dd class="hv-pass">
                  {#if reveal["h" + h.index]}
                    <span class="secret mono selectable">{@html breakable(secrets["h" + h.index] ?? "")}</span>
                  {:else}
                    <span class="secret masked" role="img" aria-label="скрыт">{DOTS}</span>
                  {/if}
                  <button
                    class="btn btn-icon"
                    aria-pressed={!!reveal["h" + h.index]}
                    aria-label={reveal["h" + h.index] ? "Скрыть пароль этой версии" : "Показать пароль этой версии"}
                    onclick={() => toggleReveal("h" + h.index)}
                  >
                    <Icon name={reveal["h" + h.index] ? "eyeOff" : "eye"} />
                  </button>
                  <button class="btn btn-icon" aria-label="Копировать пароль этой версии" data-tip="Копировать" onclick={() => copyOld(h.index)}>
                    <Icon name="copy" />
                  </button>
                </dd>
                {#if versionDiffs(version.data).length}
                  <dt class="secondary">Ещё отличается</dt>
                  <dd>{versionDiffs(version.data).join(", ")}</dd>
                {/if}
              </dl>
            {/if}
          </div>
        {/each}
      </div>
      {#snippet actions()}
        <button class="btn btn-primary" onclick={() => ((showHistory = false), (version = null))}>Готово</button>
      {/snippet}
    </Dialog>
  {/if}

  {#if confirmPurge}
    <Dialog title="Удалить «{entry.title}» насовсем?" onClose={() => (confirmPurge = false)}>
      <p>Запись и её история исчезнут из базы на всех устройствах. Отменить это нельзя.</p>
      {#snippet actions()}
        <button class="btn" data-autofocus onclick={() => (confirmPurge = false)}>Оставить</button>
        <button class="btn btn-danger" onclick={purge}>Удалить</button>
      {/snippet}
    </Dialog>
  {/if}
{/if}

<style>
  .entry {
    max-width: 680px;
    margin: 0 auto;
    padding: var(--s-2) var(--s-8) 96px;
  }
  .bin {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--s-2) var(--s-3);
    margin-bottom: var(--s-5);
    padding: var(--s-2) var(--s-2) var(--s-2) var(--s-4);
    border-radius: var(--r-l);
    background: var(--card);
  }
  .weak {
    display: flex;
    gap: var(--s-3);
    margin: var(--s-2) 0 var(--s-4);
    padding: var(--s-3) var(--s-4);
    border-radius: var(--r-l);
    background: var(--warning-soft);
  }
  .weak .link {
    min-height: 0;
  }
  .weak > :global(.ico) {
    flex: none;
    color: var(--warning);
  }
  .bin > :global(.ico) {
    color: var(--label-2);
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--s-4);
    margin: var(--s-2) 0 var(--s-5);
  }
  .head-text {
    min-width: 0;
    display: grid;
    gap: 2px;
  }
  .title {
    overflow-wrap: anywhere;
  }
  .head :global(.inline) {
    display: inline-block;
    width: 12px;
    height: 12px;
    margin-right: 4px;
    vertical-align: -1px;
  }
  .tags {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-1);
    margin-top: var(--s-1);
  }
  .g-value {
    font-size: var(--t-callout);
    line-height: var(--lh-callout);
  }
  .secret {
    letter-spacing: 0.02em;
  }
  .masked {
    letter-spacing: 0.12em;
    font-size: 15px;
  }
  .otp {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
  .otp-code {
    font-size: 19px;
    line-height: 24px;
    font-weight: var(--w-semibold);
    letter-spacing: 0.04em;
  }
  .ring-track {
    fill: none;
    stroke: var(--fill-3);
    stroke-width: 2;
  }
  .ring-left {
    fill: none;
    stroke: var(--accent-text);
    transition: stroke-dashoffset 1s linear;
  }
  .ring.low .ring-left {
    stroke: var(--warning);
  }
  @media (prefers-reduced-motion: reduce) {
    .ring-left {
      transition: none;
    }
  }
  :global(.c-btn.done) {
    color: var(--success) !important;
  }
  .keys {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-1) var(--s-4);
    margin: var(--s-2) var(--s-4) 0;
  }
  .keys .kbd {
    margin-right: 2px;
  }
  .g-row :global(.row-ico) {
    color: var(--label-2);
  }
  .url-host {
    font-weight: var(--w-medium);
  }
  .notes {
    display: block;
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    padding-top: var(--s-3);
    padding-bottom: var(--s-3);
  }
  .add {
    color: var(--accent-text);
    font-weight: var(--w-medium);
    gap: var(--s-2);
  }
  .spaced {
    margin-top: var(--s-6);
  }
  .srv {
    display: grid;
    gap: 1px;
    padding: 2px 0;
  }
  .srv .mono {
    font-size: 13px;
  }
  .lines {
    white-space: pre-line;
  }
  .add:disabled {
    opacity: 0.6;
  }
  .group :global(.chev) {
    color: var(--label-2);
    width: 14px;
    height: 14px;
  }
  .danger-row {
    margin-top: var(--s-6);
    display: flex;
    justify-content: center;
  }
  .hist-intro {
    margin-bottom: var(--s-3);
  }
  .hv + .hv {
    border-top: 1px solid var(--separator);
  }
  .hv-body {
    display: grid;
    grid-template-columns: 80px minmax(0, 1fr);
    gap: var(--s-1) var(--s-3);
    align-items: center;
    padding: 0 var(--s-4) var(--s-3);
  }
  .hv-pass {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
  @media (max-width: 860px) {
    .entry {
      padding: var(--s-2) var(--s-5) 96px;
    }
    .g-row .g-label {
      flex-basis: 84px;
    }
  }
</style>
