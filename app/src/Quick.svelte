<script lang="ts">
  import { onMount } from "svelte";
  import { api, on, errorText, type EntrySummary } from "./lib/api";

  let query = $state("");
  let list = $state<EntrySummary[]>([]);
  let index = $state(0);
  let message = $state("");
  let input = $state<HTMLInputElement>();

  async function load() {
    try {
      list = query.trim() ? await api.entries(query) : await api.recent();
      index = 0;
      message = "";
    } catch (e) {
      list = [];
      message = errorText(e);
    }
  }

  $effect(() => {
    void query;
    load();
  });

  onMount(() => {
    const sub = on("vault://quick-open", () => {
      query = "";
      load();
      input?.focus();
    });
    input?.focus();
    return () => sub.then((u) => u());
  });

  async function act(field: "password" | "username" | "totp") {
    const e = list[index];
    if (!e) return;
    if (field === "totp" && !e.has_otp) {
      message = "У этой записи нет 2FA";
      return;
    }
    try {
      await api.copyField(e.id, field);
      query = "";
      await api.hideQuick();
    } catch (err) {
      message = errorText(err);
    }
  }

  function key(e: KeyboardEvent) {
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === "Escape") {
      api.hideQuick();
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      index = Math.min(index + 1, list.length - 1);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      index = Math.max(index - 1, 0);
    } else if (e.key === "Enter") {
      e.preventDefault();
      act(mod ? "username" : "password");
    } else if (mod && (e.key === "t" || e.key === "е")) {
      e.preventDefault();
      act("totp");
    }
  }
</script>

<div class="quick">
  <input
    class="q"
    placeholder="Поиск: название, сайт, логин, метка"
    bind:value={query}
    bind:this={input}
    onkeydown={key}
    spellcheck="false"
    autocomplete="off"
  />
  <ul>
    {#each list as e, i (e.id)}
      <li>
        <button class:active={i === index} onmouseenter={() => (index = i)} onclick={() => act("password")}>
          <span class="t">{e.title}</span>
          <span class="s muted">{e.username}{e.urls[0] ? " · " + e.urls[0] : ""}</span>
        </button>
      </li>
    {:else}
      <li class="muted empty">{message || (query ? "Ничего не найдено" : "Начните вводить")}</li>
    {/each}
  </ul>
  <footer class="muted">
    <span><kbd>Enter</kbd> пароль</span>
    <span><kbd>⌘Enter</kbd> логин</span>
    <span><kbd>⌘T</kbd> код 2FA</span>
    <span><kbd>Esc</kbd> закрыть</span>
  </footer>
</div>

<style>
  .quick {
    display: flex;
    flex-direction: column;
    height: 100vh;
    background: var(--panel);
  }
  .q {
    font-size: 20px;
    padding: 14px 16px;
    border: none;
    border-bottom: 1px solid var(--border);
    border-radius: 0;
  }
  .q:focus {
    outline: none;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 6px;
    overflow: auto;
    flex: 1;
  }
  li button {
    width: 100%;
    text-align: left;
    border: none;
    background: none;
    padding: 8px 10px;
    border-radius: 6px;
    display: flex;
    flex-direction: column;
    white-space: normal;
  }
  li button.active {
    background: var(--accent-soft);
  }
  .t {
    font-weight: 600;
  }
  .s {
    font-size: 12px;
  }
  .empty {
    padding: 14px;
  }
  footer {
    display: flex;
    gap: 14px;
    padding: 7px 14px;
    border-top: 1px solid var(--border);
    font-size: 12px;
  }
  kbd {
    font-family: var(--mono);
    font-size: 11px;
    padding: 0 4px;
    border: 1px solid var(--border);
    border-radius: 3px;
  }
</style>
