> 单次实测记录模板，路径 `evidence/2026-12-25-20-core-port/SUMMARY.md`（PIPE-EVID-004、PIPE-EVID-003）。八节固定，不得增删。

## 1. 环境矩阵

| 机型 | 系统版本 | 固件 | 连接方式 | 备注 |
|---|---|---|---|---|
| DESKTOP-9VMAUO4 | Windows 10 专业版 10.0.19045 | rustc 1.91.1 (ed61e7d7e 2025-11-07) / cargo 1.91.1 / pwsh 7.6.4 / git 2.55.0.windows.5 / Python 3.10.4（ruff 0.17.8、pytest 9.2.0，`$env:TEMP\siungo20-venv`） | 本地 | 默认 target 为 x86_64-pc-windows-gnu；W: 盘默认 target 目录上 `proc-macro2` 构建脚本清理 probe 报 os error 145，本机验证统一用 `CARGO_TARGET_DIR=$env:TEMP\siungo20-target`（C 盘），命令与 CI 完全相同 |
| windows-latest runner | GitHub Actions `ci` workflow（job `build`） | 稳定版 Rust 工具链（`dtolnay/rust-toolchain@stable` + clippy）；Python 3.10 | CI | 默认 MSVC target；run 51760483744 / 51760525773（a9c2681 绿）；51760888298 / 51760895855（8d2ef8f 红）；51761259081 / 51761265190（95880e8 绿） |

## 2. 被测对象
- 被测 commit：`a9c2681`（a9c268132e57b075bb0324e65c2fe40d39170eb8，`refactor(core): 新增 Rust 核心规则 crate siungo-core、黄金夹具与 CI 门禁 (#20)`），位于 worktree `W:\doubaowork\siungo-photo-moving\.worktrees\wt-20`（分支 `refactor/20-rust-core-port`，自 `1b32460` 切出）。
- 对应 issue：#20（阶段 PA：Rust 核心移植，施工依据 issue `## plan` 评论）；PR：#23（state=OPEN，只创建不合并）。
- 构建 profile：`ci`（同一套命令在 GitHub Actions windows-latest 执行）+ 本机 debug profile 验证。
- 被测项：`crates/core`（`siungo-core` 0.1.2，13 模块 `errors/domain/layout/paths/config/csv_reader/scanner/matcher/planner/executor/reporter/workflow/session` + `clock`）；黄金夹具（`gen_fixtures.py` + 7 个 JSON + 20 个 CSV）；`tests/golden_fixtures.rs`；CI 追加 `Set up Rust` / `Rust lint` / `Rust test` 三步（Python 步骤保留）。
- 分支提交序列：`a9c2681`（实现）→ `8d2ef8f`（PIPE-CI-002 故意改坏）→ `95880e8`（还原转绿）→ 证据提交（仅本文件与 `evidence/EVIDENCE.md` 一行）。
- 执行者：OrganizerAgent / o_000d3M8C5LF / 2026-12-25。

## 3. 方法
- 本机命令（worktree 根，pwsh 7.6.4，`$env:CARGO_TARGET_DIR=$env:TEMP\siungo20-target`）：

```powershell
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
# Python 基线（$env:TEMP\siungo20-venv：py -3.10 -m venv + pip install -e ".[dev]"）
& "$env:TEMP\siungo20-venv\Scripts\python.exe" -m ruff check src tests tools
& "$env:TEMP\siungo20-venv\Scripts\python.exe" -m pytest -q -o addopts=""
# 夹具确定性（两次运行比对 SHA256）
py -3.10 crates/core/fixtures/gen_fixtures.py
# 资产门（-Staged 与 pre-commit 钩子同命令；CI 用 -All）
pwsh -NoProfile -File tools/check-assets.ps1 -Staged
pwsh -NoProfile -File tools/check-assets.ps1 -All
```

- 执行顺序：① 在 `a9c2681` 上跑全量本机门禁并提交、push → CI run 51760525773（pull_request）/ 51760483744（push）；② PIPE-CI-002 改坏看红：把 `planner.rs` 第 5 步「清单里完全没出现的素材 → 不保留」的 `Category::Reject` 改成 `Category::Keep`（提交 `8d2ef8f`）→ 本机先确认 `cargo test` 变红（160 passed; 2 failed）→ push → CI run 51760895855 变红；③ 还原为 `Category::Reject`（提交 `95880e8`）→ push → CI run 51761265190 转绿；④ 在 `95880e8` 上重跑本机全量门禁（结果同 ①）；⑤ 以 `git add -f` 落证据提交（仅 `SUMMARY.md` 与 `EVIDENCE.md` 一行）。
- 样本次数：门禁结果为计数/二值判定，取 1 次（n=1）；无性能样本与冷启动漂移记录（PIPE-EVID-007 不适用）。

