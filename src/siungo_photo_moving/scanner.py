"""扫描：把工作目录 + 待分类 两层里的素材归成「同主群」。

「哪些文件夹要看」由 ``layout.WorkLayout`` 说了算；这里只负责真的去看，
并把结果装成一份可传值的 ``ScanResult``。
"""

from __future__ import annotations

import logging
import os
from collections.abc import Sequence
from pathlib import Path

from .domain import (
    CSV_EXTENSION,
    MEDIA_EXTENSIONS,
    SIDECAR_EXTENSIONS,
    AssetFile,
    StemGroup,
    is_video_name,
    normalise_stem,
)
from .errors import WorkRootError
from .layout import ScanResult, WorkLayout
from .paths import as_long_path, path_exists, path_is_dir
from .reporter import is_report_file

log = logging.getLogger(__name__)


def iter_files(folder: Path) -> list[Path]:
    """列出一层里的文件（非递归）；目录不存在或不可读时返回空表。

    走 ``os.scandir`` + 长路径形式：素材目录本身可能就超过 MAX_PATH。
    返回的仍然是常规 ``Path``（界面与报告里显示原样路径）。
    """
    try:
        if not path_is_dir(folder):
            return []
        with os.scandir(as_long_path(folder)) as entries:
            names: list[str] = []
            for entry in entries:
                try:
                    if entry.is_file():
                        names.append(entry.name)
                except OSError:
                    continue
    except OSError as exc:
        log.warning("无法读取目录 %s：%s", folder, exc)
        return []
    return [folder / name for name in names]


def _make_asset(path: Path) -> AssetFile | None:
    try:
        stat = os.stat(as_long_path(path))
    except OSError as exc:
        log.warning("无法读取文件信息 %s：%s", path, exc)
        return None
    return AssetFile(
        path=path,
        stem=normalise_stem(path.name),
        ext=path.suffix.lower(),
        is_video=is_video_name(path.name),
        mtime=stat.st_mtime,
        size=stat.st_size,
    )


def group_files(files: list[Path]) -> dict[str, StemGroup]:
    """按文件主干分组；侧车文件跟随同主群，其它扩展名直接忽略。"""
    groups: dict[str, StemGroup] = {}
    sidecars: dict[str, list[Path]] = {}

    for path in files:
        stem = normalise_stem(path.name)
        if not stem:
            continue
        ext = path.suffix.lower()
        if ext in MEDIA_EXTENSIONS:
            asset = _make_asset(path)
            if asset is not None:
                groups.setdefault(stem, StemGroup(stem=stem)).files.append(asset)
        elif ext in SIDECAR_EXTENSIONS:
            sidecars.setdefault(stem, []).append(path)

    for stem, paths in sidecars.items():
        group = groups.get(stem)
        if group is None:
            # 侧车文件没有对应的素材，留在原地不动。
            continue
        for path in paths:
            asset = _make_asset(path)
            if asset is not None:
                group.files.append(asset)

    for group in groups.values():
        group.files.sort(key=lambda item: item.path.name.lower())
    return dict(sorted(groups.items()))


def merge_groups(target: dict[str, StemGroup], extra: dict[str, StemGroup]) -> None:
    for stem, group in extra.items():
        existing = target.get(stem)
        if existing is None:
            target[stem] = group
        else:
            existing.files.extend(group.files)
            existing.files.sort(key=lambda item: item.path.name.lower())


def check_root(layout: WorkLayout) -> None:
    """工作根目录必须是一个存在的文件夹；不是就抛 ``WorkRootError``。"""
    root = Path(layout.root)
    if not path_exists(root):
        raise WorkRootError(f"工作目录不存在：{root}")
    if not path_is_dir(root):
        raise WorkRootError(f"工作目录不是文件夹：{root}")


def list_csv_candidates(
    layout: WorkLayout, files: Sequence[Path] | None = None
) -> list[Path]:
    """列出两层里的选片清单候选。

    只看文件名，**不 stat 素材**：列一个下拉框不该付整次扫描的代价，
    那是「预览」才需要做的事。整理报告要排除掉——它的表头含「原文件名」「分类」，
    会被列名同义词当成第二份选片清单。
    """
    if files is None:
        files = [path for folder in layout.media_dirs for path in iter_files(folder)]
    found = {
        path
        for path in files
        if path.suffix.lower() == CSV_EXTENSION and not is_report_file(path)
    }
    return sorted(found, key=lambda item: item.name.lower())


def scan(layout: WorkLayout) -> ScanResult:
    """按 ``layout`` 扫一遍工作目录，返回快照。

    - 候选素材：工作根目录 + ``待分类/`` 两层里的文件
    - 已就位素材：各输出文件夹里的文件（只用于判断幂等与重复运行）
    - 选片清单候选：上述两层里的 ``.csv``
    """
    check_root(layout)

    candidate_files = [path for folder in layout.media_dirs for path in iter_files(folder)]
    candidates = group_files(candidate_files)

    placed: dict[str, StemGroup] = {}
    for folder in layout.output_dirs:
        merge_groups(placed, group_files(iter_files(folder)))

    csv_candidates = list_csv_candidates(layout, candidate_files)

    log.info(
        "扫描完成：候选 %d 群 / %d 个文件；已就位 %d 群；清单候选 %d 份",
        len(candidates),
        sum(len(group.files) for group in candidates.values()),
        len(placed),
        len(csv_candidates),
    )

    return ScanResult(
        layout=layout,
        candidates=candidates,
        placed=placed,
        csv_candidates=csv_candidates,
    )
