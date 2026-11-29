<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type AppInfo } from "../lib/api";
  import GitHubConnect from "./GitHubConnect.svelte";

  let { info, onDone }: { info: AppInfo; onDone: () => void } = $props();

  let mode = $state<"choose" | "create" | "clone" | "import">("choose");
  let password = $state("");
  let password2 = $state("");
  let repo = $state("");
  let file = $state("");
  let busy = $state(false);
  let error = $state("");
  let weak = $state<string | null>(null);
  let suggestion = $state("");
  let repos = $state<string[]>([]);

  $effect(() => {
    if (mode === "clone" && info.github_connected && !repos.length) {
      api.githubRepos().then((r) => {
        repos = r;
        if (!repo && r.length === 1) repo = r[0];
        else if (!repo) repo = r.find((x) => x.endsWith("/vault")) ?? "";
      }).catch(() => {});
    }
  });

  async function suggest() {
    const r = await api.generate({ kind: "passphrase", passphrase: { words: 5, separator: "-" } });
    suggestion = r.password;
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
    api.checkMasterPassword(p).then((r) => (weak = r));
  });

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

  async function pickFile() {
    const f = await open({ multiple: false, filters: [{ name: "KeePass", extensions: ["kdbx"] }] });
    if (typeof f === "string") file = f;
  }
</script>

<div class="center-screen">
  <div class="card" style="width: min(520px, 100%)">
    <h1>Sandiq</h1>
    <p class="muted">Пароли в одном зашифрованном файле KeePass, синхронизация через ваш приватный репозиторий GitHub.</p>

    {#if mode === "choose"}
      <div style="display:grid; gap:10px; margin-top:16px">
        <button class="primary" onclick={() => (mode = "create")}>Создать новую базу</button>
        <button onclick={() => (mode = "clone")}>Войти через GitHub — база уже есть на другом компьютере</button>
        <button onclick={() => (mode = "import")}>Взять существующий файл KeePass (.kdbx)</button>
      </div>
    {:else if mode === "create"}
      <h2 style="margin-top:16px">Новая база</h2>
      <label for="pw">Мастер-пароль (не меньше 5 случайных слов или 16 символов)</label>
      <input id="pw" type="password" bind:value={password} autocomplete="new-password" />
      {#if weak}<div class="muted" style="color:var(--danger)">{weak}</div>{/if}
      <div class="muted" style="margin-top:6px">
        Например: <span class="mono">{suggestion}</span>
        <button class="link" onclick={suggest}>другой</button>
      </div>
      <label for="pw2">Ещё раз</label>
      <input id="pw2" type="password" bind:value={password2} autocomplete="new-password" />
      <label for="repo">Репозиторий для синхронизации (можно позже)</label>
      <input id="repo" placeholder="owner/vault" bind:value={repo} />
      <div class="card" style="background:var(--warn-soft); border:none; margin-top:14px; padding:12px">
        <strong>Как не потерять доступ</strong>
        <ol style="margin:6px 0 0; padding-left:18px">
          <li>Запишите мастер-пароль на бумаге и храните дома. Его потерю исправить нельзя.</li>
          <li>Копии vault.kdbx: этот Mac, GitHub, флешка (Настройки → Резервная копия).</li>
          <li>Если Sandiq не запускается — откройте vault.kdbx в KeePassXC тем же паролем.</li>
          <li>Если потерян доступ к GitHub — база есть на Mac и на флешке.</li>
        </ol>
      </div>
      {#if error}<div class="error">{error}</div>{/if}
      <div class="row" style="margin-top:14px">
        <button onclick={() => (mode = "choose")}>Назад</button>
        <span class="grow"></span>
        <button
          class="primary"
          disabled={busy || !password || password !== password2 || !!weak}
          onclick={() => run(() => api.create(password, repo || null))}
        >
          {busy ? "Создаю… (подбираю Argon2id)" : "Создать"}
        </button>
      </div>
    {:else if mode === "clone"}
      <h2 style="margin-top:16px">База с другого компьютера</h2>
      {#if !info.github_connected}
        <GitHubConnect clientId={info.github_client_id} onConnected={onDone} />
      {:else}
        <label for="repo2">Репозиторий</label>
        <input id="repo2" placeholder="owner/vault" bind:value={repo} list="repos" />
        <datalist id="repos">
          {#each repos as r (r)}<option value={r}></option>{/each}
        </datalist>
        <label for="pw3">Мастер-пароль</label>
        <input id="pw3" type="password" bind:value={password} />
        {#if error}<div class="error">{error}</div>{/if}
        <div class="row" style="margin-top:14px">
          <button onclick={() => (mode = "choose")}>Назад</button>
          <span class="grow"></span>
          <button class="primary" disabled={busy || !repo || !password} onclick={() => run(() => api.clone(repo, password))}>
            {busy ? "Скачиваю…" : "Скачать и открыть"}
          </button>
        </div>
      {/if}
    {:else}
      <h2 style="margin-top:16px">Файл KeePass</h2>
      <p class="muted">Файл останется совместимым с KeePassXC. Если в нём старый способ защиты ключа, он будет заменён на Argon2id.</p>
      <div class="row">
        <input readonly value={file} placeholder="vault.kdbx" />
        <button onclick={pickFile}>Выбрать…</button>
      </div>
      <label for="pw4">Мастер-пароль файла</label>
      <input id="pw4" type="password" bind:value={password} />
      <label for="repo3">Репозиторий для синхронизации (можно позже)</label>
      <input id="repo3" placeholder="owner/vault" bind:value={repo} />
      {#if error}<div class="error">{error}</div>{/if}
      <div class="row" style="margin-top:14px">
        <button onclick={() => (mode = "choose")}>Назад</button>
        <span class="grow"></span>
        <button class="primary" disabled={busy || !file || !password} onclick={() => run(() => api.importFile(file, password, repo || null))}>
          {busy ? "Открываю…" : "Открыть"}
        </button>
      </div>
    {/if}
  </div>
</div>
