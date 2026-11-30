<script lang="ts">
  import { api, errorText } from "../lib/api";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";

  let { onClose }: { onClose: () => void } = $props();
  let password = $state("");
  let error = $state("");
  let busy = $state(false);
  let input = $state<HTMLInputElement>();

  async function submit(e?: Event) {
    e?.preventDefault();
    if (busy) return;
    if (!password) {
      error = "Введите мастер-пароль, которым база зашифрована сейчас.";
      input?.focus();
      return;
    }
    busy = true;
    error = "";
    try {
      await api.syncWithNewPassword(password);
      password = "";
      onClose();
    } catch (err) {
      error = errorText(err);
      busy = false;
      setTimeout(() => {
        input?.focus();
        input?.select();
      });
    }
  }
</script>

<Dialog title="База на GitHub не открывается вашим паролем" {onClose}>
  <p>Обычно это значит, что мастер-пароль сменили на другом вашем компьютере. Но так же выглядит и подменённый файл: если вы пароль не меняли, нажмите «Позже» и проверьте репозиторий.</p>
  <p class="caption secondary">Sandiq примет только файл, где пароль сменён не раньше, чем у вас, а слабые параметры шифрования при сохранении поднимет до своих. Ваши правки на этом компьютере не потеряются.</p>
  <form id="np-form" onsubmit={submit} novalidate>
    <label for="np">Мастер-пароль базы на GitHub</label>
    <input
      id="np"
      type="password"
      bind:value={password}
      bind:this={input}
      autocomplete="current-password"
      aria-invalid={error ? "true" : "false"}
      aria-describedby="np-error"
      disabled={busy}
      data-autofocus
    />
    <p class="error" id="np-error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>
  </form>
  {#snippet actions()}
    <button class="btn" type="button" onclick={onClose}>Позже</button>
    <button class="btn btn-primary" type="submit" form="np-form" aria-busy={busy}>
      {#if busy}<Icon name="spinner" cls="spin" />Проверяю…{:else}Получить изменения{/if}
    </button>
  {/snippet}
</Dialog>
