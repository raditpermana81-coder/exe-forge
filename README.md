# ExeForge — Auto-Installer Game `.exe` untuk Linux

Aplikasi desktop Linux modern berbasis **Tauri v2 (Rust + React/TypeScript)** untuk menginstal, mengoptimasi, dan memainkan game Windows (`.exe`) secara otomatis menggunakan **UMU-Launcher** dan **GE-Proton**.

## Fitur Utama
- **Auto-Install `.exe` Installer**: Drag-and-drop `setup.exe` → buat Proton prefix terisolasi → jalankan via `umu-run` → deteksi otomatis executable game utama (Pre/Post Snapshot Diff) → analisis DLL & auto-saran/install dependensi via `winetricks`.
- **Dukungan Game Portable**: Pilih `.exe` game pre-installed untuk langsung dibuatkan prefix & profil.
- **Runner Manager Otomatis**: Unduh dan kelola **GE-Proton** & **UMU-Launcher** langsung dari GitHub Releases dengan progress real-time.
- **Optimasi Performa**: Deteksi otomatis `gamemoderun`, `mangohud`, `vulkaninfo`, serta toggle per-game untuk **FSR**, **DXVK Async**, **Esync/Fsync**, dan **NVAPI**.
- **Metadata & Integrasi Desktop Linux**: Fetch cover art otomatis via **SteamGridDB API** (dengan fallback ekstraksi ikon langsung dari resource PE `.exe`) serta generator shortcut `.desktop` di `~/.local/share/applications/` lengkap dengan dukungan CLI `--launch <game-id>`.

## Lokasi Data (Linux)
Seluruh data disimpan di `~/.local/share/exeforge/`:
- `library.db` — Database SQLite library game, runner, dan pengaturan
- `prefixes/<game-id>/` — Proton prefix terisolasi per game
- `runners/` — Versi GE-Proton dan UMU-Launcher terpasang
- `covers/` & `icons/` — Cache cover art & ikon hasil ekstraksi `.exe`
- `logs/` — Log eksekusi per game

## Pengembangan & Build

### Prasyarat Linux (Ubuntu 22.04+)
```bash
sudo apt install -y libwebkit2gtk-4.1-dev build-essential curl wget file libxdo-dev libssl-dev libayatana-appindicator3-dev librsvg2-dev patchelf
```

### Perintah
```bash
npm install
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
npm run tauri build
```

Untuk build AppImage otomatis tanpa mesin Linux lokal, push ke GitHub dan jalankan workflow `.github/workflows/build-appimage.yml` (`ubuntu-22.04`).
