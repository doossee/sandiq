<script lang="ts">
  import { api, emptyEntry, errorText, type EntryData } from "../lib/api";
  import Generator from "./Generator.svelte";

  let { id, onSaved, onCancel }: { id: string | null; onSaved: (id: string) => void; onCancel: () => void } = $props();

  let data = $state<EntryData>(emptyEntry());
  let urlsText = $state("");
  let tagsText = $state("");
  let group = $state("");
  let showPassword = $state(false);
  let showGenerator = $state(false);
  let error = $state("");
  let busy = $state(false);

  $effect(() => {
    if (id) {
      api.entry(id).then((r) => {
        data = r.data;
        urlsText = r.data.urls.join("\n");
        tagsText = r.data.tags.join(", ");
      });
    } else {
      data = emptyEntry();
      urlsText = "";
      tagsText = "";
      showGenerator = true;
    }
  });

  function addField() {
    data.fields.push({ name: "", value: "", protected: false });
  }

  async function submit(e: Event) {
    e.preventDefault();
    busy = true;
    error = "";
    data.urls = urlsText.split("\n").map((u) => u.trim()).filter(Boolean);
    data.tags = tagsText.split(",").map((t) => t.trim()).filter(Boolean);
    data.fields = data.fields.filter((f) => f.name.trim() || f.value);
    try {
      const saved = await api.saveEntry(id, $state.snapshot(data), id ? null : group || null);
      onSaved(saved);
    } catch (err) {
      error = errorText(err);
    } finally {
      busy = false;
    }
  }
</script>

<form onsubmit={submit} class="form">
  <h2>{id ? "Изменить запись" : "Новая запись"}</h2>
  <label for="t">Название</label>
  <input id="t" bind:value={data.title} required />
  <label for="u">Логин</label>
  <input id="u" bind:value={data.username} autocomplete="off" />
  <label for="p">Пароль</label>
  <div class="row">
    <input id="p" class="mono" type={showPassword ? "text" : "password"} bind:value={data.password} autocomplete="new-password" />
    <button type="button" class="icon" onclick={() => (showPassword = !showPassword)}>{showPassword ? "Скрыть" : "Показать"}</button>
    <button type="button" class="icon" onclick={() => (showGenerator = !showGenerator)}>Генератор</button>
  </div>
  {#if showGenerator}
    <div class="gen card"><Generator onUse={(p) => {
      data.password = p;
      showPassword = true;
    }} /></div>
  {/if}
  <label for="urls">Адреса сайтов (по одному в строке)</label>
  <textarea id="urls" class="mono" rows="2" bind:value={urlsText} placeholder="https://github.com"></textarea>
  <label for="otp">2FA: ссылка otpauth:// или секрет</label>
  <input id="otp" class="mono" bind:value={data.otp} autocomplete="off" />
  <label for="tags">Метки (через запятую)</label>
  <input id="tags" bind:value={tagsText} />
  {#if !id}
    <label for="g">Группа (необязательно), например Work/Servers</label>
    <input id="g" bind:value={group} />
  {/if}
  <label for="n">Заметка</label>
  <textarea id="n" bind:value={data.notes}></textarea>

  <h3>Свои поля</h3>
  {#each data.fields as f, i (i)}
    <div class="row field">
      <input placeholder="Название" bind:value={f.name} />
      <input class="mono" placeholder="Значение" type={f.protected ? "password" : "text"} bind:value={f.value} />
      <label class="check"><input type="checkbox" bind:checked={f.protected} /> скрытое</label>
      <button type="button" class="icon danger" onclick={() => data.fields.splice(i, 1)}>✕</button>
    </div>
  {/each}
  <button type="button" class="link" onclick={addField}>+ Поле</button>

  {#if error}<div class="error">{error}</div>{/if}
  <div class="row actions">
    <button type="button" onclick={onCancel}>Отмена</button>
    <span class="grow"></span>
    <button class="primary" disabled={busy || !data.title.trim()}>Сохранить</button>
  </div>
</form>

<style>
  .form {
    max-width: 620px;
  }
  .gen {
    margin-top: 8px;
    padding: 12px;
  }
  .field {
    margin-bottom: 6px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 4px;
    margin: 0;
    white-space: nowrap;
  }
  .check input {
    width: auto;
  }
  .actions {
    margin-top: 16px;
  }
</style>
