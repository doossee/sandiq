<script lang="ts">
  let { request, onAnswer }: { request: { name: string; code: string }; onAnswer: (accept: boolean) => void } = $props();
  const pretty = $derived(request.code.slice(0, 3) + " " + request.code.slice(3));
</script>

<div class="modal-backdrop">
  <div class="card modal" role="dialog" aria-modal="true" aria-labelledby="pair-title">
    <h2 id="pair-title">Подключить браузер?</h2>
    <p>Расширение «{request.name}» просит доступ к паролям. Подключайте, только если этот же код показан в расширении:</p>
    <div class="code-big">{pretty}</div>
    <div class="row">
      <button onclick={() => onAnswer(false)}>Отмена</button>
      <span class="grow"></span>
      <button class="primary" onclick={() => onAnswer(true)}>Коды совпадают — подключить</button>
    </div>
  </div>
</div>
