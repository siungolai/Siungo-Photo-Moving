# CHANGELOG

本文件记录产品版本变更；每次版本变更须写版本、日期、变更类型、受影响规则编号、迁移动作（PIPE-VER-002）。

## 2.1.3 - 2027-01-02

### 变更类型

patch：缺陷修复与诊断可观测性加固（#86 更新助手隐藏 conhost 不符合项；#94 日志落盘失败页签告警；#95 app_data_dir 可写探测回退；#96 搬运失败详情补失败阶段与目标路径；#100 等宽字体回退指向未登记名导致日志页签 panic；#101 logs 子目录被拒写时回退 exe 旁日志目录；#104 等宽回退链末尾追加已登记 CJK 族兜底；#102 探测文件名加 pid + 进程内原子计数，含生产代码改动；#93/#108/#110 为文档/注释口径同步收尾；#114 补齐 CHANGELOG 未发布段漏记），向后兼容，无新增用户功能或破坏性变更，按语义化版本升 patch（判定依据 PIPE-VER-001）。版本 `2.1.2` → `2.1.3`。

### 主要变更

- **更新助手由 `powershell.exe` 改为 `wscript.exe` + VBScript**（#86）：`siungo-core` `build_replace_script` 生成 UTF-16 VBScript 替换脚本（等旧 PID 退出 → old→backup → new→old → 失败回滚 backup→old → 可见重启新 exe）；`siungo-photo-moving` `prepare_replace` 写 `.vbs`（UTF-16 LE BOM），`launch_helper` 以 `wscript.exe //B //Nologo` 拉起。wscript 是 Windows GUI 子系统脚本宿主，不分配控制台、不派生 conhost；旧 powershell 为控制台子进程，即便 `CREATE_NO_WINDOW` 仍挂隐藏 conhost，真机复验不符合「无 conhost.exe、无控制台黑框」口径。
- **搬运失败详情补充失败阶段与目标路径**（#96）：`executor.rs` 两处 `Outcome::Failed` 分支 detail 改为 `创建目标目录失败（<父目录>）：OSError: <详情>` / `移动文件失败（→ <目标>）：OSError: <详情>`，失败记录行可区分建目录与搬运阶段并定位目标路径；搬运行为、`Outcome` 分类、冲突文案与提示行格式不变。
- **`app_data_dir` 候选判定增加可写探测**（#95）：`siungo-core` `app_data_dir_with` 在 `create_dir_all` 成功后再创建唯一名临时探测文件验证可写；`%APPDATA%` 目录已存在但不可写时继续回退 exe 目录 `.SiungoPhotoMoving`，全部候选不可写仍返回最后候选、不抛异常。候选顺序、目录名与配置格式不变。
- **日志落盘失败在「日志」页签明确提示**（#94）：`logging::init` 返回带 `path` 与 `error` 的 `LogInit` 结构体，把目录创建 / 文件创建失败的 `io::Error` 转成可读原因；`SiungoApp` 增加 `log_error` 字段；「日志」页签抽出纯函数 `log_header_line`，未落盘时显示「本次运行日志未能写入文件：<原因>」，内存缓冲照常回显，不弹窗、不阻塞启动。
- **等宽字体回退不再指向未登记名，避免日志页签 panic**（#100）：`fonts.rs` 候选表按 `consola.ttf` → `consolas.ttf` → `cascadiamono.ttf` 依次尝试，Consolas 改用本机真实存在文件名；某一字族一个本机字体都没登记时不再回填 `Monospace`/`Proportional` 占位名，也不覆盖 egui 默认内置族链，消除 `epaint` `No font data found for "Monospace"` panic。未打包字体、不改界面布局与其它页签行为。
- **logs 子目录被拒写时回退 exe 旁日志目录**（#101 / PR #106）：`siungo-core` `log_dir_with_probe` 对 APPDATA `SiungoPhotoMoving\logs` 与 exe 旁隐藏目录 `.<APP_NAME>\logs` 两个候选做可写探测；主候选 logs 子目录不可写时回退兜底隐藏目录，两处都不可写仍交出最后一个（兜底）候选路径、由调用方容忍写失败，不抛异常。日志落点候选顺序、目录名与配置格式不变。
- **等宽回退链末尾追加已登记 CJK 族兜底**（#104 / PR #107）：`fonts.rs` `mono_chain` 在等宽候选之后，从 body/heading 已登记族名中追加未重复的 CJK 族到链尾，只引用已写入 font_data 的族名、不引用未登记名；等宽候选全缺时返回空链、保留 egui 默认内置族链，修复日志页签中文豆腐块。未打包字体、不改界面布局与其它页签行为。
- **探测文件名加 pid + 进程内原子计数，避免并发探测碰撞**（#102 / PR #109）：`siungo-core` `probe_file_name()` 生成 `.write-probe-<pid>-<原子计数>` 唯一名（`AtomicU64` 进程内自增），替代仅带 pid 的探测名；同进程多线程并发探测同一新目录时不再同名碰撞，探测后不留临时文件。本单另校正《真机测试流程》executor 行号指针。
- **文档/注释口径同步（收尾）**：#93 / PR #105 同步 #86 助手改 wscript/VBScript 后 ADR-0006 与《真机测试流程》证据小节口径（`.ps1`/`powershell.exe` → `.vbs`/`wscript.exe //B //Nologo`）；#108 / PR #111 校正 `log_dir_with_probe` 兜底候选注释措辞为「最后一个（兜底）候选路径」；#110 / PR #112 校正《真机测试流程》散文中 executor.rs 行号指针。三者均为文档/注释改动，无行为变更。
- **发布版本面**（#115 / PR 见本单关联 PR）：`Cargo.toml`/`Cargo.lock` 升至 `2.1.3`；README/README.en/真机测试流程版本口径同步；`is_newer_matrix` 补充 `2.1.2 → v2.1.3` 等断言；合并后人工构建 Windows release exe 并发布 `v2.1.3` GitHub Release。

