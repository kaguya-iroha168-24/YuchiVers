# Workspace Layout & UX — Analisis dan Blueprint Redesign

> **Status:** Dokumen analisis & spesifikasi desain final (belum ada perubahan kode)
> **Cakupan:** Top Bar Workspace, Area Kiri (Pages + Tool Rail), Kanvas (`Original` / `Cleaned`), Panel **Clean & Inpaint**, dan Kontrol Tampilan (`Split`, `Curtain`, `Focus`, `Raw`, `Mask`, `Clean`, `Final`, `Debug`, `Zoom −/%/+`, `Fit`).
> **Prinsip Utama:** **Tidak ada satu pun fitur/kontrol yang dihapus.** Semua kontrol yang ada hari ini tetap tersedia dan mudah dijangkau lewat mouse maupun keyboard, hanya dipindah ke posisi strategis agar tidak menutupi gambar komik.

---

## 1. Audit Masalah dari 4 Screenshot

| # | Area | Masalah yang Terlihat | Dampak ke UX |
| :--- | :--- | :--- | :--- |
| **W1** | **Top Bar** | 4 kelompok bersaing dalam satu baris: navigasi bab (`01 / 12`), tab tahap (`Clean / Translate / Typeset / QA`), kontrol deteksi (`1P / All` + `0 bubbles detected`), dan aksi file (`Undo/Redo`, `Save`, `Ctrl+K`, `Export`, `Pengaturan`). | Mata sulit memindai prioritas; terlalu padat di layar `1366px`. |
| **W2** | **Top Bar** | Chip `0 bubbles detected` memakai warna kuning/amber seperti peringatan error, padahal 0 balon adalah kondisi normal sebelum `Detect` dijalankan. Tombol toggle panel **Pages** juga muncul ganda (di Top Bar sebelah Home **dan** di header panel `PAGES`). | Sinyal visual keliru (false alarm) & ikon duplikat memakan ruang. |
| **W3** | **Top Bar** | Ikon **Undo / Redo** terlalu pudar/gelap tanpa pemisah jelas di sebelah `Save`, dan tab tahap (`Clean` dst.) masih memakai garis aksen **biru** tipis. | Status aktif/nonaktif sulit dibaca; tidak konsisten dengan aksen merah Sumi & Vermilion. |
| **W4** | **Area Kiri (~7%)** | Panel **Pages** (±196–208px) ditambah **Tool Rail mengambang** di sisi kiri kanvas memakan ~7% ruang kerja efektif dan **menutupi tepi kiri gambar manga** (terlihat jelas di cover *Cune* saat zoom rendah maupun tinggi). | Area gambar yang hendak dibersihkan/di-lasso terhalang oleh toolbar alat itu sendiri. |
| **W5** | **Tool Rail** | 8 ikon alat ditumpuk vertikal tanpa pemisah kategori dan tanpa petunjuk pintasan yang cepat dipindai. | Memperlambat pemilihan alat saat berpindah cepat antara Select, Brush, Eraser, Restore, dan Lasso. |
| **W6** | **Header Kanvas** | Baris `Original` / `1392 × 2000` / `Cleaned · Inpainted` memakan ~36–40px tinggi vertikal hanya untuk label statis. | Tinggi kanvas terbuang sia-sia. |
| **W7** | **Bar Tampilan Bawah (Saat Zoom)** | Seluruh kontrol (`Split · Curtain · Focus`, `Raw · Mask · Clean · Final`, `Debug`, `− 123% + Fit`) digabung ke satu pil mengambang panjang di tengah bawah. **Saat zoom (mis. 123%–300%), pil ini langsung menutupi artwork dan balon bawah.** | Mengganggu proses cleaning & typesetting presisi di bagian bawah halaman. |
| **W8** | **Clean & Inpaint** | Tombol utama **`Auto-Clean Page [D]`** berwarna **biru** (tidak senada dengan identitas merah YuchiVers); `Engine`, tombol aksi, dan `Spot brush` belum dipisahkan secara visual sebagai urutan langkah kerja. | Hierarki visual tidak selaras dengan Beranda & Pengaturan baru. |
| **W9** | **Clean & Inpaint (Slider)** | Pada slider **`Size`** (`20 px`) dan **`Hardness`** (`85 %`), garis handle/thumb berada satu baris dengan teks sehingga **menabrak tulisan `Size`** saat nilai kecil dan mendekati angka `%` saat nilai tinggi. | Mengurangi keterbacaan nilai dan terasa sempit saat di-drag. |

