<script lang="ts" generics="T extends string">
  let { label, options, value, onpick }: { label: string; options: [T, string][]; value: T; onpick: (value: T) => void } = $props();
  const uid = $props.id();
  const anchor = `--${uid}`;
</script>

<div role="radiogroup" aria-label={label} class="bg-muted relative flex shrink-0 rounded-full p-0.5">
  <span class="bg-background dark:bg-border slide-to-anchor rounded-full shadow-xs" style="position-anchor: {anchor}"></span>
  {#each options as [id, text] (id)}
    <label
      class="has-focus-visible:ring-ring/50 text-muted-foreground hover:text-foreground has-checked:text-foreground relative flex h-7 cursor-pointer items-center rounded-full px-3 text-xs font-medium transition-colors has-focus-visible:ring-3"
      style={value === id ? `anchor-name: ${anchor}` : undefined}
    >
      <input type="radio" name={label} class="sr-only" checked={value === id} onchange={() => onpick(id)} />
      {text}
    </label>
  {/each}
</div>
