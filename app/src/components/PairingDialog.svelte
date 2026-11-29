<script lang="ts">
  import Dialog from "./Dialog.svelte";

  let { request, onAnswer }: { request: { name: string; code: string }; onAnswer: (accept: boolean) => void } = $props();
  const pretty = $derived(request.code.slice(0, 3) + " " + request.code.slice(3));
</script>

<Dialog title="Подключить браузер?" onClose={() => onAnswer(false)}>
  <p>Расширение «{request.name}» просит доступ к паролям. Подключайте, только если в расширении показан этот же код:</p>
  <div class="code-big" aria-label={"Код " + request.code.split("").join(" ")}>{pretty}</div>
  <p class="caption secondary">Если кода в расширении нет или он другой — нажмите «Не подключать»: кто-то пытается подключиться вместо вас.</p>
  {#snippet actions()}
    <button class="btn" data-autofocus onclick={() => onAnswer(false)}>Не подключать</button>
    <button class="btn btn-primary" onclick={() => onAnswer(true)}>Коды совпадают — подключить</button>
  {/snippet}
</Dialog>
