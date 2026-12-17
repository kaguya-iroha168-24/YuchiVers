# Rust migration plan: YuchiVers-R (Python)

1 package, 63 source files (15731 lines), 43 test files, 0 UI files, grouped into 5 units.

| Ready | Caution | Blocked | Keep in source language |
| ---: | ---: | ---: | ---: |
| 1 | 2 | 2 | 0 |

## Start here

Check runtime dependencies and side effects before porting. Priority combines readiness, loops, tests and size. Test counts show direct runtime imports.

| # | Unit | Status | Next step | Lines | Priority | Readiness | Tests | Bridge | Main risks |
| ---: | --- | --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| 1 | `engine/YuchiClean/services/` | caution | review | 5804 | 26 | 0 | 0 | PyO3 | String offsets and slicing (258); Hash iteration order (56); Regex features the `regex` crate lacks (36) |
| 2 | `engine/YuchiClean/core/` | caution | review | 1600 | 23 | 0 | 0 | PyO3 | String offsets and slicing (108); numpy array parameters (42); Hash iteration order (10) |

### `engine/YuchiClean/services/`

5804 lines in 21 files, full import wave 0, priority 26, readiness 0, bridge **PyO3**.

- 5 PyPI dependencies not in the crate table: check them by hand.
- 27 imports use aliases or virtual modules and were not followed.
- Status caution: read its risks before you pick it.
- String offsets and slicing x258: `engine/YuchiClean/services/archive_io.py:134`, `engine/YuchiClean/services/archive_io.py:141`, `engine/YuchiClean/services/archive_io.py:143`
- Hash iteration order x56: `engine/YuchiClean/services/archive_io.py:17`, `engine/YuchiClean/services/archive_io.py:18`, `engine/YuchiClean/services/archive_io.py:96`
- Regex features the `regex` crate lacks x36: `engine/YuchiClean/services/archive_io.py:131`, `engine/YuchiClean/services/archive_io.py:137`, `engine/YuchiClean/services/archive_io.py:157`
- numpy array parameters x19: `engine/YuchiClean/services/detection.py:28`, `engine/YuchiClean/services/detection.py:51`, `engine/YuchiClean/services/detection.py:69`
- Dynamic typing x212: `engine/YuchiClean/services/bubble_geometry.py:10`, `engine/YuchiClean/services/bubble_geometry.py:16`, `engine/YuchiClean/services/bubble_geometry.py:23`
- Division and modulo x37: `engine/YuchiClean/services/archive_io.py:244`, `engine/YuchiClean/services/cleaning_pipeline.py:159`, `engine/YuchiClean/services/cleaning_pipeline.py:375`
- State outside the arguments (globals, environment) x34: `engine/YuchiClean/services/chapter.py:35`, `engine/YuchiClean/services/chapter.py:91`, `engine/YuchiClean/services/chapter.py:157`
- Class inheritance x8: `engine/YuchiClean/services/detection_runtime.py:8`, `engine/YuchiClean/services/ocr.py:22`, `engine/YuchiClean/services/ocr.py:26`
- Concurrency x5: `engine/YuchiClean/services/ocr.py:256`, `engine/YuchiClean/services/ogkalu_text.py:239`, `engine/YuchiClean/services/typesetting.py:75`
- Generators x4: `engine/YuchiClean/services/ocr.py:277`, `engine/YuchiClean/services/text_regions.py:121`
- Integer width and overflow x4: `engine/YuchiClean/services/typesetting_render.py:182`, `engine/YuchiClean/services/typesetting_render.py:471`, `engine/YuchiClean/services/typesetting_render.py:774`
- Exceptions x279: `engine/YuchiClean/services/archive_io.py:29`, `engine/YuchiClean/services/archive_io.py:30`, `engine/YuchiClean/services/archive_io.py:34`
- Number semantics x110: `engine/YuchiClean/services/archive_io.py:129`, `engine/YuchiClean/services/archive_io.py:187`, `engine/YuchiClean/services/archive_io.py:190`
- Clock and random numbers x37: `engine/YuchiClean/services/candidate_recovery.py:26`, `engine/YuchiClean/services/candidate_recovery.py:29`, `engine/YuchiClean/services/candidate_recovery.py:37`

