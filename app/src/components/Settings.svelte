<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, errorText, type AppInfo, type Pairing } from "../lib/api";
  import { toast } from "../lib/toast.svelte";
  import GitHubConnect from "./GitHubConnect.svelte";

  let { info, onChanged, onClose }: { info: AppInfo; onChanged: () => void; onClose: () => void } = $props();

  let repo = $state("");
  let autolock = $state(10);
  let clipboard = $state(30);
  let device = $state("");
  let pairings = $state<Pairing[]>([]);
  let current = $state("");
  let next = $state("");
  let next2 = $state("");
  let pwError = $state("");

  onMount(async () => {
    repo = info.remote ?? "";
    autolock = info.settings.autolock_minutes;
    clipboard = info.settings.clipboard_seconds;
    device = info.device_name;
    pairings = await api.pairings();
  });

  async function run(fn: () => Promise<unknown>, ok: string) {
    try {
      await fn();
      toast(ok);
      onChanged();
    } catch (e) {
      toast(errorText(e), "error", 8000);
    }
  }

  async function backup() {
    const dir = await open({ directory: true, title: "Куда сохранить копию (флешка)" });
    if (typeof dir === "string") run(() => api.backup(dir), "Копия сохранена и проверена");
  }

  async function changePassword(e: Event) {
    e.preventDefault();
    pwError = (await api.checkMasterPassword(next)) ?? "";
    if (pwError) return;
    if (next !== next2) {
      pwError = "Пароли не совпадают";
      return;
    }
    try {
      await api.changeMasterPassword(current, next);
      current = next = next2 = "";
      toast("Мастер-пароль изменён. Другие компьютеры спросят его при синхронизации.");
    } catch (err) {
      pwError = errorText(err);
    }
  }
</script>

<div class="settings">
  <div class="row"><h2 class="grow">Настройки</h2><button onclick={onClose}>Готово</button></div>

  <section>
    <h3>Синхронизация с GitHub</h3>
    <p class="muted">{info.status.text}</p>
    <label for="repo">Приватный репозиторий</label>
    <div class="row">
      <input id="repo" placeholder="owner/vault" bind:value={repo} />
      <button onclick={() => run(() => api.setRemote(repo), "Репозиторий сохранён")} disabled={!repo}>Сохранить</button>
    </div>
    {#if info.github_connected}
      <p>GitHub подключён. <button class="link" onclick={() => run(() => api.githubLogout(), "Токен удалён")}>Отключить</button></p>
    {:else}
      <GitHubConnect clientId={info.github_client_id} onConnected={() => { toast("GitHub подключён"); onChanged(); }} />
    {/if}
  </section>

  <section>
    <h3>Безопасность</h3>
    <label for="al">Блокировать после бездействия, минут (0 — не блокировать)</label>
    <input id="al" type="number" min="0" max="1440" bind:value={autolock} />
    <label for="cb">Очищать буфер обмена через, секунд</label>
    <input id="cb" type="number" min="5" max="600" bind:value={clipboard} />
    <button style="margin-top:8px" onclick={() => run(() => api.updateSettings({ autolock_minutes: autolock, clipboard_seconds: clipboard }), "Сохранено")}>Сохранить</button>
    <p class="muted">Sandiq блокируется также при сне Mac и блокировке экрана.</p>

    {#if info.touch_id_available}
      <label class="check">
        <input type="checkbox" checked={info.quick_unlock} onchange={(e) => run(() => api.setQuickUnlock((e.currentTarget as HTMLInputElement).checked), "Готово")} />
        Разблокировка по Touch ID (после перезагрузки и раз в 7 дней — мастер-пароль)
      </label>
    {:else}
      <p class="muted">Touch ID на этом компьютере недоступен.</p>
    {/if}

    <form onsubmit={changePassword}>
      <h3>Сменить мастер-пароль</h3>
      <input type="password" placeholder="Текущий" bind:value={current} autocomplete="current-password" />
      <input type="password" placeholder="Новый (5+ слов или 16+ символов)" bind:value={next} autocomplete="new-password" style="margin-top:6px" />
      <input type="password" placeholder="Новый ещё раз" bind:value={next2} autocomplete="new-password" style="margin-top:6px" />
      {#if pwError}<div class="error">{pwError}</div>{/if}
      <button style="margin-top:8px" disabled={!current || !next}>Сменить</button>
    </form>
  </section>

  <section>
    <h3>Браузеры</h3>
    <p class="muted">
      Расширение Sandiq для Chrome и Edge подключается к приложению через Native Messaging.
      <button class="link" onclick={() => run(async () => { const files = await api.installBrowserHost(); return files; }, "Готово: браузеры найдут Sandiq")}>Зарегистрировать в браузерах</button>
    </p>
    {#if !pairings.length}<p class="muted">Нет подключённых расширений.</p>{/if}
    {#each pairings as p (p.client_id)}
      <div class="row">
        <span class="grow">{p.name}</span>
        <button class="icon danger" onclick={async () => { await api.unpair(p.client_id); pairings = await api.pairings(); }}>Отключить</button>
      </div>
    {/each}
  </section>

  <section>
    <h3>Резервная копия</h3>
    <p class="muted">Копия файла на флешку с проверкой, что она открывается. Sandiq напоминает раз в неделю.</p>
    <button onclick={backup}>Сохранить копию…</button>
  </section>

  <section>
    <h3>Этот компьютер</h3>
    <label for="dev">Имя (в истории синхронизации)</label>
    <div class="row">
      <input id="dev" bind:value={device} />
      <button onclick={() => run(() => api.updateSettings({ device_name: device }), "Сохранено")}>Сохранить</button>
    </div>
    <p class="muted mono small">{info.db_file}</p>
  </section>
</div>

<style>
  .settings {
    max-width: 620px;
  }
  section {
    border-top: 1px solid var(--border);
    padding: 6px 0 14px;
  }
  .check {
    display: flex;
    gap: 8px;
    align-items: center;
    color: var(--text);
    font-size: 14px;
  }
  .check input {
    width: auto;
  }
  .small {
    font-size: 11px;
  }
</style>
