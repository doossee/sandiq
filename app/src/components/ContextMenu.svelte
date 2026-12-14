<script lang="ts">
  import { tick } from "svelte";
  import { htmlMenu, closeMenu } from "../lib/contextmenu.svelte";
  import { keys } from "../lib/platform";

  let box = $state<HTMLDivElement>();
  let pos = $state({ x: 0, y: 0 });

  $effect(() => {
    if (!htmlMenu.open) return;
    pos = { x: htmlMenu.x, y: htmlMenu.y };
    tick().then(() => {
      if (!box) return;
      const r = box.getBoundingClientRect();
      const top = htmlMenu.bottom != null ? htmlMenu.bottom - r.height : htmlMenu.y;
      pos = {
        x: Math.max(4, Math.min(htmlMenu.x, window.innerWidth - r.width - 4)),
        y: Math.max(4, Math.min(top, window.innerHeight - r.height - 4)),
      };
      box.querySelector<HTMLElement>('[role^="menuitem"]:not([aria-disabled="true"])')?.focus();
    });
  });

  function items(): HTMLElement[] {
    return Array.from(box?.querySelectorAll<HTMLElement>('[role^="menuitem"]:not([aria-disabled="true"])') ?? []);
  }

  function onKey(e: KeyboardEvent) {
    const list = items();
    const i = list.indexOf(document.activeElement as HTMLElement);
    if (e.key === "Escape" || e.key === "Tab") {
      e.preventDefault();
      e.stopPropagation();
      closeMenu();
    } else if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      const d = e.key === "ArrowDown" ? 1 : -1;
      list[(i + d + list.length) % list.length]?.focus();
    } else if (e.key === "Home" || e.key === "End") {
      e.preventDefault();
      (e.key === "Home" ? list[0] : list[list.length - 1])?.focus();
    }
  }
</script>

{#if htmlMenu.open}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="cm-scrim" onpointerdown={() => closeMenu(false)} oncontextmenu={(e) => (e.preventDefault(), closeMenu(false))}></div>
  <div class="cm" role="menu" tabindex="-1" bind:this={box} style="left:{pos.x}px; top:{pos.y}px" onkeydown={onKey}>
    {#each htmlMenu.items as it, i (i)}
      {#if "separator" in it}
        <div class="cm-sep" role="separator"></div>
      {:else}
        <button
          role={it.checked !== undefined ? "menuitemcheckbox" : "menuitem"}
          aria-checked={it.checked !== undefined ? it.checked : undefined}
          class="cm-item"
          class:danger={it.danger}
          aria-disabled={it.enabled === false ? "true" : undefined}
          tabindex="-1"
          onclick={() => {
            if (it.enabled === false) return;
            closeMenu();
            it.action();
          }}
          onpointermove={(e) => (e.currentTarget as HTMLElement).focus()}
        >
          {#if htmlMenu.items.some((x) => "checked" in x && x.checked !== undefined)}
            <span class="cm-check" aria-hidden="true">{it.checked ? "✓" : ""}</span>
          {/if}
          <span class="cm-text">{it.text}</span>
          {#if it.keys}<span class="cm-keys">{keys(it.keys)}</span>{/if}
        </button>
      {/if}
    {/each}
  </div>
{/if}

<style>
  .cm-scrim {
    position: fixed;
    inset: 0;
    z-index: 90;
  }
  .cm {
    position: fixed;
    z-index: 91;
    min-width: 220px;
    max-width: 320px;
    padding: 5px;
    border-radius: 10px;
    background: var(--glass);
    -webkit-backdrop-filter: blur(30px) saturate(180%);
    backdrop-filter: blur(30px) saturate(180%);
    box-shadow: inset 0 0.5px 0 var(--glass-hi), var(--shadow-pop);
    animation: cm-in var(--motion-fast) var(--ease);
  }
  @keyframes cm-in {
    from {
      opacity: 0;
      transform: scale(0.98);
    }
  }
  .cm-item {
    display: flex;
    align-items: center;
    gap: var(--s-4);
    width: 100%;
    min-height: 26px;
    padding: 0 var(--s-2) 0 10px;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--label);
    text-align: left;
    font-size: var(--t-body);
  }
  .cm-item:focus {
    outline: none;
    background: var(--accent);
    color: var(--on-accent);
  }
  .cm-item:focus .cm-keys {
    color: var(--on-accent-2);
  }
  .cm-item.danger {
    color: var(--danger);
  }
  .cm-item.danger:focus {
    color: var(--on-accent);
  }
  .cm-item[aria-disabled="true"] {
    opacity: 0.45;
  }
  .cm-text {
    flex: 1;
  }
  .cm-check {
    width: 10px;
    margin-right: calc(var(--s-4) * -1 + 6px);
    font-size: var(--t-caption);
  }
  .cm-keys {
    color: var(--label-2);
    font-size: var(--t-caption);
    letter-spacing: 0.04em;
  }
  .cm-sep {
    height: 1px;
    margin: 4px 10px;
    background: var(--separator);
  }
</style>
