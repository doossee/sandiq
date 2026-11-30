<script lang="ts">
  import { api, errorText } from "../lib/api";
  import Icon from "./Icon.svelte";

  let { clientId, onConnected }: { clientId: string | null; onConnected: () => void } = $props();
  let mode = $state<"device" | "token">("device");
  let cid = $state("");
  let token = $state("");
  let code = $state<{ user_code: string; verification_uri: string } | null>(null);
  let busy = $state(false);
  let error = $state("");

  $effect(() => {
    if (!cid && clientId) cid = clientId;
  });

  async function device() {
    busy = true;
    error = "";
    try {
      code = await api.githubDeviceStart(cid || null);
      await api.githubDeviceWait();
      onConnected();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
      code = null;
    }
  }

  async function saveToken() {
    busy = true;
    error = "";
    try {
      await api.githubSetToken(token);
      token = "";
      onConnected();
    } catch (e) {
      error = errorText(e);
    } finally {
      busy = false;
    }
  }
</script>

<div class="gh">
  <div class="seg" role="group" aria-label="Способ входа">
    <button type="button" aria-pressed={mode === "device"} onclick={() => (mode = "device")}>Через браузер</button>
    <button type="button" aria-pressed={mode === "token"} onclick={() => (mode = "token")}>Токен доступа</button>
  </div>
  {#if mode === "device"}
    {#if code}
      <p class="gh-text">Откройте <span class="mono selectable">{code.verification_uri}</span> и введите код:</p>
      <div class="code-big selectable">{code.user_code}</div>
      <p class="s-wait secondary" role="status"><Icon name="spinner" cls="spin" />Жду подтверждения на github.com…</p>
    {:else}
      <div class="group">
        <div class="g-row g-edit">
          <label class="g-label" for="cid">Client ID</label>
          <input id="cid" class="mono" bind:value={cid} placeholder="Iv23li…" autocomplete="off" spellcheck="false" aria-describedby="cid-hint" />
        </div>
      </div>
      <p class="g-foot" id="cid-hint">Client ID вашего приложения GitHub. Доступ получит только репозиторий, на который оно установлено (см. README).</p>
      <div class="p-actions end">
        <button type="button" class="btn btn-primary" disabled={!cid} aria-busy={busy} onclick={device}>Получить код</button>
      </div>
    {/if}
  {:else}
    <div class="group">
      <div class="g-row g-edit">
        <label class="g-label" for="tok">Токен</label>
        <input id="tok" type="password" placeholder="github_pat_…" bind:value={token} autocomplete="off" aria-describedby="tok-hint" />
      </div>
    </div>
    <p class="g-foot" id="tok-hint">
      github.com → Settings → Developer settings → Fine-grained tokens. Repository access: только ваш vault; Permissions → Contents: Read and write.
      Токен хранится в связке ключей macOS.
    </p>
    <div class="p-actions end">
      <button type="button" class="btn btn-primary" disabled={!token} aria-busy={busy} onclick={saveToken}>Сохранить токен</button>
    </div>
  {/if}
  <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
</div>

<style>
  .gh {
    display: grid;
    gap: var(--s-3);
  }
  .gh .seg {
    justify-self: start;
  }
  .gh .g-foot {
    margin-top: calc(var(--s-1) * -1);
  }
  .gh .p-actions {
    margin-top: 0;
  }
  .end {
    justify-content: flex-end;
  }
  .g-row input {
    flex: 1;
    min-width: 0;
  }
  .s-wait {
    display: flex;
    align-items: center;
    gap: var(--s-2);
  }
</style>
