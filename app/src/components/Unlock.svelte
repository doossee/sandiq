<script lang="ts">
  import { onMount, tick, untrack } from "svelte";
  import { api, errorText, type AppInfo } from "../lib/api";
  import { plural } from "../lib/format";
  import { isMac, keys } from "../lib/platform";
  import { openVaultMenu, vaultTile, vaultLetter } from "../lib/vaults";
  import Icon from "./Icon.svelte";
  import AddVault from "./AddVault.svelte";

  let {
    info,
    source = null,
    request = 0,
    onDone,
  }: {
    info: AppInfo;
    source?: "quick" | "type" | "browser" | null;
    /** grows with every unlock request from outside (⌥Space, ⇧⌥Space, the browser) */
    request?: number;
    onDone: () => void;
  } = $props();

  let password = $state("");
  let error = $state<"wrong" | "empty" | string | null>(null);
  let busy = $state(false);
  let show = $state(false);
  let caps = $state(false);
  let layout = $state<"ru" | "en" | null>(null);
  let input = $state<HTMLInputElement>();
  let vaultBtn = $state<HTMLButtonElement>();
  let showAddVault = $state(false);

  function vaultMenu() {
    if (vaultBtn && !busy) openVaultMenu(vaultBtn, { add: () => (showAddVault = true) });
  }

  const touchUsable = $derived(info.quick_unlock && info.touch_id_available && info.quick_unlock_usable);
  const touchExpired = $derived(info.quick_unlock && info.touch_id_available && !info.quick_unlock_usable);

  // what happens after the unlock, when it was asked for from outside
  const next = $derived.by(() => {
    if (source === "quick") return `Окно поиска (${keys("⌥Space")}) откроется само`;
    if (source === "type") return `Окно ввода (${keys("⇧⌥Space")}) откроется само`;
    if (source === "browser") return "Браузер ждёт — расширение продолжит само";
    return null;
  });

  // why it is locked: shown also under a shortcut's request, so that a lock
  // with the screen or by the timer is not a mystery
  const reason = $derived.by(() => {
    const m = info.settings.autolock_minutes;
    switch (info.lock_reason) {
      case "inactivity":
        return `Заблокирован после ${m} ${plural(m, "минуты", "минут", "минут")} без действий`;
      case "sleep":
        return `Заблокирован, когда ${isMac ? "Mac" : "компьютер"} ушёл в сон`;
      case "screen-locked":
        return `Заблокирован вместе с экраном${isMac ? " Mac" : ""}`;
      case "manual":
        return "Заблокирован вручную";
      case "update":
        return "Устанавливаю обновление — Sandiq сейчас перезапустится";
      default:
        return "Введите мастер-пароль, чтобы открыть базу";
    }
  });

  const dbName = $derived(info.db_file.split(/[\\/]/).pop() ?? info.db_file);
  const remoteText = $derived(info.remote ? info.remote.replace(/^https?:\/\//, "").replace(/\.git$/, "") : null);

  async function focusInput(select = false) {
    await tick();
    input?.focus();
    if (select) input?.select();
  }

  // ⌥Space / ⇧⌥Space: the app itself opens their window after the unlock
  function finish() {
    password = "";
    onDone();
  }

  async function unlock(e?: Event) {
    e?.preventDefault();
    if (busy) return;
    if (!password) {
      error = "empty";
      focusInput();
      return;
    }
    busy = true;
    error = null;
    try {
      await api.unlock(password);
      finish();
    } catch (err) {
      const text = errorText(err);
      error = /парол|password|key/i.test(text) ? "wrong" : text;
      busy = false;
      // keep what was typed and select it: the next keystroke replaces it,
      // but a single typo can still be fixed (input re-enabled before focus)
      focusInput(true);
      return;
    }
    busy = false;
  }

  async function touchId() {
    if (busy) return;
    busy = true;
    error = null;
    try {
      await api.unlockTouchId();
      finish();
    } catch (err) {
      const text = errorText(err);
      // closing the system Touch ID prompt is a choice, not an error
      error = /отмен|cancel/i.test(text) ? null : text;
      busy = false;
      // the stored key may be gone now: the page stops offering Touch ID
      if (error) onDone();
      focusInput();
      return;
    }
    busy = false;
  }

  // a typed password does not wait in the field forever
  let idleTimer: ReturnType<typeof setTimeout> | undefined;
  function armIdleClear() {
    clearTimeout(idleTimer);
    idleTimer = setTimeout(() => {
      if (busy) return;
      password = "";
      show = false;
      if (error && error !== "empty") error = null;
    }, 60_000);
  }
  $effect(() => {
    void password;
    if (password) armIdleClear();
    return () => clearTimeout(idleTimer);
  });

  function onKey(e: KeyboardEvent) {
    if (e.getModifierState) caps = e.getModifierState("CapsLock");
    if (e.key && e.key.length === 1 && /[a-zA-Zа-яА-ЯёЁ]/.test(e.key)) layout = /[а-яА-ЯёЁ]/.test(e.key) ? "ru" : "en";
  }

  function toggleShow() {
    show = !show;
    input?.focus();
  }

  const errorMessage = $derived.by(() => {
    if (!error) return "";
    if (error === "empty") return "Введите мастер-пароль.";
    if (error === "wrong") {
      if (layout === "ru") return "Пароль не подошёл. Сейчас включена русская раскладка — проверьте её.";
      if (caps) return "Пароль не подошёл. Включён Caps Lock.";
      return "Пароль не подошёл. Проверьте раскладку и Caps Lock. Если пароль точно верный — файл мог повредиться: откройте копию с флешки.";
    }
    return error;
  });

  const pendingWord = (n: number) => `${n} ${plural(n, "изменение ждёт", "изменения ждут", "изменений ждут")}`;

  // Touch ID once when the screen comes up and once more for each request
  // from outside, and only when you are looking at Sandiq: locked in the
  // background (inactivity, sleep), it waits until you open the window instead
  // of asking over whatever app you are working in. One prompt at a time.
  // Locked with the screen while Sandiq is in front, the page still has the
  // focus: it waits until the screen is unlocked ("vault://back" is a request
  // too). A shortcut or a click into the window means somebody is here.
  let touchAsked = false;
  function maybeTouchId(here = false) {
    if (touchAsked || busy || !touchUsable || !document.hasFocus()) return;
    if (info.away && !here) return;
    touchAsked = true;
    touchId();
  }
  $effect(() => {
    if (!request) return;
    untrack(() => {
      // a prompt already on screen answers this request too
      touchAsked = busy;
      maybeTouchId(source === "quick" || source === "type");
    });
  });

  onMount(() => {
    input?.focus();
    maybeTouchId();
    const onFocus = () => maybeTouchId(true);
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  });
</script>

<div class="unlock" data-tauri-drag-region>
  <main class="u-main" data-tauri-drag-region>
    <form class="u-form" onsubmit={unlock} novalidate>
      <div class="appmark" style="--mark:88px" aria-hidden="true">
        <svg viewBox="0 0 16 16"><circle cx="8" cy="6.6" r="2.3" /><path d="M6.9 8.3 6.2 12.4h3.6L9.1 8.3z" /></svg>
      </div>
      <h1 class="u-title">Sandiq заблокирован</h1>
      {#if info.several_vaults}
        <button type="button" class="u-vault" bind:this={vaultBtn} onclick={vaultMenu} aria-haspopup="menu" data-tip="Другая база">
          <span class="tile {vaultTile(info.vault.id)}" aria-hidden="true">{vaultLetter(info.vault.name)}</span>
          <span class="u-vault-name">{info.vault.name}</span>
          <Icon name="chevronUpDown" />
        </button>
      {/if}
      <p class="u-reason secondary">
        <span>{reason}</span>
        {#if next}<span>{next}</span>{/if}
      </p>

      <label class="sr-only" for="mp">Мастер-пароль</label>
      <div class="u-field" class:invalid={!!error} class:busy>
        <input
          id="mp"
          type={show ? "text" : "password"}
          placeholder="Мастер-пароль"
          bind:value={password}
          bind:this={input}
          autocomplete="current-password"
          spellcheck="false"
          aria-invalid={error ? "true" : "false"}
          aria-describedby="u-error u-touch-note"
          disabled={busy}
          onkeydown={onKey}
          oninput={() => {
            if (error === "empty") error = null;
          }}
        />
        {#if caps}<span class="u-hint is-warning" title="Включён Caps Lock"><Icon name="capslock" /><span class="sr-only">Caps Lock</span></span>{/if}
        {#if layout}<span class="u-hint" title="Раскладка клавиатуры">{layout === "ru" ? "RU" : "EN"}</span>{/if}
        <button
          type="button"
          class="u-eye"
          onclick={toggleShow}
          aria-label={show ? "Скрыть пароль" : "Показать пароль"}
          aria-pressed={show}
          data-tip={show ? "Скрыть" : "Показать"}
        >
          <Icon name={show ? "eyeOff" : "eye"} />
        </button>
        <button type="submit" class="u-go" aria-busy={busy} aria-label={busy ? "Открываю" : "Открыть"} data-tip={busy ? "Открываю…" : "Открыть — ↵"}>
          {#if busy}<Icon name="spinner" cls="spin" />{:else}<Icon name="arrowRight" />{/if}
        </button>
      </div>
      <p class="u-error" id="u-error" role="alert">
        {#if errorMessage}<Icon name="alert" /><span>{errorMessage}</span>{/if}
      </p>

      {#if touchUsable}
        <button type="button" class="u-touch" onclick={touchId} disabled={busy}>
          <span class="u-touch-ring"><Icon name="finger" /></span>
          <span class="caption">{info.biometry_name ?? "Touch ID"}</span>
        </button>
      {/if}
      <p class="u-touch-note caption secondary" id="u-touch-note">
        {#if touchExpired}
          <Icon name="finger" /><span
            >После перезапуска {isMac ? "Mac" : "компьютера"} и раз в 7 дней нужен мастер-пароль. Потом снова можно по {info.biometry_name ??
              "Touch ID"}.</span
          >
        {/if}
      </p>
    </form>
  </main>

  <footer class="u-foot">
    <span role="status">
      {#if info.status.error}
        <span class="is-danger sync-text"><Icon name="alert" />Ошибка синхронизации: {info.status.error}</span>
      {:else if info.status.offline}
        <span class="is-warning sync-text"
          ><Icon name="offline" />Нет сети{info.status.pending ? ` — ${pendingWord(info.status.pending)} · сохранены на этом Mac` : ""}</span
        >
      {:else if !info.remote}
        <span class="is-ok sync-text"><Icon name="sync" />Синхронизация не настроена</span>
      {:else}
        <span class="is-ok sync-text"><Icon name="checkCircle" />{info.status.text}</span>
      {/if}
    </span>
    <span class="secondary">{dbName}{remoteText ? " · " + remoteText : ""}</span>
  </footer>
</div>

{#if showAddVault}
  <AddVault {info} onClose={() => ((showAddVault = false), input?.focus())} />
{/if}

<style>
  .unlock {
    display: grid;
    grid-template-rows: minmax(0, 1fr) auto;
    min-height: 100vh;
    background: var(--window);
  }
  :global(html.vibrant) .unlock {
    background: var(--glass);
  }
  .u-main {
    display: grid;
    place-items: center;
    padding: var(--s-12) var(--s-4) var(--s-6);
  }
  .u-form {
    width: min(320px, 100%);
    display: grid;
    justify-items: center;
    gap: var(--s-2);
    text-align: center;
    margin-top: -24px;
  }
  .u-form :global(.appmark) {
    margin-bottom: var(--s-3);
  }
  .u-title {
    font: var(--w-bold) var(--t-title2) / var(--lh-title2) var(--font-display);
  }
  .u-reason {
    display: grid;
    gap: var(--s-1);
    margin-bottom: var(--s-4);
  }
  .u-vault {
    display: inline-flex;
    align-items: center;
    gap: var(--s-2);
    max-width: 100%;
    height: 30px;
    padding: 0 var(--s-2) 0 4px;
    border: 0;
    border-radius: var(--r-pill);
    background: var(--fill-1);
    color: var(--label);
    font-weight: var(--w-semibold);
  }
  .u-vault:hover {
    background: var(--fill-2);
  }
  .u-vault .tile {
    font-size: 12px;
    font-weight: var(--w-bold);
  }
  .u-vault-name {
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .u-vault :global(.ico) {
    color: var(--label-2);
  }
  .u-field {
    display: flex;
    align-items: center;
    gap: 4px;
    width: 100%;
    height: 40px;
    padding: 0 4px 0 var(--s-4);
    border: 1px solid var(--control-border);
    border-radius: var(--r-pill);
    background: var(--control-bg);
    box-shadow: 0 1px 2px rgba(0, 0, 0, 0.05);
  }
  .u-field:focus-within {
    outline: 2px solid var(--focus);
    outline-offset: 2px;
  }
  .u-field.invalid {
    border-color: var(--danger);
    box-shadow: inset 0 0 0 1px var(--danger);
    animation: shake 320ms var(--ease);
  }
  @keyframes shake {
    25% { transform: translateX(-6px); }
    50% { transform: translateX(5px); }
    75% { transform: translateX(-3px); }
  }
  @media (prefers-reduced-motion: reduce) {
    .u-field.invalid {
      animation: none;
    }
  }
  .u-field input {
    flex: 1;
    min-width: 0;
    height: 100%;
    border: 0;
    padding: 0;
    background: transparent;
    font-size: var(--t-callout);
    letter-spacing: 0.02em;
  }
  .u-field input[type="password"]:not(:placeholder-shown) {
    letter-spacing: 0.14em;
  }
  .u-field input:focus-visible {
    outline: none;
  }
  .u-field input[aria-invalid="true"] {
    box-shadow: none;
  }
  .u-hint {
    display: inline-flex;
    align-items: center;
    height: 20px;
    padding: 0 6px;
    border-radius: var(--r-pill);
    background: var(--fill-2);
    font-size: var(--t-caption);
    font-weight: var(--w-semibold);
    color: var(--label);
  }
  .u-hint.is-warning {
    background: var(--warning-soft);
    color: var(--warning);
  }
  .u-hint :global(.ico) {
    width: 13px;
    height: 13px;
  }
  .u-eye,
  .u-go {
    display: grid;
    place-items: center;
    flex: none;
    width: 30px;
    height: 30px;
    padding: 0;
    border: 0;
    border-radius: 50%;
    background: transparent;
    color: var(--label-2);
  }
  .u-eye:hover {
    background: var(--fill-1);
    color: var(--label);
  }
  .u-go {
    background: var(--accent);
    color: var(--on-accent);
  }
  .u-go:hover {
    background: var(--accent-hover);
  }
  .u-go :global(.ico) {
    stroke-width: 2;
  }
  .u-error {
    display: flex;
    gap: var(--s-2);
    align-items: flex-start;
    color: var(--danger);
    text-align: left;
  }
  .u-error:empty {
    display: none;
  }
  .u-error :global(.ico) {
    margin-top: 1px;
  }
  .u-touch {
    display: grid;
    justify-items: center;
    gap: 6px;
    margin-top: var(--s-4);
    padding: var(--s-1);
    border: 0;
    border-radius: var(--r-m);
    background: transparent;
    color: var(--label-2);
  }
  .u-touch-ring {
    display: grid;
    place-items: center;
    width: 44px;
    height: 44px;
    border-radius: 50%;
    border: 1px solid var(--control-border);
    color: var(--accent-text);
  }
  .u-touch-ring :global(.ico) {
    width: 24px;
    height: 24px;
    stroke-width: 1.4;
  }
  .u-touch:hover .u-touch-ring {
    background: var(--fill-1);
  }
  .u-touch-note {
    display: flex;
    gap: var(--s-2);
    align-items: flex-start;
    margin-top: var(--s-2);
    text-align: left;
  }
  .u-touch-note:empty {
    display: none;
  }
  .u-foot {
    display: flex;
    flex-wrap: wrap;
    justify-content: center;
    gap: var(--s-1) var(--s-4);
    padding: var(--s-3) var(--s-4) var(--s-4);
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
  }
  .sync-text {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .sync-text :global(.ico) {
    width: 14px;
    height: 14px;
  }
</style>
