<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import FolderOpenIcon from "@lucide/svelte/icons/folder-open";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";

  let { id, label, help, error = "", value = $bindable(), onchange }: { id: string; label: string; help: string; error?: string; value: string; onchange?: () => void } = $props();

  async function browse() {
    const dir = await open({ directory: true, defaultPath: value || undefined });
    if (typeof dir !== "string") return;
    value = dir;
    onchange?.();
  }
</script>

<div class="flex flex-col gap-2">
  <Label for={id}>{label}</Label>
  <div class="flex gap-2">
    <Input {id} bind:value {onchange} spellcheck={false} aria-invalid={error ? true : undefined} aria-describedby="{id}-help" />
    <Button variant="secondary" aria-label="Browse for {label}" onclick={browse}><FolderOpenIcon /> Browse</Button>
  </div>
  <p id="{id}-help" role={error ? "alert" : undefined} class="text-xs {error ? 'text-destructive-text' : 'text-muted-foreground'}">{error || help}</p>
</div>
