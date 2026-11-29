<script lang="ts">
  import { onMount, tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type AppInfo, type Pairing, type Status } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import { dateLong, parseUtc } from "../lib/format";
  import GitHubConnect from "./GitHubConnect.svelte";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";

  let {
    info,
    status = null,
    focusOn = null,
    onChanged,
    onClose,
  }: {
    info: AppInfo;
    status?: Status | null;
    focusOn?: "github" | "repo" | null;
    onChanged: () => void;
    onClose: () => void;
  } = $props();

  const st = $derived(status ?? info.status);
  // a stored token that GitHub no longer accepts still counts as "connected" on disk
  const authBroken = $derived(st.error_kind === "auth");
  const repoBroken = $derived(st.error_kind === "repo");
  let saved = $state<string | null>(null);
  let savedTimer: ReturnType<typeof setTimeout> | undefined;
  let backupBusy = $state(false);
  let backupError = $state<string | null>(null);
  let backupPath = $state<string | null>(null);
  let confirmLogout = $state(false);
  let repoInput = $state<HTMLInputElement>();

  let repo = $state("");
  let autolock = $state(10);
  let clipboard = $state(30);
  let device = $state("");
  let pairings = $state<Pairing[]>([]);
  let current = $state("");
  let next = $state("");
  let next2 = $state("");
  let pwError = $state<{ field: "current" | "next" | "next2"; text: string } | null>(null);
  let pwBusy = $state(false);
  let unpairing = $state<Pairing | null>(null);

  onMount(async () => {
    repo = info.remote ?? "";
    autolock = info.settings.autolock_minutes;
    clipboard = info.settings.clipboard_seconds;
    device = info.device_name;
    pairings = await api.pairings().catch(() => []);
    if (focusOn) {
      await tick();
      const section = document.getElementById(focusOn === "repo" ? "s-sync" : "s-gh");
      section?.scrollIntoView({ block: "start" });
      if (focusOn === "repo") {
        repoInput?.focus();
        repoInput?.select();
      } else {
        document.querySelector<HTMLElement>("#s-gh-body button, #s-gh-body input")?.focus();
      }
    }
  });

  // number fields and the device name apply as soon as the person leaves the field
  async function apply(patch: Record<string, unknown>, what: string) {
    try {
      await api.updateSettings(patch);
      saved = what;
      clearTimeout(savedTimer);
      savedTimer = setTimeout(() => (saved = null), 3000);
      onChanged();
    } catch (e) {
      toast(errorText(e), "error", 8000);
    }
  }

  async function run(fn: () => Promise<unknown>, ok: string) {
    try {
      await fn();
      toast(ok);
      onChanged();
    } catch (e) {
      toast(errorText(e), "error", 8000);
    }
  }

  async function backup() {
    if (backupBusy) return;
    const dir = await open({ directory: true, title: "Куда сохранить копию (флешка)" });
    if (typeof dir !== "string") return;
    backupBusy = true;
    backupError = null;
    try {
      backupPath = await api.backup(dir);
      onChanged();
    } catch (e) {
      backupError = errorText(e);
    } finally {
      backupBusy = false;
    }
  }

  async function changePassword(e: Event) {
    e.preventDefault();
    if (pwBusy) return;
    pwError = null;
    if (!current) return (pwError = { field: "current", text: "Введите текущий мастер-пароль." });
    const weak = next ? await api.checkMasterPassword(next) : "Придумайте новый мастер-пароль.";
    if (weak) return (pwError = { field: "next", text: weak });
    if (next !== next2) return (pwError = { field: "next2", text: "Пароли не совпадают." });
    pwBusy = true;
    try {
      await api.changeMasterPassword(current, next);
      current = next = next2 = "";
      toast("Мастер-пароль изменён. Другие Mac спросят его при следующей синхронизации.");
    } catch (err) {
      const text = errorText(err);
      pwError = { field: /парол/i.test(text) ? "current" : "next", text };
    } finally {
      pwBusy = false;
    }
  }

  const lastBackup = $derived(parseUtc(info.last_backup));
  // pairing times are unix seconds
  const since = (s: string) => (/^\d+$/.test(s) ? new Date(Number(s) * 1000) : parseUtc(s));
