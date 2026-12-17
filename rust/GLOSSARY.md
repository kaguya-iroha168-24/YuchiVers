# Domain Glossary — YuchiVers Rust Engine

| Python Term (`engine/`) | Meaning | Rust Equivalent (`src-tauri/src/`) |
| --- | --- | --- |
| `Document` | Single loaded manga page with `source`, `working`, `mask`, `bubbles`, `text_regions`, `dialogues`, and undo/redo history | `server::state::PageDocument` |
| `Chapter` | Ordered multi-page manga session with active page ID and save path | `server::state::ChapterSession` |
| `State` (`/v1/state`) | Top-level JSON snapshot consumed by React `src/api.ts` | `server::state::ApiState` |
| `Bubble` | Detected or manual speech bubble candidate with rect, review/cleaning status, and masks | `server::state::BubbleDto` |
| `TextRegion` | Source text bounding box with OCR proposal and reading direction | `server::state::TextRegionDto` |
| `Dialogue` | Typeset text layer with font family, size, weight, color, alignment, and style | `server::state::DialogueDto` |
| `Job` | Background async task reported over `/v1/progress` WebSocket | `server::state::JobDto` |
| `ogkalu_text` | Ogkalu v4-s INT8 ONNX comic text & bubble detector | `ai::ogkalu` |
| `ppocr_v4_en` | PP-OCRv4 English det+rec ONNX OCR | `ai::ppocr` |
| `manga_inpaint` | LaMa 512x512 tiled ONNX inpainting + mask ops | `ai::inpaint` |
| `font_catalog` | Read-only local Windows/app font scanner | `fonts` |
| `typesetting_render` | Dialogue word-wrap, auto-fit, and glyph rendering | `typeset` |
| `project_io` / `archive_io` | `.yui` atomic package & `.cbz`/`.zip` archive IO | `io::project` / `io::archive` |
| `translation` | Gemini/OpenAI/DeepSeek HTTP clients + LRU cache | `translation` |
