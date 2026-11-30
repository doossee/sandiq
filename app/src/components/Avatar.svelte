<script lang="ts">
  import { monogram } from "../lib/avatar";
  let { title, urls = [], size = 32 }: { title: string; urls?: string[]; size?: number } = $props();
  const m = $derived(monogram(title, urls));
</script>

<span class="avatar" aria-hidden="true" style="--size:{size}px; background:{m.background}">{m.letter}</span>

<style>
  .avatar {
    display: inline-grid;
    place-items: center;
    flex: none;
    width: var(--size);
    height: var(--size);
    border-radius: 24%;
    color: #ffffff;
    font: 600 calc(var(--size) * 0.46) / 1 var(--font-display);
    box-shadow: inset 0 0.5px 0 rgba(255, 255, 255, 0.35);
    text-shadow: 0 0.5px 1px rgba(0, 0, 0, 0.15);
  }
</style>
