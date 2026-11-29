<script lang="ts">
  import { api, errorText } from "../lib/api";
  import { toast } from "../lib/toast.svelte";

  let { onUse }: { onUse?: (password: string) => void } = $props();

  let kind = $state<"password" | "passphrase">("password");
  let length = $state(20);
  let upper = $state(true);
  let lower = $state(true);
  let digits = $state(true);
  let symbols = $state(true);
  let excludeAmbiguous = $state(true);
  let words = $state(5);
  let capitalize = $state(false);
  let result = $state("");
  let bits = $state(0);
  let error = $state("");

  async function generate() {
    error = "";
    try {
      const r = await api.generate(
        kind === "password"
          ? { kind, password: { length, lower, upper, digits, symbols, exclude_ambiguous: excludeAmbiguous } }
          : { kind, passphrase: { words, separator: "-", capitalize, add_digit: false } },
      );
      result = r.password;
      bits = r.bits;
    } catch (e) {
      error = errorText(e);
    }
  }

  $effect(() => {
    void [kind, length, upper, lower, digits, symbols, excludeAmbiguous, words, capitalize];
    generate();
  });

  const strength = $derived(bits >= 100 ? "очень сильный" : bits >= 70 ? "сильный" : bits >= 50 ? "средний" : "слабый");
</script>

<div class="gen">
  {#if !onUse}<h2>Генератор паролей</h2>{/if}
  <div class="row">
    <button type="button" class:primary={kind === "password"} onclick={() => (kind = "password")}>Символы</button>
    <button type="button" class:primary={kind === "passphrase"} onclick={() => (kind = "passphrase")}>Слова через дефис</button>
  </div>
  <div class="out mono">{result}</div>
  <div class="muted">{Math.round(bits)} бит — {strength}</div>
  {#if kind === "password"}
    <label for="len">Длина: {length}</label>
    <input id="len" type="range" min="8" max="64" bind:value={length} />
    <div class="checks">
      <label><input type="checkbox" bind:checked={upper} /> A–Z</label>
      <label><input type="checkbox" bind:checked={lower} /> a–z</label>
      <label><input type="checkbox" bind:checked={digits} /> 0–9</label>
      <label><input type="checkbox" bind:checked={symbols} /> !#$%</label>
      <label><input type="checkbox" bind:checked={excludeAmbiguous} /> без похожих (l1O0)</label>
    </div>
  {:else}
    <label for="w">Слов: {words}</label>
    <input id="w" type="range" min="4" max="10" bind:value={words} />
    <div class="checks"><label><input type="checkbox" bind:checked={capitalize} /> С заглавной буквы</label></div>
  {/if}
  {#if error}<div class="error">{error}</div>{/if}
  <div class="row" style="margin-top:10px">
    <button type="button" onclick={generate}>Ещё</button>
    <button type="button" onclick={async () => toast(`Скопировано, очистится через ${await api.copyText(result)} с`)}>Копировать</button>
    {#if onUse}<button type="button" class="primary" onclick={() => onUse?.(result)}>Использовать</button>{/if}
  </div>
</div>

<style>
  .gen {
    max-width: 560px;
  }
  .out {
    margin: 12px 0 4px;
    padding: 10px 12px;
    background: var(--panel-2);
    border-radius: 6px;
    font-size: 16px;
    overflow-wrap: anywhere;
    min-height: 44px;
  }
  .checks {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 14px;
  }
  .checks label {
    display: flex;
    align-items: center;
    gap: 4px;
    margin: 6px 0 0;
    color: var(--text);
    font-size: 13px;
  }
  .checks input {
    width: auto;
  }
  input[type="range"] {
    padding: 0;
    border: none;
  }
</style>
