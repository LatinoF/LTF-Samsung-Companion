<div align="center">

# LTF Samsung Companion

**Protect a Samsung OLED TV used as a PC monitor from static-image burn-in, and control it over the local network.**

[![Release](https://img.shields.io/github/v/release/LatinoF/LTF-Samsung-Companion?style=flat-square)](https://github.com/LatinoF/LTF-Samsung-Companion/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat-square)](LICENSE)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?style=flat-square&logo=windows)
![Rust](https://img.shields.io/badge/Rust-WinUI%203-B7410E?style=flat-square&logo=rust)
![AI-assisted](https://img.shields.io/badge/AI-assisted-8A2BE2?style=flat-square)

</div>

> [!NOTE]
> **AI-assisted project.** The code was written largely with AI tools, under the author's direction.

## Features

- **Idle protection**: after a configurable idle timeout, shows an exact-black fullscreen overlay so no static image burns into the panel. Suppressible while any app is fullscreen, a screensaver is running, or a process holds a display-required power request; per-application exceptions on top of that.
- **Devices**: add one or more Samsung TVs by IP, pair with the local WebSocket remote-control API, send Wake-on-LAN and remote keys, and try candidate keys (game mode, picture mode, and similar) that are not part of Samsung's documented API and need to be verified per model.
- **Automation**: Windows session and power events (lock/unlock, sleep/resume, sign-in, shutdown) and the PC's own idle/active transitions can send Wake-on-LAN or a power key to the TV. Off by default.
- **Fluent design**: light, dark, and system themes, accent colors (presets or any custom color), eleven bundled fonts, five icon libraries in filled or outline style, and a choice of TV-themed tray icons, in the same visual language as [LTF MediaBox](https://github.com/LatinoF/LTF-MediaBox).
- **Your data, portable**: export settings, TVs, and pairing tokens to a password-encrypted file and import them on another PC.
- **Updates**: checks GitHub releases, verifies the download against its published checksum, and installs it in place.

## Install

1. Download `LTF-Samsung-Companion.exe` from the [latest release](https://github.com/LatinoF/LTF-Samsung-Companion/releases/latest). It is a single file, with nothing to install.
2. It needs the [Windows App Runtime](https://learn.microsoft.com/windows/apps/windows-app-sdk/downloads) and the [Visual C++ Redistributable](https://learn.microsoft.com/cpp/windows/latest-supported-vc-redist).
3. It runs with administrator rights: one of its idle checks (whether another app is holding the display awake, such as a browser playing video) needs them. Expect a UAC prompt at every launch.
4. Add your TV from the Devices page and approve the pairing prompt that appears on the TV screen.

New versions can be installed from **Settings > General**, or automatically.

## Build

```powershell
cargo build --release --target x86_64-pc-windows-msvc
```

This needs Rust with the `x86_64-pc-windows-msvc` target, Visual C++ Build Tools, and the Windows SDK.

## Scope and honesty about what is verified

This app only uses Samsung's documented local REST/WebSocket API (`/api/v2/` and the `samsung.remote.control` channel). Game mode, pixel shift, logo brightness, and similar panel-care features are **not** part of that documented API; any related buttons send a candidate `KEY_*` command as a best-effort probe, not a confirmed feature, and results vary by model and firmware.

## License

[MIT](LICENSE). The vendored `windows-reactor` crate is under MIT or Apache 2.0.