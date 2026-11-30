<script lang="ts">
  // Caps Lock, keyboard layout and a «show» toggle for a row of password
  // fields — the same aids as on the unlock screen.
  import Icon from "./Icon.svelte";
  import type { KeyState } from "../lib/keystate.svelte";

  let { keys, show = $bindable(false), what = "пароль" }: { keys: KeyState; show?: boolean; what?: string } = $props();
</script>

<span class="aids">
  {#if keys.caps}<span class="hint is-warning" title="Включён Caps Lock"><Icon name="capslock" /><span class="sr-only">Caps Lock</span></span>{/if}
  {#if keys.layout}<span class="hint" title="Раскладка клавиатуры">{keys.layout === "ru" ? "RU" : "EN"}</span>{/if}
  <button
    type="button"
    class="btn btn-icon"
    onclick={() => (show = !show)}
    aria-label={(show ? "Скрыть " : "Показать ") + what}
    aria-pressed={show}
    data-tip={show ? "Скрыть" : "Показать"}
    data-tip-pos="side"
  >
    <Icon name={show ? "eyeOff" : "eye"} />
  </button>
</span>

<style>
  .aids {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    flex: none;
  }
  .hint {
    display: inline-flex;
    align-items: center;
    height: 20px;
    padding: 0 6px;
    border-radius: var(--r-pill);
    background: var(--fill-2);
    font-size: var(--t-caption);
    font-weight: var(--w-semibold);
    color: var(--label);
  }
  .hint.is-warning {
    background: var(--warning-soft);
    color: var(--warning);
  }
  .hint :global(.ico) {
    width: 13px;
    height: 13px;
  }
</style>
