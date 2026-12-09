# ExeForge — Auto-Installer & Launcher Game `.exe` / `.iso` untuk Linux

[![Build Linux AppImage](https://github.com/raditpermana81-coder/exe-forge/actions/workflows/build-appimage.yml/badge.svg)](https://github.com/raditpermana81-coder/exe-forge/actions/workflows/build-appimage.yml)
[![Latest Release](https://img.shields.io/github/v/release/raditpermana81-coder/exe-forge?label=release)](https://github.com/raditpermana81-coder/exe-forge/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Stack: Tauri v2 + Rust + React](https://img.shields.io/badge/Tauri_v2-Rust_%2B_React-f59e0b.svg)](https://tauri.app/)

Aplikasi desktop Linux berbasis **Tauri v2 (Rust + React/TypeScript)** untuk memasang, memindai dependensi, mengoptimasi performa secara universal, dan memainkan game Windows (`.exe`, `.msi`, `.iso`) menggunakan **UMU-Launcher** dan **GE-Proton**.

---

## Tampilan Aplikasi

| Library & Dropzone | Auto-Install & Scanner PE/DLL |
| :---: | :---: |
| ![Tampilan Library ExeForge](docs/screenshots/01-library.png) | ![Modal Instalasi dan Scanner PE/DLL ExeForge](docs/screenshots/02-install-modal.png) |

| Optimasi Performa & Atur Game | Runner Manager (GE-Proton & UMU) |
| :---: | :---: |
| ![Drawer Pengaturan Game & Boost ExeForge](docs/screenshots/03-game-settings.png) | ![Runner Manager GE-Proton dan UMU-Launcher](docs/screenshots/04-runner-manager.png) |

---

## Fitur Utama

- **Auto-Install `.exe`, `.msi` & `.iso`**: Drag-and-drop installer atau ISO → mount/ekstrak tanpa root (`udisksctl`, `7z`, `bsdtar`, `xorriso`) → buat Proton prefix terisolasi → jalankan via `umu-run` → deteksi executable utama otomatis lewat Pre/Post Snapshot Diff.
- **Universal Compatibility Auto-Tuning (`v0.1.1`)**: Memeriksa arsitektur (`x86` vs `x64`) dan API grafis (`DirectX 8–12`, `Vulkan`, `OpenGL`) langsung dari PE Header & Import Address Table:
  - **Game Klasik (`x86` / DirectX 8–9)**: otomatis menggunakan profil `Seimbang`, mengunci `60 FPS` (mencegah engine *abort* pada monitor 100Hz+), membatasi maksimal `8 Thread CPU`, serta menonaktifkan NVAPI/FSR/GameMode agar stabil.
  - **Game Modern (`x64` DX10/11/12/Vulkan/Unity/Unreal)**: menggunakan profil `Boost Ultra` (pada Auto-Boost), `NTSync`, `WINE_CPU_TOPOLOGY` berbasis core fisik (`16 Thread` untuk CPU >= 24 thread), `NVAPI`/Reflex, `VKD3D`/`DXVK` shader cache persisten per-prefix, serta alokasi VRAM penuh (`low_vram_mode` opsional).
- **Smart Portable Game Detection**: Pilih atau drop `.exe` game pre-installed untuk langsung dibuatkan prefix tanpa menjalankan installer — mengenali signature **Unity**, **Unreal Engine**, **Godot**, **GameMaker**, **RPG Maker**, **Ren'Py**, Steam, dan GOG.
- **Pre-Launch DLL Mod & PE IAT Runtime Scanner**:
  - Memindai proxy/mod loader DLL lokal (`dinput8.dll`, `dxgi.dll`, `version.dll`, `winhttp.dll`, `bink2w64.dll`, dll.) dan otomatis menyuntikkan `WINEDLLOVERRIDES="<dll>=n,b"` dengan toggle per-game.
  - Mem-parse Import Address Table (PE IAT) secara native via `goblin` untuk mendeteksi runtime yang dibutuhkan (`vcrun2022`/`2013`/`2012`/`2010`, `d3dcompiler_47`, `d3dx9`, `dotnet48`, `physx`, `mf`, `xact`) dan memasang komponen yang hilang otomatis via `umu-run winetricks` / `winetricks`.
- **Runner Manager Otomatis**: Unduh & kelola rilis **GE-Proton** dan **UMU-Launcher** dari GitHub Releases dengan progress real-time, serta auto-deteksi Proton lokal Steam (`compatibilitytools.d` & `steamapps/common`).
- **Metadata & Shortcut Desktop**: Fetch cover art otomatis via **SteamGridDB API** (atau upload Cover Lokal + ekstraksi ikon PNG dari resource PE `.exe`) dan generator shortcut `.desktop` dengan dukungan headless CLI `--launch <game-id>`.

---

## Persyaratan Sistem (System Requirements)

| Komponen | Spesifikasi Minimum / Rekomendasi |
| --- | --- |
| **OS / Arsitektur** | Linux `x86_64` (Ubuntu 22.04+, Debian 12+, Fedora, Arch / CachyOS) |
| **Kernel Linux** | Kernel **6.14+** untuk kernel **NTSync** (otomatis fallback ke **Fsync / Esync** pada kernel lebih lama) |
| **GPU & Driver** | GPU dengan dukungan **Vulkan 1.3+** — **NVIDIA** driver proprietary/open `550+`, **AMD** `Mesa RADV 24+`, atau **Intel** `Mesa ANV 24+` |
| **Ruang Disk** | ~2 GB untuk runner (`GE-Proton` + `UMU-Launcher` + `steamrt4`), ~500 MB per prefix game, ditambah ukuran game + shader cache |
| **Paket Opsional (Disarankan)** | `gamemode` (+ `lib32-gamemode` untuk game 32-bit), `mangohud` (+ `lib32-mangohud`), `winetricks`, serta `p7zip` / `libarchive` (`bsdtar`) / `xorriso` untuk ekstraksi `.iso` |

---

## Instalasi

### 1. AppImage (Universal Linux)
Unduh `ExeForge_<versi>_amd64.AppImage` dari halaman [Releases](https://github.com/raditpermana81-coder/exe-forge/releases/latest):
```bash
chmod +x ExeForge_*.AppImage
./ExeForge_*.AppImage
```

### 2. Debian / Ubuntu (`.deb`)
Unduh `ExeForge_<versi>_amd64.deb` dari halaman [Releases](https://github.com/raditpermana81-coder/exe-forge/releases/latest):
```bash
sudo apt install ./ExeForge_*.deb
```

### 3. Arch Linux / CachyOS (`PKGBUILD`)
Repositori menyediakan [packaging/arch/PKGBUILD](packaging/arch/PKGBUILD) untuk membangun dan memasang paket native Pacman lengkap dengan ikon & shortcut desktop:
```bash
git clone https://github.com/raditpermana81-coder/exe-forge.git
cd exe-forge/packaging/arch
makepkg -si
```

---

## Cara Mendapatkan SteamGridDB API Key (Cover Art Otomatis)

Secara default, kolom **SteamGridDB API Key** dikosongkan sehingga cover otomatis tidak diunduh sampai key diisi. Untuk mengaktifkannya:

1. Buka [https://www.steamgriddb.com](https://www.steamgriddb.com) dan login (bisa memakai akun Steam).
2. Masuk ke halaman **Preferences → API**:  
   `https://www.steamgriddb.com/profile/preferences/api`
3. Salin **API Key** kamu (jika belum ada, klik **Generate API Key**).
4. Di ExeForge, klik tombol **Pengaturan** (ikon gir di kanan atas) → tempel ke kolom **SteamGridDB API Key** → klik **Simpan**.
5. Untuk game yang sudah terlanjur ada di Library, buka **Atur → Perbarui Cover**. Jika tidak ingin memakai API key, kamu tetap bisa memasang gambar sendiri lewat **Atur → Cover Lokal**.

---

## Troubleshooting Umum

<details>
<summary><strong>1. Error: <code>umu-run</code> tidak ditemukan / gagal download GE-Proton</strong></summary>

- Buka menu **Mesin Game** (di navbar kanan atas) lalu klik **Siapkan Otomatis** atau unduh **UMU-Launcher** & **GE-Proton** versi terbaru dari tab tersebut.
- Alternatif paket distro (Arch/CachyOS): `sudo pacman -S umu-launcher winetricks`.
- Jika unduhan dari GitHub Releases gagal karena rate-limit jaringan (error `403` / `429`) atau koneksi terputus, tunggu beberapa menit lalu coba ulang dari **Mesin Game**, atau pasang GE-Proton secara manual ke `/usr/share/steam/compatibilitytools.d/` / `~/.local/share/Steam/compatibilitytools.d/` lalu buka ulang ExeForge agar terdeteksi otomatis.

</details>

<details>
<summary><strong>2. Cover game tidak muncul / kosong setelah install</strong></summary>

- Cover otomatis menggunakan **SteamGridDB API**. Pastikan API key sudah diisi di **Pengaturan** (lihat panduan SteamGridDB di atas), lalu klik **Atur → Perbarui Cover**.
- Untuk gambar custom dari komputer lokal, gunakan tombol **Atur → Cover Lokal** (`.png`, `.jpg`, `.webp`).

</details>

<details>
<summary><strong>3. Game klasik 32-bit / DirectX 9 langsung keluar atau crash</strong></summary>

- Di **Atur Game**, klik **Auto-Boost PC Ini** agar ExeForge otomatis mengenali binary `x86`/DX9 dan menerapkan profil aman (`Seimbang`, kunci `60 FPS`, batas maksimal `8 Thread`, tanpa NVAPI/FSR/GameMode).
- Pastikan juga `lib32-gamemode` dan library 32-bit driver GPU (seperti `lib32-nvidia-utils` atau `lib32-vulkan-radeon`) terpasang di sistem.

</details>

<details>
<summary><strong>4. Blackscreen di Wayland pada GPU NVIDIA</strong></summary>

- Jangan mengaktifkan `PROTON_ENABLE_WAYLAND=1` di *Environment Tambahan* saat menggunakan GPU NVIDIA di dalam `steamrt4` (dapat memicu error `MESA-EGL dri2`). Klik **Auto-Boost PC Ini** untuk membersihkan override Wayland berbahaya secara otomatis.

</details>

<details>
<summary><strong>5. Gagal membuka file <code>.iso</code> tanpa root</strong></summary>

- Pasang salah satu utilitas non-root berikut: `p7zip` (`7z`), `libarchive` (`bsdtar`), `xorriso`, atau `udisks2` (`udisksctl`).

</details>

---

## Lokasi Data & Uninstall

### Lokasi Data Pengguna (`$XDG_DATA_HOME/exeforge/`)
Seluruh data disimpan terpisah di `~/.local/share/exeforge/`:
- `library.db` — Database SQLite library game, runner, dan pengaturan
- `prefixes/<game-id>/` — Proton prefix terisolasi & `shadercache/` per game
- `runners/` — Versi GE-Proton dan UMU-Launcher yang dikelola ExeForge
- `covers/` & `icons/` — Cache cover art & ikon hasil ekstraksi `.exe`
- `logs/` — Log instalasi, winetricks, dan eksekusi per game

### Cara Uninstall & Menghapus Data Prefix
1. **Hapus aplikasi**:
   - **AppImage**: hapus file `ExeForge_*.AppImage`.
   - **Debian / Ubuntu**: `sudo apt remove exeforge`
   - **Arch / CachyOS**: `sudo pacman -Rns exeforge`
2. *(Opsional)* **Hapus seluruh prefix game, runner, cache, dan shortcut menu desktop**:
   ```bash
   rm -rf ~/.local/share/exeforge
   rm -f ~/.local/share/applications/exeforge-*.desktop
   ```
   *(Catatan: perintah di atas juga menghapus save game yang tersimpan di dalam `drive_c` prefix milik ExeForge; backup dulu folder save game bila masih diperlukan).*

---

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
npm test
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
npm run tauri build
```

Untuk build AppImage & `.deb` otomatis via CI, workflow berada di [.github/workflows/build-appimage.yml](.github/workflows/build-appimage.yml).

## Dokumentasi & Komunitas
- [CHANGELOG.md](CHANGELOG.md) — Riwayat perubahan setiap versi
- [CONTRIBUTING.md](CONTRIBUTING.md) — Panduan kontribusi, struktur modul, dan checklist PR
- [SECURITY.md](SECURITY.md) — Kebijakan keamanan & pelaporan kerentanan

## Lisensi

[MIT](LICENSE) © 2026 ExeForge Contributors