</script>

{#if confirmLogout}
  <Dialog title="Выйти из GitHub?" onClose={() => (confirmLogout = false)}>
    <p>Sandiq забудет токен на этом Mac, и синхронизация остановится, пока вы не войдёте снова. Правки будут копиться здесь.</p>
    {#snippet actions()}
      <button class="btn" data-autofocus onclick={() => (confirmLogout = false)}>Остаться</button>
      <button
        class="btn btn-danger"
        onclick={() => {
          confirmLogout = false;
          run(() => api.githubLogout(), "Вход в GitHub забыт на этом Mac");
        }}>Выйти</button
      >
    {/snippet}
  </Dialog>
{/if}

{#if unpairing}
  <Dialog title="Отключить «{unpairing.name}»?" onClose={() => (unpairing = null)}>
    <p>Расширение больше не сможет подставлять пароли. Подключить его снова можно в любой момент — по шестизначному коду.</p>
    {#snippet actions()}
      <button class="btn" data-autofocus onclick={() => (unpairing = null)}>Оставить</button>
      <button
        class="btn btn-danger"
        onclick={async () => {
          const p = unpairing;
          unpairing = null;
          if (!p) return;
          await run(() => api.unpair(p.client_id), "Расширение отключено");
          pairings = await api.pairings().catch(() => []);
        }}>Отключить</button
      >
    {/snippet}
  </Dialog>
{/if}

<div class="settings">
  <div class="p-head"><h2>Настройки</h2><button class="btn" onclick={onClose}>Готово</button></div>

  <section class="p-section" aria-labelledby="s-sync">
    <h3 id="s-sync">Синхронизация</h3>
    <p class="secondary">{st.error ? "Ошибка: " + st.error : st.text}</p>
    <label for="repo">Приватный репозиторий на GitHub</label>
    <div class="p-row">
      <input
        id="repo"
        placeholder="owner/vault"
        bind:value={repo}
        bind:this={repoInput}
        autocomplete="off"
        spellcheck="false"
        aria-invalid={repoBroken ? "true" : "false"}
        aria-describedby="repo-hint"
      />
      <button class="btn" onclick={() => run(() => api.setRemote(repo.trim()), "Репозиторий сохранён")} disabled={!repo.trim() || repo.trim() === info.remote}>Сохранить</button>
    </div>
    {#if repoBroken}
      <p class="error" id="repo-hint" role="alert">
        <Icon name="alert" /><span>Репозиторий не найден, или у входа в GitHub нет к нему доступа. Проверьте имя или разрешите приложению Sandiq доступ к нему на github.com.</span>
      </p>
    {:else}
      <p class="hint" id="repo-hint">В нём лежат только vault.kdbx и .gitattributes. Репозиторий должен быть приватным.</p>
    {/if}
  </section>

  <section class="p-section" aria-labelledby="s-gh">
    <h3 id="s-gh">Вход в GitHub</h3>
    <div id="s-gh-body">
      {#if info.github_connected && !authBroken}
        <p class="s-line"><Icon name="checkCircle" /><span>Вход выполнен</span>
          <button class="link" onclick={() => (confirmLogout = true)}>Выйти из GitHub…</button></p>
      {:else}
        {#if authBroken}
          <p class="error" role="alert"><Icon name="alert" /><span>Вход в GitHub больше не действует: GitHub не принимает сохранённый токен. Войдите заново — правки на этом Mac никуда не денутся и уйдут при следующей синхронизации.</span></p>
        {/if}
        <GitHubConnect
          clientId={info.github_client_id}
          onConnected={() => {
            toast("Вход в GitHub выполнен");
            onChanged();
            api.syncNow().catch(() => {});
          }}
        />
      {/if}
    </div>
  </section>

  <section class="p-section" aria-labelledby="s-sec">
    <h3 id="s-sec">Блокировка и буфер обмена</h3>
    <div class="s-grid">
      <div>
        <label for="al">Блокировать после бездействия</label>
        <div class="p-row">
          <input
            id="al"
            class="s-num"
            type="number"
            min="0"
            max="1440"
            bind:value={autolock}
            aria-describedby="al-hint"
            onchange={() => autolock !== info.settings.autolock_minutes && apply({ autolock_minutes: autolock }, "al")}
          /><span>мин</span>
          {#if saved === "al"}<span class="s-saved caption" role="status"><Icon name="check" />Сохранено</span>{/if}
        </div>
        <p class="hint" id="al-hint">0 — не блокировать по времени. Сон Mac и блокировка экрана закрывают базу всегда.</p>
      </div>
      <div>
        <label for="cb">Очищать буфер обмена через</label>
        <div class="p-row">
          <input
            id="cb"
            class="s-num"
            type="number"
            min="5"
            max="600"
            bind:value={clipboard}
            onchange={() => clipboard !== info.settings.clipboard_seconds && apply({ clipboard_seconds: clipboard }, "cb")}
          /><span>с</span>
          {#if saved === "cb"}<span class="s-saved caption" role="status"><Icon name="check" />Сохранено</span>{/if}
        </div>
      </div>
    </div>

    {#if info.touch_id_available}
      <label class="check s-check">
        <input
          type="checkbox"
          checked={info.quick_unlock}
          onchange={(e) => run(() => api.setQuickUnlock((e.currentTarget as HTMLInputElement).checked), "Сохранено")}
          aria-describedby="tid-hint"
        />
        Открывать по Touch ID
      </label>
      <p class="hint" id="tid-hint">После перезапуска Mac и раз в 7 дней Sandiq всё равно спросит мастер-пароль, чтобы вы его не забыли.</p>
    {:else}
      <p class="hint">Touch ID на этом Mac недоступен.</p>
    {/if}
  </section>

  <section class="p-section" aria-labelledby="s-mp">
    <h3 id="s-mp">Мастер-пароль</h3>
    <form onsubmit={changePassword} novalidate>
      <label for="mp-cur">Текущий мастер-пароль</label>
      <input
        id="mp-cur"
        type="password"
        bind:value={current}
        autocomplete="current-password"
        aria-invalid={pwError?.field === "current" ? "true" : "false"}
        aria-describedby="mp-cur-msg"
      />
      {#if pwError?.field === "current"}<p class="error" id="mp-cur-msg" role="alert"><Icon name="alert" /><span>{pwError.text}</span></p>{/if}
      <label for="mp-new">Новый мастер-пароль</label>
      <input
        id="mp-new"
        type="password"
        bind:value={next}
        autocomplete="new-password"
        aria-invalid={pwError?.field === "next" ? "true" : "false"}
        aria-describedby="mp-new-msg"
      />
      {#if pwError?.field === "next"}
        <p class="error" id="mp-new-msg" role="alert"><Icon name="alert" /><span>{pwError.text}</span></p>
      {:else}
        <p class="hint" id="mp-new-msg">Не меньше 5 случайных слов или 16 символов.</p>
      {/if}
      <label for="mp-new2">Новый мастер-пароль ещё раз</label>
      <input
        id="mp-new2"
        type="password"
        bind:value={next2}
        autocomplete="new-password"
        aria-invalid={pwError?.field === "next2" ? "true" : "false"}
        aria-describedby="mp-new2-msg"
      />
      {#if pwError?.field === "next2"}<p class="error" id="mp-new2-msg" role="alert"><Icon name="alert" /><span>{pwError.text}</span></p>{/if}
      <div class="p-actions">
        <button class="btn" type="submit" aria-busy={pwBusy}>
          {#if pwBusy}<Icon name="spinner" cls="spin" />Меняю…{:else}Сменить мастер-пароль{/if}
        </button>
      </div>
      <p class="hint">Новый пароль запишите на бумагу сразу — старый перестанет открывать базу и копии, сделанные после смены.</p>
    </form>
  </section>

  <section class="p-section" aria-labelledby="s-br">
    <h3 id="s-br">Браузеры</h3>
    <p class="secondary">Расширение Sandiq для Chrome и Edge подключается к приложению через Native Messaging.</p>
    <div class="p-actions">
      <button class="btn" onclick={() => run(() => api.installBrowserHost(), "Готово: браузеры найдут Sandiq")}>Зарегистрировать в браузерах</button>
    </div>
    {#if !pairings.length}
      <p class="hint">Подключённых расширений нет.</p>
    {:else}
      <ul class="s-list" aria-label="Подключённые расширения">
        {#each pairings as p (p.client_id)}
          <li>
            <span class="grow">{p.name}</span>
            {#if since(p.created)}<span class="caption secondary">с {dateLong(since(p.created)!)}</span>{/if}
            <button class="btn btn-plain btn-danger" onclick={() => (unpairing = p)}>Отключить…</button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section class="p-section" aria-labelledby="s-bk">
    <h3 id="s-bk">Резервная копия</h3>
    <p class="secondary">
      Копия файла на флешку с проверкой, что она открывается.
      {#if lastBackup}Последняя — {dateLong(lastBackup)}.{:else}Копий ещё не было.{/if}
    </p>
    {#if backupPath ?? info.last_backup_path}<p class="hint mono s-path">{backupPath ?? info.last_backup_path}</p>{/if}
    {#if backupError}
      <p class="error" role="alert"><Icon name="alert" /><span>Копия не сохранена: {backupError}</span></p>
    {:else if backupPath}
      <p class="s-line" role="status"><Icon name="checkCircle" /><span>Копия сохранена и проверена: она открывается.</span></p>
    {/if}
    <div class="p-actions">
      <button class="btn" onclick={backup} aria-busy={backupBusy} disabled={backupBusy}>
        {#if backupBusy}<Icon name="spinner" cls="spin" />Сохраняю и проверяю…{:else}<Icon name="drive" />{backupError ? "Попробовать ещё раз…" : "Сохранить копию…"}{/if}
      </button>
    </div>
  </section>

  <section class="p-section" aria-labelledby="s-dev">
    <h3 id="s-dev">Этот Mac</h3>
    <label for="dev">Имя в истории синхронизации</label>
    <div class="p-row">
      <input
        id="dev"
        bind:value={device}
        autocomplete="off"
        onchange={() => device.trim() && device.trim() !== info.device_name && apply({ device_name: device.trim() }, "dev")}
      />
      {#if saved === "dev"}<span class="s-saved caption" role="status"><Icon name="check" />Сохранено</span>{/if}
    </div>
    <p class="hint">Файл базы:</p>
    <p class="hint mono s-path">{info.db_file}</p>
  </section>
</div>

<style>
  .settings {
    max-width: 620px;
  }
  .s-line {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-3);
  }
  .s-line :global(.ico) {
    color: var(--success);
  }
  .s-line .link {
    margin-left: var(--space-2);
  }
  .s-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: 0 var(--space-6);
  }
  .s-num {
    width: 96px;
    flex: none !important;
  }
  .s-check {
    margin-top: var(--space-4);
  }
  .s-list {
    margin-top: var(--space-3);
    border-top: 1px solid var(--line-divider);
  }
  .s-list li {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-height: 40px;
    border-bottom: 1px solid var(--line-divider);
  }
  .s-saved {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--success);
  }
  .s-path {
    overflow-wrap: anywhere;
  }
</style>
