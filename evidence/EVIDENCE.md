> 这是什么：仓库实测台账，一条实测一行，15 列固定（PIPE-EVID-003）。
> 谁写：每次行为类 PR 的执行者；行为类 PR 至少新增一行，见 PIPE-EVID-009。
> 什么时候写：实测完成、结论确定时；否定结论当次入档，见 PIPE-EVID-006。

| date | issue | pr | commit | profile | device | samples | metric | expected | actual | deviation | scene | conclusion | evidence | agent |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 2026-12-25 | #3 | - | 51c8a02 | ci | DESKTOP-9VMAUO4/Windows 10 10.0.19045/pwsh 7.6.4/本地 | 1 | L2 证据门 PIPE-EVID-003/004 不符合项数 | 0 项 | 0 项（EVID-003 符合、EVID-004 符合，见 SUMMARY §4） | ±0 n=1（不外推） | 建台账与首份 SUMMARY 后在仓库根跑 pipeline-check L2 -Rules PIPE-EVID-003,PIPE-EVID-004 | pass | evidence/2026-12-25-3-evidence-ledger/ | Implementer/s_0002nJYfcwK/2026-12-25 |
| 2026-12-25 | #1 | - | 51c8a02 | ci | DESKTOP-9VMAUO4/Windows 10 10.0.19045/pwsh 7.6.4/本地 | 1 | L1 接入门禁 PIPE-GOV-003/004/VER-004/ISSUE-008/PR-002/FLAG-007/CI-009/WIP-001/002/WT-001/002 不符合项数 | 0 项 | 0 项（不符合: 0，EXIT=0，git status 为空，见 SUMMARY §4） | ±0 n=1（不外推） | 仓库根跑 pipeline-check L1 与 git status --short，本地单次只读逐项核对，非真机 A/B/A | pass | evidence/2026-12-25-1-l1-adoption/ | Verifier/s_000d03hZN2b/2026-12-25 |
| 2026-12-25 | #2 | #14 | 6a3e912 | ci | windows-latest runner/Python 3.10.11/CI；本地 DESKTOP-9VMAUO4/pwsh 7.6.4 | 1 | L2 门禁 PIPE-CI-001 不符合项数（workflow 同时含 lint 与 test 步骤） | 0 项 | 0 项（PIPE-CI-001 符合；CI run 51739773683 conclusion=success，见 SUMMARY §4） | ±0 n=1（不外推） | 合并后 main CI run 全绿，本地 L2 门禁单次核对；无性能样本 | pass | evidence/2026-12-25-2-ci-workflow/ | Verifier/s_000d03hmSN2/2026-12-25 |
| 2026-12-25 | #4 | - | 51c8a02 | ci | DESKTOP-9VMAUO4/Windows 10 10.0.19045/pwsh 7.6.4/本地 | 1 | L2 门禁 PIPE-FLAG-007 不符合项数（登记表六列合法、表体 0 行） | 0 项 | 0 项（PIPE-FLAG-007 符合；git status 为空，见 SUMMARY §4） | ±0 n=1（不外推） | 仓库根跑 pipeline-check L2 -Rules PIPE-FLAG-007 与逐项只读核对，本地单次 | pass | evidence/2026-12-25-4-flags-ledger/ | Verifier/s_0002nJYU2zn/2026-12-25 |
| 2026-12-25 | #6 | #15 | 28a9e67 | ci | windows-latest runner/CI；本地 DESKTOP-9VMAUO4/Select-String 静态核对 | 1 | README/LICENSE 许可证链接静态核对差异项数（README.en.md:175、README.md:269、LICENSE:2） | 0 差异 | 0 差异（三处链接与 SPDX 标识一致；CI run 51741872635 conclusion=success，见 SUMMARY §4） | ±0 n=1（不外推） | 本地静态核对 + 合并后 main CI run 全绿，单次；纯文档无行为变更 | pass | evidence/2026-12-25-6-readme-en-license/ | Verifier/s_000d03h42ZX/2026-12-25 |
| 2026-12-25 | #8 | #16 | 36977d2 | ci | DESKTOP-9VMAUO4/Windows 10 10.0.19045/Python 3.10.4 pip 22.0.4/本地 TEMP venv；CI windows-latest run 51742419919 | 3 | setuptools 下限三组构建对照成败（组1 77.0.3 非隔离、组2 默认隔离、组3 76.1.0 预期失败对照） | 组1、组2 构建成功；组3 按原签名预期失败 | 组1/组2 EXIT=0 成功，组3 EXIT=1 预期失败；CI run 51742419919 conclusion=success | ±0 n=3（不外推；组3 为预期失败对照，不计入成功样本） | TEMP 三组独立副本与 venv 对照：非隔离、默认构建隔离、下界以下对照；合并后 main CI 全绿 | pass | evidence/2026-12-25-8-setuptools-floor/ | Verifier/s_000d03hUyxk/2026-12-25 |
| 2026-12-25 | #20 | #23 | a9c2681 | ci | DESKTOP-9VMAUO4/Windows 10 专业版 10.0.19045/rustc 1.91.1 cargo 1.91.1/本地；windows-latest runner/CI | 1 | Rust 核心移植门禁（cargo clippy -D warnings 告警数 + cargo test 通过数）与 Python 基线 pytest 通过数 | clippy 告警 0 条；cargo test 162+7 项全通过；pytest 183 passed | clippy 0 告警 EXIT=0；cargo test 162 passed + 7 passed EXIT=0；pytest 183 passed；CI 改坏看红 run 51760895855 failure → 还原转绿 run 51761265190 success（见 SUMMARY §4） | ±0 n=1（不外推） | 本机 pwsh7 单次全量跑 clippy + test + ruff + pytest；CI 改坏看红 1 次后还原转绿 1 次 | pass | evidence/2026-12-25-20-core-port/ | OrganizerAgent/o_000d3M8C5LF/2026-12-25 |

