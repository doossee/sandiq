<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type EntryData, type EntrySummary, type HistoryItem } from "../lib/api";
  import { breakable, dateLong, dateTime, parseUtc, plural, purgeText, sizeText, splitUrl, esc } from "../lib/format";
  import Icon from "./Icon.svelte";

  let {
    entry,
    trashDays,
    copied,
    onEdit,
    onCopy,
    onMoveToBin,
    onToast,
    onChanged,
  }: {
    entry: EntrySummary;
    trashDays: number;
    copied: string | null;
    onEdit: () => void;
    onCopy: (field: string, text?: string) => void;
    onMoveToBin: () => void;
    onToast: (text: string, icon: string, undo?: () => Promise<void>, alert?: boolean) => void;
    onChanged: (nextId?: string | null) => Promise<void>;
  } = $props();

  let data = $state<EntryData | null>(null);
  let error = $state("");
  let reveal = $state<Record<string, boolean>>({});
  let otp = $state<{ code: string; remaining: number; period: number } | null>(null);
  let history = $state<HistoryItem[]>([]);
  let histOpen = $state(false);
  let version = $state<{ index: number; data: EntryData } | null>(null);
  let confirmPurge = $state(false);
  let loadedFor = "";

  async function load(id: string) {
    error = "";
    try {
      const r = await api.entry(id);
      data = r.data;
      history = await api.history(id);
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
      reveal = {};
      histOpen = false;
      version = null;
      confirmPurge = false;
    }
    load(entry.id);
  });

  async function refreshOtp() {
    otp = entry.has_otp ? await api.totp(entry.id).catch(() => null) : null;
  }

  const timer = setInterval(() => {
    if (!otp) return;
    otp.remaining -= 1;
    if (otp.remaining <= 0) refreshOtp();
  }, 1000);
  onDestroy(() => clearInterval(timer));

  const DOTS = "••••••••••••";

  async function restore() {
    try {
      await api.restoreEntry(entry.id);
      onToast(`«${entry.title}» восстановлена — она снова во «Все»`, "restore");
      await onChanged(null);
    } catch (e) {
      onToast(errorText(e), "alert", undefined, true);
    }
  }

  async function askPurge() {
    confirmPurge = true;
    await tick();
    document.getElementById("purge-no")?.focus();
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
      reveal = {};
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
    const path = await save({ defaultPath: name });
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

  async function toggleVersion(i: number) {
    if (version?.index === i) {
      version = null;
      return;
    }
    version = { index: i, data: await api.historyVersion(entry.id, i) };
  }

  const modified = $derived(parseUtc(entry.modified));
</script>

{#if error}
  <div class="entry"><p class="error" role="alert"><Icon name="alert" />{error}</p></div>
{:else if data}
  <article class="entry">
    {#if entry.in_trash}
      {#if confirmPurge}
        <div class="binbar danger" role="alert">
          <p><strong>Удалить «{entry.title}» насовсем?</strong> Запись и её история исчезнут из базы на всех устройствах. Отменить это нельзя.</p>
          <div class="binbar-acts">
            <button class="btn btn-danger" onclick={purge}>Удалить насовсем</button>
            <button class="btn btn-plain" id="purge-no" onclick={() => (confirmPurge = false)}>Оставить в корзине</button>
          </div>
        </div>
      {:else}
        <div class="binbar">
          <p><Icon name="trash" /><span>В корзине — {purgeText(entry.trashed_at, trashDays)}.</span></p>
          <div class="binbar-acts">
            <button class="btn btn-primary" onclick={restore}><Icon name="restore" />Восстановить</button>
            <button class="btn btn-plain btn-danger" onclick={askPurge}>Удалить насовсем…</button>
          </div>
        </div>
      {/if}
    {/if}

    <header class="entry-head">
      <div class="entry-name">
        <h1 class="entry-title">{data.title || "(без названия)"}</h1>
        {#if entry.group.length || data.tags.length}
          <p class="entry-meta">
            {#if entry.group.length}<span class="group"><Icon name="folder" /><span>{entry.group.join(" / ")}</span></span>{/if}
            {#each data.tags as t (t)}<span class="chip">{t}</span>{/each}
          </p>
        {/if}
      </div>
      {#if !entry.in_trash}
        <div class="entry-acts">
          <button class="btn" onclick={onEdit}><Icon name="edit" />Изменить</button>
          <button class="btn btn-plain" onclick={onMoveToBin} data-tip="⌘⌫" data-tip-pos="left"><Icon name="trash" />В корзину</button>
        </div>
      {/if}
    </header>

    <dl class="well" aria-label="Для входа">
      {#if data.username}
        <div class="w-row">
          <dt class="w-label">Логин</dt>
          <dd class="w-val">{@html breakable(data.username)}</dd>
          <dd class="w-acts">
            <span class="w-eye-slot"></span>
            <button class="btn w-copy" class:done={copied === "username"} onclick={() => onCopy("username")} aria-label="Копировать логин" aria-keyshortcuts="Meta+Enter">
              <Icon name={copied === "username" ? "check" : "copy"} /><span>{copied === "username" ? "Скопировано" : "Копировать"}</span><span class="kbd" aria-hidden="true">⌘↵</span>
            </button>
          </dd>
        </div>
      {/if}
      <div class="w-row w-pass">
        <dt class="w-label">Пароль</dt>
        <dd class="w-val">
          {#if !data.password}
            <span class="secondary">— нет</span>
          {:else if reveal.password}
            <span class="secret mono">{@html breakable(data.password)}</span>
          {:else}
            <span class="secret mono masked" role="img" aria-label="скрыто">{DOTS}</span>
          {/if}
        </dd>
        <dd class="w-acts">
          {#if data.password}
            <button class="btn btn-plain w-eye" aria-pressed={!!reveal.password} onclick={() => (reveal.password = !reveal.password)}>
              <Icon name={reveal.password ? "eyeOff" : "eye"} /><span class="w-eye-label">{reveal.password ? "Скрыть" : "Показать"}</span><span class="sr-only"> пароль</span>
            </button>
            <button
              class="btn w-copy"
              class:btn-primary={!entry.in_trash}
              class:done={copied === "password"}
              onclick={() => onCopy("password")}
              aria-label="Копировать пароль"
              aria-keyshortcuts="Enter"
            >
              <Icon name={copied === "password" ? "check" : "copy"} /><span>{copied === "password" ? "Скопировано" : "Копировать"}</span><span class="kbd" aria-hidden="true">↵</span>
            </button>
          {/if}
        </dd>
      </div>
      {#if otp}
        <div class="w-row w-otp">
          <dt class="w-label">Код 2FA</dt>
          <dd class="w-val">
            <span class="w-code mono num">{otp.code.slice(0, 3)} {otp.code.slice(3)}</span>
            <span class="otp-live">
              <svg class="ring" class:low={otp.remaining <= 5} width="20" height="20" viewBox="0 0 20 20" aria-hidden="true">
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
              <span class="num nowrap" class:is-warning={otp.remaining <= 5} class:secondary={otp.remaining > 5}>{otp.remaining}&nbsp;с</span>
            </span>
          </dd>
          <dd class="w-acts">
            <span class="w-eye-slot"></span>
            <button class="btn w-copy" class:done={copied === "totp"} onclick={() => onCopy("totp")} aria-label="Копировать код 2FA" aria-keyshortcuts="Meta+T">
              <Icon name={copied === "totp" ? "check" : "copy"} /><span>{copied === "totp" ? "Скопировано" : "Копировать"}</span><span class="kbd" aria-hidden="true">⌘T</span>
            </button>
          </dd>
        </div>
      {/if}
    </dl>

    <div class="ref">
      <div class="ref-col">
        {#if data.urls.length}
          <section class="ref-sec">
            <h2 class="ref-h">{data.urls.length > 1 ? "Сайты" : "Сайт"}</h2>
            <dl class="rfs">
              {#each data.urls as u, i (i)}
                {@const p = splitUrl(u)}
                <div class="rf">
                  <dt class="sr-only">Сайт {i + 1}</dt>
                  <dd class="rf-val">
                    <span class="url-host">{@html breakable(p.host)}</span>{#if p.rest}<span class="secondary">{@html breakable(p.rest)}</span>{/if}
                  </dd>
                  <dd class="rf-acts">
                    <button class="btn btn-icon" onclick={() => onCopy("url", u)} aria-label={"Копировать адрес " + splitUrl(u).host} data-tip="Копировать адрес" data-tip-pos="side"><Icon name="copy" /></button>
                  </dd>
                </div>
              {/each}
            </dl>
          </section>
        {/if}
        {#if data.fields.length}
          <section class="ref-sec">
            <h2 class="ref-h">Другие поля</h2>
            <dl class="rfs rfs-named">
              {#each data.fields as f (f.name)}
                <div class="rf">
                  <dt>{f.name}</dt>
                  <dd class="rf-val">
                    {#if f.protected && !reveal["f:" + f.name]}
                      <span class="secret mono masked" role="img" aria-label="скрыто">{DOTS}</span>
                    {:else}
                      <span class:mono={f.protected}>{@html breakable(f.value)}</span>
                    {/if}
                  </dd>
                  <dd class="rf-acts">
                    {#if f.protected}
                      <button
                        class="btn btn-icon"
                        aria-pressed={!!reveal["f:" + f.name]}
                        aria-label={(reveal["f:" + f.name] ? "Скрыть " : "Показать ") + f.name}
                        data-tip={reveal["f:" + f.name] ? "Скрыть" : "Показать"}
                        data-tip-pos="side"
                        onclick={() => (reveal["f:" + f.name] = !reveal["f:" + f.name])}
                      >
                        <Icon name={reveal["f:" + f.name] ? "eyeOff" : "eye"} />
                      </button>
                    {/if}
                    <button
                      class="btn btn-icon"
                      onclick={() => onCopy(f.name)}
                      aria-label={"Копировать «" + f.name + "»"}
                      data-tip={"Копировать «" + f.name + "»"}
                      data-tip-pos="side"><Icon name="copy" /></button
                    >
                  </dd>
                </div>
              {/each}
            </dl>
          </section>
        {/if}
      </div>
      <div class="ref-col">
        {#if data.notes}
          <section class="ref-sec">
            <h2 class="ref-h">Заметка</h2>
            <p class="notes-text">{data.notes}</p>
          </section>
        {/if}
        <section class="ref-sec">
          <h2 class="ref-h">Вложения{#if !entry.attachments.length}<span class="secondary">&nbsp;— нет</span>{/if}</h2>
          <ul class="atts">
            {#each entry.attachments as a (a.name)}
              <li>
                <Icon name="clip" />
                <span class="att-name">{@html breakable(a.name)}</span>
                <span class="att-size secondary num">{sizeText(a.size)}</span>
                <span class="att-acts">
                  <button class="btn btn-plain" onclick={() => exportAttachment(a.name)}>Сохранить…</button>
                  {#if !entry.in_trash}<button class="btn btn-plain btn-danger" onclick={() => removeAttachment(a.name)}>Убрать</button>{/if}
                </span>
              </li>
            {/each}
          </ul>
          {#if !entry.in_trash}<button class="btn btn-plain add-att" onclick={attach}><Icon name="plus" />Приложить файл…</button>{/if}
        </section>
      </div>
    </div>

    <div class="meta">
      <span class="secondary">Изменена {modified ? dateTime(modified) : "—"}</span>
      {#if history.length}
        <button class="link" aria-expanded={histOpen} onclick={() => ((histOpen = !histOpen), (version = null))}>
          История: {history.length}
          {plural(history.length, "прежняя версия", "прежние версии", "прежних версий")}
        </button>
      {:else}
        <span class="secondary">Прежних версий нет</span>
      {/if}
    </div>
    {#if histOpen && history.length}
      <ol class="history">
        {#each history as h (h.index)}
          {@const when = parseUtc(h.modified)}
          <li>
            <div class="hv-line">
              <span class="num">{when ? dateTime(when) : "—"}</span>
              <span class="secondary caption">{h.password_differs ? "другой пароль" : "тот же пароль"}</span>
              <span class="hv-acts">
                <button class="btn btn-plain" aria-expanded={version?.index === h.index} onclick={() => toggleVersion(h.index)}>
                  {version?.index === h.index ? "Свернуть" : "Показать"}
                </button>
                {#if !entry.in_trash}<button class="btn" onclick={() => restoreVersion(h.index, when)}>Сделать текущей</button>{/if}
              </span>
            </div>
            {#if version?.index === h.index}
              <dl class="hv-body">
                <dt>Логин</dt>
                <dd>{@html breakable(version.data.username) || esc("—")}</dd>
                <dt>Пароль</dt>
                <dd class="hv-pass">
                  {#if reveal["h" + h.index]}
                    <span class="secret mono">{@html breakable(version.data.password)}</span>
                  {:else}
                    <span class="secret mono masked" role="img" aria-label="скрыто">{DOTS}</span>
                  {/if}
                  <button
                    class="btn btn-icon"
                    aria-pressed={!!reveal["h" + h.index]}
                    aria-label={reveal["h" + h.index] ? "Скрыть пароль этой версии" : "Показать пароль этой версии"}
                    onclick={() => (reveal["h" + h.index] = !reveal["h" + h.index])}
                  >
                    <Icon name={reveal["h" + h.index] ? "eyeOff" : "eye"} />
                  </button>
                </dd>
              </dl>
            {/if}
          </li>
        {/each}
      </ol>
      <p class="caption secondary">Текущая версия при этом не пропадёт — она уйдёт в историю.</p>
    {/if}
  </article>
{/if}

<style>
  .entry {
    padding: var(--space-6) var(--space-8) 96px;
    max-width: 900px;
    display: grid;
    gap: var(--space-6);
  }
  .entry-head {
    display: flex;
    flex-wrap: wrap;
    align-items: flex-start;
    gap: var(--space-3) var(--space-4);
  }
  .entry-name {
    flex: 1 1 280px;
    min-width: 0;
    display: grid;
    gap: var(--space-1);
  }
  .entry-title {
    overflow-wrap: anywhere;
  }
  .entry-meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-3);
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
  }
  .group {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    color: var(--text-secondary);
  }
  .entry-acts {
    display: flex;
    gap: var(--space-2);
  }

  /* the leading block: login, password, 2FA */
  .well {
    background: var(--surface-side);
    border-radius: var(--radius-panel);
    padding: 0 var(--space-4);
  }
  .w-row {
    display: grid;
    grid-template-columns: 88px minmax(0, 1fr) auto;
    column-gap: var(--space-4);
    align-items: center;
    min-height: 60px;
    padding: var(--space-3) 0;
  }
  .w-row + .w-row {
    border-top: 1px solid var(--line-divider);
  }
  .w-label {
    color: var(--text-secondary);
  }
  .w-val {
    min-width: 0;
    font-size: var(--text-lead);
    line-height: var(--lh-lead);
    overflow-wrap: anywhere;
  }
  .w-otp .w-val {
    display: flex;
    align-items: center;
    gap: var(--space-3);
  }
  .w-code {
    font-size: var(--text-title);
    line-height: var(--lh-title);
    letter-spacing: 0.05em;
  }
  .w-acts {
    display: grid;
    grid-template-columns: auto 168px;
    gap: var(--space-2);
    justify-content: end;
    align-items: center;
  }
  .w-copy {
    width: 168px;
    justify-content: flex-start;
  }
  .w-copy .kbd {
    margin-left: auto;
  }
  .w-copy.done:not(.btn-primary) {
    color: var(--success);
  }
  .w-eye :global(.ico) {
    color: var(--text-secondary);
  }
  .masked {
    letter-spacing: 2px;
    white-space: nowrap;
    overflow: hidden;
    display: inline-block;
    max-width: 100%;
    vertical-align: bottom;
  }
  .otp-live {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--text-body);
  }
  .ring {
    flex: none;
  }
  .ring-track {
    fill: none;
    stroke: var(--text-secondary);
    stroke-width: 1.5;
  }
  .ring-left {
    fill: none;
    stroke: var(--text-secondary);
    transition: stroke-dashoffset 900ms linear;
  }
  .ring.low .ring-track,
  .ring.low .ring-left {
    stroke: var(--warning);
  }
  @media (prefers-reduced-motion: reduce) {
    .ring-left {
      transition: none;
    }
  }

  /* reference below */
  .ref {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-6);
  }
  .ref-col {
    display: grid;
    gap: var(--space-6);
    align-content: start;
    min-width: 0;
  }
  @media (min-width: 1100px) {
    .ref {
      grid-template-columns: minmax(0, 1fr) minmax(0, 1fr);
      column-gap: var(--space-8);
    }
  }
  .ref-sec {
    min-width: 0;
  }
  .ref-h {
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
    font-weight: var(--weight-strong);
    color: var(--text-secondary);
    margin: 0 0 var(--space-2);
  }
  .rfs {
    border-top: 1px solid var(--line-divider);
  }
  .rf {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    column-gap: var(--space-2);
    align-items: start;
    padding: var(--space-1) 0;
    border-bottom: 1px solid var(--line-divider);
  }
  .rfs-named .rf dt {
    grid-column: 1 / -1;
    padding-top: var(--space-1);
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
    color: var(--text-secondary);
    overflow-wrap: anywhere;
  }
  .rf-val {
    min-width: 0;
    padding: 4px 0;
    overflow-wrap: anywhere;
  }
  .rf-acts {
    display: flex;
    gap: 2px;
  }
  .notes-text {
    white-space: pre-wrap;
    max-width: 64ch;
    overflow-wrap: anywhere;
  }
  .atts > li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-2);
    min-height: 32px;
  }
  .atts > li > :global(.ico) {
    color: var(--text-secondary);
  }
  .att-name {
    flex: 1 1 220px;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .att-size {
    font-size: var(--text-caption);
  }
  .att-acts {
    display: flex;
    gap: var(--space-1);
    margin-left: auto;
  }
  .add-att {
    margin: var(--space-1) 0 0 calc(-1 * var(--space-3));
    color: var(--accent-text);
  }

  /* meta and history */
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-3);
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
    margin-top: calc(-1 * var(--space-2));
  }
  .meta .link {
    font-size: var(--text-caption);
  }
  .history {
    border-top: 1px solid var(--line-divider);
    margin-top: calc(-1 * var(--space-3));
  }
  .history > li {
    border-bottom: 1px solid var(--line-divider);
    padding: var(--space-2) 0;
  }
  .hv-line {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-1) var(--space-3);
  }
  .hv-acts {
    margin-left: auto;
    display: flex;
    gap: var(--space-2);
  }
  .hv-body {
    display: grid;
    grid-template-columns: 72px minmax(0, 1fr);
    gap: var(--space-1) var(--space-3);
    align-items: center;
    margin: var(--space-2) 0 var(--space-1);
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-control);
    background: var(--surface-side);
  }
  .hv-body dt {
    color: var(--text-secondary);
    font-size: var(--text-caption);
  }
  .hv-body dd {
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .hv-pass {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }

  /* recycle bin */
  .binbar {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-4);
    padding: var(--space-3) var(--space-4);
    border-radius: var(--radius-panel);
    background: var(--surface-side);
  }
  .binbar p {
    flex: 1 1 260px;
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
  }
  .binbar p :global(.ico) {
    margin-top: 2px;
    color: var(--text-secondary);
  }
  .binbar.danger {
    background: var(--danger-soft);
  }
  .binbar.danger p {
    display: block;
  }
  .binbar-acts {
    display: flex;
    gap: var(--space-2);
    flex-wrap: wrap;
  }

  @media (max-width: 860px) {
    .entry {
      padding: var(--space-5) var(--space-5) 96px;
    }
    .well {
      padding: 0 var(--space-3);
    }
    .w-row {
      grid-template-columns: minmax(0, 1fr) auto;
      row-gap: var(--space-1);
    }
    .w-label {
      grid-column: 1 / -1;
      font-size: var(--text-caption);
      line-height: var(--lh-caption);
    }
    .w-acts {
      grid-template-columns: auto minmax(148px, max-content);
    }
    .w-copy {
      width: auto;
      min-width: 148px;
    }
    .w-eye {
      width: var(--control-h);
      padding: 0;
    }
    .w-eye-label {
      position: absolute;
      width: 1px;
      height: 1px;
      overflow: hidden;
      clip: rect(0 0 0 0);
      white-space: nowrap;
    }
  }
</style>
