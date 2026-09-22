"""计划：把「扫描结果 + 选片清单」变成一份可预览、可确认的搬运清单。"""

from __future__ import annotations

import logging
from pathlib import Path

from .config import AppConfig
from .domain import (
    Category,
    Issue,
    MoveAction,
    MovePlan,
    Outcome,
    ParsedList,
    ScanResult,
    StemGroup,
)
from .matcher import match_rows

log = logging.getLogger(__name__)

_CATEGORY_ORDER = {
    Category.RETOUCH: 0,
    Category.KEEP: 1,
    Category.REJECT: 2,
    Category.VIDEO: 3,
}

_OUTCOME_ORDER = {
    Outcome.CONFLICT: 0,
    Outcome.AMBIGUOUS: 1,
    Outcome.UNMATCHED: 2,
    Outcome.TIME_UNREADABLE: 3,
    Outcome.FAILED: 4,
    Outcome.NOTED: 5,
    Outcome.LEFT_IN_PLACE: 6,
    Outcome.ALREADY_PLACED: 7,
}


def target_dirs(scan_result: ScanResult, config: AppConfig) -> dict[Category, Path]:
    """分类 -> 目标文件夹（不创建，只计算）。"""
    return {
        category: scan_result.work_root / config.dir_name(category.value)
        for category in Category
    }


