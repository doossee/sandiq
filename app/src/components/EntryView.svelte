<script lang="ts">
  import { onDestroy } from "svelte";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type EntryData, type EntrySummary, type HistoryItem } from "../lib/api";
  import { toast } from "../lib/toast.svelte";

  let { id, onEdit, onChanged }: { id: string; onEdit: () => void; onChanged: () => void } = $props();

  let data = $state<EntryData | null>(null);
  let summary = $state<EntrySummary | null>(null);
  let reveal = $state<Record<string, boolean>>({});
  let otp = $state<{ code: string; remaining: number; period: number } | null>(null);
  let history = $state<HistoryItem[] | null>(null);
  let shownVersion = $state<{ index: number; data: EntryData } | null>(null);
  let error = $state("");
  let timer: ReturnType<typeof setInterval> | undefined;

  async function load(entryId: string) {
    error = "";
    history = null;
    shownVersion = null;
    reveal = {};
    try {
      const r = await api.entry(entryId);
      data = r.data;
      summary = r.summary;
      await refreshOtp();
    } catch (e) {
      error = errorText(e);
    }
  }

  async function refreshOtp() {
    otp = summary?.has_otp ? await api.totp(id).catch(() => null) : null;
  }

  $effect(() => {
    load(id);
  });

  timer = setInterval(() => {
    if (!otp) return;
    otp.remaining -= 1;
    if (otp.remaining <= 0) refreshOtp();
  }, 1000);
  onDestroy(() => clearInterval(timer));

  async function copy(field: string, label: string) {
    try {
      const secs = await api.copyField(id, field);
      toast(`${label} скопирован${label.endsWith("а") ? "а" : ""}, очистится через ${secs} с`);
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  async function remove() {
    try {
      await api.deleteEntry(id);
      toast(summary?.in_trash ? "Удалено насовсем" : "Перемещено в корзину (30 дней)");
      onChanged();
      await load(id).catch(() => {});
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  async function restore() {
    await api.restoreEntry(id);
    toast("Восстановлено");
    onChanged();
    await load(id);
  }

  async function showHistory() {
    history = await api.history(id);
  }

  async function restoreVersion(index: number) {
    await api.restoreVersion(id, index);
    toast("Прежняя версия снова текущая");
    onChanged();
    await load(id);
  }

  async function attach() {
    const f = await open({ multiple: false });
    if (typeof f !== "string") return;
    try {
      await api.addAttachment(id, f);
      await load(id);
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  async function exportAttachment(name: string) {
    const path = await save({ defaultPath: name });
    if (!path) return;
    try {
      await api.saveAttachment(id, name, path);
      toast(`Сохранено: ${path}`);
    } catch (e) {
      toast(errorText(e), "error");
    }
  }

  async function removeAttachment(name: string) {
    await api.removeAttachment(id, name);
    await load(id);
  }

  const dots = "••••••••••";
</script>

{#if error}
  <div class="error">{error}</div>
{:else if data && summary}
  <div class="head">
    <div class="grow">
      <h1>{data.title || "(без названия)"}</h1>
      {#if summary.group.length}<div class="muted">{summary.group.join(" / ")}</div>{/if}
    </div>
    {#if summary.in_trash}
      <button onclick={restore}>Восстановить</button>
      <button class="danger" onclick={remove}>Удалить насовсем</button>
    {:else}
      <button onclick={onEdit}>Изменить</button>
      <button class="danger" onclick={remove}>Удалить</button>
    {/if}
  </div>

  <dl class="fields">
    {#if data.username}
      <dt>Логин</dt>
      <dd class="row"><span class="grow mono">{data.username}</span><button class="icon" onclick={() => copy("username", "Логин")}>Копировать</button></dd>
    {/if}
    <dt>Пароль</dt>
    <dd class="row">
      <span class="grow mono" class:masked={!reveal.password}>{reveal.password ? data.password : data.password ? dots : "—"}</span>
      <button class="icon" onclick={() => (reveal.password = !reveal.password)}>{reveal.password ? "Скрыть" : "Показать"}</button>
      <button class="icon primary" onclick={() => copy("password", "Пароль")}>Копировать</button>
    </dd>
    {#if otp}
      <dt>Код 2FA</dt>
      <dd class="row">
        <span class="grow mono otp">{otp.code.slice(0, 3)} {otp.code.slice(3)}</span>
        <span class="muted">{otp.remaining} с</span>
        <button class="icon" onclick={() => copy("totp", "Код")}>Копировать</button>
      </dd>
    {/if}
    {#each data.urls as url, i (i)}
      <dt>{i === 0 ? "Сайт" : ""}</dt>
      <dd class="mono">{url}</dd>
    {/each}
    {#each data.fields as f (f.name)}
      <dt>{f.name}</dt>
      <dd class="row">
        <span class="grow mono" class:masked={f.protected && !reveal[f.name]}>{f.protected && !reveal[f.name] ? dots : f.value}</span>
        {#if f.protected}
          <button class="icon" onclick={() => (reveal[f.name] = !reveal[f.name])}>{reveal[f.name] ? "Скрыть" : "Показать"}</button>
        {/if}
        <button class="icon" onclick={() => copy(f.name, "Поле")}>Копировать</button>
      </dd>
    {/each}
    {#if data.tags.length}
      <dt>Метки</dt>
      <dd>{#each data.tags as t (t)}<span class="tag">{t}</span>{/each}</dd>
    {/if}
    {#if data.notes}
      <dt>Заметка</dt>
      <dd class="notes">{data.notes}</dd>
    {/if}
    <dt>Вложения</dt>
    <dd>
      {#each summary.attachments as a (a.name)}
        <div class="row att">
          <span class="grow mono">{a.name}</span>
          <span class="muted">{(a.size / 1024).toFixed(1)} КБ</span>
          <button class="icon" onclick={() => exportAttachment(a.name)}>Сохранить…</button>
          <button class="icon danger" onclick={() => removeAttachment(a.name)}>Убрать</button>
        </div>
      {/each}
      {#if !summary.in_trash}<button class="link" onclick={attach}>+ Приложить файл</button>{/if}
    </dd>
  </dl>

  <div class="muted small">
    Изменена: {summary.modified ? new Date(summary.modified + "Z").toLocaleString("ru-RU") : "—"}
    · <button class="link" onclick={showHistory}>История изменений</button>
  </div>

  {#if history}
    <h3>История</h3>
    {#if !history.length}<p class="muted">Прежних версий нет.</p>{/if}
    <ul class="history">
      {#each history as h (h.index)}
        <li class="row">
          <span class="grow">
            {h.modified ? new Date(h.modified + "Z").toLocaleString("ru-RU") : "—"} — {h.title}
            {#if h.password_differs}<span class="tag">другой пароль</span>{/if}
          </span>
          <button class="icon" onclick={async () => (shownVersion = { index: h.index, data: await api.historyVersion(id, h.index) })}>Показать</button>
          <button class="icon" onclick={() => restoreVersion(h.index)}>Вернуть</button>
        </li>
      {/each}
    </ul>
    {#if shownVersion}
      <div class="card version">
        <div class="row"><strong class="grow">Версия {shownVersion.index}</strong><button class="icon" onclick={() => (shownVersion = null)}>Закрыть</button></div>
        <div>Логин: <span class="mono">{shownVersion.data.username}</span></div>
        <div>Пароль: <span class="mono">{shownVersion.data.password}</span></div>
      </div>
    {/if}
  {/if}
{/if}

<style>
  .head {
    display: flex;
    gap: 8px;
    align-items: flex-start;
    margin-bottom: 16px;
  }
  .fields {
    display: grid;
    grid-template-columns: 110px 1fr;
    gap: 8px 14px;
    margin: 0 0 16px;
    align-items: center;
  }
  dt {
    color: var(--muted);
    font-size: 12px;
  }
  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
  }
  .masked {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: clip;
  }
  .otp {
    font-size: 18px;
    letter-spacing: 2px;
  }
  .notes {
    white-space: pre-wrap;
  }
  .att {
    margin-bottom: 4px;
    flex-wrap: wrap;
  }
  .att .grow {
    min-width: 10ch;
  }
  .small {
    font-size: 12px;
  }
  .history {
    list-style: none;
    padding: 0;
    margin: 0;
    display: grid;
    gap: 6px;
  }
  .version {
    margin-top: 10px;
    padding: 12px;
  }
</style>
