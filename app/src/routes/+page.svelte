<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { fade, fly, scale, slide } from "svelte/transition";
  import { flip } from "svelte/animate";
  import { quintOut } from "svelte/easing";
  import { toast } from "svelte-sonner";
  import { Dialog } from "bits-ui";

  import { pathParts, productFolders, productTags, TYPE_ORDER } from "$lib/product-info";
  import { Badge } from "$lib/components/ui/badge";
  import TypeIcon from "$lib/components/type-icon.svelte";
  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import { Switch } from "$lib/components/ui/switch";
  import { Toaster } from "$lib/components/ui/sonner";
  import * as AlertDialog from "$lib/components/ui/alert-dialog";
  import FilterMenu from "$lib/components/filter-menu.svelte";
  import FolderField from "$lib/components/folder-field.svelte";
  import Hint from "$lib/components/hint.svelte";
  import SettingsPanel from "$lib/components/settings-panel.svelte";
  import type { Settings } from "$lib/settings";
  import { findUpdate, openReleasePage } from "$lib/updates";
  import SetupArt from "$lib/components/setup-art.svelte";

  import SearchIcon from "@lucide/svelte/icons/search";
  import FolderIcon from "@lucide/svelte/icons/folder";
  import LibraryIcon from "@lucide/svelte/icons/library";
  import ActivityIcon from "@lucide/svelte/icons/activity";
  import SettingsIcon from "@lucide/svelte/icons/settings";
  import XIcon from "@lucide/svelte/icons/x";
  import Trash2Icon from "@lucide/svelte/icons/trash-2";
  import PackageIcon from "@lucide/svelte/icons/package";
  import CircleCheckIcon from "@lucide/svelte/icons/circle-check";
  import CircleXIcon from "@lucide/svelte/icons/circle-x";
  import ClockIcon from "@lucide/svelte/icons/clock";
  import CircleMinusIcon from "@lucide/svelte/icons/circle-minus";
  import PauseIcon from "@lucide/svelte/icons/pause";
  import PlayIcon from "@lucide/svelte/icons/play";
  import LoaderIcon from "@lucide/svelte/icons/loader-circle";

  type Activity = { id: number; time: number; archive: string; kind: string; message: string; details: string[]; folders: string[] };
  type Pending = { key: string; archive: string; name: string; size: number };
  type Product = {
    id: number; name: string; archive: string; installedAt: number; library: string;
    folders: string[]; fileCount: number; existingCount: number; thumbnail: string | null;
  };
  type Installing = { key: number; archive: string; name: string; thumbnail: string | null; done: number; total: number };

  // Short, subtle motion; none when the system asks for reduced motion.
  const reduced = typeof matchMedia !== "undefined" && matchMedia("(prefers-reduced-motion: reduce)").matches;
  const ms = (n: number) => (reduced ? 0 : n);

  const nav = [
    { id: "library", label: "Library", icon: LibraryIcon },
    { id: "activity", label: "Activity", icon: ActivityIcon },
    { id: "settings", label: "Settings", icon: SettingsIcon },
  ] as const;

  type Page = (typeof nav)[number]["id"];
  let tab = $state<Page>("library");
  let main = $state<HTMLElement | null>(null);
  // Side the new page comes in from: -1 left, 1 right.
  let from = $state(0);
  // Switching with the keyboard skips the animation.
  let instant = $state(false);
  function go(to: Page, keyboard: boolean) {
    if (to === tab) return;
    const at = (id: Page) => nav.findIndex((n) => n.id === id);
    from = Math.sign(at(to) - at(tab));
    instant = keyboard;
    tab = to;
    main?.scrollTo(0, 0);
  }
  let settings = $state<Settings | null>(null);
  let form = $state<Settings | null>(null);
  let activity = $state<Activity[]>([]);
  let products = $state<Product[]>([]);
  let pending = $state<Pending[]>([]);
  let installing = $state<Record<string, Installing>>({});
  let query = $state("");
  let searchBox = $state<HTMLElement | null>(null);
  // The product stays set while its dialog closes, so the text doesn't vanish mid-animation.
  let selected = $state.raw<Product | null>(null);
  let dialog = $state<"details" | "uninstall" | null>(null);
  let saveError = $state("");
  // The first close asks what closing should do.
  let closing = $state(false);
  let keepInTray = $state(false);
  // False: the product's drive has no Recycle Bin, so its files are deleted for good.
  let recycles = $state(true);

  const matches = (p: { name: string }) => p.name.toLowerCase().includes(query.trim().toLowerCase());
  let info = $derived(new Map(products.map((p) => [p.id, { folders: productFolders(p.name, p.folders), ...productTags(p.name, p.folders) }])));
  let figures = $derived([...new Set(products.flatMap((p) => info.get(p.id)!.figures))].sort((a, b) => b.localeCompare(a)));
  let types = $derived(TYPE_ORDER.filter((t) => products.some((p) => info.get(p.id)!.types.includes(t))));
  let pickedFigure = $state<string | null>(null);
  let pickedType = $state<string | null>(null);
  // A picked tag stops counting once its last product is gone.
  let figure = $derived(pickedFigure && figures.includes(pickedFigure) ? pickedFigure : null);
  let type = $derived(pickedType && types.includes(pickedType) ? pickedType : null);
  let shown = $derived(
    products.filter((p) => {
      const tags = info.get(p.id)!;
      return matches(p) && (!figure || tags.figures.includes(figure)) && (!type || tags.types.includes(type));
    }),
  );
  // Its tags aren't known until it's installed.
  let arriving = $derived(figure || type ? [] : Object.values(installing).filter(matches));
  // A finished product keeps the key of its installing tile, so the same tile stays on screen.
  let landed: Record<number, number> = {};
  let lastKey = 0;
  let tiles = $derived([
    ...arriving.map((i) => ({ key: i.key, name: i.name, thumbnail: i.thumbnail, product: null, installing: i })),
    ...shown.map((p) => ({ key: landed[p.id] ?? p.id, name: p.name, thumbnail: p.thumbnail, product: p, installing: null })),
  ]);
  // The watcher installs one archive at a time.
  let active = $derived(Object.values(installing)[0]);
  // save_settings names the folder it couldn't find.
  let libraryError = $derived(saveError.startsWith("Library folder") ? "This folder doesn't exist. Choose another one." : "");
  let watchError = $derived(saveError.startsWith("Downloads folder") ? "This folder doesn't exist. Choose another one." : "");
  let days = $derived.by(() => {
    const groups: { day: string; items: Activity[] }[] = [];
    for (const a of activity) {
      const day = dayLabel(a.time);
      if (groups.at(-1)?.day !== day) groups.push({ day, items: [] });
      groups.at(-1)!.items.push(a);
    }
    return groups;
  });

  async function loadProducts() {
    products = await invoke<Product[]>("list_products");
  }

  // Tiles glide only when a product arrives or leaves. Search and filters must feel instant.
  let gliding = false;
  const glide = () => (gliding ? ms(240) : 0);
  function letTilesGlide() {
    gliding = true;
    setTimeout(() => (gliding = false));
  }

  function onInstalling(p: Partial<Installing> & { archive: string }) {
    if (!installing[p.archive]) {
      letTilesGlide();
      toast.loading("Download finished", { id: p.archive, description: `Installing ${p.archive}` });
    }
    installing[p.archive] = { ...(installing[p.archive] ?? { key: --lastKey, name: p.archive, thumbnail: null, done: 0, total: 0 }), ...p };
  }

  function onPaused(archive: string) {
    letTilesGlide();
    delete installing[archive];
    toast.dismiss(archive);
  }

  let libraryUpdate = Promise.resolve();
  // Turns the installing tile into the finished product in one update, so the grid doesn't move.
  async function onLibraryChanged() {
    const finished = Object.values(installing);
    const next = await invoke<Product[]>("list_products");
    letTilesGlide();
    for (const { archive, key } of finished) {
      const product = next.find((p) => p.archive === archive && !products.some((old) => old.id === p.id));
      if (product) landed[product.id] = key;
      delete installing[archive];
    }
    products = next;
  }

  function onActivity(a: Activity) {
    activity = [a, ...activity].slice(0, 200);
    const wasInstalling = !!installing[a.archive];
    // This event can overtake the product list, which still needs the tile to turn it into the product.
    libraryUpdate.finally(() => delete installing[a.archive]);
    if (a.kind === "installed") toast.success(a.message, { id: a.archive, description: a.archive });
    else if (a.kind === "failed") toast.error(a.message, { id: a.archive, description: a.archive });
    else if (a.kind === "waiting") toast.info(a.message, { id: a.archive, description: a.archive });
    else if (wasInstalling) toast.dismiss(a.archive);
  }

  onMount(() => {
    const unlisten = [
      listen<Activity>("activity", (e) => onActivity(e.payload)),
      listen<Installing>("install-progress", (e) => onInstalling(e.payload)),
      listen<Installing>("install-preview", (e) => onInstalling(e.payload)),
      listen<string>("install-paused", (e) => onPaused(e.payload)),
      listen<Pending[]>("pending", (e) => (pending = e.payload)),
      listen<Settings>("settings", (e) => (settings = e.payload)),
      listen("close-asked", () => {
        if (!closing) keepInTray = settings?.keepInTray ?? false;
        closing = true;
      }),
      listen("library-changed", () => (libraryUpdate = libraryUpdate.catch(() => {}).then(onLibraryChanged))),
    ];
    (async () => {
      const snap = await invoke<{ settings: Settings; activity: Activity[]; pending: Pending[] }>("get_state");
      settings = snap.settings;
      form = { ...snap.settings };
      activity = snap.activity;
      pending = snap.pending;
      await loadProducts();
      if (settings.checkUpdates) {
        // Being offline isn't worth a message at every start.
        const version = await findUpdate().catch(() => null);
        if (version) toast.info(`Daztaller ${version} is available`, { duration: 15000, action: { label: "Download", onClick: openReleasePage } });
      }
    })();
    return () => unlisten.forEach((u) => u.then((f) => f()));
  });

  async function startWatching() {
    if (!form) return;
    saveError = "";
    try {
      settings = await invoke<Settings>("save_settings", { settings: form });
      toast.success("Watching for downloads");
    } catch (e) {
      saveError = String(e);
    }
  }

  let lastSave = Promise.resolve("");
  /** Saves some settings, one save after the other so none undoes another. Returns what went wrong, or "". */
  function save(patch: Partial<Settings>) {
    return (lastSave = lastSave.then(async () => {
      try {
        settings = await invoke<Settings>("save_settings", { settings: { ...settings, ...patch } });
        return "";
      } catch (e) {
        return String(e);
      }
    }));
  }

  async function togglePause() {
    const error = await save({ paused: !settings?.paused });
    if (error) toast.error("Couldn't change that", { description: error });
  }

  function answer(p: Pending, install: boolean) {
    pending = pending.filter((o) => o.key !== p.key);
    invoke("answer_pending", { key: p.key, install });
  }

  function answerClose(toTray: boolean) {
    closing = false;
    // Lets the dialog fade out first, or it would still be there when the window opens again.
    setTimeout(() => invoke("answer_close", { toTray, keepInTray }), 160);
  }

  const size = (bytes: number) => (bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`);

  async function askUninstall(p: Product) {
    recycles = await invoke<boolean>("has_recycle_bin", { dir: p.library });
    dialog = "uninstall";
  }

  async function uninstall(p: Product) {
    dialog = null;
    try {
      const n = await invoke<number>("uninstall_product", { id: p.id });
      toast.success(`Removed ${p.name}`, { description: `${plural(n, "file")} ${recycles ? "moved to the Recycle Bin" : "deleted"}` });
      const next = await invoke<Product[]>("list_products");
      letTilesGlide();
      products = next;
    } catch (e) {
      toast.error(`Couldn't uninstall ${p.name}`, { description: String(e) });
    }
  }

  function openFolder(p: Product, folder: string) {
    invoke("open_product_folder", { id: p.id, folder }).catch((e) => toast.error("Couldn't open folder", { description: String(e) }));
  }

  const date = (t: number) =>
    new Date(t * 1000).toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
  const time = (t: number) =>
    new Date(t * 1000).toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
  function dayLabel(t: number) {
    const day = new Date(t * 1000).toDateString();
    const yesterday = new Date();
    yesterday.setDate(yesterday.getDate() - 1);
    if (day === new Date().toDateString()) return "Today";
    return day === yesterday.toDateString() ? "Yesterday" : date(t);
  }
  const plural = (n: number, w: string) => `${n} ${w}${n === 1 ? "" : "s"}`;
  const pct = (p: Installing) => (p.total ? Math.round((100 * p.done) / p.total) : 0);
