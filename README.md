# ExeForge — Auto-Installer & Launcher Game `.exe` / `.iso` untuk Linux

Aplikasi desktop Linux berbasis **Tauri v2 (Rust + React/TypeScript)** untuk memasang, memindai dependensi, mengoptimasi performa, dan memainkan game Windows (`.exe`, `.msi`, `.iso`) secara otomatis menggunakan **UMU-Launcher** dan **GE-Proton**.

## Fitur Utama

- **Auto-Install `.exe`, `.msi` & `.iso`**: Drag-and-drop installer atau ISO → mount/ekstrak tanpa root (`udisksctl`, `7z`, `bsdtar`, `xorriso`) → buat Proton prefix terisolasi → jalankan via `umu-run` → deteksi executable utama otomatis lewat Pre/Post Snapshot Diff.
- **Smart Portable Game Detection**: Pilih atau drop `.exe` game pre-installed untuk langsung dibuatkan prefix tanpa menjalankan installer — mengenali signature engine **Unity**, **Unreal Engine**, **Godot**, **GameMaker**, **RPG Maker**, **Ren'Py**, Steam/GOG, maupun folder multi-DLL.
- **Pre-Launch DLL Mod & PE IAT Runtime Scanner**:
  - Memindai proxy/mod loader DLL lokal (`dinput8.dll`, `dxgi.dll`, `version.dll`, `winhttp.dll`, `bink2w64.dll`, dll.) dan otomatis menyuntikkan `WINEDLLOVERRIDES="<dll>=n,b"` dengan toggle per-game di modal instalasi maupun Game Settings.
  - Mem-parse Import Address Table (PE IAT) secara native dengan `goblin` untuk mendeteksi runtime yang dibutuhkan (`vcrun2022`/`2013`/`2012`/`2010`, `d3dcompiler_47`, `d3dx9`, `dotnet48`, `physx`, `mf`, `xact`), mengecek status di prefix, dan memasang yang hilang otomatis via `umu-run winetricks` / `winetricks`.
- **Performance Boost Engine**: Profil `Standar`, `Seimbang`, dan `Boost Ultra` plus **Auto-Boost** per-hardware (kernel `NTSync`, `WINE_CPU_TOPOLOGY` berbasis core fisik, `VKD3D`/`DXVK` shader cache persisten per-prefix, `GameMode`, `MangoHud`, `FSR`, `NVAPI`/Reflex, frame pacing FPS cap, serta mode Hemat VRAM opsional).
- **Runner Manager Otomatis**: Unduh & kelola rilis **GE-Proton** dan **UMU-Launcher** dari GitHub Releases dengan progress real-time, serta auto-deteksi Proton lokal Steam (`compatibilitytools.d` & `steamapps/common`).
- **Metadata & Shortcut Desktop**: Fetch cover art via **SteamGridDB API** (atau cover lokal custom + ekstraksi ikon PNG resolusi terbaik langsung dari resource PE `.exe`) dan generator shortcut `.desktop` dengan dukungan headless CLI `--launch <game-id>`.

## Lokasi Data (Linux)

Seluruh data disimpan di `$XDG_DATA_HOME/exeforge/` (`~/.local/share/exeforge/`):
- `library.db` — Database SQLite library game, runner, dan pengaturan
- `prefixes/<game-id>/` — Proton prefix terisolasi & unified `shadercache/` per game
- `runners/` — Versi GE-Proton dan UMU-Launcher yang dikelola ExeForge
- `covers/` & `icons/` — Cache cover art & ikon hasil ekstraksi `.exe`
- `logs/` — Log instalasi, winetricks, dan eksekusi per game

## Instalasi Paket Jadi (AppImage / `.deb`)

Paket `.AppImage` (universal Linux) dan `.deb` (Debian/Ubuntu) dibuat otomatis oleh workflow GitHub Actions pada tab **Releases** atau **Actions → Artifacts**.

## Pengembangan & Build dari Source

### Prasyarat Linux (Ubuntu / Debian)
```bash
sudo apt install -y libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf
```

### Prasyarat Linux (Arch / CachyOS)
```bash
sudo pacman -S --needed webkit2gtk-4.1 base-devel curl wget file openssl appmenu-gtk-module libappindicator-gtk3 librsvg patchelf
```

### Perintah Build & Uji
```bash
npm install
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
npm run tauri build
```

Untuk build AppImage & `.deb` otomatis via CI, push ke GitHub dan workflow [.github/workflows/build-appimage.yml](.github/workflows/build-appimage.yml) akan berjalan.

## Lisensi

[MIT](LICENSE) © 2026 ExeForge Contributors
