<script lang="ts">
  import { api, errorText } from "../lib/api";
  import Icon from "./Icon.svelte";

  let { onUse, onClose }: { onUse?: (password: string) => void; onClose?: () => void } = $props();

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
  let copiedFor = $state<number | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  async function copy() {
    try {
      copiedFor = await api.copyText(result);
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copiedFor = null), 4000);
    } catch (e) {
      error = errorText(e);
    }
  }
</script>

<div class="gen" class:embedded={!!onUse}>
  {#if !onUse}
    <div class="p-head">
      <h2>Генератор паролей</h2>
      {#if onClose}<button type="button" class="btn" onclick={onClose}>Закрыть</button>{/if}
    </div>
  {/if}
  <div class="seg" role="group" aria-label="Вид пароля">
    <button type="button" aria-pressed={kind === "password"} onclick={() => (kind = "password")}>Символы</button>
    <button type="button" aria-pressed={kind === "passphrase"} onclick={() => (kind = "passphrase")}>Слова через дефис</button>
  </div>

  <div class="out">
    <output class="mono" aria-live="polite" aria-label="Пароль">{result}</output>
    <button type="button" class="btn btn-icon" onclick={generate} aria-label="Другой вариант" data-tip="Другой вариант" data-tip-pos="left">
      <Icon name="dice" />
    </button>
  </div>
  <p class="caption secondary">Стойкость: {Math.round(bits)} бит — {strength}</p>

  {#if kind === "password"}
    <label for="len">Длина: <span class="num">{length}</span></label>
    <input id="len" type="range" min="8" max="64" bind:value={length} />
    <div class="checks" role="group" aria-label="Из каких символов">
      <label class="check"><input type="checkbox" bind:checked={upper} />A–Z</label>
      <label class="check"><input type="checkbox" bind:checked={lower} />a–z</label>
      <label class="check"><input type="checkbox" bind:checked={digits} />0–9</label>
      <label class="check"><input type="checkbox" bind:checked={symbols} />!#$%</label>
      <label class="check"><input type="checkbox" bind:checked={excludeAmbiguous} />Без похожих: l 1 O 0</label>
    </div>
  {:else}
    <label for="w">Слов: <span class="num">{words}</span></label>
    <input id="w" type="range" min="4" max="10" bind:value={words} />
    <div class="checks"><label class="check"><input type="checkbox" bind:checked={capitalize} />С заглавной буквы</label></div>
  {/if}
  <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>

  <div class="p-actions">
    {#if onUse}
      <button type="button" class="btn btn-primary" onclick={() => onUse?.(result)}>Вставить в поле «Пароль»</button>
    {/if}
    <button type="button" class="btn" onclick={copy}><Icon name="copy" />Копировать</button>
    {#if copiedFor !== null}
      <span class="caption secondary" role="status">Скопирован, исчезнет из буфера через {copiedFor} с</span>
    {/if}
  </div>
</div>

<style>
  .gen {
    max-width: 560px;
  }
  .out {
    display: flex;
    align-items: center;
    gap: var(--space-2);
    margin: var(--space-4) 0 var(--space-1);
    padding: var(--space-2) var(--space-2) var(--space-2) var(--space-3);
    border: 1px solid var(--line-divider);
    border-radius: var(--radius-control);
    background: var(--surface-content);
    min-height: 48px;
  }
  .out output {
    flex: 1;
    min-width: 0;
    font-size: var(--text-lead);
    line-height: var(--lh-lead);
    overflow-wrap: anywhere;
  }
  .checks {
    display: flex;
    flex-wrap: wrap;
    gap: var(--space-1) var(--space-4);
  }
  input[type="range"] {
    max-width: 360px;
  }
</style>
