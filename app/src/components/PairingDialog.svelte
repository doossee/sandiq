<script lang="ts">
  import Dialog from "./Dialog.svelte";

  let { request, onAnswer }: { request: { name: string; code: string }; onAnswer: (accept: boolean) => void } = $props();
  const pretty = $derived(request.code.slice(0, 3) + " " + request.code.slice(3));
  // "Connect" works only after a moment: a click meant for something else
  // must not land on a dialog that has just appeared.
  let ready = $state(false);
  $effect(() => {
    const t = setTimeout(() => (ready = true), 1200);
    return () => clearTimeout(t);
  });
</script>

<Dialog title="Подключить браузер?" onClose={() => onAnswer(false)}>
  <p>Расширение «{request.name}» просит доступ к паролям. Подключайте, только если в расширении показан этот же код:</p>
  <div class="code-big" aria-label={"Код " + request.code.split("").join(" ")}>{pretty}</div>
  <p class="caption secondary">Если кода в расширении нет или он другой — нажмите «Не подключать»: кто-то пытается подключиться вместо вас.</p>
  {#snippet actions()}
    <button class="btn" data-autofocus onclick={() => onAnswer(false)}>Не подключать</button>
    <button class="btn btn-primary" disabled={!ready} onclick={() => ready && onAnswer(true)}>Коды совпадают — подключить</button>
  {/snippet}
</Dialog>
