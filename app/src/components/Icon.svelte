<script lang="ts">
  import { ICON_PATHS } from "../lib/icons";

  let { name, cls = "" }: { name: string; cls?: string } = $props();
</script>

<svg class="ico {cls}" viewBox="0 0 16 16" aria-hidden="true" focusable="false">{@html ICON_PATHS[name] ?? ""}</svg>
