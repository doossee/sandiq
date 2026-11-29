<script lang="ts">
  import { tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type AppInfo } from "../lib/api";
  import GitHubConnect from "./GitHubConnect.svelte";
  import Icon from "./Icon.svelte";

  let { info, onDone }: { info: AppInfo; onDone: () => void } = $props();

  type Mode = "choose" | "create" | "clone" | "import";
  let mode = $state<Mode>("choose");
  let password = $state("");
  let password2 = $state("");
  let repo = $state("");
  let file = $state("");
  let busy = $state(false);
  let error = $state("");
  let suggestion = $state("");
  let repos = $state<string[]>([]);

  // field-level messages appear after the person leaves a field or submits,
  // never while they are still typing (ui-rules STATE-3)
  let weak = $state<string | null>(null);
  let weakShown = $state(false);
  let mismatchShown = $state(false);
  let missing = $state<Record<string, boolean>>({});

  const mismatch = $derived(!!password2 && password !== password2);

  $effect(() => {
    if (mode === "clone" && info.github_connected && !repos.length) {
      api
        .githubRepos()
        .then((r) => {
          repos = r;
          if (!repo && r.length === 1) repo = r[0];
          else if (!repo) repo = r.find((x) => x.endsWith("/vault")) ?? "";
        })
        .catch(() => {});
    }
  });

  async function suggest() {
    try {
      const r = await api.generate({ kind: "passphrase", passphrase: { words: 5, separator: "-" } });
      suggestion = r.password;
    } catch {
      suggestion = "";
    }
  }

  $effect(() => {
    if (mode === "create" && !suggestion) suggest();
  });

  $effect(() => {
    const p = password;
    if (mode !== "create" || !p) {
      weak = null;
      return;
    }
    api.checkMasterPassword(p).then((r) => {
      if (p === password) weak = r;
    });
  });

  async function go(m: Mode) {
    mode = m;
    error = "";
    password = password2 = "";
    weakShown = mismatchShown = false;
    missing = {};
    await tick();
    document.querySelector<HTMLElement>(m === "choose" ? ".choice" : "[data-first]")?.focus();
  }

  async function run(fn: () => Promise<void>) {
    busy = true;
    error = "";
    try {
      await fn();
      onDone();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }

  function focusFirstInvalid() {
    tick().then(() => document.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus());
  }

  async function create(e: Event) {
    e.preventDefault();
    if (busy) return;
    weakShown = mismatchShown = true;
    missing = { pw: !password, pw2: !password2 };
    if (!password || weak || !password2 || mismatch) return focusFirstInvalid();
    await run(() => api.create(password, repo.trim() || null));
  }

  async function clone(e: Event) {
    e.preventDefault();
    if (busy) return;
    missing = { repo: !repo.trim(), pw: !password };
    if (missing.repo || missing.pw) return focusFirstInvalid();
    await run(() => api.clone(repo.trim(), password));
  }

  async function importFile(e: Event) {
    e.preventDefault();
    if (busy) return;
    missing = { file: !file, pw: !password };
    if (missing.file || missing.pw) return focusFirstInvalid();
    await run(() => api.importFile(file, password, repo.trim() || null));
  }

  async function pickFile() {
    const f = await open({ multiple: false, filters: [{ name: "KeePass", extensions: ["kdbx"] }] });
    if (typeof f === "string") {
      file = f;
      missing.file = false;
    }
  }
</script>

<div class="welcome">
  <div class="w-card" class:wide={mode === "create"}>
    <header class="w-head">
      <div class="w-icon" aria-hidden="true">
        <svg viewBox="0 0 16 16"><circle cx="8" cy="6.6" r="2.3" /><path d="M6.9 8.3 6.2 12.4h3.6L9.1 8.3z" /></svg>
      </div>
      <div>
        <h1>{mode === "create" ? "Новая база" : mode === "clone" ? "База с другого Mac" : mode === "import" ? "Файл KeePass" : "Sandiq"}</h1>
        <p class="secondary">
          {#if mode === "choose"}Пароли в одном зашифрованном файле KeePass. Синхронизация — через ваш приватный репозиторий GitHub.
          {:else if mode === "create"}Файл vault.kdbx на этом Mac, зашифрованный мастер-паролем.
          {:else if mode === "clone"}Скачаю vault.kdbx из вашего репозитория и открою тем же мастер-паролем.
          {:else}Файл останется совместимым с KeePassXC. Старую защиту ключа заменю на Argon2id.{/if}
        </p>
      </div>
    </header>

    {#if mode === "choose"}
      <div class="choices">
        <button class="choice" onclick={() => go("create")}>
          <span class="c-title">Создать новую базу</span>
          <span class="c-sub">Первый запуск: базы ещё нигде нет</span>
          <Icon name="chevronRight" />
        </button>
        <button class="choice" onclick={() => go("clone")}>
          <span class="c-title">Скачать базу с GitHub</span>
          <span class="c-sub">База уже есть на другом Mac и синхронизируется через GitHub</span>
          <Icon name="chevronRight" />
        </button>
        <button class="choice" onclick={() => go("import")}>
          <span class="c-title">Открыть файл KeePass</span>
          <span class="c-sub">Есть файл .kdbx из KeePassXC или с флешки</span>
          <Icon name="chevronRight" />
        </button>
      </div>
    {:else if mode === "create"}
      <div class="w-cols">
        <form class="w-form" onsubmit={create} novalidate>
          <label for="pw">Мастер-пароль</label>
          <input
            id="pw"
            data-first
            type="password"
            bind:value={password}
            onblur={() => (weakShown = !!password)}
            autocomplete="new-password"
            aria-invalid={(weakShown && !!weak) || missing.pw ? "true" : "false"}
            aria-describedby="pw-hint"
          />
          {#if weakShown && weak}
            <p class="error" id="pw-hint" role="alert"><Icon name="alert" /><span>{weak}</span></p>
          {:else if missing.pw}
            <p class="error" id="pw-hint" role="alert"><Icon name="alert" /><span>Придумайте мастер-пароль.</span></p>
          {:else}
            <p class="hint" id="pw-hint">Не меньше 5 случайных слов или 16 символов.</p>
          {/if}

          <label for="pw2">Мастер-пароль ещё раз</label>
          <input
            id="pw2"
            type="password"
            bind:value={password2}
            onblur={() => (mismatchShown = !!password2)}
            oninput={() => {
              if (!mismatch) mismatchShown = false;
            }}
            autocomplete="new-password"
            aria-invalid={(mismatchShown && mismatch) || missing.pw2 ? "true" : "false"}
            aria-describedby="pw2-hint"
          />
          {#if mismatchShown && mismatch}
            <p class="error" id="pw2-hint" role="alert"><Icon name="alert" /><span>Пароли не совпадают.</span></p>
          {:else if missing.pw2}
            <p class="error" id="pw2-hint" role="alert"><Icon name="alert" /><span>Повторите мастер-пароль.</span></p>
          {:else}
            <p class="hint" id="pw2-hint">Чтобы не ошибиться в пароле, который нельзя восстановить.</p>
          {/if}

          {#if suggestion}
            <p class="hint w-idea">
              Нужна идея? Например: <span class="mono">{suggestion}</span>
              <button type="button" class="link" onclick={suggest}>Другой пример</button>
            </p>
          {/if}

          <label for="repo">Репозиторий GitHub для синхронизации</label>
          <input id="repo" placeholder="owner/vault" bind:value={repo} autocomplete="off" spellcheck="false" aria-describedby="repo-hint" />
          <p class="hint" id="repo-hint">Необязательно — можно указать потом в настройках. Только приватный.</p>

          <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
          <div class="w-acts">
            <button type="button" class="btn" onclick={() => go("choose")}>Назад</button>
            <span class="grow"></span>
            {#if busy}<span class="caption secondary">Подбираю защиту под этот Mac — несколько секунд</span>{/if}
            <button type="submit" class="btn btn-primary" aria-busy={busy}>
              {#if busy}<Icon name="spinner" cls="spin" />Создаю…{:else}Создать базу{/if}
            </button>
          </div>
        </form>

        <aside class="w-advice" aria-labelledby="adv-title">
          <h2 id="adv-title">Как не потерять доступ</h2>
          <ol>
            <li>Запишите мастер-пароль на бумаге и храните дома. Забытый пароль не восстановит никто — ни Sandiq, ни GitHub.</li>
            <li>Копии vault.kdbx будут на этом Mac, на GitHub и на флешке (Настройки → Резервная копия).</li>
            <li>Если Sandiq не запускается — откройте vault.kdbx в KeePassXC тем же паролем.</li>
            <li>Если пропал доступ к GitHub — база останется на Mac и на флешке.</li>
          </ol>
        </aside>
      </div>
    {:else if mode === "clone"}
      {#if !info.github_connected}
        <GitHubConnect clientId={info.github_client_id} onConnected={onDone} />
        <div class="w-acts"><button type="button" class="btn" onclick={() => go("choose")}>Назад</button></div>
      {:else}
        <form class="w-form" onsubmit={clone} novalidate>
          <label for="repo2">Репозиторий</label>
          <input
            id="repo2"
            data-first
            placeholder="owner/vault"
            bind:value={repo}
            list="repos"
            autocomplete="off"
            spellcheck="false"
            aria-invalid={missing.repo ? "true" : "false"}
            aria-describedby="repo2-hint"
          />
          <datalist id="repos">
            {#each repos as r (r)}<option value={r}></option>{/each}
          </datalist>
          {#if missing.repo}
            <p class="error" id="repo2-hint" role="alert"><Icon name="alert" /><span>Укажите репозиторий, в котором лежит vault.kdbx.</span></p>
          {:else}
            <p class="hint" id="repo2-hint">Тот же, что выбран на другом Mac: владелец/имя.</p>
          {/if}
          <label for="pw3">Мастер-пароль</label>
          <input id="pw3" type="password" bind:value={password} autocomplete="current-password" aria-invalid={missing.pw ? "true" : "false"} />
          {#if missing.pw}<p class="error" role="alert"><Icon name="alert" /><span>Введите мастер-пароль от этой базы.</span></p>{/if}
          <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
          <div class="w-acts">
            <button type="button" class="btn" onclick={() => go("choose")}>Назад</button>
            <span class="grow"></span>
            <button type="submit" class="btn btn-primary" aria-busy={busy}>
              {#if busy}<Icon name="spinner" cls="spin" />Скачиваю…{:else}Скачать и открыть{/if}
            </button>
          </div>
        </form>
      {/if}
    {:else}
      <form class="w-form" onsubmit={importFile} novalidate>
        <label for="file">Файл базы</label>
        <div class="w-file">
          <input
            id="file"
            readonly
            value={file}
            placeholder="Файл не выбран"
            aria-invalid={missing.file ? "true" : "false"}
            onclick={pickFile}
          />
          <button type="button" class="btn" data-first onclick={pickFile}><Icon name="folder" />Выбрать…</button>
        </div>
        {#if missing.file}<p class="error" role="alert"><Icon name="alert" /><span>Выберите файл .kdbx.</span></p>{/if}
        <label for="pw4">Мастер-пароль файла</label>
        <input id="pw4" type="password" bind:value={password} autocomplete="current-password" aria-invalid={missing.pw ? "true" : "false"} />
        {#if missing.pw}<p class="error" role="alert"><Icon name="alert" /><span>Введите мастер-пароль от этого файла.</span></p>{/if}
        <label for="repo3">Репозиторий GitHub для синхронизации</label>
        <input id="repo3" placeholder="owner/vault" bind:value={repo} autocomplete="off" spellcheck="false" aria-describedby="repo3-hint" />
        <p class="hint" id="repo3-hint">Необязательно — можно указать потом в настройках.</p>
        <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
        <div class="w-acts">
          <button type="button" class="btn" onclick={() => go("choose")}>Назад</button>
          <span class="grow"></span>
          <button type="submit" class="btn btn-primary" aria-busy={busy}>
            {#if busy}<Icon name="spinner" cls="spin" />Открываю…{:else}Открыть{/if}
          </button>
        </div>
      </form>
    {/if}
  </div>
</div>

<style>
  .welcome {
    min-height: 100%;
    display: grid;
    place-items: center;
    padding: var(--space-8) var(--space-4);
    background: var(--surface-side);
  }
  .w-card {
    width: min(480px, 100%);
    padding: var(--space-6);
    border: 1px solid var(--line-divider);
    border-radius: var(--radius-panel);
    background: var(--surface-content);
  }
  .w-card.wide {
    width: min(820px, 100%);
  }
  .w-head {
    display: flex;
    gap: var(--space-4);
    align-items: flex-start;
    margin-bottom: var(--space-4);
  }
  .w-head p {
    margin-top: var(--space-1);
  }
  .w-icon {
    flex: none;
    width: 44px;
    height: 44px;
    border-radius: 10px;
    background: var(--accent-fill);
    display: grid;
    place-items: center;
  }
  .w-icon svg {
    width: 28px;
    height: 28px;
    fill: var(--on-accent);
  }
  .choices {
    display: grid;
    gap: var(--space-2);
  }
  .choice {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    grid-template-areas: "t i" "s i";
    align-items: center;
    gap: 2px var(--space-3);
    width: 100%;
    padding: var(--space-3) var(--space-3) var(--space-3) var(--space-4);
    border: 1px solid var(--line-control);
    border-radius: var(--radius-control);
    background: var(--surface-content);
    text-align: left;
    white-space: normal;
    cursor: default;
  }
  .choice:hover {
    background: var(--surface-hover);
  }
  .choice:active {
    background: var(--surface-pressed);
  }
  .c-title {
    grid-area: t;
    font-weight: var(--weight-strong);
  }
  .c-sub {
    grid-area: s;
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
    color: var(--text-secondary);
  }
  .choice :global(.ico) {
    grid-area: i;
    color: var(--text-secondary);
  }
  .w-cols {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 300px);
    gap: var(--space-6);
    align-items: start;
  }
  @media (max-width: 760px) {
    .w-cols {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .w-form label:first-child {
    margin-top: 0;
  }
  .w-idea {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 var(--space-2);
    margin-top: var(--space-3);
    overflow-wrap: anywhere;
  }
  .w-idea .link {
    min-height: 0;
  }
  .w-file {
    display: flex;
    gap: var(--space-2);
  }
  .w-acts {
    display: flex;
    align-items: center;
    gap: var(--space-3);
    margin-top: var(--space-4);
  }
  .w-acts .btn {
    height: 32px;
  }
  .w-advice {
    padding: var(--space-4);
    border-radius: var(--radius-panel);
    background: var(--surface-side);
  }
  .w-advice h2 {
    font-size: var(--text-body);
    line-height: var(--lh-body);
    margin-bottom: var(--space-2);
  }
  .w-advice ol {
    list-style: decimal;
    padding-left: var(--space-5);
    display: grid;
    gap: var(--space-2);
    font-size: var(--text-caption);
    line-height: var(--lh-caption);
  }
</style>
