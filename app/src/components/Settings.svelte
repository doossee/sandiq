<script lang="ts">
  import { onMount, tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type AppInfo, type CliStatus, type Pairing, type Status, type VaultsList, type VaultSummary } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import { dateLong, parseUtc } from "../lib/format";
  import { isMac, isWindows, shortcutsTaken } from "../lib/platform";
  import GitHubConnect from "./GitHubConnect.svelte";
  import Import from "./Import.svelte";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";
  import PasswordAids from "./PasswordAids.svelte";
  import AddVault from "./AddVault.svelte";
  import { vaultTile, vaultLetter, noteAfterReload, takeNoteAfterReload } from "../lib/vaults";
  import { keyState } from "../lib/keystate.svelte";
  import { updates, updateActions, checkUpdates } from "../lib/update.svelte";

  let {
    info,
    status = null,
    focusOn = null,
    onChanged,
  }: {
    info: AppInfo;
    status?: Status | null;
    focusOn?: "github" | "repo" | "import" | "vaults" | null;
    onChanged: () => void;
  } = $props();

  type Tab = "general" | "sync" | "master" | "browsers" | "terminal" | "backup" | "import";
  const TABS: { id: Tab; label: string; icon: string; tile: string }[] = [
    { id: "general", label: "Основные", icon: "sliders", tile: "t-gray" },
    { id: "sync", label: "Синхронизация", icon: "sync", tile: "t-blue" },
    { id: "master", label: "Мастер-пароль", icon: "key", tile: "t-orange" },
    { id: "browsers", label: "Браузеры", icon: "globe", tile: "t-indigo" },
    { id: "terminal", label: "Терминал", icon: "terminal", tile: "t-gray" },
    { id: "backup", label: "Копии", icon: "drive", tile: "t-green" },
    { id: "import", label: "Импорт", icon: "import", tile: "t-purple" },
  ];
  let tab = $state<Tab>("general");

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
  // a new sign-in is under way: the old "sign-in no longer works" is not repeated over it
  let ghActive = $state(false);
  let repoInput = $state<HTMLInputElement>();

  let repo = $state("");
  let autolock = $state(10);
  let clipboard = $state(30);
  let device = $state("");
  let pairings = $state<Pairing[]>([]);
  let current = $state("");
  let showMp = $state(false);
  const mpKeys = keyState();
  let next = $state("");
  let next2 = $state("");
  let pwError = $state<{ field: "current" | "next" | "next2"; text: string } | null>(null);
  // the outcome of the last password change stays in the tab
  let pwChangedAt = $state<Date | null>(null);
  // an error of a settings action shows in the sheet, not in a toast under it
  let sheetError = $state("");
  $effect(() => {
    void tab;
    sheetError = "";
  });
  const repoChanged = $derived(!!repo.trim() && repo.trim() !== (info.remote ?? ""));
  const saveRepo = () => run(() => api.setRemote(repo.trim()), "Репозиторий сохранён");
  let pwBusy = $state(false);
  let unpairing = $state<Pairing | null>(null);

  // the `sandiq` command that comes with the app
  let cli = $state<CliStatus | null>(null);
  let cliBusy = $state(false);
  $effect(() => {
    if (tab === "terminal" && !cli) api.cliStatus().then((c) => (cli = c), () => {});
  });
  async function cliChange(install: boolean) {
    if (cliBusy) return;
    cliBusy = true;
    try {
      cli = install ? await api.cliInstall() : await api.cliRemove();
      sheetError = "";
      toast(install ? "Команда sandiq установлена" : "Команда sandiq убрана");
    } catch (e) {
      const text = errorText(e);
      if (text !== "Отменено") sheetError = text;
    } finally {
      cliBusy = false;
    }
  }

  // several vaults: rename, remove, add
  let vaults = $state<VaultsList | null>(null);
  let renaming = $state<string | null>(null);
  let newName = $state("");
  let removing = $state<VaultSummary | null>(null);
  let removeTyped = $state("");
  let removeBusy = $state(false);
  let showAddVault = $state(false);
  const loadVaults = () => api.vaultsList().then((v) => (vaults = v), () => {});
  $effect(() => {
    if (tab === "general" && !vaults) loadVaults();
  });
  function vaultWhere(v: VaultSummary): string {
    if (!v.initialized) return "не создана";
    if (!v.repo) return "только на этом компьютере";
    return v.branch && v.branch !== "main" ? `${v.repo}, ветка ${v.branch}` : v.repo;
  }
  async function startRename(v: VaultSummary) {
    renaming = v.id;
    newName = v.name;
    await tick();
    const el = document.getElementById("vn-" + v.id) as HTMLInputElement | null;
    el?.focus();
    el?.select();
  }
  async function finishRename(v: VaultSummary) {
    const name = newName.trim();
    if (renaming !== v.id) return;
    renaming = null;
    if (!name || name === v.name) return;
    await run(() => api.vaultRename(v.id, name), "База переименована");
    loadVaults();
  }
  async function removeVault() {
    const v = removing;
    if (!v || removeBusy) return;
    removeBusy = true;
    const text = `База «${v.name}» убрана с этого компьютера`;
    // removing the open vault switches to the main one and the page reloads
    if (v.id === vaults?.current) noteAfterReload(text);
    try {
      await api.vaultRemove(v.id);
      removing = null;
      sheetError = "";
      toast(text);
      onChanged();
      loadVaults();
    } catch (e) {
      takeNoteAfterReload();
      sheetError = errorText(e);
      removing = null;
    } finally {
      removeBusy = false;
    }
  }

  onMount(async () => {
    repo = info.remote ?? "";
    autolock = info.settings.autolock_minutes;
    clipboard = info.settings.clipboard_seconds;
    device = info.device_name;
    pairings = await api.pairings().catch(() => []);
    if (focusOn === "import") {
      tab = "import";
    } else if (focusOn === "vaults") {
      await loadVaults();
      await tick();
      const head = document.getElementById("s-vaults");
      head?.scrollIntoView({ block: "start" });
      document.querySelector<HTMLElement>("#s-vaults-list button")?.focus();
    } else if (focusOn) {
      tab = "sync";
      await tick();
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
      sheetError = "";
    } catch (e) {
      sheetError = errorText(e);
    }
  }

  async function run(fn: () => Promise<unknown>, ok: string) {
    try {
      await fn();
      sheetError = "";
      toast(ok);
      onChanged();
    } catch (e) {
      sheetError = errorText(e);
    }
  }

  // names where it registered: the browser you use must be among them
  async function registerBrowsers() {
    try {
      const names = await api.installBrowserHost();
      sheetError = "";
      toast(`Готово: Sandiq зарегистрирован в ${names.join(", ")}. Если браузер открыт, нажмите «Повторить» в окне расширения.`, "info", 8000);
      onChanged();
    } catch (e) {
      sheetError = errorText(e);
    }
  }

  // Touch ID is switched on only with the master password
  let touchAsk = $state(false);
  let touchPassword = $state("");
  let touchError = $state("");
  let touchOn = $state(false);
  $effect(() => {
    touchOn = info.quick_unlock;
  });
  async function changeQuickUnlock(e: Event) {
    const box = e.currentTarget as HTMLInputElement;
    if (box.checked) {
      box.checked = false;
      touchPassword = "";
      touchError = "";
      touchAsk = true;
      return;
    }
    await run(() => api.setQuickUnlock(false), `${bio} выключен`);
    touchOn = false;
  }
  async function confirmTouchId(e?: Event) {
    e?.preventDefault();
    try {
      await api.setQuickUnlock(true, touchPassword);
      touchPassword = "";
      touchAsk = false;
      touchOn = true;
      toast(`${bio} включён`);
      onChanged();
    } catch (err) {
      touchError = errorText(err);
    }
  }
  const keysTaken = $derived(shortcutsTaken(info.shortcuts));
  // "Touch ID" or "Windows Hello"; the computer's name in the 7-day note
  const bio = $derived(info.biometry_name ?? "Touch ID");
  const thisComputer = isMac ? "Mac" : "компьютера";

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

  let phoneBusy = $state(false);
  // the folders a person knows by name instead of "Library/Mobile Documents/…"
  const phonePlace = (f: string) => f.replace(/^.*\/com~apple~CloudDocs\//, "iCloud Drive/");
  async function phoneOn(choose: boolean) {
    if (phoneBusy) return;
    let dir: string | null = null;
    if (choose) {
      const d = await open({ directory: true, title: "Папка, которую видно с телефона" });
      if (typeof d !== "string") return;
      dir = d;
    }
    phoneBusy = true;
    await run(() => api.phoneOn(dir), "Копия для телефона готова");
    phoneBusy = false;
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
      showMp = false;
      pwChangedAt = new Date();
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

{#if touchAsk}
  <Dialog title={`Включить ${bio}?`} onClose={() => (touchAsk = false)}>
    <p>Введите мастер-пароль: {bio} будет открывать базу вместо него.</p>
    <form id="tid-form" onsubmit={confirmTouchId}>
      <label class="sr-only" for="tid-pw">Мастер-пароль</label>
      <input id="tid-pw" type="password" bind:value={touchPassword} autocomplete="current-password" placeholder="Мастер-пароль" data-autofocus aria-describedby="tid-err" />
      <p class="error caption" id="tid-err" role="alert">{touchError}</p>
    </form>
    {#snippet actions()}
      <button class="btn" onclick={() => (touchAsk = false)}>Отмена</button>
      <button class="btn btn-primary" type="submit" form="tid-form">Включить</button>
    {/snippet}
  </Dialog>
{/if}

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

{#if showAddVault}
  <AddVault {info} onClose={() => (showAddVault = false)} />
{/if}

{#if removing}
  {@const v = removing}
  <Dialog title="Убрать базу «{v.name}» с этого компьютера?" onClose={() => (removing = null)}>
    {#if !v.repo}
      <p>Эта база есть только здесь: её файл удалится вместе со всеми паролями, и вернуть их будет нельзя. Если пароли ещё нужны, сначала сохраните копию.</p>
    {:else if v.only_here}
      <p>Часть изменений ещё не отправлена в {v.repo} — они пропадут. Сначала синхронизируйте базу, если они нужны.</p>
    {:else}
      <p>Файл удалится с этого компьютера. В {v.repo} база останется: подключить её снова можно через «Добавить базу» → «С другого компьютера».</p>
    {/if}
    {#if v.only_here}
      <form id="vr-form" onsubmit={(e) => (e.preventDefault(), removeTyped.trim() === v.name && removeVault())}>
        <label for="vr-name">Чтобы подтвердить, введите «{v.name}»</label>
        <input id="vr-name" data-autofocus bind:value={removeTyped} autocomplete="off" spellcheck="false" />
      </form>
    {/if}
    {#snippet actions()}
      <button class="btn" data-autofocus={!v.only_here || undefined} onclick={() => (removing = null)}>Оставить</button>
      <button class="btn btn-danger" onclick={removeVault} aria-busy={removeBusy} disabled={removeBusy || (v.only_here && removeTyped.trim() !== v.name)}>
        {v.only_here ? "Удалить" : "Убрать"}
      </button>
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
  <div class="tabs" role="tablist" aria-label="Разделы настроек">
    {#each TABS as t (t.id)}
      <button
        role="tab"
        id={"tab-" + t.id}
        aria-selected={tab === t.id}
        aria-controls="tabpanel"
        tabindex={tab === t.id ? 0 : -1}
        onclick={() => (tab = t.id)}
        onkeydown={(e) => {
          const i = TABS.findIndex((x) => x.id === tab);
          if (e.key === "ArrowRight" || e.key === "ArrowLeft") {
            e.preventDefault();
            const j = (i + (e.key === "ArrowRight" ? 1 : TABS.length - 1)) % TABS.length;
            tab = TABS[j].id;
            document.getElementById("tab-" + tab)?.focus();
          }
        }}
      >
        <span class="tile {t.tile}"><Icon name={t.icon} /></span>
        <span>{t.label}</span>
      </button>
    {/each}
  </div>

  <div class="panel" id="tabpanel" role="tabpanel" aria-labelledby={"tab-" + tab}>
    {#if sheetError}
      <p class="error sheet-error" role="alert"><Icon name="alert" /><span>Не получилось: {sheetError}</span></p>
    {/if}
    {#if tab === "general"}
      <div class="group">
        <div class="g-row">
          <label class="g-label wide" for="al">Блокировать после бездействия</label>
          <select id="al" bind:value={autolock} onchange={() => apply({ autolock_minutes: Number(autolock) }, "al")}>
            {#each [1, 2, 5, 10, 15, 30, 60, 0] as m (m)}<option value={m}>{m ? m + " мин" : "Никогда"}</option>{/each}
          </select>
          {#if saved === "al"}<span class="s-saved caption" role="status"><Icon name="check" />Сохранено</span>{/if}
        </div>
        <div class="g-row">
          <label class="g-label wide" for="ls"
            >{isMac ? "Блокировать вместе с экраном Mac" : isWindows ? "Блокировать вместе с экраном (Win+L)" : "Блокировать вместе с экраном"}</label
          >
          <input
            id="ls"
            type="checkbox"
            class="switch"
            checked={info.settings.lock_with_screen}
            onchange={(e) => apply({ lock_with_screen: e.currentTarget.checked }, "ls")}
            aria-describedby="tid-hint"
          />
          {#if saved === "ls"}<span class="s-saved caption" role="status"><Icon name="check" />Сохранено</span>{/if}
        </div>
        <div class="g-row">
          <label class="g-label wide" for="cb">Очищать буфер обмена через</label>
          <select id="cb" bind:value={clipboard} onchange={() => apply({ clipboard_seconds: Number(clipboard) }, "cb")}>
            {#each [15, 30, 45, 60, 90, 120] as c (c)}<option value={c}>{c} с</option>{/each}
          </select>
          {#if saved === "cb"}<span class="s-saved caption" role="status"><Icon name="check" />Сохранено</span>{/if}
        </div>
        {#if info.touch_id_available}
          <div class="g-row">
            <label class="g-label wide" for="tid">Открывать по {bio}</label>
            <input id="tid" type="checkbox" class="switch" checked={touchOn} onchange={changeQuickUnlock} aria-describedby="tid-hint" />
          </div>
        {/if}
      </div>
      <p class="g-foot" id="tid-hint">
        {isMac
          ? "Бездействие — когда вы не трогаете клавиатуру и мышь Mac, в любом приложении. Сон Mac закрывает базу всегда."
          : isWindows
            ? "Бездействие — когда вы не трогаете клавиатуру и мышь, в любом приложении. После сна компьютера база закрывается."
            : "Бездействие — когда вы не трогаете клавиатуру и мышь (GNOME, KDE; на других рабочих столах — когда не пользуетесь Sandiq). После сна компьютера база закрывается."}
        {#if Number(autolock) === 0 && info.settings.lock_with_screen}С «Никогда» база всё равно закроется вместе с экраном{isMac
            ? " Mac"
            : ""}, а он блокируется и сам, когда гаснет после простоя.
        {/if}
        {#if info.touch_id_available}После перезапуска {thisComputer} и раз в 7 дней Sandiq спросит мастер-пароль, даже с {bio}, — чтобы вы его не забыли.{:else if isMac}Touch ID на этом Mac недоступен.{/if}
      </p>
      {#if keysTaken}
        <p class="g-foot warn" role="note">{keysTaken}</p>
      {/if}
      {#if touchOn && info.quick_unlock_mode === "touch-id-gate"}
        <p class="g-foot warn" role="note">
          Эта сборка не подписана Apple, поэтому ключ для Touch ID лежит в обычной связке ключей
          входа, а Touch ID — только проверка внутри Sandiq. Тот, кто знает пароль входа в этот Mac,
          может достать ключ и открыть базу без мастер-пароля. Если это важно — выключите Touch ID.
        </p>
      {/if}
      {#if touchOn && info.quick_unlock_mode === "hello-gate"}
        <p class="g-foot warn" role="note">
          Ключ для Windows Hello лежит в диспетчере учётных данных Windows (только на этом
          компьютере), а Windows Hello — проверка внутри Sandiq. Программа, запущенная под вашей
          учётной записью, может достать ключ и без неё. Если это важно — выключите Windows Hello.
        </p>
      {/if}

      <h3 class="g-head" id="s-vaults">Базы</h3>
      <div class="group" id="s-vaults-list">
        {#each vaults?.vaults ?? [] as v (v.id)}
          <div class="g-row v-row">
            <span class="tile {vaultTile(v.id)} v-tile" aria-hidden="true">{vaultLetter(v.name)}</span>
            {#if renaming === v.id}
              <label class="sr-only" for={"vn-" + v.id}>Название базы</label>
              <input
                id={"vn-" + v.id}
                bind:value={newName}
                maxlength="64"
                autocomplete="off"
                onblur={() => finishRename(v)}
                onkeydown={(e) => {
                  if (e.key === "Enter") (e.preventDefault(), finishRename(v));
                  else if (e.key === "Escape") (e.preventDefault(), e.stopPropagation(), (renaming = null));
                }}
              />
            {:else}
              <span class="g-value">
                {v.name}{#if v.id === vaults?.current}<span class="caption secondary">{" · открыта"}</span>{/if}
                <br /><span class="caption secondary">{vaultWhere(v)}</span>
              </span>
              <span class="g-acts">
                <button class="btn btn-icon" onclick={() => startRename(v)} aria-label="Переименовать «{v.name}»" data-tip="Переименовать"><Icon name="edit" /></button>
                {#if v.id !== "main"}
                  <button class="btn btn-icon" onclick={() => ((removeTyped = ""), (removing = v))} aria-label="Убрать «{v.name}»" data-tip="Убрать с этого компьютера"><Icon name="trash" /></button>
                {/if}
              </span>
            {/if}
          </div>
        {/each}
        <div class="g-row">
          <button class="btn btn-plain" onclick={() => (showAddVault = true)}><Icon name="plus" />Добавить базу…</button>
        </div>
      </div>
      <p class="g-foot">
        Например, личная и рабочая: у каждой свой файл и свой мастер-пароль, открыта одна.
        {#if vaults && vaults.vaults.length > 1}Переключаться — в боковой панели и на экране блокировки.{:else}Можно хранить в том же репозитории — в своей ветке.{/if}
      </p>

      <h3 class="g-head">Этот Mac</h3>
      <div class="group">
        <div class="g-row g-edit">
          <label class="g-label wide" for="dev">Имя в истории синхронизации</label>
          <input
            id="dev"
            bind:value={device}
            autocomplete="off"
            onchange={() => device.trim() && device.trim() !== info.device_name && apply({ device_name: device.trim() }, "dev")}
          />
          {#if saved === "dev"}<span class="s-saved caption" role="status"><Icon name="check" />Сохранено</span>{/if}
        </div>
        <div class="g-row">
          <span class="g-label wide">Файл базы</span>
          <span class="g-value caption mono secondary selectable path">{info.db_file}</span>
        </div>
      </div>

      <h3 class="g-head">Обновления</h3>
      <div class="group">
        <div class="g-row">
          <span class="g-label wide">Sandiq {info.version}</span>
          {#if updates.available && !info.updates_unsupported}
            <button class="btn" onclick={() => updateActions.requestInstall?.()} aria-busy={updates.installing} disabled={updates.installing}>
              {#if updates.installing}<Icon name="spinner" cls="spin" />Скачиваю{updates.progress != null ? ` ${updates.progress}%` : "…"}{:else}Обновить до {updates.available}{/if}
            </button>
          {:else if !info.updates_unsupported}
            <button class="btn btn-plain" onclick={checkUpdates} aria-busy={updates.checking} disabled={updates.checking}>
              {#if updates.checking}<Icon name="spinner" cls="spin" />Проверяю…{:else}Проверить{/if}
            </button>
          {/if}
        </div>
        {#if !info.updates_unsupported}
          <div class="g-row">
            <label class="g-label wide" for="upd">Проверять раз в день</label>
            <input id="upd" type="checkbox" class="switch" checked={info.check_updates} onchange={(e) => apply({ check_updates: e.currentTarget.checked }, "upd")} aria-describedby="upd-hint" />
            {#if saved === "upd"}<span class="s-saved caption" role="status"><Icon name="check" />Сохранено</span>{/if}
          </div>
        {/if}
      </div>
      {#if updates.error}
        <p class="error" id="upd-hint" role="alert"><Icon name="alert" /><span>{updates.error}</span></p>
      {:else}
        <p class="g-foot" id="upd-hint" role="status">
          {#if info.updates_unsupported === "source"}
            Эта копия собрана из исходников: обновления выключены, чтобы не заменить её сборкой проекта. Новую версию соберите так же.
          {:else if info.updates_unsupported === "package"}
            Sandiq установлен пакетом .deb или .rpm — новую версию ставьте так же, пакетом с GitHub.
          {:else if info.updates_unsupported === "unsigned"}
            В этой сборке обновления выключены: она собрана без ключа подписи обновлений.
          {:else if updates.available}
            Доступна версия {updates.available}. Sandiq скачает её, проверит подпись, сохранит базу и перезапустится.
            <button class="link" onclick={() => api.githubOpen("releases").catch(() => {})}>Что нового<Icon name="external" /></button>
          {:else if updates.checked}
            Установлена последняя версия (проверено в {updates.checked.toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" })}).
          {:else}
            Новая версия ставится только по вашей кнопке. Обновление подписано: файл с чужой подписью не установится.
          {/if}
        </p>
      {/if}
    {:else if tab === "sync"}
      <div class="status-line">
        {#if authBroken || repoBroken}
          <!-- the cause and the fix stand below, at the place where it is fixed: no second copy of the error here -->
          <Icon name="alert" cls="is-danger" /><span>Синхронизация остановлена: {authBroken ? "нужен вход в GitHub" : "репозиторий не найден"}</span>
        {:else if st.error}
          <Icon name="alert" cls="is-danger" /><span>Ошибка: {st.error}</span>
        {:else if st.offline}
          <Icon name="offline" cls="is-warning" /><span>{st.text}</span>
        {:else if st.remote === false}
          <Icon name="sync" /><span>{st.text}</span>
        {:else}
          <Icon name="checkCircle" cls="is-success" /><span>{st.text}</span>
        {/if}
      </div>
      <div class="group">
        <div class="g-row g-edit" data-invalid={repoBroken}>
          <label class="g-label" for="repo">Репозиторий</label>
          <input
            id="repo"
            class="mono"
            placeholder="owner/vault"
            bind:value={repo}
            bind:this={repoInput}
            autocomplete="off"
            spellcheck="false"
            aria-invalid={repoBroken ? "true" : "false"}
            aria-describedby="repo-hint"
            onkeydown={(e) => {
              if (e.key === "Enter" && repoChanged) saveRepo();
            }}
          />
          <!-- no grey button: «Сохранить» is here only when there is a new name to save -->
          {#if repoChanged}<button class="btn" onclick={saveRepo}>Сохранить</button>{/if}
        </div>
      </div>
      {#if repoBroken}
        <p class="error" id="repo-hint" role="alert">
          <Icon name="alert" /><span>Репозиторий не найден, или у входа в GitHub нет к нему доступа. Проверьте имя или разрешите {info.github_app && !info.github_client_id ? `приложению ${info.github_app.name}` : "вашему приложению GitHub"} доступ к нему на github.com.</span>
        </p>
        {#if info.github_connected && !authBroken}
          <div class="repo-acts">
            <button class="btn btn-plain" onclick={() => api.githubOpen(info.github_client_id || !info.github_app ? "apps" : "install").catch(() => {})}>
              <Icon name="external" />Разрешить доступ на github.com
            </button>
            <button class="btn btn-plain" onclick={() => api.syncNow().catch(() => {}).finally(onChanged)}>Проверить снова</button>
          </div>
        {/if}
      {:else}
        <p class="g-foot" id="repo-hint">Приватный репозиторий на GitHub. В нём лежат только vault.kdbx и .gitattributes.</p>
      {/if}

      <h3 class="g-head" id="s-gh">Вход в GitHub</h3>
      <div id="s-gh-body">
        <!-- a sign-in under way stays on screen even when the status changes under it -->
        {#if info.github_connected && !authBroken && !ghActive}
          <div class="group">
            <div class="g-row">
              <span class="tile t-green"><Icon name="check" /></span>
              <span class="g-value">Вход выполнен</span>
              <button class="btn btn-plain" onclick={() => (confirmLogout = true)}>Выйти…</button>
            </div>
          </div>
        {:else}
          {#if authBroken && !ghActive}
            <p class="error" role="alert"><Icon name="alert" /><span>Вход в GitHub больше не действует: GitHub не принимает сохранённый токен. Войдите заново — правки на этом Mac никуда не денутся и уйдут при следующей синхронизации.</span></p>
          {/if}
          <GitHubConnect
            clientId={info.github_client_id}
            app={info.github_app}
            repo={info.remote}
            bind:active={ghActive}
            onConnected={() => {
              toast("Вход в GitHub выполнен");
              onChanged();
              api.syncNow().catch(() => {});
            }}
          />
        {/if}
      </div>

      <h3 class="g-head">Телефон</h3>
      <div class="group">
        {#if info.phone.file}
          <div class="g-row">
            <span class="tile t-green"><Icon name="check" /></span>
            <span class="g-value caption mono selectable path">{phonePlace(info.phone.file)}</span>
            <button class="btn btn-plain" onclick={() => run(() => api.phoneOff(), "Копия для телефона выключена, файл остался на месте")}>Выключить</button>
          </div>
        {:else}
          <div class="g-row">
            <span class="g-label wide">Копия базы для телефона</span>
            {#if info.phone.icloud}
              <button class="btn btn-plain" onclick={() => phoneOn(true)} disabled={phoneBusy}>Другая папка…</button>
              <button class="btn" onclick={() => phoneOn(false)} aria-busy={phoneBusy} disabled={phoneBusy}>Включить в iCloud Drive</button>
            {:else}
              <button class="btn" onclick={() => phoneOn(true)} aria-busy={phoneBusy} disabled={phoneBusy}>Выбрать папку…</button>
            {/if}
          </div>
        {/if}
      </div>
      {#if info.phone.error}
        <p class="error" role="alert"><Icon name="alert" /><span>{info.phone.error}</span></p>
      {:else if info.phone.file}
        <p class="g-foot">Откройте этот файл на телефоне в KeePassium (iPhone) или KeePassDX (Android) тем же мастер-паролем. Правки с телефона попадают в базу, пока она открыта на этом компьютере, а правки отсюда — на телефон.</p>
      {:else}
        <p class="g-foot">Зашифрованный файл в папке, которую видно с телефона. Его открывает приложение KeePassium (iPhone) или KeePassDX (Android) и подставляет пароли; правки идут в обе стороны.</p>
      {/if}
    {:else if tab === "master"}
      {#if pwChangedAt}
        <p class="changed" role="status">
          <Icon name="checkCircle" /><span>Мастер-пароль изменён сегодня в {pwChangedAt.toLocaleTimeString("ru-RU", { hour: "2-digit", minute: "2-digit" })}. Другие компьютеры спросят его при следующей синхронизации.</span>
        </p>
      {/if}
      <form onsubmit={changePassword} novalidate>
        <div class="group">
          <div class="g-row g-edit" data-invalid={pwError?.field === "current"}>
            <label class="g-label wide" for="mp-cur">Текущий</label>
            <input id="mp-cur" type={showMp ? "text" : "password"} onkeydown={mpKeys.onkey} placeholder="нынешний мастер-пароль" bind:value={current} autocomplete="current-password" aria-invalid={pwError?.field === "current" ? "true" : "false"} aria-describedby="mp-msg" />
          </div>
          <div class="g-row g-edit" data-invalid={pwError?.field === "next"}>
            <label class="g-label wide" for="mp-new">Новый</label>
            <input id="mp-new" type={showMp ? "text" : "password"} onkeydown={mpKeys.onkey} placeholder="5+ случайных слов или 16+ символов" bind:value={next} autocomplete="new-password" aria-invalid={pwError?.field === "next" ? "true" : "false"} aria-describedby="mp-msg mp-rule" />
            <PasswordAids keys={mpKeys.state} bind:show={showMp} what="пароли" />
          </div>
          <div class="g-row g-edit" data-invalid={pwError?.field === "next2"}>
            <label class="g-label wide" for="mp-new2">Новый ещё раз</label>
            <input id="mp-new2" type={showMp ? "text" : "password"} onkeydown={mpKeys.onkey} placeholder="повторите новый" bind:value={next2} autocomplete="new-password" aria-invalid={pwError?.field === "next2" ? "true" : "false"} aria-describedby="mp-msg" />
          </div>
        </div>
        {#if pwError}
          <p class="error" id="mp-msg" role="alert"><Icon name="alert" /><span>{pwError.text}</span></p>
        {/if}
        <p class="g-foot" id="mp-rule">Новый — не меньше 5 случайных слов или 16 символов. Запишите его на бумагу сразу: старый перестанет открывать базу и копии, сделанные после смены.</p>
        <div class="p-actions end">
          <button class="btn" type="submit" aria-busy={pwBusy}>
            {#if pwBusy}<Icon name="spinner" cls="spin" />Меняю…{:else}Сменить мастер-пароль{/if}
          </button>
        </div>
      </form>
    {:else if tab === "browsers"}
      <div class="group">
        {#each pairings as p (p.client_id)}
          <div class="g-row">
            <span class="tile t-indigo"><Icon name="globe" /></span>
            <span class="g-value">{p.name}{#if since(p.created)}<span class="caption secondary"> · с {dateLong(since(p.created)!)}</span>{/if}</span>
            <button class="btn btn-plain btn-danger" onclick={() => (unpairing = p)}>Отключить…</button>
          </div>
        {:else}
          <div class="g-row"><span class="g-value secondary">Подключённых расширений нет</span></div>
        {/each}
      </div>
      <p class="g-foot">Расширение Sandiq для Chrome и Edge подключается к приложению через Native Messaging и подтверждается шестизначным кодом.</p>
      <div class="p-actions end">
        <button class="btn" onclick={registerBrowsers}>Зарегистрировать в браузерах</button>
      </div>
    {:else if tab === "terminal"}
      <div class="group">
        <div class="g-row">
          <span class="tile t-gray"><Icon name="terminal" /></span>
          <span class="g-value">
            Команда <span class="mono">sandiq</span>
            {#if cli?.supported}
              <span class="caption secondary"
                ><br />{#if cli.state === "yes"}Установлена: <span class="mono path selectable">{cli.path}</span>{#if !cli.on_path} — откройте новое окно терминала{/if}{:else if cli.state === "outdated"}Установлена копия от прошлой версии приложения{:else if cli.state === "other"}В <span class="mono path selectable">{cli.path}</span> уже есть другая программа sandiq — например, поставленная вручную{:else}Не установлена{/if}</span
              >
            {:else if cli}
              <span class="caption secondary"><br />{isMac ? "В этой сборке Sandiq её нет" : "На Windows она скачивается отдельно"}</span>
            {/if}
          </span>
          {#if cli?.supported}
            {#if cli.state === "yes"}
              <button class="btn btn-plain btn-danger" onclick={() => cliChange(false)} disabled={cliBusy}>Убрать</button>
            {:else}
              <button class="btn" onclick={() => cliChange(true)} aria-busy={cliBusy} disabled={cliBusy}>
                {#if cliBusy}<Icon name="spinner" cls="spin" />Устанавливаю…{:else}{cli.state === "other" ? "Заменить" : cli.state === "outdated" ? "Обновить" : "Установить"}{/if}
              </button>
            {/if}
          {:else if cli}
            <button class="btn" onclick={() => run(() => api.githubOpen("releases"), "Открываю страницу выпусков")}>Скачать…</button>
          {/if}
        </div>
      </div>
      <p class="g-foot">
        {#if cli?.supported && isMac}Команда — ссылка на приложение и обновляется вместе с ним. macOS один раз спросит пароль администратора: папка /usr/local/bin общая для всех программ.{:else if cli?.supported && isWindows}Команда — копия в папке вашей учётной записи, обновляется вместе с приложением. Папка добавлена в PATH: команда появится в новых окнах терминала.{:else if cli?.supported}Команда обновляется вместе с приложением.{:else}Архив <span class="mono">sandiq-cli_…_windows-x64.zip</span> — на странице выпусков Sandiq.{/if}
        База та же, что в приложении, и открывается тем же мастер-паролем.
      </p>
      <div class="group examples">
        <div class="g-row"><span class="mono selectable">sandiq run -- npm start</span><span class="caption secondary">запустить проект с его секретами</span></div>
        <div class="g-row"><span class="mono selectable">sandiq env import .env myapp/dev</span><span class="caption secondary">перенести .env в базу</span></div>
        <div class="g-row"><span class="mono selectable">sandiq get github.com -c</span><span class="caption secondary">скопировать пароль</span></div>
        <div class="g-row"><span class="mono selectable">sandiq --help</span><span class="caption secondary">все команды</span></div>
      </div>
    {:else if tab === "import"}
      <Import {onChanged} />
    {:else}
      <div class="group">
        <div class="g-row">
          <span class="tile t-green"><Icon name="drive" /></span>
          <span class="g-value">
            {#if lastBackup}Последняя копия — {dateLong(lastBackup)}{:else}Копий ещё не было{/if}
            {#if backupPath ?? info.last_backup_path}<span class="caption secondary mono path selectable"><br />{backupPath ?? info.last_backup_path}</span>{/if}
          </span>
          <button class="btn" onclick={backup} aria-busy={backupBusy} disabled={backupBusy}>
            {#if backupBusy}<Icon name="spinner" cls="spin" />Сохраняю и проверяю…{:else}{backupError ? "Ещё раз…" : "Сохранить копию…"}{/if}
          </button>
        </div>
      </div>
      {#if backupError}
        <p class="error" role="alert"><Icon name="alert" /><span>Копия не сохранена: {backupError}</span></p>
      {:else if backupPath}
        <p class="g-foot ok" role="status"><Icon name="checkCircle" cls="is-success" />Копия сохранена и проверена: она открывается.</p>
      {/if}
      <p class="g-foot">Копия файла на флешку с проверкой, что она открывается тем же мастер-паролем. Sandiq напоминает о копии раз в неделю.</p>
    {/if}
  </div>
</div>

<style>
  .sheet-error {
    margin: 0 0 var(--s-3);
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
  .tabs {
    display: flex;
    justify-content: center;
    gap: 2px;
    margin: 0 calc(var(--s-5) * -1) var(--s-4);
    padding: 0 var(--s-3) var(--s-3);
    border-bottom: 1px solid var(--separator);
  }
  .tabs button {
    display: grid;
    justify-items: center;
    gap: 4px;
    min-width: 84px;
    padding: 6px var(--s-2);
    border: 0;
    border-radius: var(--r-m);
    background: transparent;
    color: var(--label-2);
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
    font-weight: var(--w-medium);
  }
  .tabs button:hover {
    background: var(--fill-1);
  }
  .tabs button[aria-selected="true"] {
    background: var(--fill-2);
    color: var(--label);
  }
  .examples {
    margin-top: var(--s-3);
  }
  .examples .g-row {
    justify-content: space-between;
    flex-wrap: wrap;
    column-gap: var(--s-4);
    row-gap: 0;
  }
  .examples .mono {
    font-size: var(--t-caption);
  }
  .tabs .tile {
    width: 26px;
    height: 26px;
    border-radius: 7px;
  }
  .panel {
    min-height: 300px;
  }
  .g-label.wide {
    flex-basis: auto;
    flex: 1;
    color: var(--label);
  }
  .g-row > select {
    flex: none;
  }
  .g-row > input:not(.switch) {
    flex: 1;
    min-width: 0;
  }
  .status-line {
    display: flex;
    align-items: flex-start;
    gap: var(--s-2);
    margin: 0 var(--s-1) var(--s-3);
  }
  .status-line :global(.ico) {
    margin-top: 1px;
  }
  .s-saved {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--success);
  }
  .path {
    overflow-wrap: anywhere;
  }
  .v-row {
    padding-left: var(--s-3);
  }
  .v-row + .v-row::before,
  .v-row + .g-row::before {
    left: 44px;
  }
  .v-tile {
    font-size: 12px;
    font-weight: var(--w-bold);
  }
  #vr-form {
    display: grid;
    gap: var(--s-1);
    margin-top: var(--s-3);
  }
  .end {
    justify-content: flex-end;
  }
  .ok {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
  .repo-acts {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s-2);
    margin-top: calc(var(--s-1) * -1);
  }
</style>