### 受影响规则编号

- 业务仓库产品版本变更；pipeline-spec 规则无变更、不适用，本仓库 `.pipeline/manifest.yaml` `spec_version` 仍为 `2.1.2`。
- 版本与变更记录对应 `PIPE-VER-001`、`PIPE-VER-002`；证据行按 `PIPE-EVID-003`/`PIPE-EVID-004` 落盘。

### 迁移与兼容

- **下载**：从 GitHub Releases 下载 `v2.1.3` 的 `SiungoPhotoMoving.exe`；已装旧版且 `auto_update` 开启的用户可由自动更新识别 `2.1.3` 并确认后整包替换。Releases 中更早的 `v0.1.x` 是旧 Python 参考实现产物，与本版不对应。
- **配置与数据**：配置键、报告格式、搬运行为与自动更新链路向后兼容，无需迁移；替换脚本由 `.ps1` 改为 `.vbs`，临时目录残留旧 `.ps1` 不影响功能；`auto_update` 默认开启语义不变。

### 变更 issue / PR 列表

- 缺陷修复：#86（更新助手 wscript/VBScript 无 conhost 真机复验；PR 号见本单关联 PR）。
- 诊断文案：#96（搬运失败详情补失败阶段与目标路径；PR 号见本单关联 PR）。
- 缺陷修复：#95（`app_data_dir` 可写探测，APPDATA 不可写时回退 exe 目录；PR 号见本单关联 PR）。
- 缺陷修复：#94（日志落盘失败在「日志」页签告警；PR 号见本单关联 PR）。
- 缺陷修复：#100（等宽字体回退指向未登记名，切「日志」页签 panic `No font data found for "Monospace"`；PR 号见本单关联 PR）。
- 缺陷修复：#101 / PR #106（logs 子目录被拒写时回退 exe 旁 `.<APP_NAME>\logs`）。
- 缺陷修复：#104 / PR #107（等宽回退链末尾追加已登记 CJK 族兜底，修复日志页签中文豆腐块）。
- 收尾项：#102 / PR #109（探测文件名加 pid + 进程内原子计数；校正 executor 行号指针）。
- 收尾项：#93 / PR #105（同步 wscript/VBScript 后 ADR-0006 与《真机测试流程》文档口径）。
- 收尾项：#108 / PR #111（校正日志目录兜底候选注释措辞）。
- 收尾项：#110 / PR #112（校正《真机测试流程》散文 executor.rs 行号指针）。
- 文档补漏：#114 / PR #116（补齐 CHANGELOG 未发布段漏记 #101/#104 与收尾项）。
- 本单：#115 / PR 见本单关联 PR（版本面与文档定版 v2.1.3；合并后人工构建并发布 Windows release）。

