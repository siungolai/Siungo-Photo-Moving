"""领域模型：本项目的语言（见 CONTEXT.md）在代码里的落点。

这里只有数据结构与纯规则，不含任何 I/O、界面或第三方依赖。
「工作目录长什么样」（待分类在哪、输出文件夹叫什么）不属于领域语言，在 ``layout.py``。
"""

from __future__ import annotations

import enum
from dataclasses import dataclass, field
from pathlib import Path

# ---------------------------------------------------------------- 常量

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
    """三分类 + 视频。值是文件夹默认名，也是界面展示名。

    值同时也是 ``config.json`` 里 ``output_dir_names`` 的键、报告里的一列，
    以及界面上表格的取值——所以别处一律用枚举成员当键，字符串只在读写文件时出现
    （那道适配在 ``config.py``）。
    """

    RETOUCH = "精修"
    KEEP = "保留"
    REJECT = "不保留"
    VIDEO = "视频"

    @property
    def is_classification(self) -> bool:
        """视频不参与三分类。"""
        return self is not Category.VIDEO

    @property
    def order(self) -> int:
        """在计划、报告与界面里的先后。只有 ``CATEGORY_ORDER`` 一处定义。"""
        return _CATEGORY_INDEX[self]


#: 分类的先后。改这一行就等于改计划、报告与「需要留意」的排序。
CATEGORY_ORDER = (Category.RETOUCH, Category.KEEP, Category.REJECT, Category.VIDEO)
_CATEGORY_INDEX = {category: index for index, category in enumerate(CATEGORY_ORDER)}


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

    @property
    def order(self) -> int:
        """「需要留意」里先看哪一类。认不出来的取值排在最后。"""
        return _OUTCOME_INDEX.get(self, len(OUTCOME_ORDER))


#: 「需要留意」的类别先后：需要人动手的排前面。
#: planner 排问题、reporter 排分组都用这一份，别按中文显示串排——那样改句文案就会改报告次序。
OUTCOME_ORDER = (
    Outcome.CONFLICT,
    Outcome.AMBIGUOUS,
    Outcome.UNMATCHED,
    Outcome.TIME_UNREADABLE,
    Outcome.FAILED,
    Outcome.NOTED,
    Outcome.LEFT_IN_PLACE,
    Outcome.ALREADY_PLACED,
)
_OUTCOME_INDEX = {outcome: index for index, outcome in enumerate(OUTCOME_ORDER)}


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


# ---------------------------------------------------------------- 计划侧


@dataclass(frozen=True)
class MoveAction:
    """一条待执行的搬运。

    ``size`` 由扫描时量好带进来：体积因此是纯计算，不必再去 stat 一遍磁盘
    （在没开长路径支持的机器上，那一次 stat 是会失败的）。
    """

    stem: str
    category: Category
    source: Path
    target: Path
    size: int = 0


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
        """预计搬运体积。纯计算：大小在扫描时就量好了。"""
        return sum(action.size for action in self.actions)

    def covered_stems(self) -> set[str]:
        """既进了计划、又被提示过的主干。

        「扫描范围内每个素材要么被搬走、要么带着原因留下」这条不变量可以据此断言
        （见 ``planner._add_uncovered``）。
        """
        return {action.stem for action in self.actions} | {issue.stem for issue in self.issues}

    def counts_by_category(self) -> dict[Category, tuple[int, int]]:
        """分类 -> (群数, 文件数)。顺序取 ``Category.order``。"""
        stems: dict[Category, set[str]] = {}
        files: dict[Category, int] = {}
        for action in self.actions:
            stems.setdefault(action.category, set()).add(action.stem)
            files[action.category] = files.get(action.category, 0) + 1
        return {
            category: (len(stems[category]), files[category])
            for category in sorted(stems, key=lambda item: item.order)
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
