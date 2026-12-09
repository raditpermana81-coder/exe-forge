# Kebijakan Keamanan (Security Policy)

## Versi yang Didukung

| Versi | Status Dukungan |
| --- | --- |
| `0.1.x` | Didukung (rilis aktif) |

## Model Keamanan & Disclaimer Penting

ExeForge adalah antarmuka desktop untuk membantu pengguna menjalankan file Windows (`.exe`, `.msi`, `.iso`) di Linux melalui **UMU-Launcher**, **GE-Proton**, dan **Winetricks**.

Harap diperhatikan:
- **Sumber File `.exe` / `.iso` Sepenuhnya Tanggung Jawab Pengguna**: ExeForge tidak memverifikasi keaslian atau bebas-malware tidaknya file installer/game yang dipilih pengguna. Pastikan Anda hanya menjalankan software atau game dari sumber resmi/tepercaya.
- **Isolasi Prefix**: Setiap game dibuatkan direktori `WINEPREFIX` terpisah di `~/.local/share/exeforge/prefixes/<game-id>/`, namun Proton/Wine **bukan** sandbox keamanan penuh (secara default Wine tetap dapat mengakses direktori home atau drive yang di-mount sesuai izin user Linux).
- **Tanpa Root**: Operasi mount ISO (`udisksctl`, `7z`, `bsdtar`, `xorriso`) dan manajemen prefix dijalankan dengan hak akses user biasa tanpa meminta privilege `root`.
- **Variabel & Verb Ter-sanitasi**: Input winetricks verb disanitasi terhadap injeksi flag/shell, dan scanner PE membatasi ukuran pembacaan biner sebelum mem-parse header.

## Melaporkan Kerentanan Keamanan

Jika Anda menemukan celah keamanan pada kode ExeForge (misalnya command injection pada parser argumen, path traversal saat ekstrak ISO/runner, atau kebocoran kredensial API key):

1. **Jangan** mempublikasikan exploit atau detail kerentanan di GitHub Issue publik sebelum diperbaiki.
2. Gunakan tab **Security → Advisories → Report a vulnerability** di repositori GitHub `raditpermana81-coder/exe-forge` (atau hubungi maintainer melalui kontak GitHub resmi).
3. Sertakan:
   - Deskripsi singkat kerentanan dan dampaknya
   - Langkah reproduksi (PoC)
   - Versi ExeForge dan distro Linux yang digunakan

Kami berusaha merespons laporan dalam 72 jam dan merilis perbaikan secepat mungkin.
