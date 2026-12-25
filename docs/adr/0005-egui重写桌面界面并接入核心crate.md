# egui 重写桌面界面并接入核心 crate

## Status

accepted

> 编号说明：issue #21 计划登记的 ADR 编号是 0004，但 #20 已占用
> `0004-清单文件名带后缀时按前缀剥离匹配.md`，本单顺延为 **0005**。

## Context

#19（Rust + egui 迁移总单）分三段推进：核心规则层先落（#20 `crates/core`），
桌面界面随后在 #21 搬到 egui，打包发布链路归 #22。截至本单开工，桌面界面仍只有
Python customtkinter 实现（`src/siungo_photo_moving/app.py` 775 行 + `theme.py`
428 行），Rust 侧没有 `crates/app`，无法产出 `SiungoPhotoMoving.exe`。

核心 crate（`siungo_core`）已经把选片清单解析、扫描、匹配、计划、执行、报告与会话
状态机收归一处，且按 ADR 0003 的口径：**界面不拥有规则**，只拿 `Snapshot` 画界面、
把动作转发进会话。因此界面迁移是一层对等重写：控件、交互、文案、品牌色与日志口径
对齐 Python 基线，规则判断一律留在 core。

## Decision

新增 workspace 成员 `crates/app`（包名 `siungo-photo-moving`，二进制名
`SiungoPhotoMoving`），用 eframe/egui 实现桌面界面，直接依赖 path 内的
`siungo-core`。

- **线程模型**：UI 线程只跑 egui 事件循环；扫描 / 解析 / 出计划 / 搬运 / 报告全部在
  一条后台 worker 线程里跑，线程内持有自己的 `TaskSession`。UI 经 mpsc channel 转发
  命令（`WorkerCommand`）、接收事件（`UiEvent`）；取消用共享 `Arc<AtomicBool>`；
  进度回传后 `ctx.request_repaint()` 刷新。UI 线程不做长 IO。
- **规则归属**：界面只渲染 `Snapshot`（工作目录、清单、计划、结果、状态映射、报告路径、
  状态文案）并转发动作；能不能点（`can_preview` / `can_run` / `can_report`）由 core
  会话判定，界面不自己判断对错（ADR 0003 口径）。
- **对等清单**：窗口标题与图标、工作目录输入 / 选择、选片清单下拉与浏览、三开关
  （`extract_videos` / `fallback_by_time` / `write_report`）、主题切换
  （light / dark / system）、预览 / 开始搬运 / 取消 / 导出报告 / 打开工作目录、进度条
  与状态文本、四页签（搬运清单 / 需要留意 / 摘要 / 日志）、未识别状态归属弹窗、错误与
  确认弹窗、`rfd` 目录 / 文件对话框，逐项对齐 Python `app.py` / `theme.py`。
- **主题与字体**：品牌色 `ORANGE=#C2410C`、`CREAM=#FAF8F4`、`BROWN=#1A1715` 与
  light/dark 调色板对齐 `theme.py`；CJK 字体走系统字体回退链（微软雅黑 / 宋体 /
  Consolas / Cascadia Mono），**不打包字体**。
- **日志**：每次运行写 `%APPDATA%\SiungoPhotoMoving\logs\%Y%m%d_%H%M%S%.log`，
  行格式 `时间 [级别] name: message`；另留内存环形缓冲供「日志」页签回显。

## Considered Options

- **保留 customtkinter，只把核心换 Rust**：否决。需要 PyO3 / 双工具链打通 Python 进程
  调 Rust 规则层，违背 Owner 选定 egui 的方向，也消不掉 1203 行界面代码的维护负担。
- **iced / Slint / Tauri**：#19 总单已排除（Tauri 要内嵌 Web 运行时，与本工具单文件、
  离线、轻量的目标不符）。
- **渲染后端选 wgpu（DX12 / WARP）**：备选。eframe 0.33 默认编译 glow 与 wgpu 两个
  后端；本机实测激活 **glow（OpenGL）**：release 产物导入 `OPENGL32.dll`，未导入
  DXGI / D3D12 / DXCore 等 wgpu 图形 DLL。若后续本机或 CI 环境 OpenGL 不可用，再切
  wgpu 后端并在本 ADR 补记原因。
- **版本取 crates.io 最新稳定**：受本机工具链约束降级。本机 rustc 1.91.1 / cargo 1.91.1；
  egui / eframe 0.34 起要求更高 MSRV（0.34 需 1.92、0.36+ 需 1.95），本机编译不过。
  最终锁定 **eframe / egui / egui_extras 0.33.3**（MSRV 1.85 / 1.88 一档，兼容
  1.91.1），`rfd` 0.17.2、`image` 0.25.10。版本随工具链升级再跟进。

## PoC 实测结论（本机，release 构建）

- 窗口可起：连续 5 次冷启动，`MainWindowTitle` 均为
  `选片整理 · Siungo Photo Moving v0.1.2`，进程 `Responding=True`。
- 冷启动到主窗口响应：n=5，P50 = 769.2 ms（min 753.8 ms，max 1172.1 ms），口径为
  从进程启动到能读到非空窗口标题的毫秒数。
- 产物体积 n=1：`SiungoPhotoMoving.exe` 15,533,751 字节（约 14.81 MiB）；同目录无
  随附 DLL，导入项全部为 Windows 系统 DLL（含 `OPENGL32.dll`，glow 后端）。
- 中文渲染 / 系统字体 / 文件对话框：字体链从系统目录加载，缺字体即跳过回退 egui 默认；
  对话框用 `rfd` 调原生目录 / 文件选择器。自动点击受执行环境限制未能逐条回放人工路径，
  未覆盖步骤记入本单证据 SUMMARY 的「未覆盖与不确定」。

## Consequences

- 新增 `crates/app` 与本 ADR；`crates/core` 规则代码、Python 源码与测试、`pyproject.toml`、
  `build.ps1`、README、`.pipeline/manifest.yaml`、`.github/` 均不改。
- 回滚：本单只新增 app crate、ADR 与本地证据，`git revert` 即回到 Python 界面；main 的
  Python 版发布链路不受影响。
- 代价一：界面与 core 之间多一层命令 / 事件转发，快照在每次事件后复制一份到 UI 侧。
- 代价二：egui 主题还原度与 customtkinter 原生控件存在视觉差异，品牌色与文案语义不变，
  细节观感在后续迭代微调。
- 后续纪律：新增规则仍归 core，界面只画快照、转发动作；不引入 tokio / async；不打包
  字体；不改品牌色 / 文案 / 配置字段语义。