## 4. 期望与实际
- 期望：
  - `cargo clippy --workspace --all-targets --locked -- -D warnings` 零告警、EXIT=0；
  - `cargo test --workspace --locked` 全绿：Rust 单测 162（12 个模块 156 条镜像 Python 核心测试 + `errors` 6 条错误消息测试）+ 黄金夹具集成测试 7；
  - Python 基线不回归：`ruff check src tests tools` 全过、`pytest` 183 passed；
  - 夹具生成脚本两次运行逐字节一致（27 个 JSON/CSV）；
  - CI 改坏看红：`Rust test` 步骤 failure 且失败测试与改坏逻辑对应，还原后全绿；
  - 资产门 `-Staged` / `-All` 0 违规（PIPE-CI-004）。
- 实际原始输出关键行：

本机 clippy（EXIT=0）：
```
    Checking siungo-core v0.1.2 (W:\doubaowork\siungo-photo-moving\.worktrees\wt-20\crates\core)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.87s
CLIPPY_EXIT=0
```

本机 test（EXIT=0）：
```
     Running unittests src\lib.rs (C:\Users\EmoBS\AppData\Local\Temp\siungo20-target\debug\deps\siungo_core-9616d614bc8cd2d8.exe)
running 162 tests
test result: ok. 162 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.22s
     Running tests\golden_fixtures.rs (C:\Users\EmoBS\AppData\Local\Temp\siungo20-target\debug\deps\golden_fixtures-df7761c3444aee91.exe)
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.20s
TEST_EXIT=0
```

Python 基线：
```
$ ruff check src tests tools
All checks passed!
RUFF_EXIT=0
$ pytest -q -o addopts=""
183 passed in 2.59s
PYTEST_EXIT=0
```
（首轮采集用 `-q`：`pyproject.toml` 的 `addopts="-q"` 与命令行叠加成双静默，pytest 9.2.0 不打印纯文本结论行；结论行取自 `-o addopts=""` 复核运行，未改任何配置或源码。）

夹具确定性：`py -3.10 crates/core/fixtures/gen_fixtures.py` 复跑后与盘上 27 个 JSON/CSV 逐一比对 SHA256：`run1 exit=0 elapsed=0.8s changed=0 files=27`；复跑后 `git status --short` 仍为 0 行脏。

资产门：
```
待检文件: 50 个；仓库: W:/doubaowork/siungo-photo-moving/.worktrees/wt-20
检查结束: 未发现违规。
ASSET_STAGED_EXIT=0
ASSET_ALL_EXIT=0
```

CI（workflow `ci`，job `build`，runs-on windows-latest）：
- `a9c2681` 全绿：pull_request run 51760525773 conclusion=success；步骤结论：`Asset gate=success, Setup Python=success, Install dev dependencies=success, Lint=success, Test=success, Set up Rust=success, Rust lint=success, Rust test=success, Complete job=success`。
- 改坏看红（PIPE-CI-002，`8d2ef8f`）：run 51760895855 conclusion=failure；步骤结论：`Asset gate=success, Lint=success, Test=success, Set up Rust=success, Rust lint=success, Rust test=failure`。`gh run view 51760895855 --log-failed` 关键行：
```
test planner::tests::test_three_categories_split ... FAILED
test planner::tests::test_unlisted_media_defaults_to_reject ... FAILED
assertion `left == right` failed
test result: FAILED. 160 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.28s
error: test failed, to rerun pass `--lib`
```
  红的内容与改坏逻辑对应：两条失败测试均为 planner 对「未列出素材默认归不保留」与三分类拆分的断言；Python 步骤与 clippy 仍绿，仅 Rust test 红。
- 还原转绿（`95880e8`）：pull_request run 51761265190 conclusion=success；push run 51761259081 conclusion=success。
- 红 run 链接：https://github.com/siungolai/Siungo-Photo-Moving/actions/runs/51760895855
- 转绿 run 链接：https://github.com/siungolai/Siungo-Photo-Moving/actions/runs/51761265190