### 遗留与已知问题

- #10、#5：分支保护与 L3 强制项未落地（OPEN blocked）。

## 2.1.2 - 2026-12-30

### 变更类型

patch：缺陷修复（#84/#85 发布版 exe 控制台子系统 / 更新助手黑框），向后兼容，无新增用户功能或破坏性变更，按语义化版本升 patch（判定依据 PIPE-VER-001）。版本 `2.1.1` → `2.1.2`。

### 主要变更

- **发布版 exe 改为 Windows GUI 子系统，更新助手不再弹控制台黑框**（#84/PR #85）：`main.rs` 声明 release 构建 `windows_subsystem = "windows"`；`update_ui.rs` 的 `launch_helper` 为 `powershell.exe` 追加 `CREATE_NO_WINDOW`（0x08000000）。
- **发布版本面**（#89）：`Cargo.toml`/`Cargo.lock` 升至 `2.1.2`；README/README.en/真机测试流程 M8 版本口径同步；`is_newer_matrix` 补充 `2.1.1 → v2.1.2` 等断言；合并后人工构建 Windows release exe 并发布 `v2.1.2` GitHub Release。

### 受影响规则编号

- 业务仓库产品版本变更；pipeline-spec 规则无变更、不适用，本仓库 `.pipeline/manifest.yaml` `spec_version` 仍为 `2.1.2`。
- 版本与变更记录对应 `PIPE-VER-001`、`PIPE-VER-002`；证据行按 `PIPE-EVID-003`/`PIPE-EVID-004` 落盘。

### 迁移与兼容

- **下载**：从 GitHub Releases 下载 `v2.1.2` 的 `SiungoPhotoMoving.exe`；已装 `v2.1.1` 且 `auto_update` 开启的用户可由自动更新识别 `2.1.2` 并确认后整包替换为 GUI 子系统 exe。Releases 中更早的 `v0.1.x` 是旧 Python 参考实现产物，与本版不对应。
- **配置与数据**：配置键、报告格式、搬运行为向后兼容，无需迁移；`auto_update` 默认开启语义不变。
- **不重发 v2.1.1**：依据 #87 Owner 决策（2026-12-30）：原地重发同版本不会触发已装 v2.1.1 用户的自动更新，且需删除重建已发布 tag/Release，风险与成本高于补丁版本；v2.1.1 的 tag/Release 保持原状，本补丁版携带 GUI 子系统修复。

### 变更 issue / PR 列表

- 缺陷修复：#84 / PR #85（发布版 exe 控制台子系统 / 更新助手黑框）。
- 决策记录：#87（不重发 v2.1.1，改发 v2.1.2 补丁版）。
- 本单：#89 / PR #91（版本面与文档定版 v2.1.2、构建并发布 Windows release）。

### 遗留与已知问题

- #86：合并后真机在线复验自动更新替换助手无控制台黑框（OPEN）。
- #10、#5：分支保护与 L3 强制项未落地（OPEN blocked）。

## 2.1.1 - 2026-12-30

### 变更类型

patch：缺陷修复与性能/重构优化（#65/#69 为 P1 缺陷修复，#66/#67/#68 为扫描、计划与日志性能改进），向后兼容，无新增用户功能或破坏性变更，按语义化版本升 patch（判定依据 PIPE-VER-001）。版本 `2.1.0` → `2.1.1`。