---

## 2. Keputusan Desain & Tata Letak Strategis

```
┌ Top Bar (50px) ──────────────────────────────────────────────────────────────────────────┐
│ [⌂] [Pages] [Logo + Vol 1 Ch 8 - Danchi] [‹ 01/12 ›] │ [Clean|Translate|Typeset|QA] │ [↶ ↷] [Save ▾] [Ctrl+K] [Export] [⚙] │
├─────┬──────────┬─────────────────────────────────────────────────────────┬───────────────┤
│Rail │ Pages    │ Original        1392 × 2000 │ Cleaned · Inpainted       │ Clean &       │
│44px │ 168px    ├─────────────────────────────┼───────────────────────────┤ Inpaint       │
│     │ (ciut ke │                             │                           │ (304px)       │
│ [V] │ 0px via  │        Original             │     Cleaned · Inpainted   │               │
│ ─── │ tombol   │   (100% BEBAS HALANGAN      │   (100% BEBAS HALANGAN    │ 1. Deteksi &  │
│ [W] │ Pages)   │    SAAT ZOOM BERAPA PUN)    │    SAAT ZOOM BERAPA PUN)  │    Bersihkan  │
│ [R] │          │                             │                           │               │
│ [B] │          │                             │                           │ 2. Spot Brush │
│ [E] │          ├─────────────────────────────┴───────────────────────────┤               │
│ ─── │          │ Bottom Canvas Bar (38px · menempel di bawah kanvas)     │ 3. Lanjutan ▸ │
│ [L] │          │ [Split|Curtain|Focus] │ [Raw|Mask|Clean|Final] │ [Debug]│  [− 123% + Fit]│
├─────┴──────────┴─────────────────────────────────────────────────────────┴───────────────┤
│ Status Bar (28px):  0 bubbles detected · Ready                                  0 errors │
└──────────────────────────────────────────────────────────────────────────────────────────┘
```

### 2.1 Solusi Area Kiri (Menghilangkan Beban 7% & Overlap Kanvas)
Ada dua masalah di sisi kiri: **ruang terbuang** dan **alat menutupi gambar**. Solusi terbaik:

1. **Tool Rail dipindah keluar kanvas menjadi Docked Slim Rail `44px`** di tepi paling kiri (hanya ~2,3% dari layar 1920px / ~3,2% dari 1366px — turun drastis dari ~7%, dan **0% menutupi artwork**!).
   - Dikelompokkan menjadi 3 grup fungsional dengan garis pemisah tipis:
     - **Navigasi & Pilih**: `Select (V)`, `Region / Frame`
     - **Perbaikan Piksel**: `Brush (B)`, `Eraser (E)`, `Restore (W)`
     - **Area & Masking**: `Lasso (L)`, `Auto / Magic`
   - Tooltip menampilkan nama + pintasan (`Spot Brush · B`), indikator aktif memakai aksen merah 10% + bar kiri `3px` (konsisten dengan Beranda & Pengaturan).
2. **Panel Pages diperamping ke `168px`** (cukup untuk thumbnail tajam + nomor halaman + status mikro) dengan **satu** tombol toggle saja di Top Bar (hapus tombol duplikat di dalam header Pages).
   - Saat pengguna menekan tombol Pages (atau saat layar `< 1280px`), panel Pages langsung menutup ke `0px` → total area kiri tinggal **`44px` saja** (hemat >170px lebar kanvas!).

