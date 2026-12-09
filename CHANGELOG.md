# Changelog

Semua perubahan penting pada **ExeForge** didokumentasikan di file ini dengan format [Keep a Changelog](https://keepachangelog.com/id/1.1.0/).

## [0.1.1] - 2026-12-09

### Ditambahkan
- **Klasifikasi Kompatibilitas Universal (`pe_scanner`)**: Mendeteksi bitness (`x86` / `x64`) dan API grafis (`DirectX 8–12`, `Vulkan`, `OpenGL`) dari PE header & Import Address Table untuk mengelompokkan game sebagai **Klasik (`legacy`)** atau **Modern (`modern`)**.
- **Default Pintar Saat Instalasi (`finalize_install`)**:
  - Game **Klasik 32-bit / DX8–DX9** otomatis mendapat profil `Seimbang`, kunci `60 FPS`, batas maksimal `8 Thread`, serta NVAPI/FSR/GameMode nonaktif agar stabil di `steamrt4`.
  - Game **Modern 64-bit** mendapat profil `Seimbang`, batas `16 Thread` untuk CPU >= 24 thread, NVAPI aktif di NVIDIA, dan `GameMode` aktif jika tersedia.
- **UI & Diagnostik Kontekstual**: Menambahkan badge tipe game di *Atur Game*, banner informasi otomatis di modal instalasi untuk game klasik, toast Auto-Boost yang akurat, dan peringatan diagnostik pre-launch sesuai kelas game.

### Diperbaiki
- **Auto-Boost Universal**: Tombol *Auto-Boost PC Ini* tidak lagi memaksa `Boost Ultra` pada game klasik 32-bit/DX9 yang berisiko *abort* akibat *Low-Latency*/FPS tak terbatas.
- **Alokasi VRAM Penuh**: `low_vram_mode` tetap nonaktif secara default dan pada Auto-Boost kecuali diaktifkan manual oleh pengguna.

## [0.1.0] - 2026-12-09

### Ditambahkan
- **Rilis Publik Pertama**: Installer & launcher game Windows (`.exe`, `.msi`, `.iso`, dan game portable) untuk Linux berbasis **Tauri v2**, **Rust**, **React**, **UMU-Launcher**, dan **GE-Proton**.
- **Auto-Install & ISO Support**: Mount/ekstrak ISO tanpa root (`udisksctl`, `7z`, `bsdtar`, `xorriso`), parsing `autorun.inf` (termasuk UTF-16LE), prefix Wine/Proton terisolasi, dan Snapshot Diff executable utama.
- **Smart Portable Game Detection**: Deteksi otomatis game pre-installed untuk engine Unity, Unreal Engine, Godot, GameMaker, RPG Maker, Ren'Py, Steam, dan GOG.
- **Pre-Launch DLL Mod & PE IAT Scanner**: Deteksi proxy/mod DLL lokal (`WINEDLLOVERRIDES`) dengan toggle per-game serta pengecekan dan instalasi otomatis runtime hilang (`vcrun*`, `d3dcompiler_*`, `d3dx9`, `dotnet48`, `physx`, `mf`, `xact`) via `umu-run winetricks` / `winetricks`.
- **Performance Boost Engine**: Dukungan `NTSync`, `Esync`/`Fsync`, `WINE_CPU_TOPOLOGY`, shader cache persisten per-prefix, `GameMode`, `MangoHud`, `FSR`, `NVAPI`/Reflex, dan FPS cap.
- **Runner Manager & Metadata**: Unduhan GE-Proton & UMU-Launcher dari GitHub Releases, auto-deteksi Proton Steam lokal, cover art via **SteamGridDB API**, ekstraksi ikon PE `.exe`, dan generator shortcut `.desktop` dengan mode headless `--launch <game-id>`.
