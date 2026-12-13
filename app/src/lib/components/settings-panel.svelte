<script lang="ts">
  import { getVersion } from "@tauri-apps/api/app";
  import { invoke } from "@tauri-apps/api/core";
  import { open, save as saveAs } from "@tauri-apps/plugin-dialog";
  import { setMode, userPrefersMode } from "mode-watcher";
  import { Tabs } from "bits-ui";
  import { toast } from "svelte-sonner";
  import type { Snippet } from "svelte";
  import { quintOut } from "svelte/easing";
  import { prefersReducedMotion } from "svelte/motion";
  import { slide } from "svelte/transition";

  import { Button } from "$lib/components/ui/button";
  import { Input } from "$lib/components/ui/input";
  import { Label } from "$lib/components/ui/label";
  import { Switch } from "$lib/components/ui/switch";
  import FolderField from "$lib/components/folder-field.svelte";
  import Segments from "$lib/components/segments.svelte";
  import type { Settings } from "$lib/settings";
  import { findUpdate, openReleasePage } from "$lib/updates";
  import FolderPlusIcon from "@lucide/svelte/icons/folder-plus";
  import XIcon from "@lucide/svelte/icons/x";

  let { settings, save, onimported }: { settings: Settings; save: (patch: Partial<Settings>) => Promise<string>; onimported: () => void } = $props();

  // A folder that couldn't be saved stays in its field with the error.
  let errors = $state<Partial<Record<"libraryDir" | "watchDir" | "failedDir", string>>>({});
  let folders = $state({ libraryDir: "", watchDir: "", failedDir: "" });
  $effect.pre(() => {
    folders = { libraryDir: settings.libraryDir, watchDir: settings.watchDir, failedDir: settings.failedDir };
    errors = {};
  });
  async function saveFolder(key: keyof typeof folders) {
    const value = folders[key].trim();
    const error = value === settings[key] ? "" : await save({ [key]: value });
    errors[key] = error.includes("not found") ? "This folder doesn't exist. Choose another one." : error;
  }

  async function apply(patch: Partial<Settings>) {
    const error = await save(patch);
    if (error) toast.error("Couldn't save the setting", { description: error });
    return !error;
  }

  async function pickFolder() {
    const dir = await open({ directory: true });
    return typeof dir === "string" ? dir : null;
  }

  async function addWatchDir() {
    const dir = await pickFolder();
    if (dir && dir !== settings.watchDir && !settings.extraWatchDirs.includes(dir)) await apply({ extraWatchDirs: [...settings.extraWatchDirs, dir] });
  }

  let ruleText = $state("");
  async function addRule() {
    const contains = ruleText.trim();
    if (!contains) return;
    const dir = await pickFolder();
    if (dir && (await apply({ libraryRules: [...settings.libraryRules, { contains, dir }] }))) ruleText = "";
  }

  const listFiles = [{ name: "Daztaller product list", extensions: ["db"] }];
  async function exportList() {
    const path = await saveAs({ defaultPath: "Daztaller products.db", filters: listFiles });
    if (!path) return;
    invoke("export_products", { path }).then(
      () => toast.success("Product list exported", { description: path }),
      (e) => toast.error("Couldn't export the product list", { description: String(e) }),
    );
  }
  async function importList() {
    const path = await open({ filters: listFiles });
    if (typeof path !== "string") return;
    try {
      const [added, skipped] = await invoke<[number, number]>("import_products", { path });
      const products = (n: number) => `${n} product${n === 1 ? "" : "s"}`;
      const description = skipped
        ? `Skipped ${products(skipped)} from a library folder that isn't in your settings. Add that folder, then import again.`
        : added ? undefined : "Every product in that list is already here.";
      (skipped ? toast.warning : toast.success)(added ? `Added ${products(added)}` : "Nothing added", { description });
      onimported();
    } catch (e) {
      toast.error("Couldn't import the product list", { description: String(e) });
    }
  }

  let checking = $state(false);
  async function checkNow() {
    checking = true;
    try {
      const version = await findUpdate();
      if (version) toast.info(`Daztaller ${version} is available`, { action: { label: "Download", onClick: openReleasePage } });
      else toast.success("You have the latest version");
    } catch (e) {
      toast.error("Couldn't check for updates", { description: e instanceof Error ? e.message : String(e) });
    }
    checking = false;
  }

  const tabs = [
    { id: "library", label: "Library", body: library },
    { id: "downloads", label: "Downloads", body: downloads },
    { id: "app", label: "App", body: app },
    { id: "updates", label: "Updates", body: updates },
  ];
  let tab = $state("library");
  // Side the new tab comes in from: -1 left, 1 right.
  let from = $state(0);
  function pickTab(id: string) {
    const at = (t: string) => tabs.findIndex((o) => o.id === t);
    from = Math.sign(at(id) - at(tab));
    tab = id;
  }
  // Switching with the keyboard skips the animation, and so does the first tab: the page itself is coming in.
  let instant = $state(true);