> **Alternatif opsional (jika ingin area kiri 0px saat Pages tertutup):** Saat tahap `Clean`, 7 ikon alat juga dapat ditempatkan sebagai strip horizontal mini di kiri **View Bar Kanvas**, sehingga sisi kiri benar-benar `0px`. Namun **Docked Slim Rail `44px`** direkomendasikan sebagai default karena lebih cepat dijangkau secara vertikal (pola standar Photoshop, Clip Studio Paint, dan Figma) tanpa memadatkan View Bar atas.

### 2.2 Solusi UX Saat Zoom — Bar Tampilan Menempel di Bawah Kanvas (Docked Bottom Bar)
Sesuai preferensi pengguna, seluruh kontrol tampilan tetap berada **di bawah kanvas** agar sesuai *muscle memory*, tetapi diubah dari pil mengambang (`position: absolute`) menjadi **Docked Bottom Canvas Bar (`38px`)** di luar area gambar:

- **0% menutupi gambar pada zoom berapa pun (30%–400%+)**: area kanvas berhenti tepat di atas bar bawah ini.
- **Semua kontrol tetap lengkap dalam 1 baris rapi di bawah**:
  - Kiri/Tengah: **`Split | Curtain | Focus`** · pemisah · **`Raw | Mask | Clean | Final`** · pemisah · **`Debug`**
  - Kanan: **`−  123%  +  Fit`**
- Pintasan tetap aktif: `\` ganti layout, `Ctrl +` / `Ctrl −` zoom, `Ctrl 0` Fit, `Space` intip Raw.

### 2.3 Pembenahan Top Bar (`50px`)
- **3 Zona Seimbang**:
  1. **Kiri (Konteks)**: `Home`, `Toggle Pages` *(tunggal, hapus duplikat)*, judul bab, navigator halaman `‹ 01 / 12 ›`.
  2. **Tengah (Tahap Kerja)**: `Clean | Translate | Typeset | QA` dengan lebar seragam (min `88px`/tab), indikator aktif **bar bawah/latar aksen merah (`--yh-accent`)** menggantikan garis biru lama.
  3. **Kanan (Aksi Global)**: `Undo / Redo` (kontras jelas saat aktif, pemisah vertikal sebelum `Save`), `Save ▾`, `Ctrl+K`, `Export`, dan ikon gerigi **`Pengaturan`** (`Settings`).
- **Pembersihan Noise**:
  - Chip `0 bubbles detected` dipindah ke **Status Bar bawah kiri** dengan warna netral (kuning hanya dipakai bila ada peringatan nyata, mis. overflow atau GPU offline).
  - Toggle **`1P / All`** dipindah masuk ke panel **Clean & Inpaint** (bagian *Cakupan*) dan **Translate**, karena hanya relevan saat menjalankan proses batch, bukan aksi global Top Bar.

### 2.4 Tata Letak Baru Panel *Clean & Inpaint* (`304px`)
Diurutkan mengikuti alur kerja nyata tukang redraw/cleaner dari atas ke bawah:

```
Clean & Inpaint
├─ [Card 1] Deteksi & Bersihkan
│   • Cakupan   [ 1 Halaman | Semua ]       ← pindahan dari 1P/All di Top Bar
│   • Engine    [ Auto LaMa | Local | AI Art ]
│   • Tombol utama: [ ✦ Auto-Clean Page   D ]  ← MERAH SOLID (--yh-accent-solid), bukan biru
│   • Tombol sekunder: [ Kotak Lasso Manual  L ]
│     (Saat ada kotak Lasso aktif, tombol [ Hapus Isi Lasso  H ] muncul tepat di bawahnya)
│
├─ [Card 2] Spot Brush
│   • Mode      [ Brush | Eraser | Restore ]
│   • Size                          20 px   ← label & angka monospace di baris atas
│     ●───────────────────────────────      ← track slider penuh di baris bawah (bebas overlap!)
│   • Hardness                      85 %
│     ───────────────────────────●────
│
└─ [Card 3] Lanjutan (1 card ringkas, tiap sub-bagian bisa dibuka)
    • Mask & behavior   ▸
    • Page layers       ▸
    • Page dimensions   ▸
