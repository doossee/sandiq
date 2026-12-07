<script lang="ts">
  // «Добавить базу»: a new vault (its own file and master password) or one made
  // on another computer. Either becomes the vault in use: the backend switches
  // and the page reloads.
  import { onMount } from "svelte";
  import { api, errorText, type AppInfo, type RemoteVaults } from "../lib/api";
  import { keyState } from "../lib/keystate.svelte";
  import { noteAfterReload } from "../lib/vaults";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";
  import PasswordAids from "./PasswordAids.svelte";

  let { info, onClose }: { info: AppInfo; onClose: () => void } = $props();

  let mode = $state<"new" | "connect">("new");
  let error = $state("");
  let busy = $state(false);

  // a new vault
  let name = $state("");
  let password = $state("");
  let password2 = $state("");
  let showPw = $state(false);
  const pwKeys = keyState();
  let sync = $state<"same" | "other" | "none">("none");
  let repo = $state("");

  // a vault from another computer
  let fromRepo = $state("");
  let found = $state<RemoteVaults | null>(null);
  let finding = $state(false);
  let chosen = $state<string | null>(null);
  let fromPw = $state("");

  onMount(() => {
    sync = info.remote ? "same" : "none";
    fromRepo = info.remote ?? "";
  });

  $effect(() => {
    void mode;
    error = "";
  });

  async function create(e: Event) {
    e.preventDefault();
    if (busy) return;
    if (!name.trim()) return void (error = "Назовите базу: например, «Работа» или «Семья».");
    const weak = await api.checkMasterPassword(password).catch(() => null);
    if (weak) return void (error = weak);
    if (password !== password2) return void (error = "Пароли не совпадают.");
    if (sync === "other" && !repo.trim()) return void (error = "Укажите репозиторий: владелец/имя.");
    busy = true;
    error = "";
    try {
      const made = await api.vaultCreate(name.trim(), password, sync === "other" ? repo.trim() : null, sync === "none");
      password = password2 = "";
      noteAfterReload(`База «${made.name}» создана. Запишите её мастер-пароль на бумаге.`);
    } catch (err) {
      error = errorText(err);
      busy = false;
    }
  }

  async function find() {
    if (finding) return;
    finding = true;
    error = "";
    found = null;
    chosen = null;
    try {
      found = await api.vaultRemoteList(fromRepo.trim() || null);
      chosen = found.vaults.find((v) => !v.connected)?.id ?? null;
    } catch (err) {
      error = errorText(err);
    } finally {
      finding = false;
    }
  }

  async function connect(e: Event) {
    e.preventDefault();
    if (busy) return;
    if (!chosen) return void (error = found ? "Выберите базу." : "Сначала найдите базы в репозитории.");
    if (!fromPw) return void (error = "Введите мастер-пароль этой базы.");
    busy = true;
    error = "";
    try {
      const got = await api.vaultConnect(fromRepo.trim() || null, chosen, fromPw);
      fromPw = "";
      noteAfterReload(`База «${got.name}» подключена.`);
    } catch (err) {
      error = errorText(err);
      busy = false;
    }
  }
</script>

