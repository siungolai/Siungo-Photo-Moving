# 选片整理 · Siungo Photo Moving

依据一份 CSV 选片清单，把一次拍摄的素材按「精修 / 保留 / 不保留」三类搬到对应文件夹的 Windows 桌面工具。

全程**只搬运，不删除、不覆盖**；执行前一定先给预览。

![界面 · 日间](docs/images/screenshot-light.png)

---

## 它做什么

1. 读一份选片清单（CSV）
2. 扫描**工作目录**与 `待分类/` 两层里的素材
3. 按「文件主干」把素材对到清单行（`IMG_0001.JPG` 与 `IMG_0001.ARW` 是同一个主干）
4. 把素材搬到 `精修/`、`保留/`、`不保留/`；视频可选搬到 `视频/`

## 它不做什么

- 不判断照片好不好看——清单是分类的唯一权威来源
- 不读 EXIF、不改文件名、不转格式
- 不删除任何东西

---

## 快速开始

### 方式一：下载 exe

1. 从 Releases 下载 `SiungoPhotoMoving.exe`
2. 把它放进本次拍摄的工作目录（与 `待分类/` 同级）
3. 双击运行

### 方式二：从源码运行

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -e ".[dev]"
.\.venv\Scripts\python.exe -m siungo_photo_moving
```

---

## 工作目录长什么样

```text
某次拍摄/
├─ SiungoPhotoMoving.exe      ← 程序
├─ 2026.05.01_选片清单.csv     ← 选片清单（放这里，或放 待分类/）
├─ 待分类/                     ← 还没整理的素材
│  ├─ IMG_0001.JPG
│  ├─ IMG_0001.ARW
│  └─ …
├─ 视频/                       ← 视频（可以一开始就存在）
└─ 运行之后出现：精修/  保留/  不保留/
```

素材放在**工作目录这一层**或 `待分类/` 里都能被认出来，两层都会扫。

---

## 选片清单的格式

最少两列：

| 文件名 | 状态 |
| --- | --- |
| IMG_0001.JPG | 精修 |
| IMG_0002.JPG | 保留 |

- **文件名**：只取「文件主干」——去掉扩展名。清单里写 `.JPG` 就够了，磁盘上的 `.ARW` 会跟着一起走。
- **状态**：`精修` / `保留` / `不保留`。
- 可选列：`拍摄时间`、`留言`。

### 认可的状态写法

忽略大小写与首尾空白。

| 分类 | 认可的写法 |
| --- | --- |
| 精修 | 精修、精修片、需精修、修图、需要精修、后期、后期处理、retouch、retouched、edit、edited、select、selected |
| 保留 | 保留、留、留存、保留片、通过、keep、kept、pass、passed、yes、ok |
| 不保留 | 不保留、不保留片、删除、删、否、不要、弃、淘汰、废片、废、no、del、delete、deleted、reject、rejected、ng、`-`、`--`、`—`、`×`、`/` |

**清单里出现程序不认识的状态取值时（例如「待定」），程序会停下来让你用下拉指定它属于哪一类，绝不自己猜。**

### 表头容错

- 列名可以换说法：`文件名` / `文件名称` / `名称` / `File` / `filename`…；`状态` / `标记` / `分类` / `Status`…
- 都不认识时会弹出列映射，让你手动指定哪一列是文件名、哪一列是状态
- 编码自动识别：UTF-8(BOM) → UTF-8 → GB18030（Excel 另存的中文 CSV 也能直接用）
- 分隔符自动识别：`,` / Tab / `;`
- 没有表头 → 报错停止，不做猜测

---

## 分类规则

| 情形 | 去向 |
| --- | --- |
| 清单里写 `精修` | `精修/` |
| 清单里写 `保留` | `保留/` |
| 清单里写 `不保留` | `不保留/` |
| 清单里**完全没提到**的素材 | `不保留/` |
| 视频（MP4 等） | 勾选时进 `视频/`，不勾选就留在原地 |

**视频不参与三分类**——即使清单里出现了某个 MP4 的行，视频也只进 `视频/`。

---

## 安全约定

- **只搬运**：任何情况下都不会删除文件
- **不覆盖**：目标已有同名文件就跳过并记录，不覆盖、不自动改名
- **先预览**：不动手之前先给你一份「哪个文件去哪个文件夹」的完整清单
- **可取消**：搬运途中随时能停，已搬完的保持已搬完
- **幂等**：重复运行同一份清单不会产生副本，已就位的会报「已在目标位置」
- **可逆**：把三个分类文件夹里的文件搬回 `待分类/`，就等于撤销
- **单个失败不中断**：某个文件被看图软件占用、无权限或路径过长时，记录后继续处理其余文件

---

## 界面

- **工作目录 / 选片清单**：选好目录后自动在该目录与 `待分类/` 两层里找 CSV；只有一份就直接选中，多份会让你在列表里挑
- **搬运清单**：每行显示 分类 / 文件主干 / 文件 / 去向
- **需要留意**：未匹配行、拍摄时间无法识别、拍摄时间歧义、重名跳过、留在原地
- **摘要**：分类计数、预计体积、执行结果
- **日志**：本次运行的全部动作
- **日间 / 夜间双主题**

![界面 · 夜间](docs/images/screenshot-dark.png)

![执行结果](docs/images/screenshot-result.png)

---

## 支持的文件类型

| 类别 | 扩展名 |
| --- | --- |
| 图片 | `jpg` `jpeg` `png` `tif` `tiff` `bmp` `gif` `webp` `heic` `heif` |
| RAW | `arw` `srf` `sr2` `cr2` `cr3` `crw` `nef` `nrw` `dng` `raf` `orf` `rw2` `raw` `srw` `pef` `3fr` `iiq` `rwl` |
| 视频 | `mp4` `mov` `mts` `m2ts` `avi` `mkv` `insv` `mxf` |
| 侧车文件 | `xmp` `aae` `dop` `pp3` `thm` `lrv`（跟随同主群一起移动） |

**其它文件——清单、报告、程序本体 exe、说明文档——一律不会被动。**

---

## 整理报告

默认**不写**。想要的话有两种方式：

- 在界面勾选「搬运后写出整理报告」
- 或者随时点「导出报告」

报告是 UTF-8-BOM 的 CSV（Excel 双击打开不乱码），逐行记录：序号 / 文件主干 / 分类 / 原文件名 / 原路径 / 目标路径 / 结果 / 说明。

---

## 日志与配置

| 内容 | 位置 |
| --- | --- |
| 日志 | `%APPDATA%\SiungoPhotoMoving\logs\时间戳.log` |
| 配置 | `%APPDATA%\SiungoPhotoMoving\config.json` |

配置里存的是：上次工作目录、视频勾选、拍摄时间兜底开关、报告开关、主题、窗口大小。

---

## 常见问题

**清单里的文件名和磁盘上的对不上怎么办？**

程序先用「文件主干」匹配。主干对不上时，如果勾了「文件名对不上时用拍摄时间兜底」，会拿清单里的 `拍摄时间` 和文件的最后修改时间比对；**一次命中多个就判为歧义、保持原状、交你确认，绝不错分**。清单里有好几行的拍摄时间撞在同一秒时同样判为歧义。清单里那一格的写法程序认不出来时（例如带毫秒），这一行会报「拍摄时间无法识别」，而不是让你以为素材不见了。

**第二次运行会把文件又搬一遍吗？**

不会。已就位的文件会报「已在目标位置」并跳过。如果在别处发现了同一个主干的文件，会把它搬到正确的分类文件夹（仍是搬运，仍可逆）。

**为什么 `不保留/` 里的文件还占磁盘？**

这是刻意的——本工具永不删除。确认无误后请自己清理 `不保留/`。

**被杀毒软件拦了？**

PyInstaller 单文件 exe 的常见误报。可以从源码运行，或对该文件加白名单。

**Excel 另存的 CSV 打开是乱码？**

程序会自动尝试 UTF-8 / GB18030，一般不用管。若仍然失败，用记事本另存为 UTF-8。

**中文路径能用吗？**

能。程序对 Windows 长路径（超过 260 字符）做了处理。

---

## 设计取舍

- **为什么做成单文件 exe**：交付对象是不装 Python 的机器，「复制到客户文件夹里双击」这个动作最不容易出错。
- **为什么用 CustomTkinter 而不是 Qt**：MIT 许可对开源最省心，体积从 100MB+ 降到 30MB 上下，而这个工具只需要表格 + 按钮 + 进度条。
- **为什么用「文件主干」而不是「拍摄时间」做主匹配键**：实测一份 181 行的清单里有 12 组同秒时间戳，秒级精度不足以区分；主干是唯一且 100% 命中的。详见 `docs/adr/0001-文件主干为唯一匹配键.md`。
- **为什么视频不参与三分类**：选片清单表达的是对照片的精修/保留意图，视频没有对应概念。
- **为什么不打包字体**：避免 exe 体积膨胀与字体授权问题；标题优先用系统已装的思源宋体 / Noto Serif SC，缺失则回退微软雅黑。

更细的决策记录在 `CONTEXT.md`（术语表）与 `docs/adr/`。

---

## 开发

```text
src/siungo_photo_moving/
├─ domain.py       领域模型与纯规则（无 I/O）
├─ layout.py       工作目录的形状：哪些是输入/输出、清单去哪找（纯计算）
├─ csv_reader.py   选片清单解析
├─ scanner.py      扫描与「同主群」归并，产出可传值的快照
├─ matcher.py      匹配：主干优先、时间兜底、歧义不猜
├─ planner.py      生成搬运计划（预览）
├─ executor.py     执行搬运
├─ reporter.py     整理报告与摘要
├─ workflow.py     把「扫描快照 + 选片清单」凑成一次任务
├─ session.py      一次整理任务的状态与迁移
├─ config.py       配置存取（唯一做「字符串 ↔ 分类」适配的地方）
├─ paths.py        Windows 长路径：文件系统访问一律过它
├─ theme.py        品牌配色与日夜主题
└─ app.py          图形界面
```

`session.py` 拥有「一次整理任务的状态」——换清单、改开关、预览、问未识别状态的归属、执行、导出报告；界面只把它的快照画出来、把动作转发进去。`layout.py` 拥有「工作目录的形状」——待分类在哪、三个分类文件夹叫什么、选片清单去哪找，别处一律问它。规则收在各自的 module 里，所以这两处不用开界面就能测。为什么这样分、以及哪些规则不许绕过，见 `docs/adr/0003-界面不拥有规则.md`。

```powershell
python -m venv .venv
.\.venv\Scripts\python.exe -m pip install -e ".[dev]"

