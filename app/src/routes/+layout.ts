// Tauri doesn't have a Node.js server to do proper SSR
// so we use adapter-static with a fallback to index.html to put the site in SPA mode
// See: https://svelte.dev/docs/kit/single-page-apps
// See: https://v2.tauri.app/start/frontend/sveltekit/ for more info
export const ssr = false;

// `npm run dev` in a plain browser has no Tauri backend, so it gets sample data. Never part of a build.
export async function load() {
  if (import.meta.env.DEV && !("__TAURI_INTERNALS__" in window)) (await import("$lib/dev-backend")).start();
}