</script>

{#snippet row(label: string, help: string, control: Snippet)}
  <div class="flex items-center justify-between gap-6">
    <div class="flex flex-col gap-1">
      <span class="text-sm font-medium">{label}</span>
      <span class="text-muted-foreground text-xs">{help}</span>
    </div>
    {@render control()}
  </div>
{/snippet}

{#snippet toggle(key: "deleteArchives" | "askFirst" | "installMissed" | "keepInTray" | "startWithWindows" | "startHidden" | "checkUpdates", label: string, help: string, disabled = false)}
  <div class="flex items-center justify-between gap-6">
    <div class="flex flex-col gap-1">
      <Label for={key}>{label}</Label>
      <span id="{key}-help" class="text-muted-foreground text-xs">{help}</span>
    </div>
    <Switch id={key} aria-describedby="{key}-help" {disabled} bind:checked={() => settings[key], (on) => apply({ [key]: on })} />
  </div>
{/snippet}

{#snippet entry(text: string, title: string, remove: () => void)}
  <li class="bg-muted/60 flex items-center gap-3 rounded-lg py-1.5 pr-1.5 pl-3 text-sm" transition:slide={{ duration: prefersReducedMotion.current ? 0 : 180, easing: quintOut }}>
    <span class="min-w-0 flex-1 truncate" {title}>{text}</span>
    <Button variant="ghost" size="icon-xs" class="text-muted-foreground rounded-full" aria-label="Remove {title}" onclick={remove}><XIcon /></Button>
  </li>
{/snippet}

{#snippet library()}
  <FolderField
    id="libraryDir"
    label="DAZ library folder"
    help="Where content goes. Existing files are never replaced."
    error={errors.libraryDir}
    bind:value={folders.libraryDir}
    onchange={() => saveFolder("libraryDir")}
  />
  <div class="flex flex-col gap-2">
    <Label for="rule">Other libraries</Label>
    <ul class="flex flex-col gap-1 empty:hidden">
      {#each settings.libraryRules as r, i (i)}
        {@render entry(`${r.contains} goes to ${r.dir}`, `${r.contains} goes to ${r.dir}`, () => apply({ libraryRules: settings.libraryRules.filter((_, j) => j !== i) }))}
      {/each}
    </ul>
    <form class="flex gap-2" onsubmit={(e) => { e.preventDefault(); addRule(); }}>
      <Input id="rule" placeholder="Genesis 8" aria-describedby="rule-help" bind:value={ruleText} />
      <Button type="submit" variant="secondary" disabled={!ruleText.trim()}><FolderPlusIcon /> Choose library</Button>
    </form>
    <p id="rule-help" class="text-muted-foreground text-xs">
      Products with this text in their folder path go to another library, like "Genesis 8", "Poses" or "Environments". The first match counts.
    </p>
  </div>
  {#snippet buttons()}
    <div class="flex shrink-0 gap-2">
      <Button variant="secondary" onclick={importList}>Import</Button>
      <Button variant="secondary" onclick={exportList}>Export</Button>
    </div>
  {/snippet}
  {@render row("Back up your product list", "Daztaller needs this list to uninstall products. Importing only adds what's missing.", buttons)}
{/snippet}

{#snippet downloads()}
  <FolderField
    id="watchDir"
    label="Downloads folder"
    help="Watched for new .zip, .rar and .7z files."
    error={errors.watchDir}
    bind:value={folders.watchDir}
    onchange={() => saveFolder("watchDir")}
  />
  <div class="flex flex-col items-start gap-2">
    <span class="text-sm font-medium">More downloads folders</span>
    <ul class="flex w-full flex-col gap-1 empty:hidden">
      {#each settings.extraWatchDirs as dir (dir)}
        {@render entry(dir, dir, () => apply({ extraWatchDirs: settings.extraWatchDirs.filter((d) => d !== dir) }))}
      {/each}
    </ul>
    <Button variant="secondary" onclick={addWatchDir}><FolderPlusIcon /> Add folder</Button>
  </div>
  <FolderField
    id="failedDir"
    label="Failed downloads folder"
    help={'Where archives go that can\'t be installed. Leave it empty to use "DAZ Failed" in the downloads folder.'}
    error={errors.failedDir}
    bind:value={folders.failedDir}
    onchange={() => saveFolder("failedDir")}
  />
  {@render toggle("installMissed", "Install missed downloads", "Also installs what you downloaded while Daztaller was closed.")}
  {@render toggle("askFirst", "Ask before installing", "New products wait in the app until you choose Install or Skip.")}
  {@render toggle("deleteArchives", "Clean up archives", "Moves them to the Recycle Bin after a successful install. On network drives and USB sticks they are kept.")}
{/snippet}

{#snippet app()}
  {#snippet theme()}
    <Segments label="Theme" options={[["system", "System"], ["light", "Light"], ["dark", "Dark"]]} value={userPrefersMode.current} onpick={setMode} />
  {/snippet}
  {@render row("Theme", "System follows your Windows setting.", theme)}
  {#snippet notifications()}
    <Segments
      label="Notifications"
      options={[["all", "All"], ["failures", "Failures"], ["off", "Off"]]}
      value={settings.notifications}
      onpick={(notifications) => apply({ notifications })}
    />
  {/snippet}
  {@render row("Notifications", "Windows notifications, shown only when Daztaller isn't in front.", notifications)}
  {@render toggle("keepInTray", "Keep running when closed", "Closing the window leaves Daztaller in the tray, still watching.")}
  {@render toggle("startWithWindows", "Start with Windows", "Opens Daztaller when you sign in.")}
  {@render toggle("startHidden", "Start hidden", "When Windows starts it, only the tray icon shows.", !settings.startWithWindows)}
{/snippet}

{#snippet updates()}
  {@render toggle("checkUpdates", "Check for updates on start", "Asks GitHub for the latest version and tells you when there's a new one.")}
  {#snippet check()}
    <Button variant="secondary" disabled={checking} onclick={checkNow}>{checking ? "Checking…" : "Check now"}</Button>
  {/snippet}
  {#await getVersion() then version}{@render row(`Version ${version}`, "New versions open in your browser to download.", check)}{/await}
{/snippet}

<Tabs.Root bind:value={() => tab, pickTab} class="group/tabs mx-auto w-full max-w-[688px] px-6 pb-8" data-instant={instant || undefined}>
  <div class="bg-background sticky top-[76px] z-10 pb-6">
    <Tabs.List
      aria-label="Settings"
      class="bg-muted relative grid grid-cols-4 rounded-full p-1"
      onpointerdowncapture={() => (instant = false)}
      onkeydowncapture={() => (instant = true)}
    >
      <!-- As wide as one tab, so moving by 100% lands on the next one. -->
      <span
        class="bg-background dark:bg-border absolute inset-y-1 left-1 w-[calc((100%-0.5rem)/4)] rounded-full shadow-xs transition-transform duration-200 ease-out group-data-instant/tabs:transition-none motion-reduce:transition-none"
        style="transform: translateX({tabs.findIndex((t) => t.id === tab) * 100}%)"
      ></span>
      {#each tabs as t (t.id)}
        <Tabs.Trigger
          value={t.id}
          class="focus-visible:ring-ring/50 text-muted-foreground hover:text-foreground data-[state=active]:text-foreground relative h-8 rounded-full text-sm font-medium outline-none transition-[color] duration-150 ease-out focus-visible:ring-3"
        >
          {t.label}
        </Tabs.Trigger>
      {/each}
    </Tabs.List>
  </div>
  {#each tabs as t (t.id)}
    <Tabs.Content
      value={t.id}
      class="page-motion flex flex-col gap-6 outline-none group-data-instant/tabs:transition-none [&[hidden]]:hidden"
      style="--from: {from}"
    >
      {@render t.body()}
    </Tabs.Content>
  {/each}
</Tabs.Root>