<Dialog title="Добавить базу" kind="sheet" width={540} {onClose}>
  <div class="av-mode">
    <span class="seg" role="group" aria-label="Какую базу">
      <button type="button" aria-pressed={mode === "new"} onclick={() => (mode = "new")}>Новая</button>
      <button
        type="button"
        aria-pressed={mode === "connect"}
        onclick={() => {
          mode = "connect";
          if (!found && fromRepo.trim()) find();
        }}>С другого компьютера</button
      >
    </span>
  </div>

  {#if mode === "new"}
    <form id="av-form" onsubmit={create} novalidate>
      <p class="g-foot av-lead">
        У каждой базы свой файл и свой мастер-пароль. Открыта одна — переключаться можно в боковой панели и на экране блокировки.
      </p>
      <div class="group">
        <div class="g-row g-edit">
          <label class="g-label" for="av-name">Название</label>
          <input id="av-name" data-autofocus placeholder="Работа" bind:value={name} maxlength="64" autocomplete="off" />
        </div>
        <div class="g-row g-edit">
          <label class="g-label" for="av-pw">Мастер-пароль</label>
          <input
            id="av-pw"
            type={showPw ? "text" : "password"}
            onkeydown={pwKeys.onkey}
            placeholder="5+ случайных слов или 16+ символов"
            bind:value={password}
            autocomplete="new-password"
          />
          <PasswordAids keys={pwKeys.state} bind:show={showPw} what="мастер-пароль" />
        </div>
        <div class="g-row g-edit">
          <label class="g-label" for="av-pw2">Ещё раз</label>
          <input id="av-pw2" type={showPw ? "text" : "password"} onkeydown={pwKeys.onkey} placeholder="повторите пароль" bind:value={password2} autocomplete="new-password" />
        </div>
      </div>
      <p class="g-foot">Не повторяйте пароль другой базы: тогда, узнав один, не откроют обе.</p>

      <h2 class="g-head">Синхронизация</h2>
      <div class="group" role="radiogroup" aria-label="Синхронизация">
        {#if info.remote}
          <label class="g-row av-choice">
            <input type="radio" name="av-sync" value="same" bind:group={sync} />
            <span class="g-value">
              Тот же репозиторий, <span class="mono">{info.remote}</span>
              <span class="caption secondary"><br />Своя ветка в нём — на GitHub ничего настраивать не нужно</span>
            </span>
          </label>
        {/if}
        <label class="g-row av-choice">
          <input type="radio" name="av-sync" value="other" bind:group={sync} />
          <span class="g-value">
            Другой репозиторий
            <span class="caption secondary"><br />Например, общий с командой: доступ к нему не откроет другие ваши базы</span>
          </span>
        </label>
        {#if sync === "other"}
          <div class="g-row g-edit">
            <label class="g-label" for="av-repo">Репозиторий</label>
            <input id="av-repo" class="mono" placeholder="owner/team-vault" bind:value={repo} autocomplete="off" spellcheck="false" />
          </div>
        {/if}
        <label class="g-row av-choice">
          <input type="radio" name="av-sync" value="none" bind:group={sync} />
          <span class="g-value">Только на этом компьютере</span>
        </label>
      </div>
    </form>
  {:else}
    <form id="av-form" onsubmit={connect} novalidate>
      <p class="g-foot av-lead">База, созданная на другом компьютере: она скачается из репозитория и откроется своим мастер-паролем.</p>
      <div class="group">
        <div class="g-row g-edit">
          <label class="g-label" for="av-from">Репозиторий</label>
          <input
            id="av-from"
            data-autofocus
            class="mono"
            placeholder="owner/vault"
            bind:value={fromRepo}
            autocomplete="off"
            spellcheck="false"
            onkeydown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                find();
              }
            }}
          />
          <button type="button" class="btn" onclick={find} aria-busy={finding} disabled={finding || !fromRepo.trim()}>
            {#if finding}<Icon name="spinner" cls="spin" />Ищу…{:else}Найти базы{/if}
          </button>
        </div>
      </div>
      {#if found}
        <h2 class="g-head">Базы в {found.repo}</h2>
        <div class="group" role="radiogroup" aria-label="База">
          {#each found.vaults as v (v.id)}
            <label class="g-row av-choice" class:muted={!!v.connected}>
              <input type="radio" name="av-vault" value={v.id} bind:group={chosen} disabled={!!v.connected} />
              <span class="g-value">
                <span class="mono">{v.id}</span>
                {#if v.connected}<span class="caption secondary"> — уже здесь: «{v.connected}»</span>{/if}
              </span>
            </label>
          {:else}
            <div class="g-row"><span class="g-value secondary">Баз в этом репозитории нет</span></div>
          {/each}
        </div>
        {#if chosen}
          <div class="group av-pw">
            <div class="g-row g-edit">
              <label class="g-label" for="av-from-pw">Мастер-пароль</label>
              <input id="av-from-pw" type="password" placeholder="пароль этой базы" bind:value={fromPw} autocomplete="current-password" />
            </div>
          </div>
        {/if}
      {/if}
    </form>
  {/if}

  <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>

  {#snippet actions()}
    {#if busy && mode === "new"}<span class="caption secondary grow">Подбираю защиту под этот Mac — несколько секунд</span>{/if}
    <button type="button" class="btn" onclick={onClose} disabled={busy}>Отмена</button>
    <button type="submit" form="av-form" class="btn btn-primary" aria-busy={busy} disabled={busy || (mode === "connect" && !chosen)}>
      {#if busy}<Icon name="spinner" cls="spin" />{mode === "new" ? "Создаю…" : "Скачиваю…"}{:else}{mode === "new" ? "Создать базу" : "Подключить"}{/if}
    </button>
  {/snippet}
</Dialog>

<style>
  .av-mode {
    display: flex;
    justify-content: center;
    margin-bottom: var(--s-4);
  }
  .av-lead {
    margin-top: 0;
  }
  label.av-choice {
    margin: 0;
    font-size: var(--t-body);
    line-height: var(--lh-body);
    font-weight: var(--w-regular);
    color: var(--label);
    cursor: default;
  }
  .av-choice.muted {
    opacity: 0.6;
  }
  .av-pw {
    margin-top: var(--s-4);
  }
  .grow {
    flex: 1;
  }
</style>