### `engine/YuchiClean/core/`

1600 lines in 13 files, full import wave 0, priority 23, readiness 0, bridge **PyO3**.

- 2 PyPI dependencies not in the crate table: check them by hand.
- 1 import uses aliases or virtual modules and was not followed.
- Status caution: read its risks before you pick it.
- String offsets and slicing x108: `engine/YuchiClean/core/bubble_detector.py:37`, `engine/YuchiClean/core/bubble_detector.py:40`, `engine/YuchiClean/core/bubble_detector.py:47`
- numpy array parameters x42: `engine/YuchiClean/core/bubble_detector.py:57`, `engine/YuchiClean/core/bubble_detector.py:101`, `engine/YuchiClean/core/bubble_detector.py:147`
- Hash iteration order x10: `engine/YuchiClean/core/bubble_review.py:42`, `engine/YuchiClean/core/composition.py:14`, `engine/YuchiClean/core/composition.py:32`
- Dynamic typing x83: `engine/YuchiClean/core/bubble_detector.py:36`, `engine/YuchiClean/core/bubble_detector.py:50`, `engine/YuchiClean/core/bubble_detector.py:135`
- Division and modulo x19: `engine/YuchiClean/core/bubble_review.py:41`, `engine/YuchiClean/core/bubble_review.py:55`, `engine/YuchiClean/core/detector.py:75`
- State outside the arguments (globals, environment) x5: `engine/YuchiClean/core/manga_inpaint.py:38`, `engine/YuchiClean/core/manga_inpaint.py:79`, `engine/YuchiClean/core/manga_inpaint.py:106`
- Integer width and overflow x1: `engine/YuchiClean/core/detector.py:42`
- Concurrency x1: `engine/YuchiClean/core/manga_inpaint.py:133`
- Exceptions x73: `engine/YuchiClean/core/bubble_detector.py:62`, `engine/YuchiClean/core/bubble_detector.py:138`, `engine/YuchiClean/core/bubble_review.py:36`
- Number semantics x46: `engine/YuchiClean/core/bubble_detector.py:21`, `engine/YuchiClean/core/bubble_detector.py:25`, `engine/YuchiClean/core/bubble_detector.py:33`
- Clock and random numbers x5: `engine/YuchiClean/core/bubble_detector.py:24`, `engine/YuchiClean/core/dialogue.py:39`, `engine/YuchiClean/core/region_graph.py:33`

## Why these picks, and what is left to decide

- `engine/YuchiClean/services/`: Pick 1 of 2: priority 26, readiness 0, 5804 lines, status caution. Runtime wave 0. Review the flagged boundaries before recording.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - Check for time or randomness on this path. Pin those inputs before recording.
  - Check concurrent access and verify ordering under repeated runs.
  - Compare arguments after each call as well as the return value.
  - Imports it could not follow (aliases or virtual modules), so its dependencies may be incomplete: `YuchiClean.core.bubble_detector` in `engine/YuchiClean/services/candidate_recovery.py`, `YuchiClean.core.bubble_review` in `engine/YuchiClean/services/cleaning_pipeline.py`, `YuchiClean.core.bubble_detector` in `engine/YuchiClean/services/cleaning_pipeline.py`.
  - No Rust crate is known for `cv2`, `fitz`, `fonttools`, `onnxruntime`, `pypdfium2`: find one, or port them first.
  - 34 of 113 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `engine/YuchiClean/services/chapter.py:35`, `engine/YuchiClean/services/candidate_recovery.py:26`, `engine/YuchiClean/services/ocr.py:256`, `engine/YuchiClean/services/manga_order.py:133`, `engine/YuchiClean/services/candidate_recovery.py`.
