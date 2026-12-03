<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import { api, errorText, type GitHubApp } from "../lib/api";
  import Icon from "./Icon.svelte";

  let {
    clientId,
    app,
    repo = null,
    active = $bindable(false),
    onConnected,
  }: {
    /** Client ID of the person's own GitHub App, if they set one up */
    clientId: string | null;
    /** the built-in GitHub App; null: this build has none */
    app: GitHubApp | null;
    /** owner/name of the vault repository, when it is already chosen */
    repo?: string | null;
    /** a sign-in is under way (code shown or waiting for the app to be installed) */
    active?: boolean;
    onConnected: () => void;
  } = $props();

  // the main way: the person's own app once they set one up, otherwise the built-in one
  const own = $derived(!!clientId);
  const hasMain = $derived(own || !!app);

  type Step = "start" | "code" | "install" | "expiring";
  type Way = "sandiq" | "own" | "token";
  const wayLabel = (w: Way) => (w === "sandiq" ? (app?.name ?? "Общее приложение") : w === "own" ? "Своё приложение" : "Токен доступа");

  let step = $state<Step>("start");
  let others = $state(false);
  let chosen = $state<Way | null>(null);
  let cid = $state("");
  let token = $state("");
  let code = $state<{ user_code: string; copied: boolean; opened: boolean } | null>(null);
  let viaOwn = $state(false); // the sign-in in progress uses the person's own app
  let expiresIn = $state<number | null>(null);
  let busy = $state<"main" | "sandiq" | "own" | "token" | null>(null);
  let error = $state("");
  let stalled = $state(false);
  let stepEl = $state<HTMLElement>();

  // a newer attempt, «Отмена» or leaving the screen makes an older attempt's answer moot
  let run = 0;
  let poll: ReturnType<typeof setInterval> | undefined;
  let checking = false;

  // the other ways: the built-in app (when the main way is the person's own), an own app, a token
  const ways = $derived<Way[]>([...(own && app ? (["sandiq"] as Way[]) : []), "own", "token"]);
  const way = $derived(chosen && ways.includes(chosen) ? chosen : ways[0]);
  $effect(() => {
    if (!cid && clientId) cid = clientId;
  });

  $effect(() => {
    active = step !== "start";
  });

  const repoName = $derived(repo ? repo.split("/").pop() : null);

  async function showStep(s: Step) {
    step = s;
    await tick();
    stepEl?.focus();
  }

  async function signIn(id: string | null, from: "main" | "sandiq" | "own") {
    const mine = ++run;
    busy = from;
    error = "";
    viaOwn = !!id;
    try {
      const c = await api.githubDeviceStart(id);
      if (mine !== run) return;
      code = c;
      busy = null;
      await showStep("code");
      const r = await api.githubDeviceWait();
      if (mine !== run) return;
      expiresIn = r.expires_in;
      if (r.access === "install") {
        if (!viaOwn) api.githubOpen("install").catch(() => {});
        await showStep("install");
        startPolling(mine);
      } else {
        finish();
      }
    } catch (e) {
      if (mine !== run) return;
      error = errorText(e);
      step = "start";
    } finally {
      if (mine === run) busy = null;
    }
  }

  function cancel() {
    run++;
    stopPolling();
    api.githubDeviceCancel().catch(() => {});
    code = null;
    showStep("start");
  }

  function finish() {
    stopPolling();
    if (expiresIn) showStep("expiring");
    else done();
  }

  function done() {
    run++;
    stopPolling();
    step = "start";
    code = null;
    onConnected();
  }

  // while the person installs the app on github.com, ask GitHub every few seconds
  function startPolling(mine: number) {
    stopPolling();
    stalled = false;
    let ticks = 0;
    poll = setInterval(async () => {
      if (mine !== run || checking) return;
      if (++ticks > 150) {
        // ten minutes: stop asking, the person can ask again
        stopPolling();
        stalled = true;
        return;
      }
      checking = true;
      try {
        const a = await api.githubAccess();
        if (mine !== run) return;
        error = "";
        if (a === "ready") finish();
      } catch (e) {
        if (mine === run) error = errorText(e);
      } finally {
        checking = false;
      }
    }, 4000);
  }

  function stopPolling() {
    clearInterval(poll);
    poll = undefined;
  }

  async function saveToken() {
    const mine = ++run;
    busy = "token";
    error = "";
    try {
      await api.githubSetToken(token);
      if (mine !== run) return;
      token = "";
      onConnected();
    } catch (e) {
      if (mine === run) error = errorText(e);
    } finally {
      if (mine === run) busy = null;
    }
  }

  function open(page: Parameters<typeof api.githubOpen>[0]) {
    api.githubOpen(page).catch((e) => (error = errorText(e)));
  }

  onDestroy(() => {
    if (step === "code") api.githubDeviceCancel().catch(() => {});
    run++;
    stopPolling();
  });
