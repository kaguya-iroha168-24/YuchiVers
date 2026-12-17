# YuchiVers

**Local-first Desktop Studio for Manga Cleaning, Digital Image Processing, and Scanlation**  
Created by **Bagas**

YuchiVers adalah aplikasi desktop Windows **100% Pure Rust + React** berbasis **Tauri 2 + React 19 + TypeScript + Embedded Axum (Rust) + ONNX Runtime (`ort`)** untuk membersihkan teks, melakukan OCR, menerjemahkan, dan menata ulang tipografi halaman manga secara lokal (*local-first*) — **tanpa Python sama sekali**.

---

## Quick Start (Setelah `git clone`)

### Prasyarat
- **Windows 10/11** (dengan WebView2 Runtime)
- **Git for Windows** (dengan **Git LFS** aktif)
- **Node.js 20+**
- **Rust (`rustup` + `cargo`)** & **Microsoft C++ Build Tools** (MSVC)
*(Tidak butuh Python, pip, atau PyTorch!)*

### 1. Clone Repositori
```powershell
git clone https://github.com/kaguya-iroha168-24/YuchiVers.git
cd YuchiVers
```
> Model ONNX lokal di `resources/models/` (`LaMa`, `Ogkalu`, `PP-OCRv4`) **otomatis ikut ter-download** lewat Git LFS (~140 MB). **`requirements.txt` tidak mengunduh PyTorch.**

### 2. Install Dependensi
```powershell
# Frontend (dependensi Rust otomatis di-download Cargo dari src-tauri/Cargo.toml)
npm install
```

### 3. Jalankan Aplikasi
Pilih salah satu cara berikut:

- **Mode Development (langsung buka + hot-reload):**
  ```powershell
  .\Start-YuchiVers-Dev.cmd
  ```
- **Compile & Jalankan `.exe` Release (tanpa terminal):**
  ```powershell
  npm run tauri build -- --no-bundle
  ```
  Setelah selesai, langsung klik dua kali **`src-tauri\target\release\YuchiVers.exe`**.
- **Build Paket Rilis Ter-stage (`releases\YuchiVers.exe` + `YuchiVers.lnk`):**
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build_release.ps1
  ```

> **Privasi API Key:** API key (Gemini / OpenAI / DeepSeek) tidak pernah disimpan di repositori Git. Pengaturan disimpan lokal di `%LOCALAPPDATA%\YuchiVersLabs\YuchiClean` pada masing-masing PC.
>
> **Estimasi Ruang Disk & Pembersihan Cache Rust:**
> - `git clone` (termasuk model ONNX): **~260 MB** · setelah `npm install` + `.venv-standalone`: **~700 MB**.
> - Kompilasi Rust menyimpan cache besar di `src-tauri/target/` (`release` **~1,6 GB**, `debug` **~3,1 GB**). Jika sudah selesai build rilis (`releases/`), cache compile dapat dihapus kapan saja untuk menghemat ruang disk:
>   ```powershell
>   cargo clean --manifest-path src-tauri\Cargo.toml
>   ```

---

## Fitur Utama

- **Pengolahan Citra Digital (100% Lokal / Offline):**
  - Deteksi balon & teks otomatis: **Ogkalu ONNX (`detector-v4-s_int8`)**, **OpenCV fallback**, dan dukungan opsional **Shima V1 (YOLO)**.
  - Inpainting & masking presisi: **LaMa ONNX** lokal, **OpenCV (Telea / Navier-Stokes)**, *White Fill*, serta alat koreksi interaktif (**Spot Brush**, **Bubble Touch-up `W`**, **Kotak Manual `L`**, **Mask Eraser `E`**, **Raw / Mask / Clean / Final**, **Undo/Redo**).
- **OCR, Terjemahan & Manual Bridge:**
  - OCR lokal: **PP-OCRv4 English (ONNX)**, **Windows OCR**, dan dukungan opsional **Manga OCR**.
  - Terjemahan API (**Gemini**, **OpenAI**, **DeepSeek**) + **Manual Bridge (`.txt`)** berbasis ID stabil `[P01-B01]` untuk *copy-paste* tanpa API.
- **Tipografi, Chapter & Ekspor Resolusi Asli:**
  - *Live Typesetting* (Auto-Fit, 5 preset, font `.ttf`/`.otf`), dukungan berkas tunggal / folder / **`.cbz` / `.pdf` / `.yui`**, serta ekspor **`.png` / `.jpg` / `.cbz` / `.pdf` / `.zip` / Krita `.ora` / Layered `.psd`**.

---

## Struktur Folder

```text
├─ src/               # Frontend React 19 + TypeScript + Vite 7 (Graphite Night + Calm Blue UI)
├─ src-tauri/         # Backend & Engine 100% Rust (Tauri 2 + Axum + ort ONNX + image + ab_glyph)
│  └─ src/            # ai/ (ogkalu, ppocr, lama), server/ (axum HTTP/WS), io/, fonts, translation, typeset
├─ resources/         # Aset & bobot model lokal
│  ├─ models/         # Model ONNX lokal (lama, ogkalu, ppocr_v4_en)
│  ├─ configs/        # Konfigurasi lokal (detection.json, ocr.json)
│  └─ assets/         # Aset pendukung
├─ rust/              # Dokumentasi migrasi (DECISIONS.md, GLOSSARY.md, MAP.md)
├─ tests/             # Unit test frontend (Node)
├─ docs/              # PRD, spesifikasi desain UI, dan dokumen PCD
└─ .github/workflows/ # GitHub Actions Auto-Release installer Windows x64 (.exe & .msi)
```

---

## Verifikasi & Pengujian

```powershell
# 1. TypeScript check & production build
npm run build

