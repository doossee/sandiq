<script lang="ts">
  import { onMount, type Snippet } from "svelte";

  // kind "alert": a small centred macOS alert (icon, title, message, buttons).
  // kind "sheet": a panel with a title bar, scrolling body and a button row.
  let {
    title,
    kind = "alert",
    width = 0,
    onClose,
    children,
    actions,
    headerExtra,
  }: {
    title: string;
    kind?: "alert" | "sheet";
    width?: number;
    onClose: () => void;
    children: Snippet;
    actions?: Snippet;
    headerExtra?: Snippet;
  } = $props();

  let box = $state<HTMLDivElement>();
  const titleId = "dlg-" + Math.random().toString(36).slice(2);
  let previous: Element | null = null;

  function focusables(): HTMLElement[] {
    return Array.from(
      box?.querySelectorAll<HTMLElement>('button, input, textarea, select, a[href], [tabindex]:not([tabindex="-1"])') ?? [],
    ).filter((el) => !el.hasAttribute("disabled") && el.offsetParent !== null);
  }

  function onKey(e: KeyboardEvent) {
    // a dialog opened from inside this one handles its own keys
    if ((e.target as HTMLElement).closest?.("[aria-modal=true]") !== box) return;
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
  <div
    class={kind === "alert" ? "alert" : "sheet"}
    style={width ? `width:min(${width}px,100%)` : ""}
    role={kind === "alert" ? "alertdialog" : "dialog"}
    aria-modal="true"
    aria-labelledby={titleId}
    bind:this={box}
    onkeydown={onKey}
    tabindex="-1"
  >
    {#if kind === "alert"}
      <div class="appmark" style="--mark:56px" aria-hidden="true">
        <svg viewBox="0 0 16 16"><circle cx="8" cy="6.6" r="2.3" /><path d="M6.9 8.3 6.2 12.4h3.6L9.1 8.3z" /></svg>
      </div>
      <h2 id={titleId} class="a-title">{title}</h2>
      <div class="a-body">{@render children()}</div>
      {#if actions}<div class="a-actions">{@render actions()}</div>{/if}
    {:else}
      <header class="s-head">
        <h2 id={titleId}>{title}</h2>
        {#if headerExtra}{@render headerExtra()}{/if}
      </header>
      <div class="s-body">{@render children()}</div>
      {#if actions}<footer class="s-actions">{@render actions()}</footer>{/if}
    {/if}
  </div>
</div>

<style>
  .alert {
    width: min(300px, 100%);
    display: grid;
    justify-items: center;
    gap: var(--s-2);
    padding: var(--s-5) var(--s-4) var(--s-4);
    border-radius: var(--r-xl);
    background: var(--glass);
    -webkit-backdrop-filter: blur(30px) saturate(180%);
    backdrop-filter: blur(30px) saturate(180%);
    box-shadow: inset 0 0.5px 0 var(--glass-hi), var(--shadow-sheet);
    text-align: center;
    animation: sheet-in var(--motion) var(--ease);
  }
  .alert .appmark {
    margin-bottom: var(--s-1);
  }
  .a-title {
    font: var(--w-bold) var(--t-body) / var(--lh-body) var(--font);
  }
  .a-body {
    display: grid;
    gap: var(--s-2);
    font-size: var(--t-caption);
    line-height: var(--lh-caption);
  }
  .a-actions {
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: 1fr;
    gap: var(--s-2);
    width: 100%;
    margin-top: var(--s-2);
  }
  /* three choices stack, the default on top (macOS) */
  .a-actions:global(:has(> :nth-child(3))) {
    grid-auto-flow: row;
  }
  .a-actions :global(.btn) {
    width: 100%;
    white-space: normal;
    height: auto;
    min-height: 28px;
    padding: 4px var(--s-2);
  }
  .s-head {
    display: flex;
    align-items: center;
    gap: var(--s-3);
    padding: var(--s-4) var(--s-5) var(--s-3);
  }
  .s-head h2 {
    flex: 1;
  }
  .s-body {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 var(--s-5) var(--s-5);
  }
  .s-actions {
    display: flex;
    justify-content: flex-end;
    gap: var(--s-2);
    padding: var(--s-3) var(--s-5);
    border-top: 1px solid var(--separator);
  }
</style>