覆盖率对照（Python 核心测试 156 个函数（收集为 175 个参数化用例）→ Rust 单测，函数名逐字同名）：

| Python 测试文件 | 函数数 | 收集用例 | Rust 测试（模块 `mod tests`，函数名同名） |
|---|---:|---:|---|
| tests/test_config.py | 11 | 11 | `crates/core/src/config.rs` 11 |
| tests/test_csv_reader.py | 13 | 22 | `crates/core/src/csv_reader.rs` 13 |
| tests/test_domain.py | 8 | 18 | `crates/core/src/domain.rs` 8 |
| tests/test_executor.py | 9 | 9 | `crates/core/src/executor.rs` 9 |
| tests/test_layout.py | 11 | 11 | `crates/core/src/layout.rs` 11 |
| tests/test_matcher.py | 16 | 16 | `crates/core/src/matcher.rs` 16 |
| tests/test_paths.py | 9 | 9 | `crates/core/src/paths.rs` 9 |
| tests/test_planner.py | 25 | 25 | `crates/core/src/planner.rs` 25 |
| tests/test_reporter.py | 12 | 12 | `crates/core/src/reporter.rs` 12 |
| tests/test_scanner.py | 12 | 12 | `crates/core/src/scanner.rs` 12 |
| tests/test_session.py | 16 | 16 | `crates/core/src/session.rs` 16 |
| tests/test_workflow.py | 14 | 14 | `crates/core/src/workflow.rs` 14 |
| **合计** | **156** | **175** | **156**（+ `errors.rs` 6 条错误消息测试 = lib 162） |

- 逐文件比对 `cargo test -p siungo-core --lib -- --list` 与 Python 测试函数名：12 个模块均 `pyNotInRust=[] rustNotInPy=[]`（156/156 逐字同名）；pytest 参数化在 Rust 测试函数体内逐条循环断言（如 `test_status_synonyms` 10 条、`test_normalise_stem` 7 条、`test_is_video_name` 5 条）。
- 黄金夹具集成测试 `tests/golden_fixtures.rs`（7 个测试，判据全部来自 Python 参考实现的真实输出）：`golden_domain` 1（枚举顺序、扩展名全集 36 个媒体扩展名逐个、`normalise_stem` 11、`is_video_name` 8）；`golden_csv_reader` 1（`status_lookup` 54、`column_cases` 21、`mapping_cases` 2、`probable_cases` 5）；`golden_matcher` 1（`shot_time_cases` 20、`cases` 17，含歧义/不可读时间/后缀剥离/时间兜底）；`golden_planner` 1（24 个 case，含 `unresolved_status_refused` 报错与 `renamed_output_folder`）；`golden_executor` 1（`human_size` 3、`cases` 5，含取消与冲突跳过）；`golden_reporter` 1（表头 8 列、`is_report_file` 6、`cases` 4 含报告 CSV 逐字符）；`golden_config` 1（`defaults`、`load_cases` 10、`save_cases` 2）。
- 不属核心、未移植的 Python 测试：`tests/test_theme.py` 6、`tests/test_packaging.py` 2（GUI/打包，归 #21 及后续）。

## 5. 偏差
- 主口径：计数型（clippy 告警数、cargo test 通过数、pytest 通过数），对称可加，取差值。
- 偏差：`±0 n=1（不外推）`（clippy 告警 0−0=0；cargo test 通过 169−169=0；pytest 183−183=0）。单次口径显式标注样本数，结论仅限本次、本机 DESKTOP-9VMAUO4（rustc 1.91.1 / x86_64-pc-windows-gnu）与 CI windows-latest runner、commit `a9c2681` / `95880e8`，不外推到其它机型、runner 或版本（PIPE-EVID-008）。无性能样本与偏差区间。

## 6. 结论
- `pass`。Rust 核心规则 crate `siungo-core` 13 模块落地且 `cargo clippy --workspace --all-targets --locked -- -D warnings` 零告警、`cargo test --workspace --locked` 162+7 全绿；黄金夹具（Python 参考实现生成）7 组断言全部与 Python 输出一致、生成脚本两次运行逐字节一致；Python 基线 ruff 与 pytest 183 passed 不回归；CI 改坏看红成立（run 51760895855 failure 指向被改坏的 planner 默认分类逻辑）且还原后转绿（run 51761265190 success）；资产门 0 违规。

