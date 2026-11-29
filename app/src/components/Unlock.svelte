<script lang="ts">
  import { onMount } from "svelte";
  import { api, errorText, type AppInfo } from "../lib/api";

  let { info, onDone }: { info: AppInfo; onDone: () => void } = $props();
  let password = $state("");
  let error = $state("");
  let busy = $state(false);
  let input = $state<HTMLInputElement>();

  async function unlock(e?: Event) {
    e?.preventDefault();
    busy = true;
    error = "";
    try {
      await api.unlock(password);
      password = "";
      onDone();
    } catch (err) {
      error = errorText(err);
      password = "";
      input?.focus();
    } finally {
      busy = false;
    }
  }

  async function touchId() {
    busy = true;
    error = "";
    try {
      await api.unlockTouchId();
      onDone();
    } catch (err) {
      error = errorText(err);
      input?.focus();
    } finally {
      busy = false;
    }
  }

  onMount(() => {
    input?.focus();
    if (info.quick_unlock && info.quick_unlock_usable) touchId();
  });
</script>

<div class="center-screen">
  <form class="card" style="width:min(380px,100%)" onsubmit={unlock}>
    <h1>Sandiq заблокирован</h1>
    <p class="muted">{info.status.text}</p>
    <label for="mp">Мастер-пароль</label>
    <input id="mp" type="password" bind:value={password} bind:this={input} autocomplete="current-password" disabled={busy} />
    {#if error}<div class="error">{error}</div>{/if}
    <div class="row" style="margin-top:14px">
      {#if info.quick_unlock && info.touch_id_available}
        <button type="button" onclick={touchId} disabled={busy || !info.quick_unlock_usable}
          title={info.quick_unlock_usable ? "" : "После перезагрузки и раз в 7 дней нужен мастер-пароль"}>
          Touch ID
        </button>
      {/if}
      <span class="grow"></span>
      <button class="primary" type="submit" disabled={busy || !password}>{busy ? "Открываю…" : "Открыть"}</button>
    </div>
  </form>
</div>
