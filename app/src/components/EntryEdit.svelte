<script lang="ts">
  import { onMount, tick } from "svelte";
  import { api, emptyEntry, errorText, type EntryData } from "../lib/api";
  import { keys } from "../lib/platform";
  import Generator from "./Generator.svelte";
  import Dialog from "./Dialog.svelte";
  import Icon from "./Icon.svelte";
  import Avatar from "./Avatar.svelte";

  let {
    id,
    groups = [],
    onSaved,
    onCancel,
    onDirty,
    onBusy,
  }: {
    id: string | null;
    /** Existing group paths, offered while typing the group. */
    groups?: string[];
    onSaved: (id: string) => void;
    onCancel: () => void;
    onDirty?: (dirty: boolean) => void;
    onBusy?: (busy: boolean) => void;
  } = $props();

  let data = $state<EntryData>(emptyEntry());
  let urls = $state<string[]>([""]);
  let tagsText = $state("");
  let group = $state("");
  let initialGroup = "";
  let showPassword = $state(false);
  let showOtp = $state(false);
  let showGenerator = $state(false);
  let error = $state("");
  // a problem with the 2FA secret is shown at its field
  let otpError = $state("");
  let errorEl = $state<HTMLElement>();
  let busy = $state(false);
  let askEmpty = $state(false);
  let initial = $state("");
  let titleMissing = $state(false);
  let generated = $state("");
  let titleInput = $state<HTMLInputElement>();
  let genButton = $state<HTMLButtonElement>();

  const snapshot = () => JSON.stringify([$state.snapshot(data), urls, tagsText, group]);

  onMount(async () => {
    if (id) {
      const r = await api.entryForEdit(id);
      data = r.data;
      urls = r.data.urls.length ? [...r.data.urls] : [""];
      tagsText = r.data.tags.join(", ");
      group = initialGroup = r.summary.group.join("/");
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

  $effect(() => {
    onBusy?.(busy);
  });

  async function addUrl() {
    urls.push("");
    await tick();
    document.querySelector<HTMLInputElement>(`#url-${urls.length - 1}`)?.focus();
  }

  async function addField() {
    data.fields.push({ name: "", value: "", protected: false });
    await tick();
    document.querySelector<HTMLInputElement>(`#fname-${data.fields.length - 1}`)?.focus();
  }

  export async function submit(e?: Event) {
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
    otpError = "";
    data.urls = urls.map((u) => u.trim()).filter(Boolean);
    data.tags = tagsText.split(",").map((t) => t.trim()).filter(Boolean);
    data.fields = data.fields.filter((f) => f.name.trim() || f.value);
    try {
      const g = group.split("/").map((p) => p.trim()).filter(Boolean).join("/");
      // editing: send the group only when it changed ("" moves to the top level)
      const saved = await api.saveEntry(id, $state.snapshot(data), id ? (g !== initialGroup ? g : null) : g || null);
      onDirty?.(false);
      onSaved(saved);
    } catch (err) {
      const text = errorText(err);
      if (/otpauth|base32|2FA|TOTP/i.test(text)) {
        otpError = text;
        await tick();
        document.getElementById("otp")?.focus();
      } else {
        // the Save button is in the toolbar: bring the message into view
        error = text;
        await tick();
        errorEl?.scrollIntoView({ block: "nearest" });
        errorEl?.focus();
      }
    } finally {
      busy = false;
    }
  }

  export function cancel() {
    onCancel();
  }

  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape" && !askEmpty && !showGenerator) {
      e.preventDefault();
      onCancel();
    }
  }
</script>

{#if askEmpty}
  <Dialog title="Сохранить без пароля?" onClose={() => (askEmpty = false)}>
    <p>У записи «{data.title}» пустое поле «Пароль». Обычно это значит, что пароль забыли вставить.</p>
    {#snippet actions()}
      <button class="btn" onclick={() => submit()}>Без пароля</button>
      <button class="btn btn-primary" data-autofocus onclick={() => (askEmpty = false)}>Вернуться</button>
    {/snippet}
  </Dialog>
{/if}

{#if showGenerator}
  <Dialog title="Подобрать пароль" kind="sheet" width={500} onClose={() => ((showGenerator = false), genButton?.focus())}>
    <Generator
      onUse={(p) => {
        data.password = p;
        generated = "";
        showPassword = true;
        showGenerator = false;
        genButton?.focus();
      }}
    />
    {#snippet actions()}
      <button class="btn" onclick={() => ((showGenerator = false), genButton?.focus())}>Отмена</button>
    {/snippet}
  </Dialog>
{/if}

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<form class="form" onsubmit={submit} novalidate onkeydown={onKey}>
  <header class="head">
    <Avatar title={data.title || "?"} urls={urls.filter(Boolean)} size={64} />
    <div class="head-field g-edit" data-invalid={titleMissing}>
      <label class="sr-only" for="t">Название</label>
      <input
        id="t"
        class="title-input"
        placeholder="Название"
        bind:value={data.title}
        bind:this={titleInput}
        oninput={() => (titleMissing = false)}
        aria-required="true"
        aria-invalid={titleMissing ? "true" : "false"}
        aria-describedby="t-msg"
        autocomplete="off"
      />
    </div>
  </header>
  {#if titleMissing}
    <p class="error" id="t-msg" role="alert"><Icon name="alert" /><span>Назовите запись — по названию её потом ищут.</span></p>
  {/if}
  {#if error}
    <p class="error save-error" role="alert" tabindex="-1" bind:this={errorEl}><Icon name="alert" /><span>Не сохранено: {error}</span></p>
  {/if}

  <div class="group">
    <div class="g-row g-edit">
      <label class="g-label" for="u">Логин</label>
      <input id="u" bind:value={data.username} autocomplete="off" spellcheck="false" placeholder="имя или почта" />
    </div>
    <div class="g-row g-edit">
      <label class="g-label" for="p">Пароль</label>
      <input id="p" class="mono" type={showPassword ? "text" : "password"} bind:value={data.password} autocomplete="new-password" spellcheck="false" />
      <span class="g-acts">
        <button
          type="button"
          class="btn btn-icon"
          onclick={() => (showPassword = !showPassword)}
          aria-label={showPassword ? "Скрыть пароль" : "Показать пароль"}
          aria-pressed={showPassword}
          data-tip={showPassword ? "Скрыть" : "Показать"}
          data-tip-pos="side"
        >
          <Icon name={showPassword ? "eyeOff" : "eye"} />
        </button>
        <button
          type="button"
          class="btn btn-icon"
          bind:this={genButton}
          onclick={() => (showGenerator = true)}
          aria-label="Подобрать пароль"
          data-tip="Подобрать пароль"
          data-tip-pos="left"
        >
          <Icon name="dice" />
        </button>
      </span>
    </div>
    <div class="g-row g-edit" data-invalid={otpError ? "true" : "false"}>
      <label class="g-label" for="otp">Код 2FA</label>
      <input
        id="otp"
        class="mono"
        type={showOtp || !data.otp ? "text" : "password"}
        bind:value={data.otp}
        autocomplete="off"
        spellcheck="false"
        placeholder="otpauth://… или секрет"
        aria-describedby={otpError ? "otp-msg" : "otp-hint"}
        aria-invalid={otpError ? "true" : "false"}
        oninput={() => (otpError = "")}
      />
      {#if data.otp}
        <span class="g-acts">
          <button
            type="button"
            class="btn btn-icon"
            onclick={() => (showOtp = !showOtp)}
            aria-label={showOtp ? "Скрыть секрет 2FA" : "Показать секрет 2FA"}
            aria-pressed={showOtp}
            data-tip={showOtp ? "Скрыть" : "Показать"}
            data-tip-pos="side"
          >
            <Icon name={showOtp ? "eyeOff" : "eye"} />
          </button>
        </span>
      {/if}
    </div>
  </div>
  {#if otpError}
    <p class="error" id="otp-msg" role="alert"><Icon name="alert" /><span>Не сохранено: {otpError}</span></p>
  {/if}
  {#if !id && generated && data.password === generated}
    <p class="g-foot">Пароль уже придуман — 20 случайных символов. Можно заменить своим или подобрать другой.</p>
  {:else}
    <p class="g-foot" id="otp-hint">Код 2FA: ссылка otpauth:// из QR-кода или секрет, который сайт показывает рядом с ним.</p>
  {/if}

  <h2 class="g-head" id="urls-h">Сайты</h2>
  <div class="group" role="group" aria-labelledby="urls-h">
    {#each urls as _, i (i)}
      <div class="g-row g-edit">
        <Icon name="globe" cls="row-ico" />
        <input id={"url-" + i} class="mono" bind:value={urls[i]} placeholder="https://example.com" autocomplete="off" spellcheck="false" aria-label={"Сайт " + (i + 1)} />
        {#if urls.length > 1 || urls[i]}
          <button
            type="button"
            class="btn btn-icon"
            onclick={() => (urls.length > 1 ? urls.splice(i, 1) : (urls[0] = ""))}
            aria-label={"Убрать сайт " + (urls[i] || i + 1)}
            data-tip="Убрать"
            data-tip-pos="side"
          >
            <Icon name="close" />
          </button>
        {/if}
      </div>
    {/each}
    <button type="button" class="g-row add" onclick={addUrl}><Icon name="plus" />Добавить сайт</button>
  </div>
  <p class="g-foot">По адресам расширение узнаёт, на каком сайте предложить этот пароль.</p>

  <h2 class="g-head">Заметка</h2>
  <div class="group">
    <div class="g-row g-edit">
      <label class="sr-only" for="n">Заметка</label>
      <textarea id="n" bind:value={data.notes} placeholder="Ответы на секретные вопросы, номер договора…"></textarea>
    </div>
  </div>

  <h2 class="g-head">Порядок</h2>
  <div class="group">
    <div class="g-row g-edit">
      <label class="g-label" for="tags">Метки</label>
      <input id="tags" bind:value={tagsText} autocomplete="off" placeholder="работа, банк" />
    </div>
    <div class="g-row g-edit">
      <label class="g-label" for="g">Группа</label>
      <input id="g" bind:value={group} autocomplete="off" placeholder="без группы" list="g-list" />
      <datalist id="g-list">
        {#each groups as p (p)}<option value={p}></option>{/each}
      </datalist>
    </div>
  </div>
  <p class="g-foot">Метки — через запятую. Группа — папка, как в KeePassXC, например Work/Servers; необязательно. Новое название создаст новую группу.</p>

  <h2 class="g-head" id="fields-h">Другие поля</h2>
  <div class="group" role="group" aria-labelledby="fields-h">
    {#each data.fields as f, i (i)}
      <div class="g-row g-edit field-row">
        <input id={"fname-" + i} class="f-name" bind:value={f.name} aria-label={"Название поля " + (i + 1)} placeholder="Название" autocomplete="off" />
        <input
          class="f-value"
          class:mono={f.protected}
          type={f.protected ? "password" : "text"}
          bind:value={f.value}
          aria-label={"Значение поля " + (f.name || i + 1)}
          placeholder="Значение"
          autocomplete="off"
          spellcheck="false"
        />
        <label class="check f-hide"><input type="checkbox" class="switch" bind:checked={f.protected} />Скрывать</label>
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
      </div>
    {/each}
    <button type="button" class="g-row add" onclick={addField}><Icon name="plus" />Добавить поле</button>
  </div>
  <p class="g-foot">Например, кодовое слово, ПИН или ключ API. Скрытые поля показываются точками, как пароль.</p>

  <p class="g-foot keys-foot"><span class="kbd">{keys("⌘S")}</span> сохранить · <span class="kbd">Esc</span> отменить</p>
  <button type="submit" class="sr-only" tabindex="-1">Сохранить</button>
</form>

<style>
  .form {
    max-width: 680px;
    margin: 0 auto;
    padding: var(--s-2) var(--s-8) 96px;
  }
  .head {
    display: flex;
    align-items: center;
    gap: var(--s-4);
    margin: var(--s-2) 0 var(--s-5);
  }
  .head-field {
    flex: 1;
    min-width: 0;
    border-radius: var(--r-m);
    background: var(--card);
    padding: var(--s-1) var(--s-3);
  }
  .title-input {
    font: var(--w-bold) var(--t-title2) / var(--lh-title2) var(--font-display);
    height: 36px;
  }
  .g-row input,
  .g-row textarea {
    flex: 1;
    min-width: 0;
    font-size: var(--t-callout);
  }
  .g-row :global(.row-ico) {
    color: var(--label-2);
  }
  .add {
    color: var(--accent-text);
    font-weight: var(--w-medium);
    gap: var(--s-2);
  }
  .field-row .f-name {
    flex: 0 0 34%;
    font-weight: var(--w-medium);
  }
  .f-hide {
    flex: none;
    font-size: var(--t-caption);
    color: var(--label-2);
  }
  .keys-foot {
    margin-top: var(--s-6);
    text-align: center;
  }
  @media (max-width: 860px) {
    .form {
      padding: var(--s-2) var(--s-5) 96px;
    }
    .g-row .g-label {
      flex-basis: 84px;
    }
  }
</style>