## 7. 未覆盖与不确定
- 本机 Rust 默认 target 为 x86_64-pc-windows-gnu，CI 为 MSVC；MSVC 目标仅由 CI run 佐证，本机未装 MSVC 复跑；代码不写死 target 特性。
- 本机 W: 盘默认 target 目录上 `proc-macro2 1.0.107` 构建脚本清理 `OUT_DIR\probe` 报 os error 145（「目录不是空的」），属该盘/占用环境问题而非代码问题；本机验证统一用 `CARGO_TARGET_DIR=$env:TEMP\siungo20-target`，CI 无此问题。
- 与 Python 的有意结构差异（PR 影响面同步声明）：① `planner::build_plan` 以 `PlanOptions { extract_videos, fallback_by_time }` 代替 Python 关键字参数；② `session::Pipeline` trait 比 Python `Pipeline` 多 `save_config(&AppConfig)`（等价 Python 测试 monkeypatch `AppConfig.save` 的 seam）；③ `AppConfig` 对已知字段类型不符时回退默认并记 warn（Python 原样保留该值；夹具未覆盖此边界）；④ `paths::absolute` 为自实现词法绝对化（不调 `std::path::absolute`）；⑤ `executor` 失败记录 detail 为 `OSError: {io 错误}`（Python 为异常类名 + 消息）；失败用例不进夹具，由 Rust 单测覆盖。
- Python 测试靠 monkeypatch 观测的 4 处改为等价可观测断言：`test_csv_listing_does_not_scale_with_the_number_of_media_files` / `test_full_scan_does_stat_every_media_file`（Rust 无法拦截 stat，改断言素材 5→20 时 CSV 候选不变、完整扫描扫全 5 个）；`test_app_data_dir_*`（经 `app_data_dir_with(Some(appdata), exe_dir)` 注入）；`test_single_failure_does_not_stop_the_rest`（用目标父路径为普通文件构造确定性 `ensure_parent_dir` 失败，替代 monkeypatch `shutil.move`）；`test_ambiguous_files_stay_put`（直接构造 `ScanResult` 的 mtime，替代 `os.utime`）。
- 长路径「所有文件系统访问都经 `as_long_path`」的注入式拦截（Python `deny_long_plain_paths`）在 Rust 无法注入；改为直接长路径用例（paths / scanner / executor 各 1 条）+ 源码核对（`iter_files` / `make_asset` / `check_root` / `ensure_parent_dir` / `move_file` 均走 `as_long_path`）。
- 夹具 README 三处与 Python 实际输出的出入（以 Python 实际输出为准，夹具与 Rust 均对齐 Python，README 未改）：`header_only.csv` 的 `is_probable_list` 实为 true（只看表头不查数据行）；`no_bom_utf8.csv` 的 encoding 实为 `utf-8-sig`（无 BOM 也能被 utf-8-sig 解码）；`planner.json` 的 `parsed.path` 为裸相对路径；另 `non_media_untouched` 夹具不含 `SiungoPhotoMoving.exe` 诱饵（资产门拒绝该扩展名内容）。
- 未做 GUI 交互验证（GUI/主题不在本单范围，归 #21）；未在 Linux/macOS 上运行；未对性能（编译时长、运行内存）取样。
- `evidence/` 按 `.git/info/exclude` 排除，本 PR 以 `git add -f` 显式入库 `SUMMARY.md` 与 `EVIDENCE.md` 两个文件；无 raw 日志入仓。

## 8. 证据清单

| 文件 | SHA256 | 存放位置 |
|---|---|---|
| evidence/EVIDENCE.md | 25FF2B5F6CA656F834E9C250C32751763A2F79ACDD34113BFED3FBA40D8FF2E8 | 仓库相对路径 `evidence/EVIDENCE.md`（本 PR 以 git add -f 入库） |
| evidence/2026-12-25-20-core-port/SUMMARY.md | 0AC11B5A1AFB8324DAE730E819EB271C3FD3D1B50A277B00726A09F678D0AF1F | 仓库相对路径 `evidence/2026-12-25-20-core-port/SUMMARY.md`（本 PR 以 git add -f 入库） |

- 原始日志/录屏出仓，仓内只留摘要与关键行（PIPE-EVID-005）；本单无 raw 原始产物入仓；CI 原始日志由 GitHub Actions run 页面承载（链接见 §4）。
- SUMMARY.md 行的 SHA256 为填写本指纹行之前版本计算（自指指纹存在循环，记录最接近的稳定值）；EVIDENCE.md 行指纹为最终落盘文件计算。