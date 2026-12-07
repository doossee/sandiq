<script lang="ts">
  import { tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type ImportReport } from "../lib/api";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";

  let { onChanged }: { onChanged: () => void } = $props();

  // where each program keeps its export (docs/import.md has the details)
  const SOURCES: { name: string; how: string }[] = [
    { name: "Пароли Apple", how: "приложение «Пароли» → Файл → Экспортировать все пароли (CSV)" },
    { name: "Chrome, Edge, Brave, Opera, Яндекс", how: "Настройки → Пароли (Менеджер паролей) → Экспорт паролей (CSV)" },
    { name: "Firefox", how: "about:logins → ⋯ → Экспортировать пароли (CSV)" },
    { name: "Bitwarden", how: "Инструменты → Экспорт хранилища → «.json» (без шифрования)" },
    { name: "1Password", how: "Файл → Экспортировать → 1PUX (или CSV)" },
    { name: "LastPass", how: "Расширенные параметры → Экспорт (CSV)" },
    { name: "Dashlane", how: "Настройки → Экспорт данных → CSV (архив ZIP)" },
    { name: "Proton Pass", how: "Настройки → Экспорт → ZIP без PGP или CSV" },
    { name: "KeePass, KeePassXC", how: "сам файл .kdbx — Sandiq спросит его пароль" },
    { name: "NordPass, RoboForm, Enpass, Keeper", how: "экспорт в CSV или JSON из настроек" },
  ];

  type Step = "pick" | "password" | "preview" | "done";
  let step = $state<Step>("pick");
  let path = $state("");
  let password = $state("");
  let report = $state<ImportReport | null>(null);
  let intoGroup = $state(false);
  let busy = $state(false);
  let error = $state("");
  let removed = $state(false);
  let confirmRemove = $state(false);
  let pwInput = $state<HTMLInputElement>();

  const fileName = $derived(path.split(/[\\/]/).pop() || path);
  const groupName = $derived(report ? `Импорт из ${report.source_name.split(" / ")[0]}` : "");
  const folders = $derived(intoGroup ? [groupName] : (report?.folders ?? []));
  const records = (n: number) => {
    const m10 = n % 10;
    const m100 = n % 100;
    if (m10 === 1 && m100 !== 11) return `${n} запись`;
    if (m10 >= 2 && m10 <= 4 && (m100 < 12 || m100 > 14)) return `${n} записи`;
    return `${n} записей`;
  };
  // "у 1 записи", "у 5 записей"
  const recordsGen = (n: number) => `${n} ${n % 10 === 1 && n % 100 !== 11 ? "записи" : "записей"}`;

  function reset() {
    step = "pick";
    path = password = error = "";
    report = null;
    intoGroup = removed = false;
  }

  async function pick() {
    const p = await open({
      title: "Файл выгрузки из другой программы",
      multiple: false,
      filters: [{ name: "Выгрузка паролей", extensions: ["csv", "json", "1pux", "zip", "kdbx", "txt"] }],
    });
    if (typeof p !== "string") return;
    reset();
    path = p;
    await preview();
  }

  async function preview(e?: Event) {
    e?.preventDefault();
    if (busy) return;
    busy = true;
    error = "";
    try {
      const r = await api.importPreview(path, step === "password" ? password : null, null);
      if (r.needs_password) {
        step = "password";
        await tick();
        pwInput?.focus();
        return;
      }
      report = r.report;
      step = "preview";
    } catch (err) {
      const text = errorText(err);
      error = step === "password" && /неверный/i.test(text) ? "Неверный пароль от этого файла (или файл повреждён)." : text;
      if (step === "password") pwInput?.select();
    } finally {
      busy = false;
    }
  }

  async function run() {
    if (busy || !report) return;
    busy = true;
    error = "";
    try {
      report = await api.importApply(path, password || null, intoGroup ? groupName : null);
      password = "";
      step = "done";
      onChanged();
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }

  async function removeFile() {
    confirmRemove = false;
    try {
      await api.importRemoveFile(path);
      removed = true;
      error = "";
    } catch (err) {
      error = errorText(err);
    }
  }
</script>

{#if confirmRemove}
  <Dialog title="Удалить «{fileName}»?" onClose={() => (confirmRemove = false)}>
    <p>Sandiq затрёт файл нулями и удалит его. Пароли из него уже в базе; сам файл восстановить будет нельзя.</p>
    {#snippet actions()}
      <button class="btn" data-autofocus onclick={() => (confirmRemove = false)}>Оставить</button>
      <button class="btn btn-danger" onclick={removeFile}>Удалить</button>
    {/snippet}
  </Dialog>
{/if}

{#if step === "pick"}
  <p class="lead">
    Выгрузите пароли из прежней программы в файл и выберите его здесь. Папки сохранятся, коды 2FA тоже; то, что уже есть в базе,
    Sandiq пропустит. Сначала он покажет, что добавит.
  </p>
  {#if error}
    <p class="error" role="alert"><Icon name="alert" /><span>Не получилось прочитать «{fileName}»: {error}</span></p>
  {/if}
  <div class="p-actions">
    <button class="btn btn-primary" onclick={pick} aria-busy={busy} disabled={busy}>
      {#if busy}<Icon name="spinner" cls="spin" />Читаю файл…{:else}<Icon name="import" />Выбрать файл…{/if}
    </button>
  </div>

  <h3 class="g-head" id="imp-how">Как выгрузить пароли</h3>
  <ul class="group how" aria-labelledby="imp-how">
    {#each SOURCES as s (s.name)}
      <li class="g-row tall">
        <span class="g-value"><span class="src">{s.name}</span><br /><span class="caption secondary">{s.how}</span></span>
      </li>
    {/each}
  </ul>
  <p class="g-foot">
    Подойдёт и любой другой CSV, если в первой строке названия столбцов (url, username, password, …). Выгрузка не зашифрована — после
    импорта Sandiq предложит её удалить.
  </p>
{:else if step === "password"}
  <form onsubmit={preview}>
    <p class="lead">«{fileName}» — база KeePass. Введите её пароль: Sandiq прочитает записи, группы и вложения. Ключевые файлы пока не поддерживаются.</p>
    <div class="group">
      <div class="g-row g-edit" data-invalid={!!error}>
        <label class="g-label" for="imp-pw">Пароль</label>
        <input id="imp-pw" type="password" bind:value={password} bind:this={pwInput} autocomplete="off" aria-invalid={error ? "true" : "false"} aria-describedby="imp-err" />
      </div>
    </div>
    <p class="error" id="imp-err" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
    <div class="p-actions end">
      <button class="btn" type="button" onclick={reset}>Отмена</button>
      <button class="btn btn-primary" type="submit" aria-busy={busy} disabled={busy || !password}>
        {#if busy}<Icon name="spinner" cls="spin" />Открываю…{:else}Открыть{/if}
      </button>
    </div>
  </form>
{:else if step === "preview" && report}
  <div class="group">
    <div class="g-row">
      <span class="tile t-purple"><Icon name="import" /></span>
      <span class="g-value"><span class="src">{report.source_name}</span><br /><span class="caption secondary path">{fileName}</span></span>
    </div>
    <div class="g-row">
      <span class="g-label wide">Будет добавлено</span>
      <span class="g-value num">{records(report.added)}</span>
    </div>
    {#if report.duplicates}
      <div class="g-row">
        <span class="g-label wide">Уже есть в базе, пропущу</span>
        <span class="g-value num secondary">{report.duplicates}</span>
      </div>
    {/if}
    {#if report.attachments}
      <div class="g-row">
        <span class="g-label wide">Вложений</span>
        <span class="g-value num">{report.attachments}</span>
      </div>
    {/if}
    {#if folders.length}
      <div class="g-row">
        <span class="g-label wide">Группы</span>
        <span class="g-value right">{folders.join(", ")}</span>
      </div>
    {/if}
    {#if report.added}
      <div class="g-row">
        <label class="g-label wide" for="imp-grp">Сложить всё в группу «{groupName}»</label>
        <input id="imp-grp" type="checkbox" class="switch" bind:checked={intoGroup} aria-describedby="imp-grp-hint" />
      </div>
    {/if}
  </div>
  {#if report.added}
    <p class="g-foot" id="imp-grp-hint">
      {intoGroup ? "Папки из файла будут внутри этой группы — её легко просмотреть и разобрать." : "Записи встанут рядом с вашими, папки из файла станут группами."}
    </p>
  {/if}
  {#if report.changed}
    <p class="g-foot warn" role="note">
      У {recordsGen(report.changed)} тот же сайт и логин, что у записей в базе, но другой пароль. Сохранятся обе — потом проверьте, какой
      верный.
    </p>
  {/if}
  {#each report.notices as n (n)}<p class="g-foot">{n}</p>{/each}
  {#if error}
    <p class="error" role="alert"><Icon name="alert" /><span>Не получилось: {error}</span></p>
  {/if}
  <div class="p-actions end">
    <button class="btn" onclick={pick} disabled={busy}>Другой файл…</button>
    <button class="btn btn-primary" onclick={run} aria-busy={busy} disabled={busy || !report.added}>
      {#if busy}<Icon name="spinner" cls="spin" />Добавляю…{:else if report.added}Добавить {records(report.added)}{:else}Всё уже в базе{/if}
    </button>
  </div>
{:else if step === "done" && report}
  <p class="changed" role="status">
    <Icon name="checkCircle" /><span
      >Добавлено: {records(report.added)}{report.attachments ? `, вложений: ${report.attachments}` : ""}{report.duplicates
        ? `. Пропущено как уже существующие: ${report.duplicates}`
        : ""}.</span
    >
  </p>
  {#each report.notices as n (n)}<p class="g-foot">{n}</p>{/each}
  {#if report.plaintext && !removed}
    <p class="g-foot warn" role="note">
      Файл «{fileName}» не зашифрован: в нём все пароли открытым текстом. Когда проверите, что всё на месте, удалите его.
    </p>
    {#if error}
      <p class="error" role="alert"><Icon name="alert" /><span>Файл не удалён: {error}</span></p>
    {/if}
    <div class="p-actions end">
      <button class="btn btn-plain" onclick={reset}>Импортировать ещё…</button>
      <button class="btn btn-danger" onclick={() => (confirmRemove = true)}><Icon name="trash" />Удалить файл…</button>
    </div>
  {:else}
    {#if removed}
      <p class="g-foot ok" role="status"><Icon name="checkCircle" cls="is-success" />Файл затёрт и удалён. Если его копия есть ещё где-то (в корзине, в облаке, в почте) — удалите и её.</p>
    {/if}
    <div class="p-actions end">
      <button class="btn btn-plain" onclick={reset}>Импортировать ещё…</button>
    </div>
  {/if}
{/if}

<style>
  .lead {
    margin: 0 0 var(--s-3);
  }
  .how {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  .src {
    font-weight: 500;
  }
  .path {
    overflow-wrap: anywhere;
  }
  .end {
    justify-content: flex-end;
  }
  .ok {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
  .changed {
    display: flex;
    gap: var(--s-2);
    align-items: flex-start;
    margin: 0 0 var(--s-3);
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-md, 8px);
    background: var(--card);
    color: var(--label);
  }
  .changed :global(.ico) {
    flex: none;
    margin-top: 2px;
    color: var(--success, var(--accent));
  }
  .g-label.wide {
    flex: 1 1 auto;
    color: var(--label);
  }
  .num {
    flex: none;
    text-align: right;
  }
  .right {
    text-align: right;
  }
</style>
