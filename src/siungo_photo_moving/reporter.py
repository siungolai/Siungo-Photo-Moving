"""报告：把一次整理的结果写成 CSV，以及给界面用的摘要文字。"""

from __future__ import annotations

import csv
import logging
from datetime import datetime
from pathlib import Path

from .domain import Category, ExecutionResult, MovePlan
from .paths import path_exists

log = logging.getLogger(__name__)

REPORT_HEADER = ["序号", "文件主干", "分类", "原文件名", "原路径", "目标路径", "结果", "说明"]

#: 报告文件名前缀。扫描时必须排除它——报告的表头含「原文件名」「分类」，
#: 会被列名同义词当成第二份选片清单。
REPORT_FILE_PREFIX = "整理报告_"
REPORT_FILE_SUFFIX = ".csv"

_CATEGORY_ORDER = {
    Category.RETOUCH: 0,
    Category.KEEP: 1,
    Category.REJECT: 2,
    Category.VIDEO: 3,
}


def default_report_path(work_root: Path) -> Path:
    """工作目录下的默认报告路径。

    同一秒里导出多次时往后编号，绝不覆盖上一份。
    """
    stamp = datetime.now().strftime("%Y%m%d_%H%M%S")
    target = work_root / f"{REPORT_FILE_PREFIX}{stamp}{REPORT_FILE_SUFFIX}"
    counter = 2
    while path_exists(target):
        target = work_root / f"{REPORT_FILE_PREFIX}{stamp}_{counter}{REPORT_FILE_SUFFIX}"
        counter += 1
    return target


def is_report_file(path: Path) -> bool:
    """判断一个文件是不是本程序写出的整理报告。"""
    return path.name.startswith(REPORT_FILE_PREFIX) and path.suffix.lower() == REPORT_FILE_SUFFIX


def build_rows(plan: MovePlan, result: ExecutionResult | None) -> list[list[str]]:
    """把计划与执行结果摊平成报告行。"""
    records = {}
    if result is not None:
        for record in result.all_records():
            records[record.source] = record

    rows: list[list[str]] = []
    index = 0
    for action in plan.actions:
        index += 1
        record = records.get(action.source)
        rows.append(
            [
                str(index),
                action.stem,
                action.category.value,
                action.source.name,
                str(action.source),
                str(action.target),
                record.outcome.value if record else "未执行",
                record.detail if record else "",
            ]
        )
    for issue in plan.issues:
        index += 1
        rows.append(
            [
                str(index),
                issue.stem,
                "",
                issue.path.name if issue.path else "",
                str(issue.path) if issue.path else "",
                "",
                issue.outcome.value,
                issue.detail,
            ]
        )
    return rows


def write_report(
    plan: MovePlan,
    result: ExecutionResult | None,
    path: Path | None = None,
) -> Path:
    """写出报告。用 utf-8-sig，Excel 双击打开不会乱码。"""
    target = path or default_report_path(plan.work_root)
    target.parent.mkdir(parents=True, exist_ok=True)
    with target.open("w", encoding="utf-8-sig", newline="") as handle:
        writer = csv.writer(handle)
        writer.writerow(REPORT_HEADER)
        writer.writerows(build_rows(plan, result))
    log.info("报告已写出：%s", target)
    return target


def summary_lines(plan: MovePlan, result: ExecutionResult | None = None) -> list[str]:
    """给界面显示的多行摘要。"""
    lines: list[str] = []
    lines.append(f"选片清单：{plan.list_path.name}")
    lines.append(f"工作目录：{plan.work_root}")
    if result is not None:
        lines.append(
            f"执行结果：移动 {result.moved_count} 个 / 跳过 {len(result.skipped)} 个 / 失败 {result.failed_count} 个"
            + ("（已取消）" if result.cancelled else "")
        )
    else:
        lines.append(f"待搬运：{plan.total_files} 个文件")

    counts = plan.counts_by_category()
    if counts:
        lines.append("")
        for category in sorted(counts, key=lambda item: _CATEGORY_ORDER.get(item, 99)):
            stems, files = counts[category]
            lines.append(f"  {category.value}：{stems} 群 / {files} 个文件")
    else:
        lines.append("  （没有需要搬运的文件）")

    issues = plan.issues_by_outcome()
    if issues:
        lines.append("")
        lines.append("需要你留意：")
        for outcome in sorted(issues, key=lambda item: item.value):
            lines.append(f"  {outcome.value}：{len(issues[outcome])} 条")
    return lines


def issues_detail_lines(plan: MovePlan) -> list[str]:
    """逐条列出不搬运的原因，供界面展开。"""
    lines: list[str] = []
    for issue in plan.issues:
        where = f" @ {issue.path}" if issue.path else ""
        source = f"[第{issue.line_no}行] " if issue.line_no else ""
        lines.append(f"{issue.outcome.value}｜{issue.stem}{where}｜{source}{issue.detail}")
    return lines
