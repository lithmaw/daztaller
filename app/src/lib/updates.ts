import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";

const REPO = "lithmaw/daztaller";

/** Compares "1.10.0" style versions. A leading "v" is ignored, and pre-releases sort before their release. */
export function isNewer(version: string, current: string): boolean {
  const parse = (s: string) => {
    const [core, pre = ""] = s.trim().replace(/^v/i, "").split("+", 1)[0].split("-", 2);
    return { nums: core.split(".").map((n) => Number(n) || 0), pre };
  };
  const a = parse(version);
  const b = parse(current);
  for (let i = 0; i < Math.max(a.nums.length, b.nums.length); i++) {
    const diff = (a.nums[i] ?? 0) - (b.nums[i] ?? 0);
    if (diff !== 0) return diff > 0;
  }
  if (!!a.pre !== !!b.pre) return !a.pre;
  return a.pre.localeCompare(b.pre, undefined, { numeric: true }) > 0;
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