### 主要变更

- **时间兜底不再抢占后缀已认领主干**（#65/PR #70）：`siungo-core` 匹配器 `time_index` 排除条件追加 `by_stem_suffix`，修复按拍摄时间兜底时可能抢占其他主干后缀文件的问题。
- **扫描阶段单次 stat 与归一化复用**（#66/PR #71）：`scanner.rs` 用 `file_type()` 复用元数据、`make_asset` 复用 stem/ext；本地基准 scan P50 536.40 → 271.64 ms（−49.4%）。
- **首次计划按目录就绪集合跳过逐文件 stat**（#67/PR #74）：`planner.rs` 按分类目录各一次 `path_is_dir` 下传就绪集合，目标目录不存在时不再逐文件 `path_exists`；本地基准 build_plan P50 255.413 → 59.288 ms（−76.8%）。
- **日志去除逐行 fsync，滚动缓冲改 O(1) VecDeque**（#68/PR #73）：`logging.rs` 删除每行 `sync_all`，`LogBuffer` 改为 `Arc<Mutex<VecDeque<String>>>` + `pop_front()`。
- **「需要留意」页签提示行加入滚动区**（#69/PR #75）：`app.rs` 抽取 `render_issue_lines_with_scroll`，提示行（含执行失败记录分支）使用 `ScrollArea::vertical().max_height(plan_table_max_height(...))`，80+ 条提示时不再把底部操作栏挤出窗口。
- **发布版本面**（#77）：`Cargo.toml`/`Cargo.lock` 升至 `2.1.1`；README/README.en/真机测试流程 M8 版本口径同步；`is_newer_matrix` 补充 `2.1.0 → v2.1.1` 等断言；发布 Windows release exe 与 `v2.1.1` GitHub Release。
- **真实 HTTPS 更新检查/下载显式选择 NativeTls**（#79/PR #80）：`update.rs` 两处 ureq 请求显式配置 `TlsProvider::NativeTls`，修复真实 GitHub 更新源因 `ureq` 默认 `Rustls` provider 未启用 `rustls` feature 而报 TLS 错误的问题（v2.1.0→v2.1.1 自动更新可在真实源工作）。

### 受影响规则编号

- 业务仓库产品版本变更；pipeline-spec 规则无变更、不适用，本仓库 `.pipeline/manifest.yaml` `spec_version` 仍为 `2.1.2`。
- 版本与变更记录对应 `PIPE-VER-001`、`PIPE-VER-002`；证据行按 `PIPE-EVID-003`/`PIPE-EVID-004` 落盘。

### 迁移与兼容

- **下载**：从 GitHub Releases 下载 `v2.1.1` 的 `SiungoPhotoMoving.exe`；已装 `v2.1.0` 且 `auto_update` 开启的用户可由自动更新识别 `2.1.1` 并确认后整包替换。Releases 中更早的 `v0.1.x` 是旧 Python 参考实现产物，与本版不对应。
- **配置与数据**：配置键、报告格式、搬运行为均向后兼容，无需迁移；`auto_update` 默认开启语义不变。
- **更新源**：默认 GitHub Releases latest；`SIUNGO_UPDATE_FEED_URL` 仍仅供测试覆盖。

### 变更 issue / PR 列表

- 缺陷修复：#65 / PR #70（时间兜底抢占后缀已认领主干）、#69 / PR #75（「需要留意」页签滚动区，操作栏保持可见）、#79 / PR #80（真实 HTTPS 更新检查/下载显式选择 NativeTls）。
- 性能/重构：#66 / PR #71（扫描单次 stat）、#67 / PR #74（计划目录就绪集合）、#68 / PR #73（日志去 fsync / VecDeque）。
- 本单：#77（版本面与文档定版 v2.1.1、构建并发布 Windows release；PR 号见本单关联 PR）。

### 遗留与已知问题

