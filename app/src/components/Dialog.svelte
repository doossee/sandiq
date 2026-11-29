<script lang="ts">
  import { onMount, type Snippet } from "svelte";

  let {
    title,
    onClose,
    children,
    actions,
  }: { title: string; onClose: () => void; children: Snippet; actions?: Snippet } = $props();

  let box = $state<HTMLDivElement>();
  const titleId = "dlg-" + Math.random().toString(36).slice(2);
  let previous: Element | null = null;

  function focusables(): HTMLElement[] {
    return Array.from(
      box?.querySelectorAll<HTMLElement>('button, input, textarea, select, a[href], [tabindex]:not([tabindex="-1"])') ?? [],
    ).filter((el) => !el.hasAttribute("disabled"));
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === "Tab") {
      const items = focusables();
      if (!items.length) return;
      const first = items[0];
      const last = items[items.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    }
  }

  onMount(() => {
    previous = document.activeElement;
    const auto = box?.querySelector<HTMLElement>("[data-autofocus]") ?? focusables()[0];
    auto?.focus();
    return () => (previous as HTMLElement | null)?.focus?.();
  });
</script>

<div class="modal-backdrop">
  <div class="card modal dialog" role="dialog" aria-modal="true" aria-labelledby={titleId} bind:this={box} onkeydown={onKey} tabindex="-1">
    <h2 id={titleId}>{title}</h2>
    <div class="dialog-body">{@render children()}</div>
    {#if actions}<div class="dialog-actions">{@render actions()}</div>{/if}
  </div>
</div>

<style>
  .dialog {
    padding: var(--space-6);
  }
  .dialog-body {
    display: grid;
    gap: var(--space-2);
  }
  .dialog-actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--space-2);
    margin-top: var(--space-6);
  }
</style>
