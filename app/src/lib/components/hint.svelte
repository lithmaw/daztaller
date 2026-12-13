<script lang="ts">
  import type { Snippet } from "svelte";
  import * as Tooltip from "$lib/components/ui/tooltip";

  /** Wraps one control, which must spread `props`. `stay` keeps the tooltip open when the control is clicked. */
  let { lines, stay = false, disabled = false, children }: { lines: string[]; stay?: boolean; disabled?: boolean; children: Snippet<[Record<string, unknown>]> } = $props();

  let open = $state(false);
  // Keeps its text while it fades out. A click that closes it can also change the text, which would then run off the window.
  let shown = $state.raw<string[]>([]);
  $effect.pre(() => {
    if (open) shown = lines;
  });
</script>

<Tooltip.Root bind:open {disabled} disableCloseOnTriggerClick={stay}>
  <Tooltip.Trigger>
    {#snippet child({ props })}{@render children(props)}{/snippet}
  </Tooltip.Trigger>
  <Tooltip.Content side="bottom" sideOffset={6} collisionPadding={12} class="max-w-xl flex-col items-start gap-1 wrap-anywhere">
    {#each shown as line (line)}<span>{line}</span>{/each}
  </Tooltip.Content>
</Tooltip.Root>
