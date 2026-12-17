# Architecture Decision Records — YuchiVers Pure Rust Migration

## ADR-001: Scope — Port `engine/` to Pure Rust, Drop Optional PyTorch/PySide6 Scripts
- **Status:** accepted (2026-12-17)
- **Context:** `rust-anything analyze --whole-app` identified 15,731 lines of Python across `engine/` and `scripts/`. Core runtime features depend only on ONNX Runtime (`ogkalu`, `ppocr_v4_en`, `lama`), image processing, ZIP/CBZ/YUI IO, font discovery/typesetting, and HTTP LLM translation. Optional dev/legacy scripts depend on PyTorch/PySide6.
- **Decision:** Port 100% of `engine/` (`backend/` + `YuchiClean/`) into `src-tauri/` in pure Rust. Drop optional PyTorch/PySide6 scripts (`Shima YOLO`, `manga-ocr`, `PySide6`) so the final desktop binary has zero Python dependency.
- **Consequences:** Single native Windows `x64` binary/installer with instant startup and lower memory usage.

## ADR-002: Embedded `axum` HTTP + WebSocket Front Door inside `src-tauri/`
- **Status:** accepted (2026-12-17)
- **Context:** The React 19 + Konva frontend (`src/`) communicates via `src/api.ts` over `http://127.0.0.1:PORT/v1/*` and WebSocket `/v1/progress`, including binary image streaming and multipart uploads.
- **Decision:** Embed an in-process `axum` HTTP + WebSocket server inside `src-tauri/src/server/` bound to `127.0.0.1:0`, keeping the exact `/v1/*` API contract and bearer token authentication.
- **Consequences:** Zero rewrite required for React/Konva UI; startup drops from 2–6s (Python spawn) to ~2ms.

## ADR-003: Pure Rust Execution Starting in Langkah 1
- **Status:** accepted (2026-12-17)
- **Context:** User chose pure Rust mode without spawning `python.exe` from Langkah 1 onward, building out the 6 steps cleanly until full feature parity (and better performance).
- **Decision:** `bootstrap` starts the embedded Rust `axum` server directly. Waves 1–5 implement every route group natively in Rust; Langkah 6 removes `engine/` and `requirements.txt`.
- **Consequences:** App opens immediately online with zero Python runtime required.

## ADR-004: Native Windows OCR & Full Export Format Parity
- **Status:** accepted (2026-12-17)
- **Context:** English OCR uses `PP-OCRv4` ONNX (`ai::ppocr`), and multilingual OCR can use Gemini Vision or offline Windows OCR (WinRT). Export Studio supports PNG, JPG, CBZ, ZIP, PDF, ORA, and PSD.
- **Decision:** Add native Windows OCR (WinRT) in Langkah 4 and port all export formats (`.png`, `.jpg`, `.cbz`, `.zip`, `.pdf`, `.ora`, `.psd`) in Langkah 5.
- **Consequences:** Complete offline & studio workflow parity with the original Python version.

## ADR-005: Equivalence Bar & Step Checkpoints
- **Status:** accepted (2026-12-17)
- **Context:** Image resizing and ONNX floating-point ops can vary by 1–2 px or `1e-5` between OpenCV and Rust `image`/`ort`.
- **Decision:** Preserve 100% JSON schema & HTTP status compatibility with `src/api.ts`, accept <= 1–2 px / `1e-5` numeric tolerance while maintaining equal or better visual quality, and verify/report after each of the 6 steps.
- **Consequences:** Every wave is tested via `cargo test` and real app verification before advancing.
