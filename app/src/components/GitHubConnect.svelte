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
      <p>Откройте <span class="mono">{code.verification_uri}</span> и введите код:</p>
      <div class="code-big">{code.user_code}</div>
      <p class="s-wait secondary" role="status"><Icon name="spinner" cls="spin" />Жду подтверждения на github.com…</p>
    {:else}
      <label for="cid">Client ID приложения GitHub</label>
      <input id="cid" bind:value={cid} placeholder="Iv23li…" autocomplete="off" spellcheck="false" aria-describedby="cid-hint" />
      <p class="hint" id="cid-hint">Доступ получит только репозиторий, на который установлено ваше приложение GitHub (см. README).</p>
      <div class="p-actions">
        <button type="button" class="btn btn-primary" disabled={!cid} aria-busy={busy} onclick={device}>Получить код</button>
      </div>
    {/if}
  {:else}
    <label for="tok">Токен</label>
    <input id="tok" type="password" bind:value={token} autocomplete="off" aria-describedby="tok-hint" />
    <p class="hint" id="tok-hint">
      github.com → Settings → Developer settings → Fine-grained tokens. Repository access: только ваш vault; Permissions →
      Contents: Read and write.
    </p>
    <div class="p-actions">
      <button type="button" class="btn btn-primary" disabled={!token} aria-busy={busy} onclick={saveToken}>Сохранить в связке ключей</button>
    </div>
  {/if}
  <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
</div>

<style>
  .gh {
    margin-top: var(--space-3);
  }
  .s-wait {
    display: flex;
    align-items: center;
    gap: var(--space-2);
  }
</style>
