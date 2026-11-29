<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, on, errorText, type EntrySummary } from "./lib/api";
  import { highlight, layoutFix, splitUrl } from "./lib/format";
  import Icon from "./components/Icon.svelte";

  let query = $state("");
  let list = $state<EntrySummary[]>([]);
  let index = $state(0);
  let message = $state<{ text: string; kind: "warning" | "error" } | null>(null);
  let done = $state<string | null>(null);
  let clipboardSeconds = $state(30);
  let input = $state<HTMLInputElement>();
  let lastPointer = { x: -1, y: -1 };

  const recent = $derived(!query.trim());
  const fixed = $derived(layoutFix(query, list));
  const markQuery = $derived(fixed ?? query.trim());
  const selected = $derived(list[index] ?? null);

  async function load() {
    try {
      list = query.trim() ? await api.entries(query) : await api.recent();
      message = null;
    } catch (e) {
      list = [];
      message = { text: errorText(e), kind: "error" };
    }
  }

  $effect(() => {
    void query;
    index = 0; // a new query always starts at its best match
    done = null;
    load();
  });

  async function keepVisible() {
    await tick();
    document.getElementById("qo-" + selected?.id)?.scrollIntoView({ block: "nearest" });
  }

  const WHAT: Record<string, string> = { password: "Пароль", username: "Логин", totp: "Код 2FA" };

  async function act(field: "password" | "username" | "totp") {
    const e = selected;
    if (!e) return;
    if (field === "totp" && !e.has_otp) {
      message = { text: "Нет кода 2FA — ↵ скопирует пароль", kind: "warning" };
      return;
    }
    try {
      await api.copyField(e.id, field);
      message = null;
      done = WHAT[field];
      setTimeout(async () => {
        query = "";
        done = null;
        await api.hideQuick();
      }, 450);
    } catch (err) {
      message = { text: errorText(err), kind: "error" };
    }
  }

  function key(e: KeyboardEvent) {
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === "Escape") {
      e.preventDefault();
      api.hideQuick();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      index = Math.min(index + 1, Math.max(0, list.length - 1));
      message = null;
      keepVisible();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      index = Math.max(index - 1, 0);
      message = null;
      keepVisible();
    } else if (e.key === "Enter") {
      e.preventDefault();
      act(mod ? "username" : "password");
    } else if (mod && e.code === "KeyT") {
      e.preventDefault();
      act("totp");
    } else if (mod && e.code === "KeyO") {
      e.preventDefault();
      api.openInMain(query.trim());
    }
  }

  // Selection follows the mouse only when the mouse really moves, never because
  // the list changed under a pointer that stood still (otherwise Enter would copy
  // the password of whatever row slid under the cursor).
  function pointerMove(ev: MouseEvent, i: number) {
    if (ev.clientX === lastPointer.x && ev.clientY === lastPointer.y) return;
    lastPointer = { x: ev.clientX, y: ev.clientY };
    if (i !== index && !done) {
      index = i;
      message = null;
    }
  }

  onMount(() => {
    api.info().then((i) => (clipboardSeconds = i.settings.clipboard_seconds)).catch(() => {});
    const sub = on("vault://quick-open", () => {
      query = "";
      index = 0;
      done = null;
      message = null;
      load();
      input?.focus();
    });
    input?.focus();
    return () => sub.then((u) => u());
  });

  const keysFor = (e: EntrySummary) => {
    const k: [string, string][] = [
      ["↵", "пароль"],
      ["⌘↵", "логин"],
    ];
    if (e.has_otp) k.push(["⌘T", "код 2FA"]);
    return k;
  };
</script>