```

Perbaikan kunci pada panel ini:
1. **Identitas konsisten**: Tombol `Auto-Clean Page` memakai merah solid (`--yh-accent-solid` `#E11D48`), menghapus warna biru primer yang bentrok dengan Beranda & Pengaturan.
2. **Perbaikan slider `Size` & `Hardness`**: Pisahkan baris header (`Label` kiri + `Nilai monospace` kanan) dari track slider di bawahnya agar handle tidak pernah menabrak teks `Size` atau angka `%`.
3. **Hierarki jelas**: Aksi harian (`Deteksi & Bersihkan` + `Spot Brush`) langsung terlihat penuh tanpa scroll, sedangkan pengaturan jarang dipakai (`Mask & behavior`, `Page layers`, `Page dimensions`) dirapikan menjadi satu grup `Lanjutan`.

---

## 3. Token Warna & Gaya (Konsisten dengan Beranda & Pengaturan)

Memakai token Sumi & Vermilion yang sudah ada di `src/design/home.css` dan `src/design/settings.css` (tanpa menambah warna mentah baru):

| Elemen | Token | Nilai |
| :--- | :--- | :--- |
| Latar kanvas | `--yh-bg` | `#0C0C0E` |
| Top bar, Rail, Pages, Panel kanan, Status bar | `--yh-card` | `#141418` |
| View bar kanvas, input, segmented track | `--yh-raised` | `#1C1C22` |
| Border standar / hover | `--yh-border` / `--yh-border-hover` | `#2A2A32` / `#3D3D47` |
| Teks utama / sekunder / redup | `--yh-text` / `--yh-text-secondary` / `--yh-text-muted` | `#F2F2F4` / `#A3A3AE` / `#8A8A96` |
| Indikator aktif (rail, tab, segmented) | `--yh-accent-soft` + `--yh-accent` | `rgba(251,90,117,0.10)` + `#FB5A75` |
| Tombol primer (`Auto-Clean Page`) | `--yh-accent-solid` | `#E11D48` (teks putih) |
| Fokus keyboard (`:focus-visible`) | `--yh-focus` | `#7DB2FF` (biru khusus fokus) |

- Radius: `8px` kontrol, `12px` card/panel.
- Teks minimal `12px`; angka dimensi, zoom, dan ukuran brush memakai `monospace`.
- Transisi `150ms ease`, menghormati `@media (prefers-reduced-motion: reduce)`.

---

## 4. Perilaku Responsif

| Lebar Layar | Rail Kiri | Panel Pages | Kanvas + View Bar | Panel Kanan |
| :--- | :---: | :---: | :--- | :---: |
| **≥ 1600px** (1920px) | `44px` | `168px` (terbuka) | View Bar penuh (`Split/Curtain/Focus`, `Raw/Mask/Clean/Final`, `Debug`, dimensi) | `304px` |
| **1280–1599px** (1366px) | `44px` | `168px` (bisa ciut ke `0px`) | View Bar penuh; label kolom ringkas | `288px` |
| **1024–1279px** (1024px) | `44px` | Default ciut `0px` (buka via tombol Pages) | View Bar penuh, dimensi pindah ke Status Bar | `272px` |
| **< 1024px** | `44px` | Overlay / drawer | View Bar ringkas | Drawer dari kanan |

---

## 5. Checklist Kontrol (100% Dipertahankan, 0 Dihapus)

