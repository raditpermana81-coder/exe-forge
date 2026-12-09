# Panduan Kontribusi ExeForge

Terima kasih sudah tertarik ikut mengembangkan **ExeForge**! Berikut alur singkat agar kontribusi berjalan rapi.

## Menyiapkan Lingkungan Pengembangan

1. Pasang prasyarat sistem Linux (lihat bagian *Pengembangan & Build dari Source* di [README.md](README.md)).
2. Pastikan sudah terpasang:
   - **Node.js** `>= 20` dan `npm`
   - **Rust** toolchain stable (`rustup`, `cargo`, `clippy`)
3. Clone dan pasang dependensi:
   ```bash
   git clone https://github.com/raditpermana81-coder/exe-forge.git
   cd exe-forge
   npm install
   ```

## Menjalankan Aplikasi dalam Mode Development

```bash
npm run tauri dev
```

Untuk preview UI cepat di browser tanpa Rust backend (menggunakan `src/utils/previewMock.ts` khusus dev):

```bash
npm run dev
```

## Pemeriksaan Sebelum Membuat Pull Request

Pastikan seluruh pemeriksaan berikut lulus tanpa error maupun warning:

```bash
# 1. Test & build frontend
npm test
npm run build

# 2. Test & linter Rust backend
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

## Aturan Kode & PR

- Pertahankan pemisahan modul yang jelas:
  - `src-tauri/src/installer/` — ISO/PE analyzer, snapshot diff, instalasi prefix
  - `src-tauri/src/scanner/` — Deteksi mod DLL & PE IAT runtime
  - `src-tauri/src/launcher/` — Komposisi env, boost engine, streaming log & proses game
  - `src-tauri/src/runner/` — Deteksi & unduhan GE-Proton / UMU-Launcher
  - `src-tauri/src/db/` — Skema SQLite & migrasi aman
  - `src/` — UI React/TypeScript (jaga teks antarmuka tetap konsisten dalam Bahasa Indonesia)
- Tambahkan unit test (Vitest untuk utilitas frontend, `#[test]` untuk logika Rust) untuk setiap fitur baru atau perbaikan bug.
- Jangan menonaktifkan check `clippy`, mengubah izin akses/sandbox tanpa alasan jelas, atau membundel file biner/game berhak cipta ke dalam repo.
