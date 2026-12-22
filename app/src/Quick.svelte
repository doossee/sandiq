<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, on, errorText, type EntrySummary, type TypeTarget, type TypeWhat } from "./lib/api";
  import { highlight, layoutFix, splitUrl } from "./lib/format";
  import { keys } from "./lib/platform";
  import Icon from "./components/Icon.svelte";
  import Avatar from "./components/Avatar.svelte";

  let query = $state("");
  let list = $state<EntrySummary[]>([]);
  let index = $state(0);
  let message = $state<{ text: string; kind: "warning" | "error" } | null>(null);
  let done = $state<string | null>(null);
  let clipboardSeconds = $state(30);
  let input = $state<HTMLInputElement>();
  let lastPointer = { x: -1, y: -1 };
  // Each search has a number; only the answer to the newest one is shown, and
  // a key pressed before that answer arrived waits for it (never acts on an
  // older list).
  let seq = 0;
  let shownSeq = 0;
  type Field = "password" | "username" | "totp" | "login";
  let waiting: Field | null = null;

  // ⇧⌥Space: the chosen entry is typed into the app that was in front
  let mode = $state<"copy" | "type">("copy");
  let target = $state<TypeTarget | null>(null);
  let typeNote = $state<string | null>(null);
  const typing = $derived(mode === "type" && !!target?.supported && !!target.app && target.permitted);
  const needsPermission = $derived(mode === "type" && !!target?.supported && !!target.app && !target.permitted);
  const suggested = $derived(typing && !query.trim() && (target?.suggestions.length ?? 0) > 0);

  const recent = $derived(!query.trim());
  const fixed = $derived(layoutFix(query, list));
  const markQuery = $derived(fixed ?? query.trim());
  const selected = $derived(list[index] ?? null);

  async function load() {
    const my = ++seq;
    try {
      const found = query.trim()
        ? await api.entries(query)
        : typing && target?.suggestions.length
          ? target.suggestions
          : await api.recent();
      if (my !== seq) return; // a newer search is on its way
      list = found;
      message = null;
    } catch (e) {
      if (my !== seq) return;
      list = [];
      message = { text: errorText(e), kind: "error" };
    }
    shownSeq = my;
    if (waiting) {
      const field = waiting;
      waiting = null;
      void act(field);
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

  async function act(field: Field) {
    if (shownSeq !== seq) {
      // the list on screen is not the answer to what was typed yet
      waiting = field;
      return;
    }
    if (mode === "type" && !target) {
      // ⇧⌥Space: where to type is still being found out — Enter waits for it
      waiting = field;
      return;
    }
    const e = selected;
    if (!e) return;
    if (field === "totp" && !e.has_otp) {
      message = { text: typing ? "Нет кода 2FA — ↵ введёт логин и пароль" : "Нет кода 2FA — ↵ скопирует пароль", kind: "warning" };
      return;
    }
    if (typing) {
      try {
        // the window hides while Sandiq types; on failure it comes back with the reason
        await api.typeEntry(e.id, field as TypeWhat);
        query = "";
        message = null;
      } catch (err) {
        message = { text: errorText(err), kind: "error" };
        input?.focus();
      }
      return;
    }
    if (field === "login") field = "password";
    try {
      await api.copyField(e.id, field);
      message = null;
      // name the entry: the confirmation says what went to the clipboard
      done = `${WHAT[field]} «${e.title || "без названия"}»`;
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
    if (e.key === "Tab") {
      // one field, one list: Tab has nowhere to go and must not lose the keyboard
      e.preventDefault();
      return;
    }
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
      act(mod ? "username" : e.shiftKey ? "password" : mode === "type" ? "login" : "password");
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
    const locked = on("vault://locked", () => location.reload());
    const sub = on("vault://quick-open", async (p: { mode?: "copy" | "type" }) => {
      query = "";
      index = 0;
      done = null;
      message = null;
      mode = p?.mode === "type" ? "type" : "copy";
      target = null;
      waiting = null;
      typeNote = null;
      input?.focus();
      if (mode === "type") {
        target = await api.typeTarget().catch(() => ({ supported: false, permitted: false, app: null, site: null, suggestions: [] }));
        if (!target.supported) typeNote = "На этой системе ввод в другие приложения пока не работает — ↵ скопирует пароль";
        else if (!target.app) typeNote = `Не знаю, куда вводить: поставьте курсор в поле входа другого приложения и нажмите ${keys("⇧⌥Space")}. Сейчас ↵ скопирует пароль`;
      }
      load();
    });
    input?.focus();
    // listening now: the shortcut that made this window shows it after this
    Promise.all([sub, locked])
      .then(() => api.pageReady())
      .catch(() => {});
    return () => {
      sub.then((u) => u());
      locked.then((u) => u());
    };
  });

  const keysFor = (e: EntrySummary) => {
    if (typing) {
      const k: [string, string, Field][] = e.username
        ? [["↵", "Войти", "login"], ["⌘↵", "Логин", "username"], ["⇧↵", "Пароль", "password"]]
        : [["↵", "Пароль и ↵", "login"], ["⇧↵", "Пароль", "password"]];
      if (e.has_otp) k.push(["⌘T", "Код 2FA", "totp"]);
      return k;
    }
    const k: [string, string, Field][] = [["↵", "Пароль", "password"]];
    if (e.username) k.push(["⌘↵", "Логин", "username"]);
    if (e.has_otp) k.push(["⌘T", "Код 2FA", "totp"]);
    return k;
  };

  async function askPermission() {
    if (await api.typePermission().catch(() => false)) {
      target = await api.typeTarget().catch(() => target);
      load();
    }
  }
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
        aria-label={typing ? `Найти запись, чтобы ввести её в ${target?.app}` : "Найти запись: название, логин, сайт или метка"}
        placeholder={typing ? "Что ввести?" : "Найти пароль"}
        autocomplete="off"
        spellcheck="false"
        bind:value={query}
        bind:this={input}
        onkeydown={key}
        onblur={() => setTimeout(() => document.hasFocus() && input?.focus())}
      />
    </label>
    {#if typing}
      <span class="q-to" title="Sandiq введёт выбранное в это приложение, как с клавиатуры"><Icon name="arrowRight" />{target?.app}</span>
    {/if}
    <span class="kbd" aria-hidden="true">Esc</span>
  </div>

  <div class="q-body">
    {#if typeNote}
      <p class="q-note caption" role="status">{typeNote}</p>
    {/if}
    {#if needsPermission}
      <div class="q-empty" role="alert">
        <p class="q-empty-title">Разрешите Sandiq вводить текст</p>
        <p class="caption secondary">
          Чтобы печатать в {target?.app}, macOS просит один раз разрешить: Системные настройки → Конфиденциальность и
          безопасность → Универсальный доступ → включите Sandiq. Потом снова нажмите ⇧⌥Space в поле входа.
        </p>
        <button class="btn btn-pill" onclick={askPermission}>Открыть настройки</button>
        <p class="caption secondary">
          Sandiq уже в списке, но не вводит? После обновления macOS иногда забывает разрешение — уберите Sandiq из
          списка кнопкой «−» и добавьте снова.
        </p>
      </div>
    {:else}
    {#if fixed}
      <p class="q-note caption" role="status">Похоже на другую раскладку — ищу «{fixed}» вместо «{query.trim()}»</p>
    {/if}
    {#if list.length}
      <p class="q-section caption" id="q-section">
        {suggested ? (target?.site ? "Для " + target.site : "Подходят к этому окну") : recent ? "Недавние" : "Найдено: " + list.length}
      </p>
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
              act(mode === "type" ? "login" : "password");
              input?.focus();
            }}
            onkeydown={() => {}}
          >
            <Avatar title={e.title} urls={e.urls} size={28} />
            <span class="q-title">{@html highlight(e.title || "(без названия)", markQuery)}</span>
            <span class="q-sub">{@html highlight(e.username, markQuery)}</span>
            <span class="q-host">{@html highlight(host, markQuery)}</span>
          </li>
        {/each}
      </ul>
    {:else if message?.kind === "error"}
      <div class="q-empty" role="alert"><p class="error"><Icon name="alert" /><span>{message.text}</span></p></div>
    {:else if !recent}
      <div class="q-empty" role="status">
        <p class="q-empty-title">Ничего не найдено по «{query.trim()}»</p>
        <p class="caption secondary">Ищу в названиях, логинах, сайтах и метках. Удалённые записи здесь не показываются.</p>
        <button class="btn btn-pill" onclick={() => api.openInMain(query.trim())}>Открыть в Sandiq <span class="kbd">{keys("⌘O")}</span></button>
      </div>
    {:else}
      <div class="q-empty"><p class="secondary">Начните вводить название, сайт или логин.</p></div>
    {/if}
    {/if}
  </div>

  <div class="q-foot" role="status">
    {#if needsPermission}
      <span class="secondary">После разрешения: ↵ — ввести логин и пароль</span>
    {:else if done}
      <span class="q-msg ok"><Icon name="checkCircle" />{done} скопирован — исчезнет из буфера через {clipboardSeconds} с</span>
    {:else if message && selected}
      <span class="q-msg" class:bad={message.kind === "error"} title={message.text}><Icon name="alert" />{message.kind === "error" ? (typing ? message.text.charAt(0).toUpperCase() + message.text.slice(1) : "Не скопировано: " + message.text) : message.text}</span>
    {:else if selected}
      {#each keysFor(selected) as k (k[0])}
        <button class="q-act" tabindex="-1" onclick={() => (act(k[2]), input?.focus())}>{k[1]} <span class="kbd">{keys(k[0])}</span></button>
      {/each}
      <!-- last in the markup (a screen reader hears the copy keys first), first on screen -->
      <button class="q-act q-open" tabindex="-1" onclick={() => api.openInMain(query.trim())}>Открыть в Sandiq <span class="kbd">{keys("⌘O")}</span></button>
    {:else if typing}
      <span class="secondary">Выбранное Sandiq введёт в {target?.app}, как с клавиатуры</span>
    {:else}
      <span class="secondary">Скопированное исчезнет из буфера через {clipboardSeconds} с</span>
    {/if}
  </div>
</div>

<style>
  :global(html.quick-window),
  :global(html.quick-window body) {
    background: transparent;
    overflow: hidden;
  }
  .quick {
    display: grid;
    grid-template-rows: 60px minmax(0, 1fr) 40px;
    height: 100vh;
    border-radius: var(--r-xl);
    background: var(--window);
    overflow: hidden;
  }
  /* the macOS panel draws its own glass behind a transparent page */
  :global(html.vibrant) .quick {
    background: transparent;
  }
  .q-head {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    padding: 0 var(--s-4) 0 var(--s-5);
    border-bottom: 1px solid var(--separator);
  }
  .q-field {
    flex: 1;
    display: flex;
    align-items: center;
    gap: var(--s-3);
    min-width: 0;
    margin: 0;
    color: var(--label-2);
  }
  .q-field :global(.ico) {
    width: 20px;
    height: 20px;
    stroke-width: 1.6;
  }
  .q-field input {
    flex: 1;
    min-width: 0;
    height: 40px;
    border: 0;
    padding: 0;
    background: transparent;
    font: var(--w-regular) 22px / 28px var(--font-display);
  }
  .q-field input:focus-visible {
    outline: none;
  }
  .q-to {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 4px;
    max-width: 180px;
    height: 24px;
    padding: 0 var(--s-2);
    border-radius: 12px;
    background: var(--accent-soft);
    color: var(--accent-text);
    font-size: var(--t-caption);
    font-weight: var(--w-semibold);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .q-to :global(.ico) {
    flex: none;
    width: 12px;
    height: 12px;
  }
  .q-body {
    overflow: auto;
    padding: var(--s-1) var(--s-2) var(--s-2);
  }
  .q-section {
    padding: var(--s-2) var(--s-3) var(--s-1);
    font-weight: var(--w-semibold);
    color: var(--label-2);
  }
  .q-note {
    margin: var(--s-2) var(--s-2) 0;
    padding: var(--s-2) var(--s-3);
    border-radius: var(--r-m);
    background: var(--accent-soft);
  }
  .q-opt {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 40px;
    padding: 4px var(--s-2);
    border-radius: var(--r-m);
  }
  .q-opt[aria-selected="true"] {
    background: var(--accent);
    color: var(--on-accent);
  }
  .q-title {
    flex: 0 0.2 auto;
    min-width: 6ch;
    font-size: var(--t-callout);
    font-weight: var(--w-semibold);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .q-sub {
    flex: 0 1 auto;
    min-width: 0;
    color: var(--label-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .q-host {
    flex: 0 1 auto;
    min-width: 0;
    margin-left: auto;
    padding-left: var(--s-3);
    font-size: var(--t-caption);
    color: var(--label-2);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .q-opt[aria-selected="true"] .q-sub,
  .q-opt[aria-selected="true"] .q-host {
    color: var(--on-accent-2);
  }
  .q-opt[aria-selected="true"] :global(mark) {
    background: transparent;
    color: inherit;
    text-decoration: underline;
    text-underline-offset: 2px;
  }
  .q-empty {
    display: grid;
    justify-items: start;
    gap: var(--s-2);
    padding: var(--s-6) var(--s-5);
    max-width: 520px;
  }
  .q-empty-title {
    font: var(--w-semibold) var(--t-title3) / var(--lh-title3) var(--font-display);
    overflow-wrap: anywhere;
  }
  .q-foot {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    padding: 0 var(--s-2) 0 var(--s-4);
    border-top: 1px solid var(--separator);
    background: var(--fill-1);
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
    white-space: nowrap;
    overflow: hidden;
  }
  .q-act {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 var(--s-2);
    border: 0;
    border-radius: var(--r-s);
    background: transparent;
    color: var(--label);
    font-size: var(--t-caption);
    font-weight: var(--w-medium);
  }
  /* the way out to the main window: quieter than the three copy keys, on the footer's left edge */
  .q-open {
    order: -1;
    margin: 0 auto 0 calc(-1 * var(--s-2));
    color: var(--label-2);
    font-weight: var(--w-regular);
  }
  /* at ⌘+ zoom (the 640 px panel becomes under 480 CSS px) the copy keys keep the whole row */
  @media (max-width: 480px) {
    .q-open {
      display: none;
    }
  }
  .q-act:hover {
    background: var(--fill-2);
  }
  .q-msg {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-weight: var(--w-medium);
    color: var(--warning);
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .q-msg.ok {
    color: var(--success);
  }
  .q-msg.bad {
    color: var(--danger);
  }
</style>
