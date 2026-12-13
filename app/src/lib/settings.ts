export type LibraryRule = { contains: string; dir: string };

/** Mirrors Settings in src-tauri/src/watcher.rs. */
export type Settings = {
  libraryDir: string;
  watchDir: string;
  deleteArchives: boolean;
  extraWatchDirs: string[];
  libraryRules: LibraryRule[];
  failedDir: string;
  paused: boolean;
  askFirst: boolean;
  installMissed: boolean;
  notifications: "all" | "failures" | "off";
  keepInTray: boolean;
  startWithWindows: boolean;
  startHidden: boolean;
  checkUpdates: boolean;
  closeAsked: boolean;
  configured: boolean;
};
