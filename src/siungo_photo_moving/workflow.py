"""流程编排：把扫描、解析、计划串成界面与命令行共用的几步。

界面只负责"显示"和"问人"，挑选清单、解析、拦截未识别状态这些规则都在这里，
免得两边各写一份、日后跑偏。
"""

from __future__ import annotations

import logging
from collections.abc import Sequence
from dataclasses import dataclass
from pathlib import Path

from .config import AppConfig
from .csv_reader import apply_status_mapping, is_probable_list, parse_list, unknown_statuses
from .domain import Category, MovePlan, ParsedList, ScanResult
from .errors import ListNotFoundError, StatusMappingRequired
from .planner import build_plan
from .scanner import scan

log = logging.getLogger(__name__)


@dataclass
class Task:
    """一次任务的两份原料：磁盘上的现状 + 解析好的清单。"""

    scan: ScanResult
    parsed: ParsedList

    @property
    def work_root(self) -> Path:
        return self.scan.work_root


@dataclass(frozen=True)
class ListChoice:
    """在一堆 CSV 里挑出要用的那一份。

    ``decided`` 为 False 时表示候选不止一份像清单，必须由人来确认；
    ``path`` 仍会预选一份，方便界面先把下拉框填上。
    """

    path: Path | None
    options: tuple[Path, ...] = ()
    probable: tuple[Path, ...] = ()
    decided: bool = False
    reason: str = ""


def choose_list(candidates: Sequence[Path]) -> ListChoice:
    """按统一规则挑选片清单，并把"为什么这样挑"讲给用户听。"""
    options = tuple(sorted(candidates, key=lambda item: item.name.lower()))
    if not options:
        return ListChoice(path=None, reason="没有找到 CSV 文件")

    probable = tuple(path for path in options if is_probable_list(path))
    if len(options) == 1:
        return ListChoice(
            path=options[0],
            options=options,
            probable=probable,
            decided=True,
            reason=f"自动选中唯一一份清单：{options[0].name}",
        )
    if len(probable) == 1:
        log.info("多份 CSV 中只有 %s 像选片清单，自动选中", probable[0].name)
        return ListChoice(
            path=probable[0],
            options=options,
            probable=probable,
            decided=True,
            reason=f"多份 CSV 中只有 {probable[0].name} 像选片清单，已自动选中",
        )
    return ListChoice(
        path=options[0],
        options=options,
        probable=probable,
        decided=False,
        reason=f"找到 {len(options)} 份 CSV，请确认要用的那一份",
    )


def find_list(scan_result: ScanResult) -> Path:
    """在工作根目录 + 待分类 两层里挑一份选片清单。

    挑不出来就抛 ``ListNotFoundError``，把候选交给界面。
    """
    choice = choose_list(scan_result.csv_candidates)
    if not choice.options:
        raise ListNotFoundError(
            [
                str(scan_result.work_root),
                str(scan_result.inbox),
            ]
        )
    if not choice.decided:
        raise ListNotFoundError([], [str(path) for path in (choice.probable or choice.options)])
    assert choice.path is not None
    return choice.path


def prepare(
    work_root: Path,
    list_path: Path | None,
    config: AppConfig,
    status_mapping: dict[str, Category] | None = None,
) -> Task:
    """扫描 + 解析。

    清单里出现未识别状态、且 ``status_mapping`` 里也没有指定归属时，
    抛 ``StatusMappingRequired``（接口返回说明要问人）。
    """
    scan_result = scan(work_root, config.output_dir_names)
    chosen = list_path or find_list(scan_result)
    parsed = parse_list(chosen)
    if status_mapping:
        parsed = apply_status_mapping(parsed, status_mapping)
    unknown = unknown_statuses(parsed)
    if unknown:
        raise StatusMappingRequired(unknown)
    return Task(scan=scan_result, parsed=parsed)


def plan_for(
    task: Task,
    config: AppConfig,
    *,
    extract_videos: bool = True,
    fallback_by_time: bool = True,
) -> MovePlan:
    return build_plan(
        task.scan,
        task.parsed,
        config,
        extract_videos=extract_videos,
        fallback_by_time=fallback_by_time,
    )
