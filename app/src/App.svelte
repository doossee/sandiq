<script lang="ts">
  import { onMount } from "svelte";
  import { api, on, errorText, type AppInfo } from "./lib/api";
  import { toasts, toast } from "./lib/toast.svelte";
  import Welcome from "./components/Welcome.svelte";
  import Unlock from "./components/Unlock.svelte";
  import Main from "./components/Main.svelte";
  import PairingDialog from "./components/PairingDialog.svelte";
  import NewPasswordDialog from "./components/NewPasswordDialog.svelte";

  let info = $state<AppInfo | null>(null);
  let loadError = $state("");
  let pairing = $state<{ request: number; name: string; code: string } | null>(null);
  let askNewPassword = $state(false);

  async function refresh() {
    try {
      info = await api.info();
      loadError = "";
    } catch (e) {
      loadError = errorText(e);
    }
  }

  onMount(() => {
    refresh();
    const subs = [
      on("vault://locked", (p: { reason: string }) => {
        refresh();
        if (p.reason === "inactivity") toast("Заблокировано после бездействия");
      }),
      on("vault://unlocked", () => refresh()),
      on("vault://warning", (p: { message: string }) => toast(p.message, "error", 8000)),
      on("vault://pairing", (p: { request: number; name: string; code: string }) => (pairing = p)),
      on("vault://remote-key-changed", () => (askNewPassword = true)),
    ];
    return () => subs.forEach((s) => s.then((u) => u()));
  });
</script>

{#if loadError}
  <div class="center-screen"><div class="error">{loadError}</div></div>
{:else if !info}
  <div class="center-screen muted">Загрузка…</div>
{:else if !info.initialized}
  <Welcome {info} onDone={refresh} />
{:else if !info.unlocked}
  <Unlock {info} onDone={refresh} />
{:else}
  <Main {info} onChanged={refresh} />
{/if}

{#if pairing}
  <PairingDialog
    request={pairing}
    onAnswer={async (accept) => {
      if (pairing) await api.pairingAnswer(pairing.request, accept);
      pairing = null;
    }}
  />
{/if}

{#if askNewPassword}
  <NewPasswordDialog onClose={() => (askNewPassword = false)} />
{/if}

<div class="toasts" aria-live="polite">
  {#each toasts as t (t.id)}
    <div class="toast" class:error={t.kind === "error"}>{t.text}</div>
  {/each}
</div>
