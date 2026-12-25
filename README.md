# YuchiVers

**Studio Desktop Manga Cleaning, OCR, Translasi, Typesetting & QA — 100% Pure Rust + React (Tauri v2)**  
*Local-first · Tanpa Python · Tanpa venv · Windows x64*

YuchiVers adalah aplikasi desktop Windows untuk *scanlation* dan pengolahan halaman manga secara lokal. Seluruh mesin gambar, deteksi balon/teks, inpainting AI, OCR, layout tipografi, dan ekspor berjalan langsung di **Rust (`axum` + `ort` ONNX Runtime + `image` + `ab_glyph`)** dengan antarmuka **React 19 + TypeScript + Tauri v2**.

---

## Fitur Utama

### 1. Clean (100% Lokal ONNX + Rust)
- **Deteksi Otomatis:**
  - **Shima (Bubble Mode):** Deteksi balon dialog penuh menggunakan `detector-v4-s_int8.onnx` + *wall ray-cast fitting* (mengikuti kontur dalam balon, mempertahankan balon elipsis non-teks).
  - **Ogkalu Tight (Text Mode):** Deteksi ketat mengikuti area teks bebas & SFX.
- **Inpainting & Masking:** **Auto LaMa (`lama_manga.onnx`)** lokal, **Local Fill**, serta alat koreksi manual (*Spot Brush*, *Restore / Healing Brush* ke gambar asli, *Bubble Touch-up `W`*, *Kotak Manual `L`*, *Mask Eraser `E`*, *Undo/Redo*).
- **Akselerasi GPU:** **Auto GPU (DirectML / DirectX 12)** untuk NVIDIA/AMD/Intel dengan *fallback* otomatis ke CPU, atau mode **CPU saja** dari Pengaturan.

### 2. Translate & OCR
- **OCR Lokal:** **PP-OCRv4 (ONNX)** dengan indikator *confidence* + *fallback* **Windows OCR**.
- **Translasi AI:** Mendukung **Gemini**, **OpenAI**, dan **DeepSeek** lengkap dengan **Glosarium per seri** (injeksi istilah otomatis) dan filter hemat token (*hanya kosong / berubah*).
- **Manual Bridge (`.txt`):** Ekspor/impor teks ber-tag stabil `[P01-B01]` untuk *copy-paste* manual tanpa API (otomatis melewati balon kosong).

### 3. Typeset (Mesin Layout Rust — `Preview = Export`)
- Layout 100% dihitung di Rust sehingga hasil preview di kanvas identik dengan hasil ekspor.
- Ekstraksi *safe mask* balon asli tanpa ekor, *balanced line-wrapping*, *optical ink centering*, pemenggalan suku kata Indonesia (PUEBI) sebagai opsi terakhir, ukuran font standar per chapter, rotasi **±90°**, dan teks vertikal manga (**Tategaki**).

### 4. QA & Ekspor
- **QA Lightbox HD:** Preview resolusi tinggi per halaman (`Final / Clean / Raw`), inspektor 1:1, dan deteksi *overflow* lintas halaman.
- **Proyek & Penyimpanan:** Format proyek **`.yui`** (per halaman) & **`.yuipack`** (arsip 1 file satu chapter), autosave + *crash recovery*, serta auto-deteksi cover volume di **Rak Studio**.
- **Ekspor Resolusi Asli:** **PNG, JPG, CBZ, PDF, ZIP, Layered PSD, Krita (`.ora`)**, plus **Preset Batch 1-klik**.

---

## Prasyarat

- **Windows 10/11 (x64)** + Microsoft WebView2 Runtime
- **Git** + **Git LFS** *(wajib agar model `lama_manga.onnx` ~106 MB terunduh utuh)*
- **Node.js 20+**
- **Rust (`rustup` + `cargo`)** & **Visual Studio C++ Build Tools (MSVC)**

> Tidak membutuhkan Python, `pip`, Conda, ataupun PyTorch.

---

## Quick Start

### 1. Clone & Unduh Model ONNX (Git LFS)
```powershell
git clone https://github.com/kaguya-iroha168-24/YuchiVers.git
cd YuchiVers
git lfs pull
```

### 2. Install Dependensi
```powershell
npm install
```
*(Crate Rust di `src-tauri/Cargo.toml` otomatis diunduh oleh Cargo saat pertama kali dijalankan/di-build.)*

### 3. Jalankan Aplikasi (Development)
```powershell
.\Start-YuchiVers-Dev.cmd
```
Perintah ini otomatis memilih port Vite yang kosong, menjalankan frontend *hot-reload*, dan membuka jendela desktop Tauri.

---

## Build Installer `.exe` & Portable

### Build Installer Windows (`x64`)
```powershell
npm run tauri build
```
Output installer otomatis tersimpan di:
- **NSIS (`.exe`):** `src-tauri\target\release\bundle\nsis\YuchiVers_<versi>_x64-setup.exe`
- **MSI (`.msi`):** `src-tauri\target\release\bundle\msi\YuchiVers_<versi>_x64_en-US.msi`

### Build Portable Tanpa Installer
```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\scripts\build_release.ps1
```
Output tersimpan di `releases\YuchiVers-portable\YuchiVers.exe` (lengkap dengan model ONNX & shortcut `YuchiVers.lnk`).

### Build Otomatis via GitHub Actions
Workflow [`.github/workflows/release.yml`](.github/workflows/release.yml) dapat membuat **Draft Release** berisi installer `.exe` & `.msi` secara otomatis melalui salah satu cara berikut:
1. **Push tag versi (`v*`):**
   ```powershell
   git tag v1.x.y
   git push origin v1.x.y
   ```
2. **Manual dari GitHub:** Buka tab **Actions** → **Build & Release Windows Installer (x64)** → **Run workflow**.

---

## Verifikasi & Pemeliharaan

```powershell
# TypeScript check + build frontend
npm run build

# Unit & integration test backend Rust (termasuk ONNX & typeset)
cargo test --manifest-path src-tauri\Cargo.toml --lib

# Opsional: bersihkan cache kompilasi Rust (~1.6–3 GB) setelah selesai build
cargo clean --manifest-path src-tauri\Cargo.toml
```

---

## Struktur Proyek

```text
├─ src/                  # Frontend React 19 + TypeScript + Vite 7 + Konva
├─ src-tauri/            # Backend & Engine 100% Rust (Tauri v2 + Axum + ort ONNX)
│  └─ src/
│     ├─ ai/             # Deteksi (Ogkalu/Shima), Inpainting (LaMa), OCR (PP-OCRv4)
│     ├─ server/         # Embedded HTTP/WS API (clean, detect, OCR, translate, export)
│     ├─ io/             # Pembaca/penulis .yui, .yuipack, CBZ, PDF, PSD, ORA
│     ├─ typeset.rs      # Engine layout & rendering tipografi (horizontal & Tategaki)
│     └─ translation.rs  # Klien API Gemini / OpenAI / DeepSeek + Glosarium
├─ resources/models/     # Bobot model ONNX lokal (lama, ogkalu, ppocr_v4_en)
├─ scripts/              # Script PowerShell dev & portable release
└─ .github/workflows/    # CI/CD build installer Windows x64
```

---

## Privasi & Atribusi

- **Privasi API Key:** Kunci API (Gemini / OpenAI / DeepSeek) disimpan lokal di `%LOCALAPPDATA%\YuchiVersLabs\YuchiClean` dan tidak pernah dikirim ke repositori Git.
- **Author:** Bagas
- **Atribusi Pihak Ketiga:** Lihat [THIRD_PARTY_SOURCE.md](THIRD_PARTY_SOURCE.md).