</script>

<div class="gh">
  {#if step === "code" && code}
    <p class="gh-text" tabindex="-1" bind:this={stepEl}>
      {code.opened ? "В браузере открылась страница github.com." : "Откройте github.com/login/device."}
      {code.copied ? "Вставьте туда этот код — он уже скопирован," : "Введите там этот код,"} нажмите Continue, затем Authorize.
    </p>
    <div class="code-big selectable" aria-label="Код для github.com">{code.user_code}</div>
    <p class="s-wait secondary" role="status"><Icon name="spinner" cls="spin" />Жду подтверждения на github.com…</p>
    <div class="p-actions">
      <button type="button" class="btn" onclick={cancel}>Отмена</button>
      <span class="grow"></span>
      <button type="button" class="btn btn-plain" onclick={() => open("device")}><Icon name="external" />Открыть страницу снова</button>
    </div>
  {:else if step === "install"}
    <h4 class="gh-title" tabindex="-1" bind:this={stepEl}>Осталось разрешить доступ к репозиторию</h4>
    {#if viaOwn}
      <p class="gh-text">
        Вход выполнен, но ваше приложение GitHub не установлено на {repo ? repo : "репозиторий с базой"}. На github.com: Settings → Developer
        settings → GitHub Apps → ваше приложение → Install App → Only select repositories → {repoName ?? "репозиторий с базой"}.
      </p>
    {:else}
      <p class="gh-text">
        Вход выполнен. На открывшейся странице github.com установите приложение {app?.name}: Only select repositories →
        <b>{repoName ?? "репозиторий с базой"}</b> → Install. Доступа к другим репозиториям у Sandiq не будет.
      </p>
    {/if}
    {#if stalled}
      <p class="secondary" role="status">Доступ так и не появился. Установите приложение и нажмите «Проверить снова».</p>
    {:else}
      <p class="s-wait secondary" role="status"><Icon name="spinner" cls="spin" />Жду, пока доступ появится…</p>
    {/if}
    <div class="p-actions">
      <button type="button" class="btn" onclick={done}>Позже</button>
      <span class="grow"></span>
      {#if stalled}<button type="button" class="btn btn-plain" onclick={() => startPolling(run)}>Проверить снова</button>{/if}
      <button type="button" class="btn btn-plain" onclick={() => open(viaOwn ? "apps" : "install")}><Icon name="external" />Открыть github.com</button>
    </div>
  {:else if step === "expiring"}
    <p class="gh-text warn" tabindex="-1" bind:this={stepEl}>
      <Icon name="alert" cls="is-warning" /><span>
        Вход выполнен, но GitHub отключит его через {Math.max(1, Math.round((expiresIn ?? 0) / 3600))} ч: у вашего приложения GitHub
        включено «Expire user authorization tokens». Снимите эту галочку в настройках приложения и войдите заново — тогда вход будет
        бессрочным.
      </span>
    </p>
    <div class="p-actions">
      <button type="button" class="btn btn-plain" onclick={() => open("apps")}><Icon name="external" />Настройки приложений</button>
      <span class="grow"></span>
      <button type="button" class="btn" onclick={done}>Понятно</button>
    </div>
  {:else}
    {#if hasMain}
      <div class="gh-main">
        <button type="button" class="btn btn-primary" aria-busy={busy === "main"} disabled={!!busy} onclick={() => signIn(own ? clientId : null, "main")}>
          {#if busy === "main"}<Icon name="spinner" cls="spin" />{/if}Войти через GitHub
        </button>
        <p class="g-foot">
          {#if own}
            Через ваше приложение GitHub <span class="mono">{clientId}</span>.
          {:else}
            Откроется github.com: вставьте код и подтвердите вход. Потом выберите репозиторий с базой — Sandiq получит доступ только к нему.
          {/if}
        </p>
      </div>
      <button type="button" class="link more" aria-expanded={others} aria-controls="gh-others" onclick={() => (others = !others)}>
        Другие способы входа<Icon name={others ? "chevronDown" : "chevronRight"} />
      </button>
    {/if}
    {#if others || !hasMain}
      <div class="gh-others" id="gh-others">
        <div class="seg" role="group" aria-label="Способ входа">
          {#each ways as w (w)}
            <button type="button" aria-pressed={way === w} onclick={() => (chosen = w)}>{wayLabel(w)}</button>
          {/each}
        </div>
        {#if way === "sandiq"}
          <p class="g-foot">Общее приложение {app?.name}: настраивать ничего не нужно, вход по коду на github.com.</p>
          <div class="p-actions end">
            <button type="button" class="btn" aria-busy={busy === "sandiq"} disabled={!!busy} onclick={() => signIn(null, "sandiq")}>Войти через {app?.name}</button>
          </div>
        {:else if way === "own"}
          <div class="group">
            <div class="g-row g-edit">
              <label class="g-label" for="cid">Client ID</label>
              <input id="cid" class="mono" bind:value={cid} placeholder="Iv23li…" autocomplete="off" spellcheck="false" aria-describedby="cid-hint" />
            </div>
          </div>
          <p class="g-foot" id="cid-hint">
            Своё приложение GitHub: доступ к репозиторию не получит никто, кроме вас. Создайте его один раз
            (<button type="button" class="link" onclick={() => open("new-app")}>на github.com<Icon name="external" /></button>), включите Device Flow,
            снимите «Expire user authorization tokens» и установите только на репозиторий с базой. Подробно — в README.
          </p>
          <div class="p-actions end">
            <button type="button" class="btn" class:btn-primary={!hasMain} aria-busy={busy === "own"} disabled={!cid.trim() || !!busy} onclick={() => signIn(cid.trim(), "own")}>Войти через своё приложение</button>
          </div>
        {:else}
          <div class="group">
            <div class="g-row g-edit">
              <label class="g-label" for="tok">Токен</label>
              <input id="tok" type="password" placeholder="github_pat_…" bind:value={token} autocomplete="off" aria-describedby="tok-hint" />
            </div>
          </div>
          <p class="g-foot" id="tok-hint">
            Fine-grained токен (<button type="button" class="link" onclick={() => open("new-token")}>создать на github.com<Icon name="external" /></button>):
            Repository access — только репозиторий с базой; Permissions → Contents: Read and write. Токен хранится в связке ключей.
          </p>
          <div class="p-actions end">
            <button type="button" class="btn" aria-busy={busy === "token"} disabled={!token || !!busy} onclick={saveToken}>Сохранить токен</button>
          </div>
        {/if}
      </div>
    {/if}
  {/if}
  <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
</div>

<style>
  .gh {
    display: grid;
    gap: var(--s-3);
  }
  .gh-main {
    display: grid;
    gap: var(--s-2);
    justify-items: start;
  }
  .gh-main .g-foot {
    margin: 0;
  }
  .more {
    justify-self: start;
  }
  .gh-others {
    display: grid;
    gap: var(--s-3);
  }
  .gh .seg {
    justify-self: start;
  }
  .gh-others .g-foot {
    margin-top: calc(var(--s-1) * -1);
  }
  .gh .p-actions {
    margin-top: 0;
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
  .grow {
    flex: 1;
  }
  .end {
    justify-content: flex-end;
  }
  .g-row input {
    flex: 1;
    min-width: 0;
  }
  .gh-title {
    margin: 0;
    font-weight: var(--w-semibold);
  }
  .gh-text {
    margin: 0;
  }
  .gh-title:focus,
  .gh-text:focus {
    outline: none;
  }
  .warn {
    display: flex;
    gap: var(--s-2);
    align-items: flex-start;
  }
  .s-wait {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    margin: 0;
  }
  .code-big {
    margin: 0;
  }
  .g-foot .link {
    font-weight: inherit;
    min-height: 0;
    display: inline;
    white-space: nowrap;
  }
  .g-foot .link :global(.ico) {
    vertical-align: -2px;
    margin-left: 2px;
  }
</style>