- #72：#66 引入的文档行号偏移（OPEN，st/intake）。
- #76：#69 失败记录分支与空提示状态回归用例补充（OPEN，st/intake）。
- #50 / open PR #62：README.en 全量版本口径同步（OPEN）。
- #10、#5：分支保护与 L3 强制项未落地（OPEN blocked）。

## 2.1.0 - 2026-12-27

### 变更类型

minor：新增向后兼容的自动更新能力（启动异步检查 → 用户确认 → 整包校验替换重启）；既有使用方式不破坏，按语义化版本升 minor（判定依据 PIPE-VER-001）。版本 `2.0.0` → `2.1.0`。

### 主要变更

- **core 更新规则模块**（#53/PR #57）：版本比较、Release 响应解析、网络检查、流式下载与 SHA-256 校验、替换脚本生成；默认更新源 GitHub Releases latest，`SIUNGO_UPDATE_FEED_URL` 可覆盖为本地测试源。
- **app 更新线程 / 状态机 / 弹窗 / 自替换重启**（#54/PR #60）：独立更新线程、事件状态机、可用更新弹窗、下载进度与校验失败分支、`.new` / `.old` 备份与替换助手、启动 3 秒延迟检查与 60 秒手动防抖。
- **`auto_update` 默认开启**（#58/PR #59 先改为关闭；#56 依据真机 E2E EVIDENCE 行转正为默认开启）：缺键与非布尔值回退 `true` 并记告警，显式 `false` 仍可关闭。
- **文档与真机测试流程**（#55/PR #61）：ADR-0006、README、真机测试流程 M8 用例口径同步。

### 受影响规则编号

- 业务仓库产品版本变更；pipeline-spec 规则无变更、不适用，本仓库 `.pipeline/manifest.yaml` `spec_version` 仍为 `2.1.2`。
- 版本与变更记录对应 `PIPE-VER-001`、`PIPE-VER-002`；`auto_update` 默认值转正依据真机 E2E EVIDENCE 行（PIPE-FLAG-002），见 `evidence/2026-12-27-56-release-v2.1.0/SUMMARY.md`。

### 迁移与兼容

- **下载**：从 GitHub Releases 下载 `v2.1.0` 的 `SiungoPhotoMoving.exe`；Releases 中更早的 `v0.1.x` 是旧 Python 参考实现产物，与本版不对应，请不要使用。也可按 README 从源码构建。
- **配置兼容**：升级后自动检查默认开启；旧配置缺 `auto_update` 键按开启处理；配置里显式 `auto_update: false` 仍保持关闭。非布尔值（字符串 / 数字 / `null` / 数组 / 对象）回退开启并记一条告警日志。
- **替换链路**：校验通过后写 `SiungoPhotoMoving.exe.new`，替换脚本换入并重启，旧 exe 备份为 `SiungoPhotoMoving.exe.old`；目录不可写、摘要不符、助手拉起失败等失败分支弹窗给出原因、已校验文件绝对路径与手动下载地址（Releases 页）。
- 更新源默认 GitHub Releases latest；`SIUNGO_UPDATE_FEED_URL` 仅供测试覆盖。

### 变更 issue / PR 列表

- 总单：#52（自动更新能力总单）。
- 核心规则：#53 / PR #57（core 更新规则模块）。
- 界面接入：#54 / PR #60（app 更新线程、状态机、弹窗与自替换重启）。
- 默认值修正：#58 / PR #59（`auto_update` 先改为关闭并同步单测夹具）。
- 文档：#55 / PR #61（README、真机测试流程 M8、ADR-0006）。
- 本单：#56（版本面与文档定版 v2.1.0、`auto_update` 默认值转正；PR 号见本单关联 PR）。

### 遗留与已知问题

- #5、#10：分支保护与 L3 强制项未落地（OPEN blocked，分支保护时间窗未到）。
- #50：OPEN。
- `README.en.md` 未随本版同步。
- 替换重启链路以本地 mock 源两轮自替换实测为准；未在真机在线 GitHub 源复测。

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
