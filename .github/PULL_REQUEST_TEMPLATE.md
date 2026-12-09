## Ringkasan Perubahan
Jelaskan secara singkat apa yang diubah atau ditambahkan pada PR ini.

## Jenis Perubahan
- [ ] Perbaikan bug
- [ ] Fitur baru
- [ ] Pembaruan dokumentasi / packaging
- [ ] Refactor / peningkatan performa / test

## Daftar Verifikasi
- [ ] `npm test` lulus
- [ ] `npm run build` lulus tanpa mock bocor ke bundle produksi
- [ ] `cargo test --manifest-path src-tauri/Cargo.toml` lulus
- [ ] `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` bersih tanpa warning
