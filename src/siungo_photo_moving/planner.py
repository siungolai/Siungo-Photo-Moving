"""计划：把「扫描快照 + 选片清单」变成一份可预览、可确认的搬运清单。

三条领域规则在这里各有明确落点，它们以前只是 pass 顺序的副产品：

- **素材不被漏掉**：收尾时任何还没被提到的候选主干都会带着一条提示出现（见 ``_add_uncovered``）。
- **同主群不被拆开**：一个文件主干的全部文件一起决定去处，哪怕它一半已经躺在输出文件夹里
  （见 ``_stem_files``，CONTEXT.md 的「同主群」）。
- **视频不参与三分类**：视频的去向只有 ``_place_video`` 一个决定点，三分类永远不接收视频。

这里只做判断：本 module 不碰磁盘（体积用扫描时量好的大小，路径比较用纯字符串）。
"""

from __future__ import annotations

import logging
import os
from pathlib import Path

from .domain import (
    AssetFile,
    Category,
    Issue,
    MoveAction,
    MovePlan,
    Outcome,
    ParsedList,
    StemGroup,
)
from .errors import SiungoError
from .layout import ScanResult
from .matcher import match_rows
from .paths import path_exists

log = logging.getLogger(__name__)


def target_dirs(scan_result: ScanResult) -> dict[Category, Path]:
    """分类 -> 目标文件夹（不创建，只计算）。去处由工作目录的形状说了算。"""
    return scan_result.layout.output_dirs_by_category


def build_plan(
    scan_result: ScanResult,
    parsed: ParsedList,
    *,
    extract_videos: bool = True,
    fallback_by_time: bool = True,
) -> MovePlan:
    """生成搬运计划。"""
    _reject_unresolved_statuses(parsed)

    plan = MovePlan(work_root=scan_result.work_root, list_path=parsed.path)
    targets = target_dirs(scan_result)
    match = match_rows(parsed, scan_result.candidates, fallback_by_time=fallback_by_time)
    groups = scan_result.candidates
    placed = scan_result.placed
    handled: set[str] = set()
    #: 已经在本次计划里占用的目标路径。全程只维护这一份，
    #: 别在每个群里重新扫一遍 plan.actions（那是 O(n²)）。
    planned: set[Path] = set()

    # 1) 清单命中的素材
    for stem, row in match.matched.items():
        if stem not in groups and stem not in placed:
            # 没人认领：留给收尾的兜底，绝不在这里静默 continue 掉。
            continue
        handled.add(stem)
        if _is_video_stem(stem, groups, placed):
            plan.issues.append(
                Issue(
                    stem=stem,
                    outcome=Outcome.NOTED,
                    path=_stem_folder(stem, groups, placed),
                    detail="该主干是视频，不参与三分类，按视频处理",
                    line_no=row.line_no,
                )
            )
            _place_video(
                plan, stem, targets, groups, placed, planned,
                extract_videos=extract_videos, line_no=row.line_no,
            )
            continue
        _add_stem_actions(plan, stem, row.category, targets[row.category], groups, placed, planned)

    # 2) 清单有行、但候选素材里找不到（可能已经躺在某个输出文件夹里）
    for row in match.unmatched:
        located = placed.get(row.stem)
        if located is None:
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
        handled.add(row.stem)
        if located.is_video:
            # 视频不参与三分类：清单里哪怕写了「精修」，也只按视频处理。
            # 少了这一条，第二次运行会把视频从 视频/ 拖回三分类文件夹。
            _place_video(
                plan, row.stem, targets, groups, placed, planned,
                extract_videos=extract_videos, line_no=row.line_no,
            )
            continue
        # 上次分错了或在别处：允许搬运纠正，仍是移动、仍可逆。
        _add_stem_actions(
            plan, row.stem, row.category, targets[row.category], groups, placed, planned
        )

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
            group = groups.get(stem)
            plan.issues.append(
                Issue(
                    stem=stem,
                    outcome=Outcome.AMBIGUOUS,
                    path=group.folder if group else None,
                    detail=f"被清单第 {row.line_no} 行的拍摄时间命中，但结果不唯一，保持原状待人工确认",
                )
            )

    # 4) 视频：清单里出现过的主干已在第 1/2 步定过去向，这里只管没被清单提到的
    for stem, group in groups.items():
        if not group.is_video or stem in handled:
            continue
        handled.add(stem)
        _place_video(
            plan, stem, targets, groups, placed, planned, extract_videos=extract_videos
        )

    # 5) 清单里完全没出现的素材 -> 不保留
    for stem in groups:
        if stem in handled:
            continue
        _add_stem_actions(
            plan, stem, Category.REJECT, targets[Category.REJECT], groups, placed, planned
        )

    # 6) 已就位、清单也没提及的素材：不动，也不报告（不属于本次任务范围）

    _add_uncovered(plan, groups)

    plan.actions.sort(
        key=lambda item: (item.category.order, item.stem, item.source.name.lower())
    )
    plan.issues.sort(key=lambda item: (item.outcome.order, item.stem, item.detail))
    log.info(
        "计划：%d 个待搬运文件 / %d 条提示",
        len(plan.actions),
        len(plan.issues),
    )
    return plan


# ---------------------------------------------------------------- 规则落点