# 2. Frontend unit tests (129 tests)
node --experimental-vm-modules --test tests/*.test.mjs

# 3. Backend & AI Rust unit + integration tests (23 tests termasuk 4 model ONNX)
cargo test --manifest-path src-tauri\Cargo.toml --lib
```

---

## Build Installer `.exe` (Windows x64 / amd64) & GitHub Actions

### 1. Cara Build Installer `.exe` Secara Lokal di PC Sendiri
Dengan Tauri v2, installer Windows `x64` (`amd64`) sudah bawaan (tidak perlu script tambahan):
```powershell
npm install
npm run tauri build
```
Setelah selesai, file installer otomatis muncul di:
- **NSIS Installer (`.exe`):** `src-tauri\target\release\bundle\nsis\YuchiVers_0.1.0_x64-setup.exe`
- **MSI Installer (`.msi`):** `src-tauri\target\release\bundle\msi\YuchiVers_0.1.0_x64_en-US.msi`

### 2. Cara Kerja GitHub Actions Auto-Release (`.github/workflows/release.yml`)
**GitHub Actions BUKAN jalan saat orang `git clone` atau download ZIP.**
GitHub Actions adalah "komputer otomatis milik GitHub di cloud" yang hanya menyala saat **kamu** memicunya dengan salah satu dari 2 cara ini:
1. **Otomatis saat push tag versi (`v*`):**
   ```powershell
   git tag v0.1.0
   git push origin v0.1.0
   ```
   Begitu tag `v0.1.0` masuk ke GitHub, server Windows milik GitHub otomatis menjalankan `npm ci` + `npm run tauri build`, lalu membuat **Draft Release** berisi file `YuchiVers_0.1.0_x64-setup.exe` siap kamu klik **Publish**.
2. **Manual lewat tombol di web GitHub:**
   Buka tab **Actions** → pilih **Build & Release Windows Installer (x64)** → klik **Run workflow**.

### 3. Push Eksperimen ke Branch Baru (Bukan `main`)
> Catatan: Nama branch Git tidak boleh mengandung spasi, jadi gunakan tanda hubung `-` (misal `YuchiVers-Rust-test`).
```powershell
git checkout -b YuchiVers-Rust-test
git add .
git commit -m "feat(rust): port io, fonts, translation, onnx ai, and typeset to rust"
git push -u origin YuchiVers-Rust-test
```

---

## Penulis & Lisensi

- **Author:** Bagas
- **Proyek:** YuchiVers (Tauri Desktop Studio)
- Atribusi pustaka & model pihak ketiga tersedia di [THIRD_PARTY_SOURCE.md](THIRD_PARTY_SOURCE.md).
