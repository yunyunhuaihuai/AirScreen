# Third-party notices for AirScreen 0.2.0

AirScreen is independently maintained. The source tree does not include the Apollo executable or driver binaries. The portable and installer builds use the files described below. The AirScreen license does not replace any third-party license.

## Apollo and Sunshine

- [Apollo v0.4.7-alpha.1](https://github.com/ClassicOldSong/Apollo/releases/tag/v0.4.7-alpha.1) by ClassicOldSong and contributors, based on [Sunshine](https://github.com/LizardByte/Sunshine).
- [Apollo source at the release tag](https://github.com/ClassicOldSong/Apollo/tree/v0.4.7-alpha.1) (commit 5af771d).
- [GNU General Public License v3](licenses/Apollo-GPL-3.0.txt).

The staging script copies Apollo's prebuilt sunshine.exe to core/airscreen-core.exe without patching it. It also copies tools/dxgi-info.exe, zlib1.dll and assets including shaders, icons and app definitions. The assets/web directory is omitted. AirScreen uses its own desktop interface and calls the local Apollo management API.

## Driver and utilities

The drivers/sudovda directory is copied from the Apollo distribution. It includes [SudoVDA](https://github.com/SudoMaker/SudoVDA) from SudoMaker, its INF, catalog, certificate, install and uninstall scripts, and nefconc.exe (Copyright (C) 2022-2025 Nefarius Software Solutions e.U.). See the SudoVDA project for its licensing notes concerning Microsoft code. The bundled [zlib](https://zlib.net/) library is a separate dependency.

## Client

[Moonlight](https://moonlight-stream.org/) is installed separately on the receiving device.

## Redistribution

When distributing builds, provide the complete corresponding source for GPL-covered binaries, including applicable build scripts and modifications, with clear access instructions alongside the downloads. Verify the exact source against the binaries being shipped. Retain required notices and review the distribution terms for the driver, tools, assets and dependencies separately.
