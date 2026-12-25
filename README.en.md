# Siungo Photo Moving

A small Windows desktop tool that sorts one shoot's files into **Retouch / Keep / Reject** folders based on a CSV selection list.

It **only moves files — never deletes, never overwrites**, and always shows a preview before touching anything.

![UI · light](docs/images/screenshot-light.png)

> The user interface is Chinese-only. This document is a short English overview; the full documentation is in [README.md](README.md) (Chinese).

---

## What it does

1. Reads a selection list (CSV)
2. Scans the working directory and its `待分类/` (inbox) folder
3. Matches files to list rows by **file stem** (so `IMG_0001.JPG` and `IMG_0001.ARW` belong together)
4. Moves them into `精修/` (retouch), `保留/` (keep) and `不保留/` (reject); videos optionally go to `视频/`

## What it does not do

- It never judges your photos — the CSV is the single source of truth
- It does not read EXIF, rename files, or convert formats
- It never deletes anything

---

## Quick start

### Option 1 — download the exe

1. Grab `SiungoPhotoMoving.exe` from Releases
2. Put it in the shoot folder (next to `待分类/`)
3. Double-click

### Option 2 — run from source

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -e ".[dev]"
.\.venv\Scripts\python.exe -m siungo_photo_moving
```

---

## Folder layout

```text
a-shoot/
├─ SiungoPhotoMoving.exe      <- the app
├─ 2026.05.01_选片清单.csv     <- selection list (here, or inside 待分类/)
├─ 待分类/                     <- unsorted material (inbox)
│  ├─ IMG_0001.JPG
│  ├─ IMG_0001.ARW
│  └─ …
├─ 视频/                       <- videos
└─ created on first run: 精修/  保留/  不保留/
```

Files may sit either directly in the working directory or inside `待分类/` — both layers are scanned (non-recursively).

---

## The selection list

Two columns are required:

| 文件名 (file name) | 状态 (status) |
| --- | --- |
| IMG_0001.JPG | 精修 |
| IMG_0002.JPG | 保留 |

- **File name** is matched by *stem* only — extension and case are ignored. Writing `.JPG` is enough; the `.ARW` sibling follows automatically.
- **Status** is one of `精修` (retouch) / `保留` (keep) / `不保留` (reject), with a synonym table that also accepts `删除`, `否`, `-`, `×`, `no`, `delete`, `reject`, `keep`, `pass`, `retouch`, `edit`, and more.
- Optional columns: `拍摄时间` (shot time), `留言` (remark).

**Unknown status values stop the run** and ask you to map them to one of the three categories. The tool never guesses.

Header names, encoding (UTF-8 / UTF-8-BOM / GB18030) and delimiter (`,` / Tab / `;`) are auto-detected. If headers cannot be recognised, a column-mapping dialog appears.

---

## Classification rules

| Situation | Destination |
| --- | --- |
| Listed as `精修` | `精修/` |
| Listed as `保留` | `保留/` |
| Listed as `不保留` | `不保留/` |
| Media **not mentioned** in the list at all | `不保留/` |
| Videos | `视频/` when the checkbox is on, otherwise left in place |

Videos never take part in the three-way classification.

### When a file name does not match

Matching is by stem first. If a row's stem is not found on disk and the shot-time fallback is enabled, the row's `拍摄时间` is compared against file mtimes. Two cases are reported instead of guessed, and the files stay exactly where they are:

- **Ambiguous** — the time hits more than one file, or several rows share the same whole second.
- **Unreadable shot time** — the cell cannot be parsed (e.g. it carries milliseconds), so the fallback cannot run for that row.

---

## Safety guarantees

- **Move only** — files are never deleted
- **Never overwrite** — an existing target with the same name is skipped and reported
- **Preview first** — you confirm the plan before anything moves
- **Cancellable** — stop mid-run at any time
- **Idempotent** — re-running the same list creates no duplicates; already-placed files are reported as such
- **Reversible** — move the files back into `待分类/` to undo
- **Per-file resilience** — a locked or unreadable file is logged and the run continues

---

## Supported file types

- Images: `jpg jpeg png tif tiff bmp gif webp heic heif`
- RAW: `arw srf sr2 cr2 cr3 crw nef nrw dng raf orf rw2 raw srw pef 3fr iiq rwl`
- Videos: `mp4 mov mts m2ts avi mkv insv mxf`
- Sidecars: `xmp aae dop pp3 thm lrv` (follow their stem group)

Everything else — the list, reports, the exe itself, documentation — is never touched.

---

## Reports, logs, config

| Item | Location |
| --- | --- |
| Report (optional, off by default) | your choice of path, or `整理报告_<timestamp>.csv` in the working directory |
| Log | `%APPDATA%\SiungoPhotoMoving\logs\<timestamp>.log` |
| Config | `%APPDATA%\SiungoPhotoMoving\config.json` |

Reports are UTF-8-BOM CSV, so Excel opens Chinese correctly.

---

## Design notes

- **Single-file exe**: the audience has no Python installed; "copy into the shoot folder and double-click" is the least error-prone distribution.
- **Stem as the primary match key**: on a real 181-row list, 12 pairs of rows shared a whole-second timestamp, so second-precision time cannot disambiguate. See `docs/adr/0001-文件主干为唯一匹配键.md`.
- **CustomTkinter over Qt**: MIT licensing and a ~30 MB exe instead of 100 MB+, which is plenty for a table/button/progress UI.
- **Videos excluded from classification**: the list expresses retouch intent for photos, which has no video counterpart.
- **No bundled fonts**: keeps the exe small and avoids font licensing issues.

Domain vocabulary lives in [CONTEXT.md](CONTEXT.md); decisions live in [docs/adr/](docs/adr/).

---

## Development

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -e ".[dev]"
.\.venv\Scripts\python.exe -m pytest -q
.\.venv\Scripts\python.exe -m ruff check src tests tools
.\.venv\Scripts\python.exe -m siungo_photo_moving
```

The Rust core rule library `siungo-core` lives in `crates/core/` (stage PA, see issue #20; the Python implementation is still the shipped product). It mirrors the Python core modules one-to-one; `crates/core/fixtures/` holds golden fixtures generated by the Python reference implementation (contract in `crates/core/fixtures/README.md`), and `crates/core/tests/golden_fixtures.rs` reads them without depending on Python at test time:

```powershell
# Rust lint (needs a stable Rust toolchain with the clippy component)
cargo clippy --workspace --all-targets --locked -- -D warnings

# Rust tests (module unit tests + golden fixture integration tests)
cargo test --workspace --locked

# Regenerate the golden fixtures (needs the Python reference implementation; output must be byte-identical)
py -3.10 crates/core/fixtures/gen_fixtures.py
```

Build the exe:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

`build.ps1` runs tests, then ruff, then generates the icon, then calls PyInstaller. Add `-Clean` to wipe old artefacts, `-SkipTests` to skip pytest (lint still runs).

Output: `dist\SiungoPhotoMoving.exe`.

---

## License

[MITNC-1.0](LICENSE)
