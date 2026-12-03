<script lang="ts">
  import { tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type AppInfo } from "../lib/api";
  import GitHubConnect from "./GitHubConnect.svelte";
  import Icon from "./Icon.svelte";
  import PasswordAids from "./PasswordAids.svelte";
  import { keyState } from "../lib/keystate.svelte";

  let { info, onDone }: { info: AppInfo; onDone: () => void } = $props();

  type Mode = "choose" | "create" | "clone" | "import";
  let mode = $state<Mode>("choose");
  let password = $state("");
  let showPw = $state(false);
  const pwKeys = keyState();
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

<div class="welcome" data-tauri-drag-region>
  <div class="w-col" class:wide={mode === "create"}>
    <header class="w-head">
      <div class="appmark" style="--mark:{mode === 'choose' ? 96 : 56}px" aria-hidden="true">
        <svg viewBox="0 0 16 16"><circle cx="8" cy="6.6" r="2.3" /><path d="M6.9 8.3 6.2 12.4h3.6L9.1 8.3z" /></svg>
      </div>
      <h1 class:big={mode === "choose"}>{mode === "create" ? "Новая база" : mode === "clone" ? "База с другого Mac" : mode === "import" ? "Файл KeePass" : "Добро пожаловать в Sandiq"}</h1>
      <p class="secondary">
        {#if mode === "choose"}Пароли в одном зашифрованном файле KeePass. Синхронизация&nbsp;— через ваш приватный репозиторий GitHub.
        {:else if mode === "create"}Файл vault.kdbx на этом Mac, зашифрованный мастер-паролем.
        {:else if mode === "clone"}Скачаю vault.kdbx из вашего репозитория и открою тем же мастер-паролем.
        {:else}Файл останется совместимым с KeePassXC. Старую защиту ключа заменю на Argon2id.{/if}
      </p>
    </header>

    {#if mode === "choose"}
      <div class="group choices">
        <button class="g-row tall choice" onclick={() => go("create")}>
          <span class="tile t-blue big"><Icon name="plus" /></span>
          <span class="c-text"><span class="c-title">Создать новую базу</span><span class="c-sub">Первый запуск: базы ещё нигде нет</span></span>
          <Icon name="chevronRight" cls="chev" />
        </button>
        <button class="g-row tall choice" onclick={() => go("clone")}>
          <span class="tile t-indigo big"><Icon name="sync" /></span>
          <span class="c-text"><span class="c-title">Скачать базу с GitHub</span><span class="c-sub">База уже есть на другом Mac и синхронизируется через GitHub</span></span>
          <Icon name="chevronRight" cls="chev" />
        </button>
        <button class="g-row tall choice" onclick={() => go("import")}>
          <span class="tile t-gray big"><Icon name="folder" /></span>
          <span class="c-text"><span class="c-title">Открыть файл KeePass</span><span class="c-sub">Есть файл .kdbx из KeePassXC или с флешки</span></span>
          <Icon name="chevronRight" cls="chev" />
        </button>
      </div>
    {:else if mode === "create"}
      <div class="w-cols">
        <form class="w-form" onsubmit={create} novalidate>
          <div class="group">
            <div class="g-row g-edit" data-invalid={(weakShown && !!weak) || !!missing.pw}>
              <label class="g-label" for="pw">Мастер-пароль</label>
              <input
                id="pw"
                data-first
                type={showPw ? "text" : "password"}
                onkeydown={pwKeys.onkey}
                placeholder="5+ случайных слов или 16+ символов"
                bind:value={password}
                onblur={() => (weakShown = !!password)}
                autocomplete="new-password"
                aria-invalid={(weakShown && !!weak) || missing.pw ? "true" : "false"}
                aria-describedby="pw-hint"
              />
              <PasswordAids keys={pwKeys.state} bind:show={showPw} what="мастер-пароль" />
            </div>
            <div class="g-row g-edit" data-invalid={(mismatchShown && mismatch) || !!missing.pw2}>
              <label class="g-label" for="pw2">Ещё раз</label>
              <input
                id="pw2"
                type={showPw ? "text" : "password"}
                onkeydown={pwKeys.onkey}
                placeholder="повторите пароль"
                bind:value={password2}
                onblur={() => (mismatchShown = !!password2)}
                oninput={() => {
                  if (!mismatch) mismatchShown = false;
                }}
                autocomplete="new-password"
                aria-invalid={(mismatchShown && mismatch) || missing.pw2 ? "true" : "false"}
                aria-describedby="pw2-hint"
              />
            </div>
          </div>
          {#if weakShown && weak}
            <p class="error" id="pw-hint" role="alert"><Icon name="alert" /><span>{weak}</span></p>
          {:else if missing.pw}
            <p class="error" id="pw-hint" role="alert"><Icon name="alert" /><span>Придумайте мастер-пароль.</span></p>
          {:else}
            <p class="g-foot" id="pw-hint">Не меньше 5 случайных слов или 16 символов.</p>
          {/if}
          {#if mismatchShown && mismatch}
            <p class="error" id="pw2-hint" role="alert"><Icon name="alert" /><span>Пароли не совпадают.</span></p>
          {:else if missing.pw2}
            <p class="error" id="pw2-hint" role="alert"><Icon name="alert" /><span>Повторите мастер-пароль.</span></p>
          {:else}
            <span id="pw2-hint" class="sr-only">Повторите пароль, чтобы не ошибиться в нём.</span>
          {/if}
          {#if suggestion}
            <p class="g-foot w-idea">
              <span>Например: <span class="mono selectable">{suggestion}</span></span>
              <button type="button" class="link" onclick={suggest}>Другой пример</button>
            </p>
          {/if}

          <h2 class="g-head">Синхронизация</h2>
          <div class="group">
            <div class="g-row g-edit">
              <label class="g-label" for="repo">Репозиторий</label>
              <input id="repo" class="mono" placeholder="owner/vault" bind:value={repo} autocomplete="off" spellcheck="false" aria-describedby="repo-hint" />
            </div>
          </div>
          <p class="g-foot" id="repo-hint">Необязательно — можно указать потом в настройках. Только приватный репозиторий GitHub.</p>

          <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
          <div class="w-acts">
            <button type="button" class="btn btn-lg btn-pill" onclick={() => go("choose")}>Назад</button>
            <span class="grow"></span>
            {#if busy}<span class="caption secondary">Подбираю защиту под этот Mac — несколько секунд</span>{/if}
            <button type="submit" class="btn btn-primary btn-lg btn-pill" aria-busy={busy}>
              {#if busy}<Icon name="spinner" cls="spin" />Создаю…{:else}Создать базу{/if}
            </button>
          </div>
        </form>

        <aside class="w-advice" aria-labelledby="adv-title">
          <h2 id="adv-title"><Icon name="shield" />Как не потерять доступ</h2>
          <ol>
            <li>Запишите мастер-пароль на бумаге и храните дома. Забытый пароль не восстановит никто — ни Sandiq, ни GitHub.</li>
            <li>Копии vault.kdbx будут на этом Mac, на GitHub и на флешке (Настройки → Копии).</li>
            <li>Если Sandiq не запускается — откройте vault.kdbx в KeePassXC тем же паролем.</li>
            <li>Если пропал доступ к GitHub — база останется на Mac и на флешке.</li>
          </ol>
        </aside>
      </div>
    {:else if mode === "clone"}
      {#if !info.github_connected}
        <GitHubConnect clientId={info.github_client_id} app={info.github_app} onConnected={onDone} />
        <div class="w-acts"><button type="button" class="btn btn-lg btn-pill" onclick={() => go("choose")}>Назад</button></div>
      {:else}
        <form class="w-form" onsubmit={clone} novalidate>
          <div class="group">
            <div class="g-row g-edit" data-invalid={!!missing.repo}>
              <label class="g-label" for="repo2">Репозиторий</label>
              <input
                id="repo2"
                data-first
                class="mono"
                placeholder="owner/vault"
                bind:value={repo}
                list="repos"
                autocomplete="off"
                spellcheck="false"
                aria-invalid={missing.repo ? "true" : "false"}
                aria-describedby="repo2-hint"
              />
            </div>
            <div class="g-row g-edit" data-invalid={!!missing.pw}>
              <label class="g-label" for="pw3">Мастер-пароль</label>
              <input id="pw3" type="password" placeholder="пароль от этой базы" bind:value={password} autocomplete="current-password" aria-invalid={missing.pw ? "true" : "false"} />
            </div>
          </div>
          <datalist id="repos">
            {#each repos as r (r)}<option value={r}></option>{/each}
          </datalist>
          {#if missing.repo}
            <p class="error" id="repo2-hint" role="alert"><Icon name="alert" /><span>Укажите репозиторий, в котором лежит vault.kdbx.</span></p>
          {:else if missing.pw}
            <p class="error" role="alert"><Icon name="alert" /><span>Введите мастер-пароль от этой базы.</span></p>
          {:else}
            <p class="g-foot" id="repo2-hint">Тот же репозиторий, что выбран на другом Mac: владелец/имя.</p>
          {/if}
          <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
          <div class="w-acts">
            <button type="button" class="btn btn-lg btn-pill" onclick={() => go("choose")}>Назад</button>
            <span class="grow"></span>
            <button type="submit" class="btn btn-primary btn-lg btn-pill" aria-busy={busy}>
              {#if busy}<Icon name="spinner" cls="spin" />Скачиваю…{:else}Скачать и открыть{/if}
            </button>
          </div>
        </form>
      {/if}
    {:else}
      <form class="w-form" onsubmit={importFile} novalidate>
        <div class="group">
          <div class="g-row" data-invalid={!!missing.file}>
            <span class="g-label">Файл</span>
            <span class="g-value mono caption selectable">{#if file}{file}{:else}<span class="secondary">не выбран</span>{/if}</span>
            <button type="button" class="btn" data-first onclick={pickFile}><Icon name="folder" />Выбрать…</button>
          </div>
          <div class="g-row g-edit" data-invalid={!!missing.pw}>
            <label class="g-label" for="pw4">Мастер-пароль</label>
            <input id="pw4" type="password" placeholder="пароль от этого файла" bind:value={password} autocomplete="current-password" aria-invalid={missing.pw ? "true" : "false"} />
          </div>
          <div class="g-row g-edit">
            <label class="g-label" for="repo3">Репозиторий</label>
            <input id="repo3" class="mono" placeholder="owner/vault" bind:value={repo} autocomplete="off" spellcheck="false" aria-describedby="repo3-hint" />
          </div>
        </div>
        {#if missing.file}
          <p class="error" role="alert"><Icon name="alert" /><span>Выберите файл .kdbx.</span></p>
        {:else if missing.pw}
          <p class="error" role="alert"><Icon name="alert" /><span>Введите мастер-пароль от этого файла.</span></p>
        {:else}
          <p class="g-foot" id="repo3-hint">Репозиторий для синхронизации — необязательно, можно указать потом в настройках.</p>
        {/if}
        <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
        <div class="w-acts">
          <button type="button" class="btn btn-lg btn-pill" onclick={() => go("choose")}>Назад</button>
          <span class="grow"></span>
          <button type="submit" class="btn btn-primary btn-lg btn-pill" aria-busy={busy}>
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
    padding: var(--s-12) var(--s-4) var(--s-8);
    background: var(--window);
  }
  .w-col {
    width: min(460px, 100%);
  }
  .w-col.wide {
    width: min(820px, 100%);
  }
  .w-head {
    display: grid;
    justify-items: center;
    gap: var(--s-2);
    margin-bottom: var(--s-6);
    text-align: center;
  }
  .w-head :global(.appmark) {
    margin-bottom: var(--s-2);
  }
  .w-head h1.big {
    font-size: var(--t-title1);
    line-height: var(--lh-title1);
  }
  .w-head p {
    max-width: 420px;
  }
  .choice {
    gap: var(--s-3);
    padding-top: var(--s-3);
    padding-bottom: var(--s-3);
    white-space: normal;
  }
  .tile.big {
    width: 32px;
    height: 32px;
    border-radius: 8px;
  }
  .tile.big :global(.ico) {
    width: 18px;
    height: 18px;
  }
  .c-text {
    flex: 1;
    min-width: 0;
    display: grid;
    gap: 2px;
  }
  .c-title {
    font-weight: var(--w-semibold);
  }
  .c-sub {
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
    color: var(--label-2);
  }
  .choices :global(.chev) {
    color: var(--label-2);
  }
  .w-cols {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 300px);
    gap: var(--s-6);
    align-items: start;
  }
  @media (max-width: 760px) {
    .w-cols {
      grid-template-columns: minmax(0, 1fr);
    }
  }
  .g-row input {
    flex: 1;
    min-width: 0;
  }
  .g-row[data-invalid="true"] {
    box-shadow: inset 0 0 0 2px var(--danger);
  }
  .w-idea {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 var(--s-2);
    overflow-wrap: anywhere;
  }
  .w-idea .link {
    min-height: 0;
  }
  .w-acts {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: var(--s-3);
    margin-top: var(--s-5);
  }
  .w-advice {
    padding: var(--s-4);
    border-radius: var(--r-l);
    background: var(--card);
  }
  .w-advice h2 {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    font: var(--w-semibold) var(--t-body) / var(--lh-body) var(--font);
    margin-bottom: var(--s-2);
  }
  .w-advice h2 :global(.ico) {
    color: var(--accent-text);
  }
  .w-advice ol {
    list-style: decimal;
    padding-left: var(--s-5);
    display: grid;
    gap: var(--s-2);
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
  }
</style>