- `engine/YuchiClean/core/`: Pick 2 of 2: priority 23, readiness 0, 1600 lines, status caution. Runtime wave 0. Review the flagged boundaries before recording.
  - Check for shared state on this path. Compare repeated calls and a fresh run.
  - Check for time or randomness on this path. Pin those inputs before recording.
  - Check concurrent access and verify ordering under repeated runs.
  - Compare arguments after each call as well as the return value.
  - Imports it could not follow (aliases or virtual modules), so its dependencies may be incomplete: `backend.translation` in `engine/YuchiClean/core/manga_inpaint.py`.
  - No Rust crate is known for `cv2`, `onnxruntime`: find one, or port them first.
  - 18 of 44 exports cannot cross the bridge as declared: `bridge` keeps them in the original and says why.
  - Look at `engine/YuchiClean/core/manga_inpaint.py:38`, `engine/YuchiClean/core/bubble_detector.py:24`, `engine/YuchiClean/core/manga_inpaint.py:133`, `engine/YuchiClean/core/ocr_result.py:23`, `engine/YuchiClean/core/manga_inpaint.py`.

## Order by package

The full import wave includes type-only dependencies. Use the runtime plan under Start here for port order.

### 1. root (`.`, portable, 43 test files)

| Full import wave | Unit | Status | Lines | Readiness | Bridge | Main risks |
| ---: | --- | --- | ---: | ---: | --- | --- |
| 0 | `engine/YuchiClean/` | ready | 2 | 100 | PyO3 | - |
| 0 | `engine/YuchiClean/core/` | caution | 1600 | 0 | PyO3 | String offsets and slicing (108); numpy array parameters (42) |
| 0 | `engine/YuchiClean/services/` | caution | 5804 | 0 | PyO3 | String offsets and slicing (258); Hash iteration order (56) |
| 0 | `engine/backend/` | blocked | 6751 | 0 | PyO3 | String offsets and slicing (160); Hash iteration order (35) |
| 0 | `scripts/` | blocked | 1574 | 0 | PyO3 | String offsets and slicing (33); Regex features the `regex` crate lacks (1) |

## PyPI dependencies

| Package | Units | Rust | Fit | Note |
| --- | ---: | --- | --- | --- |
| `fastapi` | 2 | - | none | Web framework: keep the app in Python. |
| `starlette` | 1 | - | none | Web framework: keep the app in Python. |
| `uvicorn` | 1 | axum | none | a server is an application rewrite, not a port |
| `cv2` | 4 | ? | unknown |  |
| `onnxruntime` | 2 | ? | unknown |  |
| `fitz` | 1 | ? | unknown |  |
| `fonttools` | 1 | ? | unknown |  |
| `manga-ocr` | 1 | ? | unknown |  |
| `pypdfium2` | 1 | ? | unknown |  |
| `pyside6` | 1 | ? | unknown |  |
| `torch` | 1 | ? | unknown |  |
| `transformers` | 1 | ? | unknown |  |
| `ultralytics` | 1 | ? | unknown |  |
| `numpy` | 4 | ndarray | partial | Broadcasting and dtype rules differ; check numerics. |
| `pil` | 3 | image | partial |  |
| `pydantic` | 1 | serde, garde | partial | Validation errors will differ. |

## Blocked

- `engine/backend/`: `fastapi` has no Rust equivalent.
- `scripts/`: `fastapi` has no Rust equivalent.

## Risk guide

