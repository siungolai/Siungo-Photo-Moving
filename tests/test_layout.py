"""工作目录的形状：只有一个 owner，而且是纯的。"""

from __future__ import annotations

import os
from pathlib import Path

from siungo_photo_moving.config import AppConfig
from siungo_photo_moving.domain import Category
from siungo_photo_moving.layout import (
    DEFAULT_OUTPUT_DIR_NAMES,
    INBOX_DIR_NAME,
    ScanResult,
    WorkLayout,
)
from siungo_photo_moving.scanner import list_csv_candidates, scan
from siungo_photo_moving.workflow import plan_for, prepare

# ---------------------------------------------------------------- 纯计算


def test_paths_are_derived_from_the_root(tmp_path: Path) -> None:
    layout = WorkLayout(tmp_path)

    assert layout.root == tmp_path
    assert layout.inbox == tmp_path / INBOX_DIR_NAME
    assert layout.media_dirs == (tmp_path, tmp_path / INBOX_DIR_NAME)
    assert layout.output_dir(Category.RETOUCH) == tmp_path / "精修"


def test_layout_is_pure_and_touches_nothing(tmp_path: Path) -> None:
    """目录根本不存在也不该抛异常，更不该建任何东西——看磁盘是 scanner 的事。"""
    ghost = tmp_path / "并不存在"

    layout = WorkLayout(ghost)

    assert layout.output_dir(Category.KEEP) == ghost / "保留"
    assert len(layout.output_dirs) == 4
    assert not ghost.exists()


def test_output_name_falls_back_to_defaults() -> None:
    layout = WorkLayout(
        Path("X:/某次拍摄"),
        output_names={Category.RETOUCH: "01_精修", Category.KEEP: ""},
    )

    assert layout.output_name(Category.RETOUCH) == "01_精修"  # 人改过的
    assert layout.output_name(Category.KEEP) == "保留"  # 空值回退默认
    assert layout.output_name(Category.REJECT) == "不保留"  # 缺键回退默认
    assert layout.output_dir(Category.RETOUCH) == Path("X:/某次拍摄/01_精修")


def test_output_dirs_dedupes_shared_names(tmp_path: Path) -> None:
    """人把两个分类指到同一个文件夹时，只该扫一次。"""
    layout = WorkLayout(
        tmp_path,
        output_names={
            Category.RETOUCH: "挑片",
            Category.KEEP: "挑片",
            Category.REJECT: "废",
            Category.VIDEO: "视频",
        },
    )

    assert layout.output_dirs == (tmp_path / "挑片", tmp_path / "废", tmp_path / "视频")


def test_output_dirs_by_category_covers_every_category(tmp_path: Path) -> None:
    layout = WorkLayout(tmp_path)

    by_category = layout.output_dirs_by_category

    assert set(by_category) == set(Category)
    assert by_category[Category.RETOUCH] == tmp_path / "精修"
    assert by_category[Category.VIDEO] == tmp_path / "视频"


def test_scan_result_derives_the_shape_from_its_layout(tmp_path: Path) -> None:
    layout = WorkLayout(tmp_path)
    result = ScanResult(layout=layout, candidates={}, placed={}, csv_candidates=[])

    assert result.work_root == tmp_path
    assert result.inbox == tmp_path / INBOX_DIR_NAME
    assert result.candidate_file_count == 0


def test_default_names_cover_the_four_categories() -> None:
    assert set(DEFAULT_OUTPUT_DIR_NAMES) == set(Category)


# ---------------------------------------------------------------- 便宜的那条路


def _stat_counter(monkeypatch) -> list[int]:
    counter = [0]
    real = os.stat

    def counting(path, *args, **kwargs):
        counter[0] += 1
        return real(path, *args, **kwargs)

    monkeypatch.setattr(os, "stat", counting)
    return counter


def test_csv_listing_does_not_scale_with_the_number_of_media_files(
    job, write_files, make_list, monkeypatch
) -> None:
    """列下拉框不该付整次扫描的代价：stat 次数与素材数量无关。"""
    make_list([("A1.JPG", "保留")])
    write_files(*[f"IMG_{i:04d}.JPG" for i in range(5)])

    counter = _stat_counter(monkeypatch)
    found = list_csv_candidates(WorkLayout(job))
    few = counter[0]

    write_files(*[f"EXTRA_{i:04d}.JPG" for i in range(20)])
    counter[0] = 0
    again = list_csv_candidates(WorkLayout(job))
    many = counter[0]

    assert [path.name for path in found] == ["选片清单.csv"]
    assert [path.name for path in again] == ["选片清单.csv"]
    assert many == few, "素材变多了，列 CSV 的 stat 次数不该跟着涨"


def test_full_scan_does_stat_every_media_file(
    job, write_files, make_list, monkeypatch
) -> None:
    """对照：完整扫描要逐文件 stat——所以它只该在真要算计划时做一次。"""
    make_list([("A1.JPG", "保留")])
    write_files(*[f"IMG_{i:04d}.JPG" for i in range(5)])

    counter = _stat_counter(monkeypatch)
    scan(WorkLayout(job))

    assert counter[0] >= 5


# ---------------------------------------------------------------- 改名走一遍全程


def test_renamed_output_folder_is_used_by_scan_and_plan(job, write_files, make_list) -> None:
    """人改了 config 里的输出文件夹名，扫描与计划都要认新的那个。"""
    write_files("A1.JPG")
    make_list([("A1.JPG", "精修")])
    config = AppConfig()
    config.output_dir_names = {**config.output_dir_names, Category.RETOUCH: "Retouch"}

    layout = config.layout_for(job)
    result = scan(layout)

    assert result.layout.output_dir(Category.RETOUCH) == job / "Retouch"

    plan = plan_for(prepare(result, None))

    assert [action.target for action in plan.actions] == [job / "Retouch" / "A1.JPG"]


def test_files_in_a_renamed_output_folder_are_placed_not_candidates(
    job, write_files, make_list
) -> None:
    write_files("A1.JPG", folder="Retouch")
    make_list([("A1.JPG", "精修")])
    config = AppConfig()
    config.output_dir_names = {**config.output_dir_names, Category.RETOUCH: "Retouch"}

    result = scan(config.layout_for(job))

    assert result.candidates == {}
    assert set(result.placed) == {"A1"}
