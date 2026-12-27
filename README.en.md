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

> **Release status**: the current version is **v2.0.0** (Rust + eframe/egui desktop edition). The Windows executable `SiungoPhotoMoving.exe` is published on GitHub Releases; download the latest [`v2.0.0`](https://github.com/siungolai/Siungo-Photo-Moving/releases/tag/v2.0.0) from the [Releases page](https://github.com/siungolai/Siungo-Photo-Moving/releases). Earlier `v0.1.x` releases (such as `v0.1.2`) are PyInstaller-packaged builds of the old Python reference implementation, not the current Rust version — do not download those old `v0.1.x` exes. Alternatively, build from source (Option 2).

### Option 1 — download the exe

1. Download `SiungoPhotoMoving.exe` from the latest Release [`v2.0.0`](https://github.com/siungolai/Siungo-Photo-Moving/releases/tag/v2.0.0)
2. Put it in the shoot folder (next to `待分类/`)
3. Double-click

### Option 2 — build from source

A stable Rust toolchain (with the clippy component) is required:

```powershell
# Run lint + tests, then produce the release artefact
powershell -ExecutionPolicy Bypass -File build.ps1

# Or build directly with cargo
cargo build --release --locked
```

Output: `dist\SiungoPhotoMoving.exe` (build.ps1) or `target\release\SiungoPhotoMoving.exe` (cargo directly).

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

- **Single-file exe**: the audience has no development toolchain installed; "copy into the shoot folder and double-click" is the least error-prone distribution.
- **egui/eframe**: a pure-Rust desktop stack compiled together with the core rule crate in the same workspace; no extra language runtime is bundled.
- **Stem as the primary match key**: on a real 181-row list, 12 pairs of rows shared a whole-second timestamp, so second-precision time cannot disambiguate. See `docs/adr/0001-文件主干为唯一匹配键.md`.
- **Videos excluded from classification**: the list expresses retouch intent for photos, which has no video counterpart.
- **No bundled fonts**: keeps the exe small and avoids font licensing issues.

Domain vocabulary lives in [CONTEXT.md](CONTEXT.md); decisions live in [docs/adr/](docs/adr/).

---

## Development

A stable Rust toolchain (with the clippy component) is required. The workspace has two crates:

```text
crates/
├─ core/   rule layer: domain model, list parsing, scanner, matcher, planner,
│          executor, reporter, config (pure rules, no UI dependency)
│          ├─ fixtures/  golden fixtures (JSON / CSV; contract in fixtures/README.md)
│          └─ tests/      golden_fixtures.rs: read-only fixtures, no Python at test time
└─ app/    eframe/egui desktop UI wired to siungo_core; icon in crates/app/assets/
```

`core` owns the rules and the state of one sorting session; `app` only renders the snapshot and forwards actions. Rules live in core modules and are testable without the UI. See `docs/adr/0003-界面不拥有规则.md` for the module split.

```powershell
# Rust lint (needs a stable Rust toolchain with the clippy component)
cargo clippy --workspace --all-targets --locked -- -D warnings

# Rust tests (module unit tests + golden fixture integration tests)
cargo test --workspace --locked
```

Build the exe:

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

`build.ps1` runs clippy and tests, then `cargo build --release --locked`, and copies the release exe into `dist\`. Add `-Clean` to wipe old artefacts (target and dist), `-SkipTests` to skip clippy and tests.

The release artefact is a single `SiungoPhotoMoving.exe`, roughly 15 MiB; see the `v2.0.0` asset on the GitHub Releases page for the exact byte count and SHA256 (it varies with toolchain and platform).

> The historical Python reference implementation was removed in #22; history is in git.

---

## License

[MITNC-1.0](LICENSE)