- [x] `Split`, `Curtain`, `Focus` → **Canvas View Bar (atas kanvas)**
- [x] `Raw`, `Mask`, `Clean`, `Final` → **Canvas View Bar (atas kanvas)**
- [x] `Debug` → **Canvas View Bar (atas kanvas)**
- [x] `−`, persentase zoom (`123%`), `+`, `Fit` → **Status Bar kanan bawah (28px)**
- [x] `1P / All` → **Panel Clean & Inpaint (baris Cakupan)**
- [x] `Engine`: `Auto LaMa` / `Local` / `AI Art` → **Card 1 Clean & Inpaint**
- [x] `Auto-Clean Page (D)` & `Kotak Lasso Manual (L)` (+ `Hapus Isi Lasso (H)`) → **Card 1 Clean & Inpaint**
- [x] `Spot brush`: `Brush`, `Eraser`, `Restore`, `Size`, `Hardness` → **Card 2 Clean & Inpaint**
- [x] `Mask & behavior`, `Page layers`, `Page dimensions` → **Card 3 Lanjutan (Clean & Inpaint)**
- [x] Semua 8 alat di Tool Rail → **Docked Slim Rail 44px kiri (3 grup + tooltip pintasan)**
- [x] `Home`, `Pages`, `01/12`, `Clean/Translate/Typeset/QA`, `Undo/Redo`, `Save`, `Ctrl+K`, `Export`, `Pengaturan` → **Top Bar**
- [x] Status balon terdeteksi (`0 bubbles detected`), model aktif, GPU, dimensi → **Status Bar kiri bawah**

---

## 6. Peta File untuk Tahap Implementasi Nanti

| Tahap | File Target di Repo | Fokus Perubahan |
| :--- | :--- | :--- |
| 1 | `src/components/StudioShell.tsx` | Rapikan Top Bar 3 zona, tab tahap aksen merah, hapus tombol Pages duplikat, pindahkan `1P/All` & chip balon; ubah `ToolRail` dari overlay mengambang menjadi docked rail `44px` bergrup + tooltip. |
| 2 | `src/components/CanvasWorkspace.tsx` | Pisahkan `ViewportModeControls` menjadi `CanvasViewBar` (menempel atas kanvas) dan `CanvasZoomControls` (dipasang di Status Bar kanan). |
| 3 | `src/components/ChapterNavigator.tsx` | Rampingkan lebar ke `168px` dan sinkronkan toggle buka/tutup tunggal dari Top Bar. |
| 4 | `src/components/CleanInspector.tsx` | Susun 3 card (`Deteksi & Bersihkan` + Cakupan `1P/All`, `Spot Brush` dengan slider 2-baris anti-overlap, `Lanjutan`), ubah `Auto-Clean Page` ke merah solid (`--yh-accent-solid`). |
| 5 | `src/App.tsx` | Susun ulang grid utama Workspace (`ToolRail 44px` → `ChapterNavigator` → `Canvas + CanvasViewBar` → `Inspector`) + `StatusBar 28px` dengan kontrol zoom di kanan. |
| 6 | `src/design/hyperflow.css` | Terapkan styling berbasis token `--yh-*`, hapus kelas pil mengambang lama yang menutupi kanvas, dan pastikan rapi di `1024px`, `1366px`, dan `1920px`. |

---

## 7. Kriteria Selesai (Acceptance Criteria)
1. **0% overlap pada gambar manga**: Tool rail maupun kontrol zoom/tampilan tidak pernah menutupi artwork pada zoom 30% hingga 400%.
2. **Area kiri hemat ruang**: Rail hanya `44px` (`~2,3%` di 1920px) saat Pages ditutup, dan maksimal `212px` saat Pages dibuka.
3. **Semua kontrol utuh**: Seluruh item pada Bagian 5 hadir, fungsional, dan dapat dinavigasi dengan keyboard.
4. **Slider rapi**: Label `Size`/`Hardness` dan nilainya tidak pernah bertabrakan dengan handle slider.
5. **Konsistensi visual**: Tidak ada lagi tombol primer biru di Workspace; seluruh warna memakai token Sumi & Vermilion (`--yh-*`).
