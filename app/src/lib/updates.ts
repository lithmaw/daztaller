import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";

const REPO = "lithmaw/daztaller";

/** Compares "1.10.0" style versions. A leading "v" is ignored. */
export function isNewer(version: string, current: string): boolean {
  return version.replace(/^v/, "").localeCompare(current.replace(/^v/, ""), undefined, { numeric: true }) > 0;
}

/** The newer version on GitHub, or null when this one is current. */
export async function findUpdate(): Promise<string | null> {
  const res = await fetch(`https://api.github.com/repos/${REPO}/releases/latest`);
  if (res.status === 404) throw new Error("No version has been published yet");
  if (!res.ok) throw new Error(`GitHub answered with error ${res.status}`);
  const tag: string = (await res.json()).tag_name;
  return isNewer(tag, await getVersion()) ? tag : null;
}

export const openReleasePage = () => invoke("plugin:opener|open_url", { url: `https://github.com/${REPO}/releases/latest` });