def _reject_unresolved_statuses(parsed: ParsedList) -> None:
    """状态还没定的清单不该走到这里。

    ``workflow.prepare`` 会先抛 ``StatusMappingRequired`` 让人指定归属；万一漏到这里，
    就直接喊出来——而不是伪造一条「清单有行、未见素材」。对素材明明就在磁盘上的行来说，
    那句话是假的（见 CONTEXT.md 的「未匹配行」）。
    """
    unresolved = sorted({row.status_raw for row in parsed.rows if row.category is None})
    if unresolved:
        raise SiungoError(
            "这些状态取值还没有归属，不能生成搬运计划：" + "、".join(unresolved)
        )


def _stem_files(
    stem: str,
    groups: dict[str, StemGroup],
    placed: dict[str, StemGroup],
) -> list[AssetFile]:
    """一个文件主干的**全部**文件：候选位置的一半 + 已经躺在输出文件夹里的另一半。

    「同主群在整理时不可拆分」（CONTEXT.md）。只看候选那一半，会把一个主干永久拆到
    两个分类文件夹里——而且一条提示都不会有。
    """
    files: list[AssetFile] = []
    seen: set[Path] = set()
    for group in (groups.get(stem), placed.get(stem)):
        if group is None:
            continue
        for asset in group.files:
            if asset.path in seen:
                continue
            seen.add(asset.path)
            files.append(asset)
    return files


def _stem_group(
    stem: str, groups: dict[str, StemGroup], placed: dict[str, StemGroup]
) -> StemGroup | None:
    return groups.get(stem) or placed.get(stem)


def _is_video_stem(
    stem: str, groups: dict[str, StemGroup], placed: dict[str, StemGroup]
) -> bool:
    group = _stem_group(stem, groups, placed)
    return group is not None and group.is_video


def _stem_folder(
    stem: str, groups: dict[str, StemGroup], placed: dict[str, StemGroup]
) -> Path | None:
    group = _stem_group(stem, groups, placed)
    return group.folder if group is not None else None


def _place_video(
    plan: MovePlan,
    stem: str,
    targets: dict[Category, Path],
    groups: dict[str, StemGroup],
    placed: dict[str, StemGroup],
    planned: set[Path],
    *,
    extract_videos: bool,
    line_no: int | None = None,
) -> None:
    """视频的唯一去向决定点。

    视频不参与三分类：即使清单里为它写了「精修」，也只进视频文件夹；没勾选提取就留在原地。
    """
    if not extract_videos:
        plan.issues.append(
            Issue(
                stem=stem,
                outcome=Outcome.LEFT_IN_PLACE,
                path=_stem_folder(stem, groups, placed),
                detail="未勾选提取视频，留在原地",
                line_no=line_no,
            )
        )
        return
    _add_stem_actions(
        plan, stem, Category.VIDEO, targets[Category.VIDEO], groups, placed, planned
    )


def _add_uncovered(plan: MovePlan, groups: dict[str, StemGroup]) -> None:
    """收尾兜底：到这一步还没被任何一边提到的候选主干，绝不静默丢掉。

    覆盖性原本只是「第 5 步排在最后」这条次序纪律——往中间插一条规则就可能漏掉文件，
    而且没有任何测试会响。现在它有一条明确的落点，并且可以被断言（``MovePlan.covered_stems``）。
    """
    uncovered = sorted(set(groups) - plan.covered_stems())
    for stem in uncovered:
        plan.issues.append(
            Issue(
                stem=stem,
                outcome=Outcome.NOTED,
                path=groups[stem].folder,
                detail="这次没有为它做出任何决定，保持原状",
            )
        )
    if uncovered:
        log.error("这些主干既没进计划也没被提示，已按「保持原状」记下来：%s", uncovered)


def _add_stem_actions(
    plan: MovePlan,
    stem: str,
    category: Category,
    target_dir: Path,
    groups: dict[str, StemGroup],
    placed: dict[str, StemGroup],
    planned: set[Path],
) -> None:
    """把一个同主群的全部文件挂到同一个目标分类下。

    ``planned`` 是本计划的「已占用目标」集合，由调用方一路带着走。
    """
    for asset in _stem_files(stem, groups, placed):
        target = target_dir / asset.path.name
        if _same_folder(asset.path.parent, target_dir):
            plan.issues.append(
                Issue(
                    stem=stem,
                    outcome=Outcome.ALREADY_PLACED,
                    path=asset.path,
                    detail=f"已在 {target_dir.name}/，跳过",
                )
            )
            continue
        if target in planned or path_exists(target):
            plan.issues.append(
                Issue(
                    stem=stem,
                    outcome=Outcome.CONFLICT,
                    path=asset.path,
                    detail=f"目标已有同名文件，跳过：{target}",
                )
            )
            continue
        plan.actions.append(
            MoveAction(
                stem=stem,
                category=category,
                source=asset.path,
                target=target,
                size=asset.size,
            )
        )
        planned.add(target)


def _same_folder(left: Path, right: Path) -> bool:
    """两个文件夹是不是同一个。

    纯路径比较：判断这个不该去问磁盘——``Path.resolve()`` 在没开长路径支持的机器上
    会因为路径过长而抛错，而它本来只是要个字符串。
    """
    return os.path.normcase(os.path.abspath(str(left))) == os.path.normcase(
        os.path.abspath(str(right))
    )
