<script lang="ts">
  import { api, errorText } from "../lib/api";
  import Icon from "./Icon.svelte";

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

  // For the sheet's own button («Копировать и закрыть»): seconds until the
  // clipboard is cleared, or null when copying failed (the error stays in the sheet).
  export async function copyResult(): Promise<number | null> {
    error = "";
    try {
      return await api.copyText(result);
    } catch (e) {
      error = "Не скопировано: " + errorText(e);
      return null;
    }
  }
</script>

<div class="gen">
  <div class="out" class:embedded={!!onUse}>
    <output class="mono selectable" aria-live="polite" aria-label="Пароль">{result}</output>
    <div class="out-acts">
      <button type="button" class="btn btn-icon" onclick={generate} aria-label="Другой вариант" data-tip="Другой вариант"><Icon name="dice" /></button>
      <button type="button" class="btn btn-icon" onclick={copy} aria-label="Копировать" data-tip={copiedFor !== null ? "Скопировано" : "Копировать"}>
        <Icon name={copiedFor !== null ? "check" : "copy"} />
      </button>
    </div>
  </div>
  <p class="strength caption" class:weak={bits < 50}>
    <span class="meter" aria-hidden="true"><span style="width:{Math.min(100, (bits / 128) * 100)}%"></span></span>
    {Math.round(bits)} бит — {strength}
  </p>
  {#if copiedFor !== null}
    <p class="caption secondary" role="status">Скопирован, исчезнет из буфера через {copiedFor} с</p>
  {/if}

  <div class="group opts">
    <div class="g-row">
      <span class="g-label">Вид</span>
      <span class="g-value">
        <span class="seg" role="group" aria-label="Вид пароля">
          <button type="button" aria-pressed={kind === "password"} onclick={() => (kind = "password")}>Символы</button>
          <button type="button" aria-pressed={kind === "passphrase"} onclick={() => (kind = "passphrase")}>Слова</button>
        </span>
      </span>
    </div>
    {#if kind === "password"}
      <div class="g-row">
        <label class="g-label" for="len">Длина</label>
        <input id="len" type="range" min="8" max="64" bind:value={length} />
        <span class="num len">{length}</span>
      </div>
      <div class="g-row"><label class="check" for="g-up"><input id="g-up" type="checkbox" class="switch" bind:checked={upper} /><span>Заглавные A–Z</span></label></div>
      <div class="g-row"><label class="check" for="g-lo"><input id="g-lo" type="checkbox" class="switch" bind:checked={lower} /><span>Строчные a–z</span></label></div>
      <div class="g-row"><label class="check" for="g-di"><input id="g-di" type="checkbox" class="switch" bind:checked={digits} /><span>Цифры 0–9</span></label></div>
      <div class="g-row"><label class="check" for="g-sy"><input id="g-sy" type="checkbox" class="switch" bind:checked={symbols} /><span>Символы !#$%</span></label></div>
      <div class="g-row"><label class="check" for="g-am"><input id="g-am" type="checkbox" class="switch" bind:checked={excludeAmbiguous} /><span>Без похожих: l 1 O 0</span></label></div>
    {:else}
      <div class="g-row">
        <label class="g-label" for="w">Слов</label>
        <input id="w" type="range" min="4" max="10" bind:value={words} />
        <span class="num len">{words}</span>
      </div>
      <div class="g-row"><label class="check" for="g-cap"><input id="g-cap" type="checkbox" class="switch" bind:checked={capitalize} /><span>С заглавной буквы</span></label></div>
    {/if}
  </div>
  <p class="error" role="alert">{#if error}<Icon name="alert" /><span>{error}</span>{/if}</p>

  {#if onUse}
    <button type="button" class="btn btn-primary btn-lg use" data-autofocus onclick={() => onUse?.(result)}>Вставить в поле «Пароль»</button>
  {/if}
</div>

<style>
  .out {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    min-height: 64px;
    padding: var(--s-3) var(--s-2) var(--s-3) var(--s-4);
    border-radius: var(--r-l);
    background: var(--card);
  }
  .out output {
    flex: 1;
    min-width: 0;
    font-size: 18px;
    line-height: 26px;
    font-weight: var(--w-medium);
    overflow-wrap: anywhere;
  }
  .out-acts {
    display: flex;
    gap: 2px;
  }
  .strength {
    display: flex;
    align-items: center;
    gap: var(--s-2);
    margin: var(--s-2) var(--s-1) 0;
    color: var(--label-2);
  }
  .meter {
    width: 64px;
    height: 4px;
    border-radius: 2px;
    background: var(--fill-2);
    overflow: hidden;
  }
  .meter span {
    display: block;
    height: 100%;
    background: var(--success);
  }
  .weak .meter span {
    background: var(--warning);
  }
  .opts {
    margin-top: var(--s-4);
  }
  .g-row input[type="range"] {
    flex: 1;
    min-width: 0;
  }
  .len {
    width: 24px;
    text-align: right;
    font-weight: var(--w-semibold);
  }
  .g-row .check {
    flex: 1;
    justify-content: space-between;
    flex-direction: row-reverse;
  }
  .use {
    width: 100%;
    margin-top: var(--s-4);
  }
</style>