### 取值约束（spec/00 §4.5，逐字抄录，不得改写）

| 列 | 含义 | 取值约束 |
|---|---|---|
| `date` | 实测日期 | `YYYY-MM-DD` |
| `issue` | 对应 issue | `#<N>` 或 `-` |
| `pr` | 对应 PR | `#<N>` 或 `-` |
| `commit` | 被测 commit | 7–40 位 SHA |
| `profile` | 构建类型 | `debug` / `release` / `ci` |
| `device` | 设备矩阵 | `<机型>/<系统>/<固件或版本>/<连接方式>`，多台用 `；` 分隔 |
| `samples` | 样本次数 | 正整数 |
| `metric` | 被测指标 | 如 `首帧时延`、`帧时间`、`连接成功率` |
| `expected` | 期望或基线值 | 带单位 |
| `actual` | 实测值 | 带单位，指向 `evidence` 目录中的原始输出 |
| `deviation` | 偏差 | `±<值> n=<N>` 或 `P50=<值> P95=<值>`；`n=1` 时必须显式写 `n=1` |
| `scene` | 场景与冷启动 | 如 `同机 A/B/A 三次，冷启动 1 次` |
| `conclusion` | 结论 | `pass` / `fail` / `no-gain` / `not-reproducible` / `excluded` |
| `evidence` | 证据目录 | `evidence/<YYYY-MM-DD>-<issue>-<slug>/` |
| `agent` | 执行者 | `<name>/<session-id>/<YYYY-MM-DD>` |

### 示例占位（非真实数据，落库时替换为实际值）

```
| <YYYY-MM-DD> | <#N> | <#N> | <commit> | <debug|release|ci> | <机型>/<系统>/<固件或版本>/<连接方式> | <N> | <metric> | <expected> | <actual> | <±<值> n=<N> 或 P50=<值> P95=<值>> | <scene> | <pass|fail|no-gain|not-reproducible|excluded> | evidence/<YYYY-MM-DD>-<issue>-<slug>/ | <name>/<session-id>/<YYYY-MM-DD> |
```