# 跑测试
.\.venv\Scripts\python.exe -m pytest -q

# 跑 lint
.\.venv\Scripts\python.exe -m ruff check src tests tools

# 直接运行（不开 exe）
.\.venv\Scripts\python.exe -m siungo_photo_moving
```

Rust 核心规则库 `siungo-core`（阶段 PA，见 `crates/core/` 与 issue #20；Python 实现仍是当前交付物，Rust crate 是逐模块对齐的核心规则库，界面与切换见 #21 / #22）：

```text
crates/core/
├─ src/           13 个模块逐模块对齐 Python（errors / domain / layout / paths / config / csv_reader /
│                 scanner / matcher / planner / executor / reporter / workflow / session）
├─ fixtures/      Python 参考实现生成的黄金夹具（gen_fixtures.py + 7 个 JSON + csv/，契约见 fixtures/README.md）
└─ tests/         golden_fixtures.rs：只读夹具，运行时不依赖 Python
```

```powershell
# Rust lint（需要稳定版 Rust 工具链 + clippy 组件）
cargo clippy --workspace --all-targets --locked -- -D warnings

# Rust 测试（模块单测 + 黄金夹具集成测试）
cargo test --workspace --locked

# 重新生成黄金夹具（需要 Python 参考实现；输出应与仓库内夹具逐字节一致）
py -3.10 crates/core/fixtures/gen_fixtures.py
```

### 打包

```powershell
powershell -ExecutionPolicy Bypass -File build.ps1
```

产物：`dist\SiungoPhotoMoving.exe`。

`build.ps1` 会先跑测试与 lint、再生成图标、最后调 PyInstaller。加 `-Clean` 清掉旧产物，加 `-SkipTests` 跳过测试（lint 仍然会跑）。

重新生成应用图标：

```powershell
.\.venv\Scripts\python.exe tools\make_icon.py
```

---

## 许可

[MITNC-1.0](LICENSE)
