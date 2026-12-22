<p align="center">
  <img src="app/src-tauri/icons/icon.svg" alt="" width="112" />
</p>

<h1 align="center">Daztaller</h1>

<p align="center">
  <b>Installs DAZ 3D content from your downloads, automatically</b>
</p>

<p align="center">
  <a href="https://github.com/lithmaw/daztaller/releases/latest"><img src="https://img.shields.io/badge/Download_for_Windows-5B4EF0?style=for-the-badge" alt="Download for Windows" /></a>
</p>

<p align="center">
  <a href="https://github.com/lithmaw/daztaller/releases/latest"><img src="https://img.shields.io/github/v/release/lithmaw/daztaller?style=flat-square&label=version&color=5B4EF0" alt="Latest version" /></a>
  <a href="https://github.com/lithmaw/daztaller/releases"><img src="https://img.shields.io/github/downloads/lithmaw/daztaller/total?style=flat-square&color=5B4EF0" alt="Downloads" /></a>
  <img src="https://img.shields.io/badge/windows-10_%7C_11-5B4EF0?style=flat-square" alt="Windows 10 and 11" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-5B4EF0?style=flat-square" alt="MIT license" /></a>
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#install">Install</a> ·
  <a href="#good-to-know">Good to know</a> ·
  <a href="#development">Development</a>
</p>

![The Daztaller library, with installed products and their folders](docs/library.webp)

Daztaller watches your downloads folder, finds the DAZ products in new `.zip`, `.rar` and `.7z` files, and copies them into your DAZ library.

## Features

- **Nothing gets overwritten.** Files already in your library are never replaced.
- **Uninstall any product.** Its files go to the Recycle Bin. Network drives and USB sticks don't have one, so Daztaller warns you first there.
- **See what you have.** The library shows where each product is, with filters by figure and type.
- **Runs in the background.** It can keep watching from the tray and start with Windows.
- **You decide.** It can ask before each install.
- **Several libraries.** Rules can send products to different libraries, for example everything for Genesis 8.
- **Back up your product list.** Export it, and import it again later.

## Install

1. Download `Daztaller.exe` from the [latest release](https://github.com/lithmaw/daztaller/releases/latest). It is the whole app, there is nothing to install. It needs 64-bit Windows 10 or 11.
2. Put it in a folder where it can stay, then open it.
3. Windows may show "Windows protected your PC", because the app isn't signed. If you downloaded it from the link above, choose **More info**, then **Run anyway**.
4. Pick your DAZ library folder and your downloads folder.

If it doesn't open on Windows 10, install Microsoft's [WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/). Windows 11 already has it.

## Good to know

- **Updating:** choose **Update now** when Daztaller tells you about a new version. It downloads the update and restarts. In version 0.1.1 and older, quit Daztaller from its tray icon and replace the file instead. Your product list and settings are kept.
- **Archives:** by default, an archive goes to the Recycle Bin after it was installed. On network drives and USB sticks it is kept. You can turn that off in the settings.
- **Privacy:** Daztaller goes online only to look for a new version on GitHub, and to download it when you choose to update. You can turn the check off too.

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
