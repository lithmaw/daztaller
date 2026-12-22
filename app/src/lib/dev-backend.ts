// Sample backend for viewing the UI in a browser. Pick a state with ?state=setup, ?state=empty, ?state=installing, ?state=asking or ?state=closing.
import { emit } from "@tauri-apps/api/event";
import type { Settings } from "./settings";
import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";

const DAY = 86400;
const now = Math.floor(Date.now() / 1000);

// The last three test a long title, a title without spaces and no folder.
const samples: [string, ...string[]][] = [
  ["Riley 9 HD Character Bundle", "People\\Genesis 9\\Characters\\Riley 9 HD", "People\\Genesis 9\\Characters\\Riley 9 HD\\Materials", "People\\Genesis 9\\Hair\\Riley 9 Hair"],
  ["Bamboo Zen Garden", "Environments\\Bamboo Zen Garden", "Environments\\Bamboo Zen Garden\\Props"],
  ["dForce Vintage Style Cute Dress for Genesis 9", "People\\Genesis 9\\Clothing\\Vintage Style Cute Dress"],
  ["Musk Ox by AM", "Animals\\Musk Ox", "Animals\\Musk Ox\\Poses"],
  ["Wynona 9 HD Character Bundle", "People\\Genesis 9\\Characters\\Wynona 9 HD", "People\\Genesis 9\\Characters\\Wynona 9 HD\\Materials", "People\\Genesis 9\\Clothing\\Wynona 9 Outfit"],
  ["Japanese Style Room", "Environments\\Japanese Style Room"],
  ["Wynona 9 HD Add-on Bundle", "People\\Genesis 9\\Characters\\Wynona 9 HD Add-on"],
  ["IllustrateFX", "Scripts\\IllustrateFX"],
  ["FN Project Cyclops for Genesis 9", "People\\Genesis 9\\Characters\\Project Cyclops"],
  ["HS Basketball Gym Thunderhawk", "Environments\\HS Basketball Gym"],
  ["dForce Shred Sweater Genesis 9", "People\\Genesis 9\\Clothing\\Shred Sweater"],
  ["Standing Poses for Genesis 8 Female with a title long enough to wrap", "People\\Genesis 8 Female\\Poses\\Standing Poses\\Left", "People\\Genesis 8 Female\\Poses\\Standing Poses\\Right"],
  ["Wet Skin Expansion", "People\\Genesis 8 Female\\Materials\\Wet Skin", "People\\Genesis 8 Male\\Materials\\Wet Skin"],
  ["Column_and_Arch_Set_without_any_spaces"], // only added shared library data
];

export function start() {
  const state = new URLSearchParams(location.search).get("state");
  const bare = state === "setup" || state === "empty";
  let settings: Settings = {
    libraryDir: "D:\\DAZ 3D\\Data", watchDir: "C:\\Users\\you\\Downloads", deleteArchives: true, configured: state !== "setup",
    extraWatchDirs: [], libraryRules: [], failedDir: "", paused: false, askFirst: state === "asking", installMissed: false, notifications: "all",
    keepInTray: false, startWithWindows: false, startHidden: true, checkUpdates: false, closeAsked: false,
  };
  const pending = state === "asking"
    ? [{ key: "a", archive: "IM00095521-01_OrbitalStation.zip", name: "OrbitalStation", size: 1.4e9 }, { key: "b", archive: "Rooftop Garden.rar", name: "Rooftop Garden", size: 231e6 }]
    : [];
  let products = bare ? [] : samples.map(([name, ...folders], i) => ({
    id: i + 1, name, archive: `IM00091234-01_${name.replaceAll(" ", "")}.zip`, installedAt: now - i * DAY, library: settings.libraryDir,
    folders, fileCount: 412 - i * 25, existingCount: i % 3 ? 0 : 18, thumbnail: null,
  }));
  let entryId = 0;
  const entry = (time: number, archive: string, kind: string, message: string, ...details: string[]) => ({ id: entryId++, time, archive, kind, message, details, folders: [] });
  const activity = bare ? [] : [
    entry(now - 60, "BigCityBlock.part1.rar", "waiting", "Waiting for the other parts to finish downloading"),
    entry(now - 600, "IM00091234-01_Riley9HDCharacterBundle.zip", "installed", "Installed 412 new files", "18 files already in your library (kept, not replaced)", "Archive moved to the Recycle Bin"),
    entry(now - 2000, "japanese_style_room_v2.rar", "failed", "Not installed: the archive is damaged", "Moved to Downloads\\DAZ Failed"),
    entry(now - DAY, "Bamboo Zen Garden.zip", "installed", "Installed 387 new files"),
    entry(now - DAY - 60, "invoice-november.zip", "notdaz", "Ignored: no DAZ content inside"),
  ];

  mockWindows("main");
  mockIPC((cmd, args) => {
    const a = args as Record<string, any>;
    switch (cmd) {
      case "get_state": return { settings, activity, pending };
      case "list_products": return products;
      case "save_settings":
        // Type a path containing "missing" to see the error state.
        for (const [label, dir] of [["Library", a.settings.libraryDir], ["Downloads", a.settings.watchDir], ["Failed downloads", a.settings.failedDir]])
          if (dir.includes("missing")) throw `${label} folder not found: ${dir}`;
        return (settings = { ...a.settings, extraWatchDirs: Object.values<string>(a.settings.extraWatchDirs).filter((d) => d !== a.settings.watchDir), configured: true });
      case "uninstall_product": {
        const gone = products.find((p) => p.id === a.id);
        products = products.filter((p) => p !== gone);
        return gone?.fileCount ?? 0;
      }
      // Products on E: show the warning of a drive without a Recycle Bin.
      case "has_recycle_bin": return !a.dir.startsWith("E:");
      case "install_update": return new Promise((_, fail) => setTimeout(() => fail("Sample data can't be updated"), 2000));
      case "import_products": return [3, 2];
      case "plugin:dialog|open": return "E:\\Picked folder";
      case "plugin:dialog|save": return "E:\\Daztaller products.db";
      case "plugin:app|version": return "0.1.2";
    }
  }, { shouldMockEvents: true });

  if (state === "closing") setTimeout(() => emit("close-asked"), 500);

  if (state === "installing") {
    // The newest sample is the one being installed.
    const [product, ...others] = products;
    products = others;
    const { archive, name, thumbnail } = product;
    let done = -60; // unpacks first
    const timer = setInterval(() => {
      done += 4;
      if (done < 0) return emit("install-preview", { archive, name: "Riley9HDCharacterBundle", thumbnail: null });
      if (done === 0) emit("install-preview", { archive, name, thumbnail });
      if (done <= 412) return emit("install-progress", { archive, done, total: 412 });
      clearInterval(timer);
      products = [product, ...products];
      emit("library-changed");
      emit("activity", entry(Math.floor(Date.now() / 1000), archive, "installed", "Installed 412 new files"));
    }, 150);
  }
}
