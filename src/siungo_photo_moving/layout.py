"""工作目录的形状：素材可能在哪、输出去哪、选片清单在哪。

这条知识以前分住在五个地方——``domain``（文件夹默认名）、``config``（可改的目录名）、
``scanner``（哪些文件夹算候选、哪些算已就位）、``planner``（目标 = 工作目录 / 名字）、
界面（默认工作目录）。现在只有这一个 module 拥有它，别处一律问它。

本 module 是纯的：只做 ``Path`` 运算与数据，不碰磁盘。真正去看磁盘的是 ``scanner``。
"""

from __future__ import annotations

from collections.abc import Mapping
from dataclasses import dataclass, field
from pathlib import Path

from .domain import Category, StemGroup

#: 工作目录下用于临时堆放未整理素材的文件夹（见 CONTEXT.md 的「待分类」）。
INBOX_DIR_NAME = "待分类"

#: 分类 -> 输出文件夹的默认名。改名的入口是 config.json 的 ``output_dir_names``。
DEFAULT_OUTPUT_DIR_NAMES: dict[Category, str] = {
    Category.RETOUCH: "精修",
    Category.KEEP: "保留",
    Category.REJECT: "不保留",
    Category.VIDEO: "视频",
}


@dataclass(frozen=True)
class WorkLayout:
    """一个工作目录，以及它下面每个文件夹的含义。"""

    root: Path
    #: 分类 -> 文件夹名。人在 config.json 里改过就以改过的为准。
    output_names: Mapping[Category, str] = field(
        default_factory=lambda: dict(DEFAULT_OUTPUT_DIR_NAMES)
    )

    # ---------------------------------------------------------------- 输入侧

    @property
    def inbox(self) -> Path:
        """「待分类」文件夹。"""
        return self.root / INBOX_DIR_NAME

    @property
    def media_dirs(self) -> tuple[Path, ...]:
        """素材与选片清单只可能出现在这两层里。"""
        return (self.root, self.inbox)

    # ---------------------------------------------------------------- 输出侧

    def output_name(self, category: Category) -> str:
        """某个分类的文件夹名（空值或缺键都回退默认）。"""
        return self.output_names.get(category) or DEFAULT_OUTPUT_DIR_NAMES[category]

    def output_dir(self, category: Category) -> Path:
        """某个分类的目标文件夹（只计算，不创建）。"""
        return self.root / self.output_name(category)

    @property
    def output_dirs(self) -> tuple[Path, ...]:
        """去重后的输出文件夹。

        人可以把两个分类指到同一个名字，这时只该扫一次。
        """
        seen: dict[str, Path] = {}
        for category in Category:
            name = self.output_name(category)
            seen.setdefault(name, self.root / name)
        return tuple(seen.values())

    @property
    def output_dirs_by_category(self) -> dict[Category, Path]:
        return {category: self.output_dir(category) for category in Category}


@dataclass
class ScanResult:
    """一次扫描的快照：工作目录的形状 + 当时磁盘上的分组。

    它是可传值的——「扫描」与「比清单」因此不必各自再去看一遍磁盘。
    """

    layout: WorkLayout
    candidates: dict[str, StemGroup]  # 可搬运的素材（工作目录 + 待分类）
    placed: dict[str, StemGroup]  # 输出文件夹里已就位的素材
    csv_candidates: list[Path]

    @property
    def work_root(self) -> Path:
        return self.layout.root

    @property
    def inbox(self) -> Path:
        return self.layout.inbox

    @property
    def candidate_file_count(self) -> int:
        return sum(len(group.files) for group in self.candidates.values())
