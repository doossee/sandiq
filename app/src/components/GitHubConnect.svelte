<script lang="ts">
  import { api, errorText } from "../lib/api";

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

<div>
  <div class="row" style="margin-bottom:8px">
    <button class:primary={mode === "device"} onclick={() => (mode = "device")}>Войти через GitHub</button>
    <button class:primary={mode === "token"} onclick={() => (mode = "token")}>Токен доступа</button>
  </div>
  {#if mode === "device"}
    {#if code}
      <p>Откройте <span class="mono">{code.verification_uri}</span> и введите код:</p>
      <div class="code-big">{code.user_code}</div>
      <p class="muted">Жду подтверждения на github.com…</p>
    {:else}
      <p class="muted">Доступ получит только репозиторий, на который установлено ваше приложение GitHub (см. README).</p>
      <label for="cid">Client ID приложения GitHub</label>
      <input id="cid" bind:value={cid} placeholder="Iv23li…" />
      <button class="primary" style="margin-top:10px" disabled={busy || !cid} onclick={device}>Получить код</button>
    {/if}
  {:else}
    <p class="muted">
      github.com → Settings → Developer settings → Fine-grained tokens. Repository access: только ваш vault;
      Permissions → Contents: Read and write.
    </p>
    <label for="tok">Токен</label>
    <input id="tok" type="password" bind:value={token} autocomplete="off" />
    <button class="primary" style="margin-top:10px" disabled={busy || !token} onclick={saveToken}>Сохранить в связке ключей</button>
  {/if}
  {#if error}<div class="error">{error}</div>{/if}
</div>
