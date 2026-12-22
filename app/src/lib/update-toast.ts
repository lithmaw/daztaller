import { invoke } from "@tauri-apps/api/core";
import { toast } from "svelte-sonner";
import { openReleasePage } from "./updates";

// One id, so the messages replace each other.
const id = "update";
let updating = false;

/** Tells about a new version, with a button that installs it and restarts the app. */
export function offerUpdate(version: string) {
  if (!updating) toast.info(`Daztaller ${version} is available`, { id, duration: 15000, action: { label: "Update now", onClick: (e) => { e.preventDefault(); installUpdate(version); } } });
}

async function installUpdate(version: string) {
  if (updating) return;
  updating = true;
  toast.loading(`Downloading Daztaller ${version}`, { id, description: "The app restarts when it's done.", duration: Infinity, action: undefined });
  try {
    await invoke("install_update");
  } catch (e) {
    updating = false;
    toast.error("Couldn't update", { id, description: String(e), duration: 15000, action: { label: "Download", onClick: openReleasePage } });
  }
}
