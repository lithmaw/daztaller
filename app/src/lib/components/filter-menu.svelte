<script lang="ts">
  import { Popover } from "bits-ui";
  import ListFilterIcon from "@lucide/svelte/icons/list-filter";
  import TypeIcon from "$lib/components/type-icon.svelte";

  let {
    figures,
    types,
    figure = $bindable(),
    type = $bindable(),
  }: { figures: string[]; types: string[]; figure: string | null; type: string | null } = $props();

  let count = $derived(Number(!!figure) + Number(!!type));
</script>

{#snippet group(label: string, options: string[], picked: string | null, pick: (value: string | null) => void)}
  <div class="flex flex-col gap-2" role="group" aria-label={label}>
    <span class="text-muted-foreground text-xs">{label}</span>
    <div class="flex flex-wrap gap-1.5">
      {#each options as o (o)}
        <button
          aria-pressed={picked === o}
          class="focus-visible:ring-ring/50 flex h-7 items-center gap-1.5 rounded-full px-3 text-xs font-medium outline-none transition-[color,background-color] duration-150 ease-out focus-visible:ring-3 {picked === o
            ? 'bg-primary text-primary-foreground'
            : 'bg-muted hover:bg-border'}"
          onclick={() => pick(picked === o ? null : o)}
        >
          <TypeIcon type={o} />{o}
        </button>
      {/each}
    </div>
  </div>
{/snippet}

<Popover.Root>
  <Popover.Trigger
    class="bg-muted text-muted-foreground hover:text-foreground data-[state=open]:text-foreground focus-visible:ring-ring/50 flex h-9 shrink-0 items-center gap-2 rounded-full px-3.5 text-sm font-medium outline-none transition-[color] duration-150 ease-out focus-visible:ring-3"
  >
    <!-- The count takes the icon's place so the button keeps its width. -->
    {#if count}
      <span class="bg-primary text-primary-foreground flex size-4 items-center justify-center rounded-full text-[11px] tabular-nums">{count}</span>
    {:else}
      <ListFilterIcon class="size-4" />
    {/if}
    Filter
  </Popover.Trigger>
  <Popover.Portal>
    <Popover.Content
      align="end"
      sideOffset={8}
      collisionPadding={16}
      class="dialog-motion bg-popover text-popover-foreground ring-border z-40 flex max-h-(--bits-popover-content-available-height) w-80 origin-(--bits-popover-content-transform-origin) flex-col gap-4 overflow-y-auto rounded-xl p-4 shadow-xl ring-1 outline-none motion-safe:[--dialog-from:0.96]"
    >
      {#if figures.length}{@render group("Figure", figures, figure, (v) => (figure = v))}{/if}
      {@render group("Type", types, type, (v) => (type = v))}
      {#if count}
        <button
          class="text-muted-foreground hover:text-foreground focus-visible:ring-ring/50 self-start rounded-sm text-xs font-medium outline-none transition-colors focus-visible:ring-3"
          onclick={() => (figure = type = null)}
        >
          Clear filters
        </button>
      {/if}
    </Popover.Content>
  </Popover.Portal>
</Popover.Root>
