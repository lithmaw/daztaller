# Daztaller

A Windows app that installs DAZ 3D content for you. It watches your downloads folder, finds the DAZ products in new `.zip`, `.rar` and `.7z` files, and copies them into your DAZ library.

![The Daztaller library, with installed products and their folders](docs/library.webp)

- Existing files are never replaced.
- Every product can be uninstalled again. Its files go to the Recycle Bin, except on network drives and USB sticks, which don't have one. Daztaller warns you first there.
- The library view shows where each product is, with filters by figure and type.
- It can keep watching from the tray, start with Windows, and ask before each install.
- Rules can send products to different libraries, for example everything for Genesis 8.
- The product list can be exported and imported.

## Install

1. Download `Daztaller.exe` from the [latest release](https://github.com/lithmaw/daztaller/releases/latest). It is the whole app, there is nothing to install. It needs 64-bit Windows 10 or 11.
2. Put it in a folder where it can stay, then open it.
3. Windows may show "Windows protected your PC", because the app isn't signed. If you downloaded it from the link above, choose **More info**, then **Run anyway**.
4. Pick your DAZ library folder and your downloads folder.

If it doesn't open on Windows 10, install Microsoft's [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Windows 11 already has it.

To update, quit Daztaller from its tray icon and replace the file. Your product list and settings are kept.

By default, an archive goes to the Recycle Bin after it was installed. On network drives and USB sticks it is kept. You can turn that off in the settings.

Daztaller goes online only to look for a new version on GitHub. You can turn that off too.

## Development

Needs Node.js, Rust and the [Tauri prerequisites](https://tauri.app/start/prerequisites/). Run these in `app`:

| Command | What it does |
|---|---|
| `npm install` | Installs the dependencies |
| `npm run dev` | Shows the UI in a browser with sample data, at http://127.0.0.1:1420 |
| `npx tauri dev` | Runs the real app |
| `npx tauri build` | Builds the app: `src-tauri/target/release/daztaller.exe` |
| `npm run check` | Type-checks the UI |
| `node --test src/lib/*.test.mjs` | Tests the folder, tag and version rules |
| `cargo test` (in `app/src-tauri`) | Tests the install engine |

To publish a version, set the same new version in `tauri.conf.json`, `Cargo.toml` and `package.json`, then push a tag such as `v0.1.0`. GitHub builds the app and adds it to a release.

## License

[MIT](LICENSE). The software Daztaller contains is listed in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

Daztaller is not made by or affiliated with Daz Productions, Inc.
