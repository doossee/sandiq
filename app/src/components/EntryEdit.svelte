<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, emptyEntry, errorText, type EntryData } from "../lib/api";
  import Generator from "./Generator.svelte";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";

  let {
    id,
    onSaved,
    onCancel,
    onDirty,
  }: { id: string | null; onSaved: (id: string) => void; onCancel: () => void; onDirty?: (dirty: boolean) => void } = $props();

  let data = $state<EntryData>(emptyEntry());
  let urlsText = $state("");
  let tagsText = $state("");
  let group = $state("");
  let showPassword = $state(false);
  let showGenerator = $state(false);
  let error = $state("");
  let busy = $state(false);
  let askEmpty = $state(false);
  let initial = $state("");
  let titleInput = $state<HTMLInputElement>();

  const snapshot = () => JSON.stringify([$state.snapshot(data), urlsText, tagsText, group]);

  onMount(async () => {
    if (id) {
      const r = await api.entry(id);
      data = r.data;
      urlsText = r.data.urls.join("\n");
      tagsText = r.data.tags.join(", ");
    } else {
      data = emptyEntry();
      // a new entry starts with a strong password already in its field
      const g = await api.generate({ kind: "password", password: {} }).catch(() => null);
      if (g) {
        data.password = g.password;
        generated = g.password;
      }
      showPassword = true;
    }
    initial = snapshot();
    await tick();
    titleInput?.focus();
  });

  $effect(() => {
    if (!initial) return;
    onDirty?.(snapshot() !== initial);
  });

  function addField() {
    data.fields.push({ name: "", value: "", protected: false });
  }

  let titleMissing = $state(false);
  let generated = $state("");
  let genButton = $state<HTMLButtonElement>();

  async function submit(e?: Event) {
    e?.preventDefault();
    if (busy) return;
    if (!data.title.trim()) {
      titleMissing = true;
      askEmpty = false;
      titleInput?.focus();
      return;
    }
    if (!data.password && !askEmpty) {
      askEmpty = true;
      return;
    }
    askEmpty = false;
    busy = true;
    error = "";
    data.urls = urlsText.split("\n").map((u) => u.trim()).filter(Boolean);
    data.tags = tagsText.split(",").map((t) => t.trim()).filter(Boolean);
    data.fields = data.fields.filter((f) => f.name.trim() || f.value);
    try {
      const saved = await api.saveEntry(id, $state.snapshot(data), id ? null : group || null);
      onDirty?.(false);
      onSaved(saved);
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }

  function onKey(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.code === "KeyS") {
      e.preventDefault();
      submit();
    } else if (e.key === "Escape" && !askEmpty) {
      e.preventDefault();
      onCancel();
    }
  }
</script>

