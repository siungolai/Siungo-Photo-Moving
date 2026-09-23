"""报告与摘要：内容、编码、异常行。"""

from __future__ import annotations

import csv
import re
from pathlib import Path

from siungo_photo_moving.domain import Category, Outcome
from siungo_photo_moving.executor import execute
from siungo_photo_moving.layout import WorkLayout
from siungo_photo_moving.reporter import (
    REPORT_HEADER,
    build_rows,
    default_report_path,
    is_report_file,
    issues_detail_lines,
    summary_lines,
    write_report,
)
from siungo_photo_moving.scanner import scan
from siungo_photo_moving.workflow import plan_for, prepare


def _plan(job, make_list, write_files, config, rows, files=None):
    """rows 是清单行；files 是磁盘上真实存在的文件（默认与清单一致）。"""
    if files is None:
        files = [row[0] for row in rows]
    write_files(*files)
    path = make_list(rows)
    return plan_for(prepare(scan(WorkLayout(job)), path))


def test_default_report_path_lives_in_work_root(job: Path) -> None:
    path = default_report_path(job)
    assert path.parent == job
    assert re.match(r"整理报告_\d{8}_\d{6}\.csv", path.name)


def test_report_path_does_not_overwrite_a_same_second_report(job: Path) -> None:
    """同一秒里导出两次，第二份不能把第一份盖掉。"""
    first = default_report_path(job)
    first.write_text("先写的那一份", encoding="utf-8")

    second = default_report_path(job)

    assert second != first
    assert first.read_text(encoding="utf-8") == "先写的那一份"
    assert second.parent == job


def test_report_path_still_looks_like_a_report(job: Path) -> None:
    """换了命名也要继续被认成报告，否则会被当成第二份选片清单。"""
    first = default_report_path(job)
    first.write_text("x", encoding="utf-8")

    second = default_report_path(job)

    assert is_report_file(second)


def test_report_has_header_and_every_row(job, write_files, make_list, config) -> None:
    plan = _plan(job, make_list, write_files, config, [("A1.JPG", "精修"), ("ZZ.JPG", "保留")])

    target = write_report(plan, None)

    assert target.exists()
    assert target.read_bytes().startswith(b"\xef\xbb\xbf")  # utf-8-sig，Excel 不乱码
    with target.open("r", encoding="utf-8-sig", newline="") as handle:
        rows = list(csv.reader(handle))
    assert rows[0] == REPORT_HEADER
    assert len(rows) == 1 + len(plan.actions) + len(plan.issues)


def test_report_marks_unexecuted_and_issues(job, write_files, make_list, config) -> None:
    plan = _plan(
        job,
        make_list,
        write_files,
        config,
        [("A1.JPG", "精修"), ("ZZ.JPG", "保留")],
        files=["A1.JPG"],
    )

    rows = build_rows(plan, None)

    assert any(row[6] == "未执行" for row in rows)
    assert any(row[6] == "清单有行、未见素材" for row in rows)


def test_report_after_execution_shows_moved(job, write_files, make_list, config) -> None:
    plan = _plan(job, make_list, write_files, config, [("A1.JPG", "精修")])
    result = execute(plan)

    rows = build_rows(plan, result)

    assert any(row[6] == "已移动" for row in rows)
    assert (job / "精修" / "A1.JPG").exists()


def test_custom_report_path(job, write_files, make_list, config) -> None:
    plan = _plan(job, make_list, write_files, config, [("A1.JPG", "保留")])
    target = write_report(plan, None, job / "子目录" / "报告.csv")
    assert target.exists()


def test_summary_lines_mention_categories(job, write_files, make_list, config) -> None:
    plan = _plan(job, make_list, write_files, config, [("A1.JPG", "精修"), ("A2.JPG", "保留")])

    text = "\n".join(summary_lines(plan))

    assert "精修：1 群 / 1 个文件" in text
    assert "待搬运：2 个文件" in text
    assert "选片清单" in text


def test_summary_after_execution(job, write_files, make_list, config) -> None:
    plan = _plan(job, make_list, write_files, config, [("A1.JPG", "精修")])
    result = execute(plan)
    text = "\n".join(summary_lines(plan, result))
    assert "执行结果：移动 1 个" in text


def test_issues_detail_lines(job, write_files, make_list, config) -> None:
    plan = _plan(job, make_list, write_files, config, [("ZZ.JPG", "保留")], files=[])
    lines = issues_detail_lines(plan)
    assert lines
    assert any("ZZ" in line for line in lines)


def test_counts_by_category_order(job, write_files, make_list, config) -> None:
    plan = _plan(job, make_list, write_files, config, [("A1.JPG", "精修"), ("A2.JPG", "保留")])
    counts = plan.counts_by_category()
    assert list(counts) == [Category.RETOUCH, Category.KEEP]


def test_issue_sections_follow_priority_not_wording(
    job, write_files, make_list, config
) -> None:
    """「需要留意」的先后来自 domain 的优先级，不来自中文文案。

    以前这里按 ``outcome.value``（中文显示串）排，改一句提示文案就会悄悄改掉报告次序。
    """
    write_files("A2.JPG")  # 待分类
    write_files("A2.JPG", folder="保留")  # 同名冲突
    write_files("CLIP.MP4")
    path = make_list([("A2.JPG", "保留"), ("CLIP.MP4", "精修")])
    plan = plan_for(prepare(scan(WorkLayout(job)), path))

    text = "\n".join(summary_lines(plan))
    conflict = text.index(Outcome.CONFLICT.value)
    noted = text.index(Outcome.NOTED.value)

    # 按文案排会把「提示」放前面；按优先级排是「目标同名，跳过」在前。
    assert Outcome.NOTED.value < Outcome.CONFLICT.value
    assert conflict < noted
