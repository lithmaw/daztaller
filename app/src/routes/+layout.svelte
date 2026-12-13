<script lang="ts">
  import "../app.css";
  import { getCurrentWindow } from "@tauri-apps/api/window";
  import { ModeWatcher, userPrefersMode } from "mode-watcher";
  import * as Tooltip from "$lib/components/ui/tooltip";
  let { children } = $props();

  // The title bar belongs to Windows, so it has to be told about the theme.
  $effect(() => {
    getCurrentWindow().setTheme(userPrefersMode.current === "system" ? null : userPrefersMode.current);
  });
</script>

<ModeWatcher />
<Tooltip.Provider delayDuration={400}>
  {@render children()}
</Tooltip.Provider>
