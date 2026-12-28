# Ownership & Third-Party Source Attribution

## Proprietary Models (YuchiVers Labs)

- **MajimeV2 (`resources/models/majime/MajimeV2.onnx`)** — Custom 3-class (`bubble`, `text_bubble`, `text_free`) comic detector trained on YOLO26l (`1024×1024`) by **Bagas Septio Ramadhani / YuchiVers Labs**. All rights reserved. Provided in this repository for educational review and use within YuchiVers Desktop.
- **ShimejiV1 (`resources/models/shimeji/ShimejiV1.onnx`)** — Custom single-class (`speech_bubble`) comic detector trained on YOLO26m (`1024×1024`) by **Bagas Septio Ramadhani / YuchiVers Labs**. All rights reserved.

See `resources/models/README.md` and the per-folder `LICENSE_NOTICE.txt` files for full details.

---

## Third-Party Open-Source AI Models

1. **Ogkalu Comic Text & Bubble Detector (`resources/models/ogkalu/detector-v4-s_int8.onnx`)**
   - Source: `ogkalu/comic-text-and-bubble-detector` (RT-DETR-v4-s INT8, revision `16e8a622f91fabc6b5b65c96d32d1183f8843546`)
   - License: **Apache License 2.0** (see `resources/models/ogkalu/LICENSE.txt`)
   - SHA-256: `5fe9e4f576e49d4e7e8b0e029d6d3cdc252abd4694113e1cae120e62c931ea79`

2. **LaMa Manga Inpainting (`resources/models/lama/lama_manga.onnx`)**
   - Architecture: Large Mask Inpainting with Fast Fourier Convolutions (Suvorov et al.) adapted for manga inpainting in ONNX format
   - License: **Apache License 2.0** (see `resources/models/lama/LICENSE_NOTICE.txt`)

3. **PP-OCRv4 (`resources/models/ppocr_v4_en/`)**
   - Files: `ch_PP-OCRv4_det_infer.onnx` (DBNet++ multilingual text detector) and `en_PP-OCRv4_rec_infer.onnx` (SVTR English recognizer)
   - Source: PaddleOCR (Baidu)
   - License: **Apache License 2.0**

---

## Core Open-Source Libraries & Frameworks

- **Desktop & Backend (Rust):** Tauri v2 (MIT/Apache-2.0), Axum & Tokio (MIT), `ort` ONNX Runtime bindings (MIT/Apache-2.0), `image` & `ab_glyph` (MIT/Apache-2.0), `reqwest`, `serde`, `sha2`, `zip`.
- **Frontend (TypeScript/React):** React 19 (MIT), Vite 7 (MIT), Tailwind CSS v4 (MIT), Konva / React-Konva (MIT), Radix UI (MIT), Lucide Icons (ISC), Sonner (MIT).
