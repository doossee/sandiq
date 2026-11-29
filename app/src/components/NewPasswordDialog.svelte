<script lang="ts">
  import { api, errorText } from "../lib/api";
  let { onClose }: { onClose: () => void } = $props();
  let password = $state("");
  let error = $state("");
  let busy = $state(false);

  async function submit(e: Event) {
    e.preventDefault();
    busy = true;
    error = "";
    try {
      await api.syncWithNewPassword(password);
      onClose();
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
      password = "";
    }
  }
</script>

<div class="modal-backdrop">
  <form class="card modal" onsubmit={submit}>
    <h2>Мастер-пароль изменён на другом компьютере</h2>
    <p class="muted">Введите новый мастер-пароль, чтобы получить изменения. Ваши правки на этом компьютере сохранятся.</p>
    <input type="password" bind:value={password} autocomplete="current-password" />
    {#if error}<div class="error">{error}</div>{/if}
    <div class="row" style="margin-top:12px">
      <button type="button" onclick={onClose}>Позже</button>
      <span class="grow"></span>
      <button class="primary" disabled={busy || !password}>Продолжить</button>
    </div>
  </form>
</div>