{#if askEmpty}
  <Dialog title="Сохранить без пароля?" onClose={() => (askEmpty = false)}>
    <p>У записи «{data.title}» пустое поле «Пароль». Обычно это значит, что пароль забыли вставить.</p>
    {#snippet actions()}
      <button class="btn btn-plain" onclick={() => submit()}>Сохранить без пароля</button>
      <button class="btn btn-primary" data-autofocus onclick={() => (askEmpty = false)}>Вернуться к записи</button>
    {/snippet}
  </Dialog>
{/if}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form onsubmit={submit} class="form" novalidate onkeydown={onKey}>
  <div class="p-head"><h2>{id ? "Изменить запись" : "Новая запись"}</h2></div>

  <label for="t">Название</label>
  <input
    id="t"
    bind:value={data.title}
    bind:this={titleInput}
    oninput={() => (titleMissing = false)}
    aria-required="true"
    aria-invalid={titleMissing ? "true" : "false"}
    aria-describedby="t-msg"
    autocomplete="off"
  />
  {#if titleMissing}
    <p class="error" id="t-msg" role="alert"><Icon name="alert" /><span>Назовите запись — по названию её потом ищут.</span></p>
  {/if}

  <label for="u">Логин</label>
  <input id="u" bind:value={data.username} autocomplete="off" spellcheck="false" />

  <label for="p">Пароль</label>
  <div class="field e-pass">
    <input id="p" class="mono" type={showPassword ? "text" : "password"} bind:value={data.password} autocomplete="new-password" spellcheck="false" />
    <button
      type="button"
      class="btn btn-icon"
      onclick={() => (showPassword = !showPassword)}
      aria-label={showPassword ? "Скрыть пароль" : "Показать пароль"}
      aria-pressed={showPassword}
      data-tip={showPassword ? "Скрыть" : "Показать"}
    >
      <Icon name={showPassword ? "eyeOff" : "eye"} />
    </button>
    <button
      type="button"
      class="btn btn-plain e-gen-btn"
      bind:this={genButton}
      onclick={() => (showGenerator = !showGenerator)}
      aria-expanded={showGenerator}
      aria-controls="e-gen"
    >
      <Icon name="dice" />Генератор
    </button>
  </div>
  {#if !id && generated && data.password === generated && !showGenerator}
    <p class="hint">Пароль уже придуман — 20 случайных символов. Можно заменить своим или подобрать другой в генераторе.</p>
  {/if}
  {#if showGenerator}
    <div class="e-gen" id="e-gen">
      <Generator
        onUse={(p) => {
          data.password = p;
          generated = "";
          showPassword = true;
          showGenerator = false;
          genButton?.focus();
        }}
      />
    </div>
  {/if}

  <label for="urls">Сайты</label>
  <textarea id="urls" class="mono" rows="2" bind:value={urlsText} placeholder="https://github.com" aria-describedby="urls-hint" spellcheck="false"></textarea>
  <p class="hint" id="urls-hint">По одному адресу в строке. По ним расширение узнаёт, где предложить пароль.</p>

  <label for="otp">Код 2FA</label>
  <input id="otp" class="mono" bind:value={data.otp} autocomplete="off" spellcheck="false" aria-describedby="otp-hint" />
  <p class="hint" id="otp-hint">Ссылка otpauth:// из QR-кода или секрет, который сайт показывает рядом с ним.</p>

  <label for="tags">Метки</label>
  <input id="tags" bind:value={tagsText} aria-describedby="tags-hint" autocomplete="off" />
  <p class="hint" id="tags-hint">Через запятую: работа, банк.</p>

  {#if !id}
    <label for="g">Группа</label>
    <input id="g" bind:value={group} aria-describedby="g-hint" autocomplete="off" />
    <p class="hint" id="g-hint">Необязательно. Папка как в KeePassXC, например Work/Servers.</p>
  {/if}

  <label for="n">Заметка</label>
  <textarea id="n" bind:value={data.notes}></textarea>

  <h3 id="f-title">Другие поля</h3>
  {#if data.fields.length}
    <div class="e-fields" role="group" aria-labelledby="f-title">
      <span class="e-col caption secondary" aria-hidden="true">Название</span>
      <span class="e-col caption secondary" aria-hidden="true">Значение</span>
      <span></span>
      <span></span>
      {#each data.fields as f, i (i)}
        <input bind:value={f.name} aria-label={"Название поля " + (i + 1)} autocomplete="off" />
        <input
          class="mono"
          type={f.protected ? "password" : "text"}
          bind:value={f.value}
          aria-label={"Значение поля " + (f.name || i + 1)}
          autocomplete="off"
          spellcheck="false"
        />
        <label class="check e-hide"><input type="checkbox" bind:checked={f.protected} />Скрывать</label>
        <button
          type="button"
          class="btn btn-icon"
          onclick={() => data.fields.splice(i, 1)}
          aria-label={"Убрать поле " + (f.name || i + 1)}
          data-tip="Убрать поле"
          data-tip-pos="side"
        >
          <Icon name="close" />
        </button>
      {/each}
    </div>
  {:else}
    <p class="hint">Например, кодовое слово, ПИН или ключ API. Скрытые поля показываются точками, как пароль.</p>
  {/if}
  <p class="p-actions"><button type="button" class="btn btn-plain" onclick={addField}><Icon name="plus" />Добавить поле</button></p>

  <div class="p-actions p-sticky">
    {#if error}<p class="error e-err" role="alert"><Icon name="alert" /><span>{error}</span></p>{/if}
    <span class="grow"></span>
    <button type="button" class="btn" onclick={onCancel}>Отмена <span class="kbd">Esc</span></button>
    <button type="submit" class="btn btn-primary" aria-busy={busy}>
      {#if busy}<Icon name="spinner" cls="spin" />Сохраняю…{:else}Сохранить <span class="kbd">⌘S</span>{/if}
    </button>
  </div>
</form>

<style>
  .form {
    max-width: 620px;
  }
  .e-pass {
    padding-right: var(--space-1);
  }
  .e-gen-btn {
    flex: none;
  }
  .e-gen {
    margin-top: var(--space-2);
    padding: var(--space-4);
    border: 1px solid var(--line-divider);
    border-radius: var(--radius-panel);
    background: var(--surface-side);
  }
  .e-fields {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(0, 1.4fr) auto auto;
    gap: var(--space-2);
    align-items: center;
  }
  .e-col {
    margin-bottom: calc(var(--space-1) * -1);
  }
  .e-hide {
    margin: 0;
    white-space: nowrap;
  }
  .e-err {
    margin: 0;
    flex: 1 1 100%;
  }
  .p-sticky {
    flex-wrap: wrap;
  }
</style>