</script>

<Toaster position="bottom-right" offset={20} />

{#snippet settingsFields(f: Settings)}
  <FolderField id="lib" label="DAZ library folder" help="Where content goes. Existing files are never replaced." error={libraryError} bind:value={f.libraryDir} />
  <FolderField id="watch" label="Downloads folder" help="Watched for new .zip, .rar and .7z files." error={watchError} bind:value={f.watchDir} />
  <div class="flex items-center gap-3">
    <Switch id="del" bind:checked={f.deleteArchives} />
    <Label for="del" class="font-normal">Move archives to the Recycle Bin after a successful install</Label>
  </div>
{/snippet}

{#snippet otherError()}
  {#if saveError && !libraryError && !watchError}
    <p role="alert" class="text-destructive-text text-sm">{saveError}</p>
  {/if}
{/snippet}

{#snippet empty(Icon: typeof PackageIcon, title: string, body: string)}
  <!-- The library keeps room for a scrollbar on the right only, so the middle is half of that further right. -->
  <div class="relative flex flex-1 flex-col items-center justify-center gap-4 self-center p-6 text-center {tab === 'library' ? 'left-[calc((100vw-100%)/2)]' : ''}">
    <Icon class="text-muted-foreground size-8" />
    <div class="flex max-w-[480px] flex-col gap-1">
      <h2 class="font-semibold">{title}</h2>
      <p class="text-muted-foreground text-sm">{body}</p>
    </div>
  </div>
{/snippet}

{#if settings && form && !settings.configured}
  <div class="flex h-screen">
    <main class="flex min-w-0 flex-1 overflow-y-auto px-12 py-8 max-[900px]:px-6">
      <form class="m-auto flex w-full max-w-[640px] flex-col gap-8" onsubmit={(e) => { e.preventDefault(); startWatching(); }}>
        <div class="flex flex-col gap-2">
          <h1 class="text-[28px] leading-9 font-semibold tracking-tight">Set up your library</h1>
          <p class="text-muted-foreground text-sm">
            Daztaller watches your downloads and installs DAZ content for you. Check these two folders to start.
          </p>
        </div>
        <div class="flex flex-col gap-6">{@render settingsFields(form)}</div>
        <div class="flex flex-col items-start gap-3">
          <Button type="submit">Start watching</Button>
          <p class="text-muted-foreground text-xs">Only archives downloaded after you start are installed.</p>
          {@render otherError()}
        </div>
      </form>
    </main>
    <SetupArt />
  </div>
{:else if settings && form}
  <div class="flex h-screen flex-col overflow-hidden">
    <div class="bg-sidebar text-sidebar-foreground grid h-14 shrink-0 grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-4 border-b px-6">
      <div class="flex items-center gap-2 font-semibold">
        <img src="/favicon.png" alt="" class="size-7" /> Daztaller
      </div>

      <nav aria-label="Main" class="relative flex gap-1">
        <span class="sheen bg-primary slide-to-anchor [position-anchor:--page] rounded-full {instant ? 'transition-none' : ''}"></span>
        {#each nav as n (n.id)}
          {@const on = tab === n.id}
          {@const waiting = n.id === "library" && !on && pending.length > 0}
          <button
            aria-current={on ? "page" : undefined}
            class="focus-visible:ring-ring/50 relative flex h-9 items-center gap-2 rounded-full px-3.5 text-sm font-medium outline-none max-[720px]:px-2.5 focus-visible:ring-3 {instant
              ? ''
              : 'transition-colors duration-150'} {on
              ? 'text-primary-foreground [anchor-name:--page]'
              : 'text-muted-foreground hover:text-sidebar-foreground'}"
            onclick={(e) => go(n.id, e.detail === 0)}
          >
            <span class="relative">
              <n.icon class="size-4" />
              {#if waiting}<span class="bg-primary ring-sidebar absolute -top-1 -right-1 size-2 rounded-full ring-2"></span>{/if}
            </span>
            {n.label}
            {#if n.id === "library" && products.length}
              <span class="-mr-1.5 rounded-full px-1.5 text-xs leading-5 tabular-nums {on ? 'bg-white text-black' : 'bg-foreground/10'}">{products.length}<span class="sr-only"> products</span></span>
            {/if}
            {#if waiting}<span class="sr-only">, {pending.length} waiting for your answer</span>{/if}
          </button>
        {/each}
      </nav>

      <div class="flex items-center justify-end text-xs">
        <Hint stay lines={active ? [active.archive] : [settings.watchDir, ...settings.extraWatchDirs]}>
          {#snippet children(props)}
            <button {...props} class="focus-visible:ring-ring/50 flex h-8 cursor-default items-center gap-2 rounded-full px-2 font-medium outline-none focus-visible:ring-3">
              {#if active}
                <LoaderIcon class="text-link size-4 shrink-0 animate-[spin_700ms_linear_infinite]" /> Installing
              {:else}
                <span class="size-2 rounded-full transition-colors duration-200 {settings?.paused ? 'bg-warning' : 'bg-success'}"></span>
                {settings?.paused ? "Paused" : "Watching"}
              {/if}
            </button>
          {/snippet}
        </Hint>
        <Hint lines={[settings.paused ? "Resume. Downloads that arrived meanwhile are installed." : "Pause installing new downloads"]}>
          {#snippet children(props)}
            <Button
              {...props}
              variant="ghost"
              size="icon-sm"
              class="text-muted-foreground -mr-2"
              aria-label={settings?.paused ? "Resume watching" : "Pause watching"}
              onclick={togglePause}
            >
              {#if settings?.paused}<PlayIcon />{:else}<PauseIcon />{/if}
            </Button>
          {/snippet}
        </Hint>
      </div>
    </div>

    <main bind:this={main} class="flex min-h-0 flex-1 flex-col overflow-x-hidden overflow-y-auto {tab === 'library' ? '[scrollbar-gutter:stable]' : '[scrollbar-gutter:stable_both-edges]'}">
      {#key tab}
        <div class="page-motion flex grow shrink-0 flex-col {instant ? 'transition-none' : ''}" style="--from: {from}">
          <header class="bg-background sticky top-0 z-10 flex shrink-0 items-center gap-2 px-6 py-5 {tab === 'library' ? '' : 'mx-auto w-full max-w-[688px]'}">
            <h1 class="mr-4 flex-1 text-xl leading-9 font-semibold">
              {nav.find((n) => n.id === tab)?.label}
            </h1>
            {#if tab === "library" && products.length}
              <div class="relative w-80 min-w-0">
                <SearchIcon class="text-muted-foreground pointer-events-none absolute top-1/2 left-3.5 size-4 -translate-y-1/2" />
                <Input
                  class="px-10"
                  aria-label="Search products"
                  placeholder="Search products"
                  bind:ref={searchBox}
                  bind:value={query}
                />
                {#if query}
                  <Button
                    variant="ghost"
                    size="icon-xs"
                    class="text-muted-foreground absolute top-1.5 right-2 rounded-full"
                    aria-label="Clear search"
                    onclick={() => { query = ""; searchBox?.focus(); }}
                  >
                    <XIcon />
                  </Button>
                {/if}
              </div>
              <FilterMenu {figures} {types} bind:figure={() => figure, (v) => (pickedFigure = v)} bind:type={() => type, (v) => (pickedType = v)} />
            {/if}
          </header>

          {#if tab === "library" && pending.length}
            <section aria-label="Waiting for your answer" class="mb-5 flex flex-col gap-1 px-6" transition:slide={{ duration: ms(180), easing: quintOut }}>
              {#each pending as p (p.key)}
                <div class="bg-muted/60 flex items-center gap-3 rounded-lg px-4 py-3" transition:slide={{ duration: ms(180), easing: quintOut }}>
                  <PackageIcon class="text-link size-5 shrink-0" />
                  <div class="flex min-w-0 flex-1 flex-col">
                    <span class="truncate text-sm font-medium" title={p.archive}>{p.name}</span>
                    <span class="text-muted-foreground text-xs">New download, {size(p.size)}</span>
                  </div>
                  <Button variant="ghost" aria-label="Skip {p.name}" onclick={() => answer(p, false)}>Skip</Button>
                  <Button aria-label="Install {p.name}" onclick={() => answer(p, true)}>Install</Button>
                </div>
              {/each}
            </section>
          {/if}

          {#if tab === "library"}
            {#if products.length === 0 && !active}
              {@render empty(PackageIcon, "No products yet", "Download a DAZ product and it shows up here once it's installed.")}
            {:else if tiles.length === 0}
              {#if figure || type}
                {@render empty(SearchIcon, "No products match", "Turn off a filter or change the search.")}
              {:else}
                {@render empty(SearchIcon, `Nothing matches "${query.trim()}"`, "Check the spelling or try a shorter name.")}
              {/if}
            {:else}
              <div class="grid grid-cols-[repeat(auto-fill,minmax(160px,1fr))] items-start gap-x-4 gap-y-7 px-6 pt-0.5 pb-6">
                {#each tiles as t (t.key)}
                  <button
                    class="group flex min-w-0 flex-col gap-3 text-left outline-none"
                    disabled={!t.product}
                    aria-haspopup="dialog"
                    animate:flip={{ duration: glide, easing: quintOut }}
                    in:scale={{ start: 0.95, duration: t.installing ? ms(240) : 0, easing: quintOut }}
                    onclick={() => { selected = t.product; dialog = "details"; }}
                  >
                    <span
                      class="bg-muted text-muted-foreground relative flex aspect-[4/5] w-full items-center justify-center overflow-hidden rounded-md ring-2 ring-transparent transition-[box-shadow] duration-150 ease-out group-enabled:group-hover:ring-input group-focus-visible:ring-4 group-focus-visible:ring-ring/60"
                    >
                      <span class="flex size-full items-center justify-center transition-opacity duration-300 ease-out motion-reduce:transition-none {t.installing ? 'opacity-40' : ''}">
                        {#if t.thumbnail}<img src={t.thumbnail} alt="" class="size-full object-cover" />{:else}<PackageIcon class="size-8" />{/if}
                      </span>
                      {#if t.product}
                        {@const tag = info.get(t.product.id)!.types[0]}
                        {#if tag !== "Other"}<Badge class="absolute top-2 left-2 bg-black/65 text-white"><TypeIcon type={tag} />{tag}</Badge>{/if}
                      {/if}
                      {#if t.installing}
                        <span
                          role="progressbar"
                          aria-label="Installing {t.name}"
                          aria-valuenow={t.installing.total ? pct(t.installing) : undefined}
                          class="absolute inset-0"
                          out:fade={{ duration: ms(200) }}
                        >
                          {#if t.installing.total}
                            <span
                              class="bg-primary/45 border-link absolute inset-0 border-r-2 transition-transform duration-150 ease-linear motion-reduce:transition-none"
                              style="transform: translateX({pct(t.installing) - 100}%)"
                            ></span>
                          {:else}
                            <span class="bg-primary/25 absolute inset-0 animate-pulse motion-reduce:animate-none"></span>
                          {/if}
                        </span>
                      {/if}
                    </span>
                    <span class="flex w-full flex-col gap-1">
                      <span class="line-clamp-2 text-sm font-medium wrap-anywhere" title={t.name}>{t.name}</span>
                      <span class="text-muted-foreground flex min-w-0 items-center gap-1 text-xs tabular-nums">
                        {#if t.product}
                          {@const [main, ...others] = info.get(t.product.id)!.folders}
                          {#if main}
                            {@const library = t.product.library}
                            <Hint stay lines={[main, ...others].map((f) => `${library}\\${f}`)}>
                              {#snippet children(props)}
                                <!-- Inside the product's button, so it must not take focus itself. -->
                                <span {...{ ...props, tabindex: undefined }} class="flex min-w-0 items-center gap-1">
                                  <FolderIcon class="size-3 shrink-0" />
                                  <span class="truncate">{pathParts(main).at(-1)}</span>
                                  {#if others.length}<span class="shrink-0">+{others.length}</span>{/if}
                                </span>
                              {/snippet}
                            </Hint>
                          {:else}No folder of its own{/if}
                        {:else if t.installing.total}{t.installing.done} of {plural(t.installing.total, "file")}{:else}Unpacking…{/if}
                      </span>
                    </span>
                  </button>
                {/each}
              </div>
            {/if}
          {:else if tab === "activity"}
            {#if activity.length === 0}
              {@render empty(ClockIcon, "Nothing yet", "New downloads are listed here as they're handled.")}
            {:else}
              <div class="mx-auto flex w-full max-w-[688px] flex-col gap-5 px-6 pb-6">
                {#each days as d (d.day)}
                  <section>
                    <h2 class="text-muted-foreground text-xs font-medium">{d.day}</h2>
                    <ul>
                      {#each d.items as a (a.id)}
                        <li class="flex gap-3 border-b py-4" in:fly={{ y: -6, duration: ms(180), easing: quintOut }}>
                          {#if a.kind === "installed"}<CircleCheckIcon class="text-success mt-0.5 size-4 shrink-0" />
                          {:else if a.kind === "failed"}<CircleXIcon class="text-destructive-text mt-0.5 size-4 shrink-0" />
                          {:else if a.kind === "waiting"}<ClockIcon class="text-warning mt-0.5 size-4 shrink-0" />
                          {:else}<CircleMinusIcon class="text-muted-foreground mt-0.5 size-4 shrink-0" />{/if}
                          <div class="flex min-w-0 flex-1 flex-col gap-1 text-sm">
                            <strong class="truncate font-medium" title={a.archive}>{a.archive}</strong>
                            <span class={a.kind === "failed" ? "text-destructive-text" : ""}>{a.message}</span>
                            {#each a.details as detail}<span class="text-muted-foreground text-xs">{detail}</span>{/each}
                          </div>
                          <time class="text-muted-foreground shrink-0 text-xs">{time(a.time)}</time>
                        </li>
                      {/each}
                    </ul>
                  </section>
                {/each}
              </div>
            {/if}
          {:else}
            <SettingsPanel {settings} {save} onimported={loadProducts} />
          {/if}
        </div>
      {/key}
    </main>
  </div>
{/if}

<Dialog.Root open={dialog === "details"} onOpenChange={(o) => { if (!o && dialog === "details") dialog = null; }}>
  <Dialog.Portal>
    <Dialog.Overlay class="dialog-motion fixed inset-0 z-50 bg-black/60" />
    <Dialog.Content
      class="dialog-motion bg-popover text-popover-foreground ring-border fixed top-1/2 left-1/2 z-50 flex max-h-[calc(100vh-3rem)] w-[calc(100%-3rem)] max-w-[400px] -translate-x-1/2 -translate-y-1/2 flex-col gap-4 overflow-y-auto rounded-xl p-4 shadow-2xl ring-1 outline-none motion-safe:[--dialog-from:0.96]"
      aria-describedby={undefined}
    >
      {#if selected}
        {@const p = selected}
        {@const tags = productTags(p.name, p.folders)}
        <div class="flex gap-4">
          <div class="bg-muted text-muted-foreground flex h-[100px] w-20 shrink-0 items-center justify-center overflow-hidden rounded-md">
            {#if p.thumbnail}<img src={p.thumbnail} alt="" class="size-full object-cover" />{:else}<PackageIcon class="size-6" />{/if}
          </div>
          <div class="flex min-w-0 flex-1 flex-col gap-2">
            <Dialog.Title class="line-clamp-3 pr-8 text-base leading-snug font-semibold wrap-anywhere" title={p.name}>{p.name}</Dialog.Title>
            <div class="flex flex-wrap gap-1.5">
              {#each [...tags.figures, ...tags.types] as tag (tag)}<Badge variant="outline"><TypeIcon type={tag} />{tag}</Badge>{/each}
            </div>
          </div>
        </div>
        <div class="flex flex-col gap-1">
          {#each productFolders(p.name, p.folders) as f (f)}
            {@const parts = pathParts(f)}
            <button
              class="bg-muted/60 hover:bg-muted focus-visible:ring-ring/50 flex min-w-0 items-center gap-3 rounded-lg px-3 py-2 text-left text-xs outline-none transition-[background-color] duration-150 ease-out focus-visible:ring-3"
              title="{f} (open in Explorer)"
              onclick={() => openFolder(p, f)}
            >
              <FolderIcon class="text-link size-4 shrink-0" />
              <span class="flex min-w-0 flex-col wrap-anywhere">
                <span class="text-muted-foreground">{parts.slice(0, -1).join(" › ")}</span>
                <span class="text-sm font-medium">{parts.at(-1)}</span>
              </span>
            </button>
          {:else}
            <p class="text-muted-foreground text-xs">This product only added shared library data, so it has no folder of its own.</p>
          {/each}
        </div>
        <Button variant="destructive" class="w-full" onclick={() => askUninstall(p)}><Trash2Icon /> Uninstall</Button>
        <div class="text-muted-foreground flex min-w-0 flex-col gap-0.5 text-xs">
          <span>Installed {date(p.installedAt)}</span>
          <span>{plural(p.fileCount, "file")} added{p.existingCount ? `, ${p.existingCount} already there` : ""}</span>
          <span class="truncate" title={p.archive}>{p.archive}</span>
          {#if p.library !== settings?.libraryDir}<span class="truncate" title={p.library}>In library {p.library}</span>{/if}
        </div>
      {/if}
      <!-- Last in the dialog so it isn't the first thing focused. -->
      <Dialog.Close>
        {#snippet child({ props })}
          <Button {...props} variant="ghost" size="icon-sm" class="text-muted-foreground absolute top-2.5 right-2.5" aria-label="Close"><XIcon /></Button>
        {/snippet}
      </Dialog.Close>
    </Dialog.Content>
  </Dialog.Portal>
</Dialog.Root>

<!-- Cancel goes back to the product. -->
<AlertDialog.Root open={dialog === "uninstall"} onOpenChange={(o) => { if (!o && dialog === "uninstall") dialog = "details"; }}>
  <AlertDialog.Content>
    {#if selected}
      {@const p = selected}
      <AlertDialog.Header>
        <AlertDialog.Title>Uninstall {p.name}?</AlertDialog.Title>
        <AlertDialog.Description>
          {plural(p.fileCount, "file")} this product added will {recycles
            ? "move to the Recycle Bin"
            : "be deleted for good, because this drive has no Recycle Bin"}. Files that were already in your library stay.
        </AlertDialog.Description>
      </AlertDialog.Header>
      <AlertDialog.Footer>
        <AlertDialog.Cancel>Cancel</AlertDialog.Cancel>
        <AlertDialog.Action variant="destructive" onclick={() => uninstall(p)}>Uninstall</AlertDialog.Action>
      </AlertDialog.Footer>
    {/if}
  </AlertDialog.Content>
</AlertDialog.Root>

<!-- Escape keeps the window open, and the next close asks again. -->
<AlertDialog.Root bind:open={closing}>
  <AlertDialog.Content>
    <AlertDialog.Header>
      <AlertDialog.Title>Keep Daztaller running?</AlertDialog.Title>
      <AlertDialog.Description>
        In the tray, it keeps installing your downloads. If you close it, nothing is installed until you open it again.
      </AlertDialog.Description>
    </AlertDialog.Header>
    <div class="flex items-center justify-between gap-6">
      <div class="flex flex-col gap-1">
        <Label for="closeToTray">Keep running when closed</Label>
        <span id="closeToTray-help" class="text-muted-foreground text-xs">For next time. You can change it in Settings.</span>
      </div>
      <Switch id="closeToTray" aria-describedby="closeToTray-help" bind:checked={keepInTray} />
    </div>
    <AlertDialog.Footer>
      <Button variant="destructive" onclick={() => answerClose(false)}>Close Daztaller</Button>
      <Button variant="outline" class="bg-muted hover:bg-border" onclick={() => answerClose(true)}>Minimize to tray</Button>
    </AlertDialog.Footer>
  </AlertDialog.Content>
</AlertDialog.Root>
