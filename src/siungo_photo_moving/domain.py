"""领域模型：本项目的语言（见 CONTEXT.md）在代码里的落点。

这里只有数据结构与纯规则，不含任何 I/O、界面或第三方依赖。
"""

from __future__ import annotations

import enum
from dataclasses import dataclass, field
from pathlib import Path

# ---------------------------------------------------------------- 常量

INBOX_DIR_NAME = "待分类"
VIDEO_DIR_NAME = "视频"
DEFAULT_OUTPUT_DIR_NAMES = {
    "精修": "精修",
    "保留": "保留",
    "不保留": "不保留",
    "视频": "视频",
}

#: 被当作视频的扩展名。需求只点名 MP4，这里顺带覆盖常见机型。
VIDEO_EXTENSIONS = frozenset(
    {".mp4", ".mov", ".mts", ".m2ts", ".avi", ".mkv", ".insv", ".mxf"}
)

#: 常规图片。
IMAGE_EXTENSIONS = frozenset(
    {".jpg", ".jpeg", ".png", ".tif", ".tiff", ".bmp", ".gif", ".webp", ".heic", ".heif"}
)

#: 各家相机的 RAW。
RAW_EXTENSIONS = frozenset(
    {
        ".arw", ".srf", ".sr2", ".cr2", ".cr3", ".crw", ".nef", ".nrw", ".dng",
        ".raf", ".orf", ".rw2", ".raw", ".srw", ".pef", ".3fr", ".iiq", ".rwl",
    }
)

#: 会被整理的对象 = 图片 + RAW + 视频。其余文件（清单、报告、程序本体）一律不动。
MEDIA_EXTENSIONS = IMAGE_EXTENSIONS | RAW_EXTENSIONS | VIDEO_EXTENSIONS

#: 侧车文件：本身不是素材，但跟随同主群的素材一起搬。
SIDECAR_EXTENSIONS = frozenset({".xmp", ".aae", ".dop", ".pp3", ".thm", ".lrv"})

CSV_EXTENSION = ".csv"


def normalise_stem(name: str) -> str:
    """把任意文件名归一成「文件主干」：去掉最后一个扩展名、去空白、转大写。

    匹配键在本项目中忽略扩展名与大小写（见 ADR-0001）。
    """
    text = (name or "").strip()
    if not text:
        return ""
    return Path(text).stem.strip().upper()


def is_video_name(name: str) -> bool:
    return Path(name).suffix.lower() in VIDEO_EXTENSIONS


# ---------------------------------------------------------------- 枚举


class Category(str, enum.Enum):
    """三分类 + 视频。值是文件夹默认名，也是界面展示名。"""

    RETOUCH = "精修"
    KEEP = "保留"
    REJECT = "不保留"
    VIDEO = "视频"

    @property
    def is_classification(self) -> bool:
        """视频不参与三分类。"""
        return self is not Category.VIDEO


class Outcome(str, enum.Enum):
    MOVED = "已移动"
    ALREADY_PLACED = "已在目标位置"
    CONFLICT = "目标同名，跳过"
    LEFT_IN_PLACE = "留在原地"
    AMBIGUOUS = "歧义，需人工确认"
    UNMATCHED = "清单有行、未见素材"
    TIME_UNREADABLE = "拍摄时间无法识别"
    NOTED = "提示"
    FAILED = "失败"


# ---------------------------------------------------------------- 输入侧


@dataclass(frozen=True)
class ListRow:
    """选片清单里的一行。"""

    line_no: int
    raw_name: str
    stem: str
    status_raw: str
    category: Category | None  # None 表示状态取值未被识别
    shot_time: str
    remark: str


@dataclass(frozen=True)
class ParsedList:
    """一份解析完成的选片清单。"""

    path: Path
    encoding: str
    delimiter: str
    column_map: dict[str, str]  # 语义名 -> 原始列名
    rows: tuple[ListRow, ...]

    @property
    def unique_stems(self) -> int:
        return len({row.stem for row in self.rows})