- **String offsets and slicing** (High): Rust slices strings at UTF-8 byte offsets that fall on character boundaries. Convert offsets from the source's indexing units as needed and test with non-ASCII text.
- **Regex features the `regex` crate lacks** (High): Lookaround, backreferences and the `y` flag are not in the `regex` crate. Use `fancy-regex` for those patterns, or rewrite them, and test them on non-ASCII text: `\w`, `\b` and case-insensitive matching differ between engines even where a pattern compiles. JS `/i` without `u` never matches a non-ASCII letter to an ASCII one, Rust `(?i)` does (`ſ` matches `s`, the Kelvin sign `K` matches `k`): write `(?i-u)` or compare with `eq_ignore_ascii_case`.
- **Dynamic code (eval, code built at runtime, computed import)** (High): eval, code built and run at runtime, and computed imports have no Rust equivalent. Keep this part in the original language or replace it with an explicit registry.
- **Dynamic typing** (Medium): Values whose shape is checked at runtime need an explicit Rust enum or `serde_json::Value`.
- **Exceptions** (Low): Represent source exceptions with `Result`. Preserve the original exception type and message when errors cross the bridge.
- **Async and promises** (Medium): Promises become futures. Bridge with napi-rs `async fn` or `wasm-bindgen-futures`, or keep the async shell in JS and port the sync core.
- **Generators** (Medium): Lazy generators become iterators, or return a collected Vec across the bridge.
- **Class inheritance** (Medium): Class hierarchies become traits plus composition; `instanceof` checks become enums.
- **Reflection and prototypes** (Medium): Proxy, Reflect, Symbol and prototype tricks need a redesign, not a translation.
- **Number semantics** (Low): Python ints have no width: `&`, `|`, `^` and `>>` work on any size and read a negative number as two's complement with endless sign bits (`(1 << 70) | 1` is exact). A Rust integer has a fixed width: pick `i64`, `i128` or a bignum crate deliberately, and test negative values and values past 64 bits.
- **Integer width and overflow** (Medium): Python ints never overflow; C, Go and Java ints wrap or are undefined on overflow. Pick i64, i128 or a bignum crate deliberately, and use wrapping_* where the source wraps.
- **Division and modulo** (Medium): Python integer `//` and `%` floor toward negative infinity and the remainder takes the sign of the divisor. Rust `/` and `%` truncate. `div_euclid` and `rem_euclid` equal the floor forms only for a positive divisor (`7.div_euclid(-2)` is -3, Python's `7 // -2` is -4): write `q = a / b; if a % b != 0 && (a < 0) != (b < 0) { q - 1 }` and `r = a % b; if r != 0 && (r < 0) != (b < 0) { r + b }`, and record negative divisors. Floats floor too, but the formulas are for ints: `1.0 // 0.1` is 9.0 where `(1.0 / 0.1).floor()` is 10. A zero divisor raises ZeroDivisionError for ints and floats, where Rust panics for ints and gives an infinity or NaN for floats. Ints never overflow in Python, but `i64::MIN / -1` and `i64::MIN % -1` panic in Rust: use `checked_div` for the first and `wrapping_rem` for the second, whose answer is 0.
- **Hash iteration order** (High): Set and map iteration order comes from the source language's hash function. A port cannot reproduce it: sort before output, or make the order part of the contract.
- **Concurrency** (Medium): Threads, goroutines and locks need a design in Rust (channels, Send/Sync), not a line-by-line translation; keep concurrency in the caller where possible.
- **Runtime changes to code** (High): Code that rewrites classes or modules at runtime has no Rust equivalent: keep it in the source language and port the stable parts.
- **numpy array parameters** (High): `record` passes JSON values, never numpy arrays, so a function that takes `np.ndarray` gets no valid cases on the unit path. Record the app instead (`app record`, `app replay`), or port the function together with a caller that takes and returns plain lists.
- **Clock and random numbers** (Low): Results that depend on the time or on random numbers differ on every run, so a plain recording cannot pin them down. Record with `record --pin-clock` (TS/JS with the napi bridge, Python): `Date.now()`, `new Date()` and `Math.random` (`time.time`, `datetime.now` and `random`) then return fixed values during record, diff and gate, and the port reads the same ones from `src/port/pinned.rs` (`now_ms()`, `random()`, a documented mulberry32). Or pass the time and the seed in as parameters.
- **State outside the arguments (globals, environment)** (Medium): A function that reads or changes a module, package or global variable, or reads the environment, does not depend on its arguments alone: a port owns a second copy of the variable (other code of the source module no longer sees its changes) and a recording holds this machine's value. `bridge` keeps such an export in the source language; port it together with the state, or pass the state in as a parameter.

## Whole app

Shape: **server**.

| Entry point | Kind | Found from |
| --- | --- | --- |
| `engine/backend/main.py` | server | `FastAPI(` at engine/backend/main.py:93 |
| `scripts/audit_realworld_outputs.py` | cli | `if __name__=='__main__'` at scripts/audit_realworld_outputs.py:79 |
| `scripts/capture_baseline_gui.py` | cli | `if __name__=='__main__'` at scripts/capture_baseline_gui.py:107 |
| `scripts/check_shima_cleaning_parity.py` | cli | `if __name__=='__main__'` at scripts/check_shima_cleaning_parity.py:70 |
| `scripts/check_source_integrity.py` | cli | `if __name__ == "__main__"` at scripts/check_source_integrity.py:48 |
| `scripts/dev_browser.py` | cli | `if __name__ == "__main__"` at scripts/dev_browser.py:63 |
| `scripts/finalize_parity_evidence.py` | cli | `if __name__ == '__main__'` at scripts/finalize_parity_evidence.py:104 |
| `scripts/launch_pyside_validation.py` | cli | `if __name__=='__main__'` at scripts/launch_pyside_validation.py:60 |
| `scripts/make_icon.py` | cli | `if __name__ == "__main__"` at scripts/make_icon.py:49 |
| `scripts/ocr_inference.py` | cli | `if __name__=='__main__'` at scripts/ocr_inference.py:97 |
| `scripts/parity_inference_probe.py` | cli | `if __name__ == "__main__"` at scripts/parity_inference_probe.py:66 |
| `scripts/profile_page_navigation.py` | cli | `if __name__ == '__main__'` at scripts/profile_page_navigation.py:116 |
| `scripts/realworld_validation.py` | cli | `if __name__=='__main__'` at scripts/realworld_validation.py:162 |
| `scripts/release_preflight.py` | cli | `if __name__=='__main__'` at scripts/release_preflight.py:63 |
| `scripts/stage_release.py` | cli | `if __name__=='__main__'` at scripts/stage_release.py:91 |
| `scripts/validate_real_manga_ocr.py` | cli | `if __name__=='__main__'` at scripts/validate_real_manga_ocr.py:97 |
| `scripts/verify_shima_parity.py` | cli | `if __name__ == "__main__"` at scripts/verify_shima_parity.py:138 |
| `scripts/yuchi_inference.py` | cli | `if __name__ == '__main__'` at scripts/yuchi_inference.py:296 |

### Every dependency

| Dependency | Declared | Used by | Rust | Fit | Note |
| --- | --- | --- | --- | --- | --- |
| `fastapi` (also `starlette`) | yes | 2 | - | none | Web framework: keep the app in Python. |
| `uvicorn` | yes | 1 | axum | none | a server is an application rewrite, not a port |
| `cv2` | no | 4 | ? | unknown |  |
| `onnxruntime` | yes | 2 | ? | unknown |  |
| `fitz` | no | 1 | ? | unknown |  |
| `fonttools` | yes | 1 | ? | unknown |  |
| `manga-ocr` | no | 1 | ? | unknown |  |
| `pypdfium2` | no | 1 | ? | unknown |  |
| `pyside6` | no | 1 | ? | unknown |  |
| `torch` | no | 1 | ? | unknown |  |
| `transformers` | no | 1 | ? | unknown |  |
| `ultralytics` | no | 1 | ? | unknown |  |
| `opencv-python-headless` | yes | 0 | ? | unknown |  |
| `python-multipart` | yes | 0 | ? | unknown |  |
| `numpy` | yes | 4 | ndarray | partial | Broadcasting and dtype rules differ; check numerics. |
| `pillow` (also `pil`) | yes | 3 | image | partial |  |
| `pydantic` | no | 1 | serde, garde | partial | Validation errors will differ. |
| `httpx` | yes | 0 | reqwest | good |  |
| `websockets` | yes | 0 | tokio-tungstenite | good |  |

### Pieces, in port order

- wave 0: `engine/YuchiClean/` (2 lines)
- wave 0: `engine/YuchiClean/core/` (1600 lines)
- wave 0: `engine/YuchiClean/services/` (5804 lines)
- wave 0: `engine/backend/` (6751 lines)
- wave 0: `scripts/` (1574 lines)

### Decisions for the user

**D1** (shape): The app is a server, entered through engine/backend/main.py, scripts/audit_realworld_outputs.py, scripts/capture_baseline_gui.py, scripts/check_shima_cleaning_parity.py, scripts/check_source_integrity.py, scripts/dev_browser.py, scripts/finalize_parity_evidence.py, scripts/launch_pyside_validation.py, scripts/make_icon.py, scripts/ocr_inference.py, scripts/parity_inference_probe.py, scripts/profile_page_navigation.py, scripts/realworld_validation.py, scripts/release_preflight.py, scripts/stage_release.py, scripts/validate_real_manga_ocr.py, scripts/verify_shima_parity.py, scripts/yuchi_inference.py. Port every entry point, in that shape?

> Yes: an axum front door (`app front-door`) takes the server over first

**D2** (error text): `app replay` compares the original's error messages (error bodies) byte for byte. Is their exact wording part of the contract (scripts or users match on it)?

> Keep it exact (the default) when anything reads the messages; otherwise record with `--error-bodies status-only`, so a case that fails with the original's exit code or status passes on other wording

**D3** (blocked engine/backend/): engine/backend/ is blocked: `fastapi` has no Rust equivalent. Rework that part in Rust, or keep the unit outside?

> Research the blocker first; then port it with the piece that uses it

**D4** (blocked scripts/): scripts/ is blocked: `fastapi` has no Rust equivalent. Rework that part in Rust, or keep the unit outside?

> Research the blocker first; then port it with the piece that uses it

**D5** (dependency fastapi): No crate does what fastapi does (used by 2 units; Web framework: keep the app in Python). Reimplement what the app uses, or drop the feature?

> Reimplement only the part the app uses, proved by its recorded cases

**D6** (dependency uvicorn): No crate does what uvicorn does (used by 1 unit; a server is an application rewrite, not a port). Reimplement what the app uses, or drop the feature?

> Reimplement only the part the app uses, proved by its recorded cases

**D7** (dependency cv2): Which crate replaces cv2 (used by 4 units)?

> Research it against primary sources into rust/research/cv2.md before porting what uses it

**D8** (dependency onnxruntime): Which crate replaces onnxruntime (used by 2 units)?

> Research it against primary sources into rust/research/onnxruntime.md before porting what uses it

**D9** (dependency fitz): Which crate replaces fitz (used by 1 unit)?

> Research it against primary sources into rust/research/fitz.md before porting what uses it

**D10** (dependency fonttools): Which crate replaces fonttools (used by 1 unit)?

> Research it against primary sources into rust/research/fonttools.md before porting what uses it

**D11** (dependency manga-ocr): Which crate replaces manga-ocr (used by 1 unit)?

> Research it against primary sources into rust/research/manga-ocr.md before porting what uses it

**D12** (dependency pypdfium2): Which crate replaces pypdfium2 (used by 1 unit)?

> Research it against primary sources into rust/research/pypdfium2.md before porting what uses it

**D13** (dependency pyside6): Which crate replaces pyside6 (used by 1 unit)?

> Research it against primary sources into rust/research/pyside6.md before porting what uses it

**D14** (dependency torch): Which crate replaces torch (used by 1 unit)?

> Research it against primary sources into rust/research/torch.md before porting what uses it

**D15** (dependency transformers): Which crate replaces transformers (used by 1 unit)?

> Research it against primary sources into rust/research/transformers.md before porting what uses it

**D16** (dependency ultralytics): Which crate replaces ultralytics (used by 1 unit)?

> Research it against primary sources into rust/research/ultralytics.md before porting what uses it

**D17** (dependency opencv-python-headless): Which crate replaces opencv-python-headless (declared, no unit imports it)?

> Research it against primary sources into rust/research/opencv-python-headless.md before porting what uses it

**D18** (dependency python-multipart): Which crate replaces python-multipart (declared, no unit imports it)?

> Research it against primary sources into rust/research/python-multipart.md before porting what uses it

**D19** (dependency numpy): numpy maps to ndarray only in part (used by 4 units; Broadcasting and dtype rules differ; check numerics). Use it?

> Use ndarray, and record cases for the behavior it does not cover

**D20** (dependency pillow): pillow maps to image only in part (used by 3 units). Use it?

> Use image, and record cases for the behavior it does not cover

**D21** (dependency pydantic): pydantic maps to serde, garde only in part (used by 1 unit; Validation errors will differ). Use it?

> Use serde, garde, and record cases for the behavior it does not cover

