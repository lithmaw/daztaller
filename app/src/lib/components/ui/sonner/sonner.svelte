<script lang="ts">
	import { mode } from "mode-watcher";
	import { Toaster as Sonner, type ToasterProps as SonnerProps } from "svelte-sonner";
	import Loader2Icon from '@lucide/svelte/icons/loader-2';
	import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
	import CircleXIcon from '@lucide/svelte/icons/circle-x';
	import InfoIcon from '@lucide/svelte/icons/info';
	import TriangleAlertIcon from '@lucide/svelte/icons/triangle-alert';

	let { ...restProps }: SonnerProps = $props();
</script>

<Sonner
	theme={mode.current}
	class="toaster group !font-sans"
	style="--normal-bg: var(--color-popover); --normal-text: var(--color-popover-foreground); --normal-border: var(--color-border); --border-radius: var(--radius-lg); --width: 340px;"
	toastOptions={{
		classes: {
			toast: "cn-toast",
			title: "!text-sm !leading-5",
			description: "!text-xs !text-muted-foreground",
		},
	}}
	{...restProps}
>
	{#snippet loadingIcon()}
		<Loader2Icon class="text-link size-4 animate-[spin_700ms_linear_infinite]" />
	{/snippet}
	{#snippet successIcon()}
		<CircleCheckIcon class="text-success size-4" />
	{/snippet}
	{#snippet errorIcon()}
		<CircleXIcon class="text-destructive-text size-4" />
	{/snippet}
	{#snippet infoIcon()}
		<InfoIcon class="text-warning size-4" />
	{/snippet}
	{#snippet warningIcon()}
		<TriangleAlertIcon class="size-4" />
	{/snippet}
</Sonner>