@dataclass(frozen=True)
class AssetFile:
    """扫描范围内发现的一个素材文件。"""

    path: Path
    stem: str
    ext: str
    is_video: bool
    mtime: float
    size: int

    @property
    def name(self) -> str:
        return self.path.name


@dataclass
class StemGroup:
    """同主群：磁盘上共享同一文件主干的全部文件。"""

    stem: str
    files: list[AssetFile] = field(default_factory=list)

    @property
    def media_files(self) -> list[AssetFile]:
        return [f for f in self.files if f.ext in MEDIA_EXTENSIONS]

    @property
    def is_video(self) -> bool:
        """整群都是视频才算视频；混合群按素材处理，避免视频被卷进三分类目录。"""
        media = self.media_files
        return bool(media) and all(f.is_video for f in media)

    @property
    def total_size(self) -> int:
        return sum(f.size for f in self.files)

    @property
    def mtime(self) -> float:
        return min((f.mtime for f in self.files), default=0.0)

    @property
    def folder(self) -> Path:
        return self.files[0].path.parent


@dataclass
class ScanResult:
    """一次扫描的产物。"""

    work_root: Path
    inbox: Path
    candidates: dict[str, StemGroup]  # 可搬运的素材（工作目录 + 待分类）
    placed: dict[str, StemGroup]  # 输出文件夹里已就位的素材
    csv_candidates: list[Path]

    @property
    def candidate_file_count(self) -> int:
        return sum(len(g.files) for g in self.candidates.values())


# ---------------------------------------------------------------- 计划侧


@dataclass(frozen=True)
class MoveAction:
    """一条待执行的搬运。"""

    stem: str
    category: Category
    source: Path
    target: Path


@dataclass(frozen=True)
class Issue:
    """一条不搬运但需要让人知道的事。"""

    stem: str
    outcome: Outcome
    path: Path | None
    detail: str
    line_no: int | None = None


@dataclass
class MovePlan:
    """预览：确认过这份计划才会真的搬东西。"""

    work_root: Path
    list_path: Path
    actions: list[MoveAction] = field(default_factory=list)
    issues: list[Issue] = field(default_factory=list)

    @property
    def total_files(self) -> int:
        return len(self.actions)

    @property
    def total_bytes(self) -> int:
        total = 0
        for action in self.actions:
            try:
                total += action.source.stat().st_size
            except OSError:
                continue
        return total

    def counts_by_category(self) -> dict[Category, tuple[int, int]]:
        """分类 -> (群数, 文件数)。"""
        stems: dict[Category, set[str]] = {}
        files: dict[Category, int] = {}
        for action in self.actions:
            stems.setdefault(action.category, set()).add(action.stem)
            files[action.category] = files.get(action.category, 0) + 1
        order = [Category.RETOUCH, Category.KEEP, Category.REJECT, Category.VIDEO]
        return {
            category: (len(stems[category]), files[category])
            for category in order
            if category in stems
        }

    def issues_by_outcome(self) -> dict[Outcome, list[Issue]]:
        bucket: dict[Outcome, list[Issue]] = {}
        for issue in self.issues:
            bucket.setdefault(issue.outcome, []).append(issue)
        return bucket


# ---------------------------------------------------------------- 执行侧


@dataclass(frozen=True)
class MoveRecord:
    stem: str
    category: Category
    source: Path
    target: Path
    outcome: Outcome
    detail: str = ""


@dataclass
class ExecutionResult:
    moved: list[MoveRecord] = field(default_factory=list)
    failed: list[MoveRecord] = field(default_factory=list)
    skipped: list[MoveRecord] = field(default_factory=list)
    cancelled: bool = False
    started_at: str = ""
    finished_at: str = ""

    @property
    def moved_count(self) -> int:
        return len(self.moved)

    @property
    def failed_count(self) -> int:
        return len(self.failed)

    def all_records(self) -> list[MoveRecord]:
        return [*self.moved, *self.skipped, *self.failed]
