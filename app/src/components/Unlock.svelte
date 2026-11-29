<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, errorText, type AppInfo } from "../lib/api";
  import { plural } from "../lib/format";
  import Icon from "./Icon.svelte";

  let {
    info,
    source = null,
    onDone,
  }: { info: AppInfo; source?: "quick" | "browser" | null; onDone: () => void } = $props();

  let password = $state("");
  let error = $state<"wrong" | "empty" | string | null>(null);
  let busy = $state(false);
  let show = $state(false);
  let caps = $state(false);
  let layout = $state<"ru" | "en" | null>(null);
  let input = $state<HTMLInputElement>();

  const touchUsable = $derived(info.quick_unlock && info.touch_id_available && info.quick_unlock_usable);
  const touchExpired = $derived(info.quick_unlock && info.touch_id_available && !info.quick_unlock_usable);

  const reason = $derived.by(() => {
    if (source === "quick") return "Вы нажали ⌥Space. Откройте базу — окно поиска откроется само";
    if (source === "browser") return "Браузер просит пароль. Откройте базу — расширение продолжит само";
    const m = info.settings.autolock_minutes;
    switch (info.lock_reason) {
      case "inactivity":
        return `Заблокирован после ${m} ${plural(m, "минуты", "минут", "минут")} без действий`;
      case "sleep":
        return "Заблокирован, когда Mac ушёл в сон";
      case "screen-locked":
        return "Заблокирован вместе с экраном Mac";
      case "manual":
        return "Заблокирован вручную";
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

  async function finish() {
    password = "";
    const reopenQuick = source === "quick";
    onDone();
    if (reopenQuick) api.showQuick().catch(() => {});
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
      await finish();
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
      await finish();
    } catch (err) {
      const text = errorText(err);
      // closing the system Touch ID prompt is a choice, not an error
      error = /отмен|cancel/i.test(text) ? null : text;
      busy = false;
      focusInput();
      return;
    }
    busy = false;
  }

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
      return "Пароль не подошёл. Проверьте раскладку и Caps Lock.";
    }
    return error;
  });

  const pendingWord = (n: number) => `${n} ${plural(n, "изменение ждёт", "изменения ждут", "изменений ждут")}`;

  onMount(() => {
    input?.focus();
    if (touchUsable) touchId();
  });
</script>

<div class="unlock">
  <main class="u-main">
    <form class="u-form" onsubmit={unlock} novalidate>
      <div class="u-icon" aria-hidden="true">
        <svg viewBox="0 0 16 16"><circle cx="8" cy="6.6" r="2.3" /><path d="M6.9 8.3 6.2 12.4h3.6L9.1 8.3z" /></svg>
      </div>
      <h1 class="u-title">Sandiq заблокирован</h1>
      <p class="u-reason secondary">{reason}</p>

      <label class="u-label" for="mp">Мастер-пароль</label>
      <div class="field u-field" class:invalid={!!error}>
        <Icon name="key" />
        <input
          id="mp"
          type={show ? "text" : "password"}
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
        <span class="u-hints">
          {#if caps}<span class="u-hint is-warning"><Icon name="capslock" />Caps Lock</span>{/if}
          {#if layout}<span class="u-hint" title="Раскладка клавиатуры">{layout === "ru" ? "RU" : "EN"}</span>{/if}
        </span>
        <button
          type="button"
          class="btn btn-icon"
          onclick={toggleShow}
          aria-label={show ? "Скрыть пароль" : "Показать пароль"}
          aria-pressed={show}
        >
          <Icon name={show ? "eyeOff" : "eye"} />
        </button>
      </div>
      <p class="u-error is-danger" id="u-error" role="alert">
        {#if errorMessage}<Icon name="alert" /><span>{errorMessage}</span>{/if}
      </p>

      <div class="u-acts">
        <span class="grow">
          {#if touchUsable}
            <button type="button" class="btn" onclick={touchId} disabled={busy}><Icon name="finger" />Touch ID</button>
          {/if}
        </span>
        <button type="submit" class="btn btn-primary" aria-busy={busy}>
          {#if busy}<Icon name="spinner" cls="spin" />Открываю…{:else}Открыть{/if}
        </button>
      </div>
      <p class="u-touch-note caption secondary" id="u-touch-note">
        {#if touchExpired}
          <Icon name="finger" /><span>После перезапуска Mac и раз в 7 дней нужен мастер-пароль. Потом снова можно по Touch ID.</span>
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
    <span class="grow"></span>
    <span class="secondary">{dbName}{remoteText ? " · " + remoteText : ""}</span>
  </footer>
</div>

<style>
  .unlock {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    grid-template-rows: minmax(0, 1fr) auto;
    min-height: 100vh;
    background: var(--surface-content);
  }
  .u-main {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    place-items: center;
    padding: var(--space-8) var(--space-4);
  }
  .u-form {
    width: min(360px, 100%);
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--space-2);
    margin-top: -32px;
  }
  .u-icon {
    width: 56px;
    height: 56px;
    border-radius: 13px;
    background: var(--accent-fill);
    display: grid;
    place-items: center;
    margin-bottom: var(--space-3);
  }
  .u-icon svg {
    width: 36px;
    height: 36px;
    fill: var(--on-accent);
  }
  .u-title {
    font-size: var(--text-title);
    line-height: var(--lh-title);
    font-weight: var(--weight-strong);
    letter-spacing: -0.01em;
    margin: 0;
  }
  .u-reason {
    margin-bottom: var(--space-4);
  }
  .u-label {
    margin: 0;
    font-size: var(--text-body);
    line-height: var(--lh-body);
    font-weight: var(--weight-medium);
    color: var(--text-primary);
  }
  .u-field {
    height: 40px;
    padding-right: var(--space-1);
  }
  .u-field input {
    height: 100%;
    letter-spacing: 0.02em;
  }
  .u-field input[type="password"] {
    letter-spacing: 0.12em;
  }
  .u-field.invalid {
    border-color: var(--danger);
    box-shadow: inset 0 0 0 1px var(--danger);
  }
  .u-hints {
    display: flex;
    gap: var(--space-1);
  }
  .u-hint {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 20px;
    padding: 0 6px;
    border-radius: var(--radius-small);
    background: var(--surface-hover);
    font-size: var(--text-caption);
    font-weight: var(--weight-medium);
    color: var(--text-primary);
  }
  .u-hint.is-warning {
    color: var(--warning);
    background: var(--warning-soft);
  }
  .u-hint :global(.ico) {
    width: 12px;
    height: 12px;
  }
  .u-error {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
  }
  .u-error:empty {
    display: none;
  }
  .u-error :global(.ico) {
    margin-top: 2px;
  }
  .u-acts {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin-top: var(--space-2);
  }
  .u-acts .btn {
    height: 32px;
  }
  .u-acts .btn-primary {
    min-width: 112px;
  }
  .u-touch-note {
    display: flex;
    gap: var(--space-2);
    align-items: flex-start;
  }
  .u-touch-note:empty {
    display: none;
  }
  .u-foot {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--space-2) var(--space-4);
    padding: var(--space-3) var(--space-4);
    border-top: 1px solid var(--line-divider);
    background: var(--surface-side);
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
  }
  .sync-text {
    display: inline-flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
