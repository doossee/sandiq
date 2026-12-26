<script lang="ts">
  import { onMount } from "svelte";
  import { api, on, errorText, type AppInfo, type PushResult } from "./lib/api";
  import { toasts, toast } from "./lib/toast.svelte";
  import { draft, noteDraftLost, takeDraftLost } from "./lib/draft";
  import { updatedTo } from "./lib/update.svelte";
  import { takeNoteAfterReload } from "./lib/vaults";
  import { shortcutsTaken } from "./lib/platform";
  import Welcome from "./components/Welcome.svelte";
  import Unlock from "./components/Unlock.svelte";
  import Main from "./components/Main.svelte";
  import PairingDialog from "./components/PairingDialog.svelte";
  import NewPasswordDialog from "./components/NewPasswordDialog.svelte";
  import Icon from "./components/Icon.svelte";
  import ContextMenu from "./components/ContextMenu.svelte";

  let info = $state<AppInfo | null>(null);
  let loadError = $state("");
  // Pairing requests are queued, never replaced: a new request must not swap
  // the dialog under the user's cursor.
  let pairings = $state<{ request: number; name: string; code: string }[]>([]);
  const pairing = $derived(pairings[0] ?? null);
  let askNewPassword = $state(false);
  // why the unlock screen was brought up from outside (⌥Space, the browser)
  let unlockSource = $state<"quick" | "type" | "browser" | null>(null);
  let unlockRequest = $state(0);

  let versionNoted = false;

  // once per run of the app (the page reloads on every lock)
  function noteTakenShortcuts(i: AppInfo) {
    const text = shortcutsTaken(i.shortcuts);
    if (!text) return;
    try {
      if (sessionStorage.getItem("sandiq.keysTakenNoted")) return;
      sessionStorage.setItem("sandiq.keysTakenNoted", "1");
    } catch {
      // no storage: say it every time rather than never
    }
    toast(text, "error", 12000);
  }

  async function refresh() {
    try {
      info = await api.info();
      loadError = "";
      if (!versionNoted) {
        versionNoted = true;
        const v = updatedTo(info.version);
        if (v) toast(`Sandiq обновлён до версии ${v}`, "info", 6000);
        noteTakenShortcuts(info);
      }
      if (info.unlocked) unlockSource = null;
      // an edit the lock cut short is gone: say so instead of failing silently
      if (info.unlocked && takeDraftLost()) {
        toast("Правки записи не сохранены: база заблокировалась раньше, чем вы нажали «Сохранить».", "error", 12000);
      }
    } catch (e) {
      loadError = errorText(e);
    }
  }

  onMount(() => {
    refresh();
    // a fresh page holds no unsaved edits
    api.mainDirty(false).catch(() => {});
    const note = takeNoteAfterReload();
    if (note) toast(note, "info", 8000);
    const subs = [
      // another vault is in use now: a fresh page for it
      on("vault://switched", () => {
        if (draft.dirty) noteDraftLost();
        location.reload();
      }),
      on("vault://locked", () => {
        if (draft.dirty) noteDraftLost();
        // a fresh page: nothing the unlocked session loaded stays in this webview
        location.reload();
      }),
      // ⌘L / menu bar: the main window asks about unsaved edits first
      on("vault://lock-request", () => (draft.requestLock ? draft.requestLock() : api.lock())),
      on("vault://unlocked", () => refresh()),
      // a vault added, renamed or removed: the switcher follows
      on("vault://vaults", () => refresh()),
      on("vault://unlock-request", (p: { source?: "quick" | "type" | "browser" }) => {
        unlockSource = p?.source ?? null;
        unlockRequest += 1;
        refresh();
      }),
      // the screen is unlocked again: the unlock screen may ask for Touch ID now
      on("vault://back", async () => {
        await refresh();
        unlockRequest += 1;
      }),
      on("vault://warning", (p: { message: string }) => toast(p.message, "error", 8000)),
      // an environment saved here went to its servers
      on("servers://pushed", (p: PushResult) => {
        const failed = (p.results ?? []).filter((r) => !r.ok);
        if (p.error) toast(`На серверы не отправлено: ${p.error}`, "error", 10000);
        else if (failed.length) toast(`Не отправлено на ${failed.map((r) => `${r.label} (${r.error})`).join(", ")}`, "error", 10000);
        else if (p.results?.length) toast(`Переменные ${p.env} отправлены: ${p.results.map((r) => r.label).join(", ")}`);
      }),
      on("vault://pairing", (p: { request: number; name: string; code: string }) => {
        pairings = [...pairings, p];
      }),
      on("vault://remote-key-changed", () => (askNewPassword = true)),
    ];
    // listening now: what the app kept for this window (it may have been made
    // just for an unlock or a pairing request) comes after this
    Promise.all(subs)
      .then(async () => {
        await api.pageReady();
        const waiting = await api.pairingRequests();
        const shown = new Set(pairings.map((p) => p.request));
        pairings = [...pairings, ...waiting.filter((p) => !shown.has(p.request))];
      })
      .catch(() => {});
    return () => subs.forEach((s) => s.then((u) => u()));
  });
</script>

{#if loadError}
  <div class="center-screen" role="alert"><p class="error"><Icon name="alert" /><span>Не удалось запустить Sandiq: {loadError}</span></p></div>
{:else if !info}
  <div class="center-screen secondary" role="status">Загрузка…</div>
{:else if !info.initialized}
  <Welcome {info} onDone={refresh} />
{:else if !info.unlocked}
  <!-- one screen for all requests: a second one would ask for Touch ID again -->
  <Unlock {info} source={unlockSource} request={unlockRequest} onDone={refresh} />
{:else}
  <Main {info} onChanged={refresh} />
{/if}

{#if pairing}
  {#key pairing.request}
    <PairingDialog
      request={pairing}
      onAnswer={async (accept) => {
        const p = pairing;
        pairings = pairings.slice(1);
        if (p) await api.pairingAnswer(p.request, accept).catch((e) => toast(errorText(e), "error"));
      }}
    />
  {/key}
{/if}

{#if askNewPassword}
  <NewPasswordDialog onClose={() => (askNewPassword = false)} />
{/if}

<div class="toasts" aria-live="polite">
  {#each toasts as t (t.id)}
    <div class="note" class:is-alert={t.kind === "error"}>
      <Icon name={t.kind === "error" ? "alert" : "checkCircle"} /><span>{t.text}</span>
    </div>
  {/each}
</div>

<ContextMenu />
