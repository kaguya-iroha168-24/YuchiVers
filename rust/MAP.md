# YuchiVers Pure Rust Migration Map

- **Goal:** 100% Pure Rust backend inside `src-tauri/` (0% Python dependency), preserving full UI & feature parity with `src/` React/Konva frontend.
- **ADRs:** [DECISIONS.md](DECISIONS.md) · **Glossary:** [GLOSSARY.md](GLOSSARY.md) · **Analyzer:** [plan.md](plan.md)

## Completed Pre-Steps (Foundation)
| Module | Status | Verified |
| --- | --- | --- |
| `src-tauri/src/{win32,backend,telemetry,commands}.rs` | done | `cargo test` |
| `src-tauri/src/io/{archive,project}.rs` | done | `cargo test` |
| `src-tauri/src/fonts.rs` | done | `cargo test` |
| `src-tauri/src/translation/{mod,providers}.rs` | done | `cargo test` |
| `src-tauri/src/ai/{mod,ogkalu,ppocr,inpaint}.rs` | done | `cargo test` (4 real ONNX models) |
| `src-tauri/src/typeset.rs` | done | `cargo test` |

## 6-Step Pure Rust Cutover Plan
| Step | Scope | Status |
| --- | --- | --- |
| **Langkah 1** | Embedded `axum` HTTP/WS server, bearer auth, `PageDocument`/`ChapterSession` state, `/v1/health`, `/v1/state`, `/v1/system/telemetry`, `/v1/progress`, `/v1/open`, `/v1/open-path`, `/v1/pages/*`, `/v1/image/{kind}`, `/v1/undo`, `/v1/redo`, `/v1/typography/fonts`; switch `bootstrap` to pure Rust (no Python). | **done** (`23/23` tests) |
| **Langkah 2** | `/v1/detect` (`ai::ogkalu` + anti-false-positive filter + bubble segmentation), `/v1/bubbles/*`, `/v1/text-regions/*`, `/v1/reading-order`, `/v1/jobs/{id}/cancel`. | **done** (`23/23` tests) |
| **Langkah 3** | `/v1/clean/confirm`, `/v1/healing/*`, `/v1/bubbles/*/preview`, `/v1/manual/preview` (`ai::inpaint` LaMa + White Fill + brush/eraser mask). | **done** (`23/23` tests) |
| **Langkah 4** | `/v1/text-regions/*/ocr`, `/v1/bubbles/*/ocr` (`ai::ppocr` + Windows OCR WinRT), `/v1/translation/*` (Gemini/OpenAI/DeepSeek + Vision + Manual Bridge). | **done** (`23/23` tests) |
| **Langkah 5** | `/v1/typography/preview`, `/v1/dialogues/*`, `/v1/composition`, `/v1/layers/*`, `/v1/save/{kind}` (`.yui`), `/v1/export/*` (`.png`, `.jpg`, `.cbz`, `.zip`, `.pdf`, `.ora`, `.psd`). | **done** (`23/23` tests) |
| **Langkah 6** | Remove Python spawn, `engine/`, `requirements.txt`; end-to-end UI verification, final Windows `x64` installer build & Python vs Rust benchmark comparison. | **done** (0% Python, 0 warnings) |
