# CHANGELOG

本文件记录产品版本变更；每次版本变更须写版本、日期、变更类型、受影响规则编号、迁移动作（PIPE-VER-002）。

## 2.0.0 - 2026-12-26

### 变更类型

major：Python/CustomTkinter 参考实现全量重写为 Rust + egui/eframe 桌面版，并完成一轮真机缺陷闭环；版本由 `0.1.2` 定版为 `2.0.0`。技术栈与既有实现整体替换，按语义化版本升 major（判定依据 PIPE-VER-001）。

### 主要变更

- **技术栈替换**：核心规则迁入 Rust crate `siungo-core`（清单解析、扫描、主干匹配、计划、执行、报告、配置，纯规则无界面依赖）；桌面界面由 `siungo-photo-moving`（eframe/egui）接入；旧 Python/CustomTkinter 实现与 PyInstaller 打包产物移除。
- **界面与交互**：三态主题（浅色 / 深色 / 跟随系统）、列映射弹窗、未知状态人工确认、会话记忆（工作目录、勾选开关、主题、窗口几何）、后台事件完成后自动重绘、四个页签（搬运清单 / 需要留意 / 摘要 / 日志）、大清单下底部操作栏固定可见。
- **规则与兼容**：文件主干为主匹配键、拍摄时间兜底、歧义与文件占用失败隔离、视频不参与三分类、侧车文件跟随同主群移动、CSV 编码与分隔符自动识别、整理报告 UTF-8 BOM 八列输出。
- **工程与门禁**：Rust workspace 黄金夹具与集成测试、clippy `-D warnings`、资产/隐私门、GitHub Actions CI（lint + test）。

### 受影响规则编号

- 业务仓库产品版本变更；pipeline-spec 规则无变更、不适用，本仓库 `.pipeline/manifest.yaml` `spec_version` 仍为 `2.1.2`。
- 版本与变更记录对应 `PIPE-VER-001`、`PIPE-VER-002`。

### 迁移与兼容

- **下载**：从 GitHub Releases 下载 `v2.0.0` 的 `SiungoPhotoMoving.exe`；Releases 中更早的 `v0.1.x` 是旧 Python 参考实现产物，与本版不对应，请不要使用。也可按 README 从源码构建。
- **配置兼容**：`window_geometry` 采用新编码；旧配置中无法解析的 `window_geometry` 值首次读取时忽略并回退默认窗口几何，不影响其它配置项。其余配置键（`last_work_dir`、`extract_videos`、`fallback_by_time`、`write_report`、`appearance`、`output_dir_names`）沿用既有语义。
- 旧 Python 产物与本版不兼容，不要把旧版 exe 与新版配置混用。

### 变更 issue / PR 列表

- 重写总单：#19（Rust + egui 重写桌面工具）。
- 核心与界面：#20 / PR #23（Rust 核心规则 crate 与黄金夹具）；#21 / PR #26（egui 界面接入核心 crate）；#22 / PR #27（切换 desktop-rust 构建、CI 门禁并移除 Python 实现）；#24 / PR #25（config 畸形边界等价例外登记）。
- 真机测试流程：#29 / PR #30（《真机测试流程》文档与全量 GUI 验收）。
- 缺陷闭环：#31 / PR #38（操作栏固定可见）；#32 / PR #40（自定义表头列映射弹窗与确认/取消路径）；#33 / PR #39（`last_work_dir` 持久化）；#34 / PR #41（`window_geometry` 持久化）；#35 / PR #42（后台任务完成自动重绘）；#36 / PR #43（状态栏陈旧文案复位）；#37 / PR #44（执行后陈旧报告路径清理）。
- 文档：#46 / PR #47（中文 README 与截图按 Rust/egui 版重写）。
- 本单：#48（版本面与文档定版 v2.0.0；PR 号见本单关联 PR）。

### 遗留与已知问题

- #5、#10：分支保护与 L3 强制项未落地（OPEN blocked，分支保护时间窗未到）。
- 其余遗留项均已带上述 issue 号；无未开单遗留项。