def build_plan(
    scan_result: ScanResult,
    parsed: ParsedList,
    config: AppConfig,
    *,
    extract_videos: bool = True,
    fallback_by_time: bool = True,
) -> MovePlan:
    """生成搬运计划。这里只做判断，不碰磁盘上的文件。"""
    plan = MovePlan(work_root=scan_result.work_root, list_path=parsed.path)
    targets = target_dirs(scan_result, config)
    match = match_rows(
        parsed, scan_result.candidates, fallback_by_time=fallback_by_time
    )
    handled: set[str] = set()
    #: 已经在本次计划里占用的目标路径。全程只维护这一份，
    #: 别在每个群里重新扫一遍 plan.actions（那是 O(n²)）。
    planned: set[Path] = set()

    # 1) 清单命中的素材
    for stem, row in match.matched.items():
        group = scan_result.candidates.get(stem)
        if group is None:
            continue
        handled.add(stem)
        if group.is_video:
            plan.issues.append(
                Issue(
                    stem=stem,
                    outcome=Outcome.NOTED,
                    path=group.folder,
                    detail="该主干是视频，不参与三分类，按视频处理",
                    line_no=row.line_no,
                )
            )
            continue
        if row.category is None:
            plan.issues.append(
                Issue(
                    stem=stem,
                    outcome=Outcome.UNMATCHED,
                    path=group.folder,
                    detail=f"状态取值「{row.status_raw}」未识别，未处理",
                    line_no=row.line_no,
                )
            )
            continue
        _add_group_actions(plan, group, row.category, targets[row.category], planned)

    # 2) 清单有行、但候选素材里找不到
    for row in match.unmatched:
        placed = scan_result.placed.get(row.stem)
        if placed is None:
            if row.stem in match.unreadable_time_stems:
                # 时间兜底本来该救这一行，但清单里的拍摄时间认不出来。
                plan.issues.append(
                    Issue(
                        stem=row.stem,
                        outcome=Outcome.TIME_UNREADABLE,
                        path=None,
                        detail=(
                            f"拍摄时间「{row.shot_time}」无法识别，时间兜底用不上，"
                            "且扫描范围内没有对应素材"
                        ),
                        line_no=row.line_no,
                    )
                )
                continue
            plan.issues.append(
                Issue(
                    stem=row.stem,
                    outcome=Outcome.UNMATCHED,
                    path=None,
                    detail="清单里有这一行，但扫描范围内没有对应素材",
                    line_no=row.line_no,
                )
            )
            continue
        category = row.category
        if category is None:
            plan.issues.append(
                Issue(
                    stem=row.stem,
                    outcome=Outcome.UNMATCHED,
                    path=placed.folder,
                    detail=f"状态取值「{row.status_raw}」未识别，未处理",
                    line_no=row.line_no,
                )
            )
            continue
        target = targets[category]
        if placed.folder.name == target.name:
            plan.issues.append(
                Issue(
                    stem=row.stem,
                    outcome=Outcome.ALREADY_PLACED,
                    path=placed.folder,
                    detail=f"已在 {target.name}/，跳过",
                    line_no=row.line_no,
                )
            )
        else:
            # 上次分错了或在别处：允许搬运纠正，仍是移动、仍可逆。
            _add_group_actions(plan, placed, category, target, planned)

    # 3) 时间兜底出现的歧义：命中的素材一律保持原状，且不再落入「未识别素材」
    for row, stems in match.ambiguous:
        plan.issues.append(
            Issue(
                stem=row.stem,
                outcome=Outcome.AMBIGUOUS,
                path=None,
                detail="拍摄时间命中多个素材，保持原状：" + "、".join(stems),
                line_no=row.line_no,
            )
        )
        for stem in stems:
            if stem in handled:
                continue
            handled.add(stem)
            group = scan_result.candidates.get(stem)
            plan.issues.append(
                Issue(
                    stem=stem,
                    outcome=Outcome.AMBIGUOUS,
                    path=group.folder if group else None,
                    detail=f"被清单第 {row.line_no} 行的拍摄时间命中，但结果不唯一，保持原状待人工确认",
                )
            )

    # 4) 视频
    for stem, group in scan_result.candidates.items():
        if not group.is_video:
            continue
        handled.add(stem)
        if extract_videos:
            _add_group_actions(plan, group, Category.VIDEO, targets[Category.VIDEO], planned)
        else:
            plan.issues.append(
                Issue(
                    stem=stem,
                    outcome=Outcome.LEFT_IN_PLACE,
                    path=group.folder,
                    detail="未勾选提取视频，留在原地",
                )
            )

    # 5) 清单里完全没出现的素材 -> 不保留
    for stem, group in scan_result.candidates.items():
        if stem in handled:
            continue
        _add_group_actions(plan, group, Category.REJECT, targets[Category.REJECT], planned)

    # 6) 已就位、清单也没提及的素材：不动，也不报告（不属于本次任务范围）

    plan.actions.sort(
        key=lambda item: (_CATEGORY_ORDER[item.category], item.stem, item.source.name.lower())
    )
    plan.issues.sort(
        key=lambda item: (
            _OUTCOME_ORDER.get(item.outcome, 99),
            item.stem,
            item.detail,
        )
    )
    log.info(
        "计划：%d 个待搬运文件 / %d 条提示",
        len(plan.actions),
        len(plan.issues),
    )
    return plan


def _add_group_actions(
    plan: MovePlan,
    group: StemGroup,
    category: Category,
    target_dir: Path,
    planned: set[Path],
) -> None:
    """把一个同主群的全部文件挂到同一个目标分类下。

    ``planned`` 是本计划的「已占用目标」集合，由调用方一路带着走。
    """
    for asset in group.files:
        target = target_dir / asset.path.name
        if _same_folder(asset.path.parent, target_dir) or asset.path == target:
            plan.issues.append(
                Issue(
                    stem=group.stem,
                    outcome=Outcome.ALREADY_PLACED,
                    path=asset.path,
                    detail=f"已在 {target_dir.name}/，跳过",
                )
            )
            continue
        if target in planned or target.exists():
            plan.issues.append(
                Issue(
                    stem=group.stem,
                    outcome=Outcome.CONFLICT,
                    path=asset.path,
                    detail=f"目标已有同名文件，跳过：{target}",
                )
            )
            continue
        plan.actions.append(
            MoveAction(
                stem=group.stem,
                category=category,
                source=asset.path,
                target=target,
            )
        )
        planned.add(target)


def _same_folder(left: Path, right: Path) -> bool:
    try:
        return left.resolve() == right.resolve()
    except OSError:
        return False