<div class="quick">
  <div class="q-head">
    <label class="q-field">
      <Icon name="search" />
      <input
        type="text"
        role="combobox"
        aria-expanded="true"
        aria-controls="qlist"
        aria-autocomplete="list"
        aria-activedescendant={selected ? "qo-" + selected.id : undefined}
        aria-label="Найти запись: название, логин, сайт или метка"
        placeholder="Название, сайт, логин или метка"
        autocomplete="off"
        spellcheck="false"
        bind:value={query}
        bind:this={input}
        onkeydown={key}
      />
    </label>
    <span class="kbd" aria-hidden="true">Esc</span>
  </div>

  <div class="q-body">
    {#if fixed}
      <p class="q-note caption" role="status">Похоже на другую раскладку — ищу «{fixed}» вместо «{query.trim()}»</p>
    {/if}
    {#if list.length}
      <p class="q-section caption secondary" id="q-section">{recent ? "Недавние" : "Найдено: " + list.length}</p>
      <ul class="q-list" id="qlist" role="listbox" aria-labelledby="q-section">
        {#each list as e, i (e.id)}
          {@const host = e.urls[0] ? splitUrl(e.urls[0]).host : ""}
          <li
            class="q-opt"
            id={"qo-" + e.id}
            role="option"
            aria-selected={i === index}
            onmousemove={(ev) => pointerMove(ev, i)}
            onclick={() => {
              index = i;
              act("password");
              input?.focus();
            }}
            onkeydown={() => {}}
          >
            <span class="q-line">
              <span class="q-title">{@html highlight(e.title || "(без названия)", markQuery)}</span>
              <span class="q-sub">{@html highlight(e.username, markQuery)}</span>
              <span class="q-host">{@html highlight(host, markQuery)}</span>
            </span>
            {#if i === index}
              <span class="q-keys">
                {#if done}
                  <span class="q-msg"><Icon name="check" />{done} скопирован</span>
                {:else if message}
                  <span class="q-msg" role="alert"><Icon name="alert" />{message.kind === "error" ? "Не скопировано: " + message.text : message.text}</span>
                {:else}
                  {#each keysFor(e) as k (k[0])}
                    <span class="q-key"><span class="kbd">{k[0]}</span>{k[1]}</span>
                  {/each}
                {/if}
              </span>
            {/if}
          </li>
        {/each}
      </ul>
    {:else if message?.kind === "error"}
      <div class="q-empty" role="alert"><p class="error">{message.text}</p></div>
    {:else if !recent}
      <div class="q-empty" role="status">
        <p class="q-empty-title">Ничего не найдено по «{query.trim()}»</p>
        <p class="caption secondary">Ищу в названиях, логинах, сайтах и метках. Записи из корзины здесь не показываются.</p>
        <p><button class="btn" onclick={() => api.openInMain(query.trim())}>Открыть в Sandiq <span class="kbd">⌘O</span></button></p>
        <p class="caption secondary">В главном окне запрос останется в поиске: там можно заглянуть в корзину или создать запись.</p>
      </div>
    {:else}
      <div class="q-empty"><p class="secondary">Начните вводить название, сайт или логин.</p></div>
    {/if}
  </div>

  <div class="q-foot">
    {#if list.length}
      <span><span class="kbd">↑</span><span class="kbd">↓</span>выбрать</span>
    {/if}
    <span class="grow"></span>
    <span>Скопированное исчезнет из буфера через {clipboardSeconds} с</span>
  </div>
</div>

<style>
  :global(body.quick) {
    overflow: hidden;
  }
  .quick {
    display: grid;
    grid-template-rows: 56px minmax(0, 1fr) 36px;
    height: 100vh;
    background: var(--surface-content);
  }
  .q-head {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    padding: 0 var(--space-4);
    border-bottom: 1px solid var(--line-control);
  }
  .q-head:focus-within {
    border-bottom-color: var(--focus);
    box-shadow: inset 0 -1px 0 var(--focus);
  }
  .q-field {
    flex: 1;
    display: flex;
    align-items: center;
    gap: var(--space-3);
    min-width: 0;
    margin: 0;
    color: var(--text-secondary);
  }
  .q-field :global(.ico) {
    width: 18px;
    height: 18px;
  }
  .q-field input {
    flex: 1;
    min-width: 0;
    height: 40px;
    border: 0;
    padding: 0;
    background: transparent;
    font-size: var(--text-lead);
    line-height: var(--lh-lead);
  }
  .q-field input:focus-visible {
    outline: none;
  }
  .q-body {
    overflow: auto;
    padding: var(--space-1) var(--space-2) var(--space-2);
  }
  .q-section {
    padding: var(--space-2) var(--space-3) var(--space-1);
  }
  .q-note {
    margin: var(--space-2) var(--space-2) 0;
    padding: var(--space-2) var(--space-3);
    border-radius: var(--radius-control);
    background: var(--accent-soft);
  }
  .q-opt {
    display: grid;
    align-content: center;
    gap: 2px;
    min-height: 40px;
    padding: var(--space-1) var(--space-3);
    border-radius: var(--radius-control);
    cursor: default;
  }
  .q-opt[aria-selected="true"] {
    background: var(--accent-fill);
    color: var(--on-accent);
    padding-bottom: var(--space-2);
  }
  .q-line {
    display: flex;
    align-items: baseline;
    gap: var(--space-2);
    min-width: 0;
  }
  .q-title {
    flex: 0 0.2 auto;
    min-width: 6ch;
    font-weight: var(--weight-strong);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .q-sub {
    flex: 0 1 auto;
    min-width: 0;
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .q-host {
    flex: 0 1 auto;
    min-width: 0;
    margin-left: auto;
    padding-left: var(--space-3);
    font-size: var(--text-caption);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .q-opt[aria-selected="true"] .q-sub,
  .q-opt[aria-selected="true"] .q-host {
    color: var(--on-accent-secondary);
  }
  .q-opt[aria-selected="true"] :global(mark) {
    background: transparent;
    color: inherit;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .q-keys {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-4);
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
  }
  .q-key {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    white-space: nowrap;
  }
  .q-opt[aria-selected="true"] .kbd {
    color: var(--on-accent);
    border-color: var(--on-accent-secondary);
  }
  .q-msg {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-weight: var(--weight-medium);
  }
  .q-empty {
    display: grid;
    gap: var(--space-2);
    padding: var(--space-6) var(--space-4);
    max-width: 520px;
  }
  .q-empty-title {
    font-size: var(--text-lead);
    line-height: var(--lh-lead);
    font-weight: var(--weight-strong);
    overflow-wrap: anywhere;
  }
  .q-foot {
    display: flex;
    align-items: center;
    gap: var(--space-4);
    padding: 0 var(--space-4);
    border-top: 1px solid var(--line-divider);
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
    color: var(--text-secondary);
    white-space: nowrap;
    overflow: hidden;
  }
  .q-foot .kbd {
    margin-right: 4px;
  }
</style>
