"""扫描：同主群、侧车文件、输出目录不算候选。"""

from __future__ import annotations

from pathlib import Path

import pytest

from siungo_photo_moving.config import AppConfig
from siungo_photo_moving.domain import INBOX_DIR_NAME
from siungo_photo_moving.errors import WorkRootError
from siungo_photo_moving.paths import as_long_path
from siungo_photo_moving.scanner import group_files, scan


def test_pairs_raw_and_jpg_into_one_group(job, write_files) -> None:
    write_files("SIU0001.JPG", "SIU0001.ARW", "SIU0002.JPG")
    result = scan(job, AppConfig().output_dir_names)
    assert set(result.candidates) == {"SIU0001", "SIU0002"}
    assert len(result.candidates["SIU0001"].files) == 2
    assert result.candidate_file_count == 3


def test_ignores_non_media_files(job, write_files, write_sidecar) -> None:
    write_files("SIU0001.JPG")
    write_sidecar("SiungoPhotoMoving.exe", "README.md", "笔记.txt", "config.json")
    result = scan(job, AppConfig().output_dir_names)
    assert set(result.candidates) == {"SIU0001"}


def test_list_file_is_not_a_candidate(job, write_files, make_list) -> None:
    write_files("SIU0001.JPG")
    make_list([("SIU0001.JPG", "保留")])
    result = scan(job, AppConfig().output_dir_names)
    assert set(result.candidates) == {"SIU0001"}
    assert [path.name for path in result.csv_candidates] == ["选片清单.csv"]


def test_sidecar_follows_its_group(job, write_files, write_sidecar) -> None:
    write_files("SIU0001.JPG")
    write_sidecar("SIU0001.xmp")
    result = scan(job, AppConfig().output_dir_names)
    names = {item.path.name for item in result.candidates["SIU0001"].files}
    assert names == {"SIU0001.JPG", "SIU0001.xmp"}


def test_orphan_sidecar_is_dropped(job, write_sidecar) -> None:
    write_sidecar("ORPHAN.xmp")
    result = scan(job, AppConfig().output_dir_names)
    assert result.candidates == {}


def test_output_folders_are_placed_not_candidates(job, write_files) -> None:
    write_files("SIU0001.JPG", folder="精修")
    write_files("SIU0002.JPG", folder="视频")
    result = scan(job, AppConfig().output_dir_names)
    assert result.candidates == {}
    assert set(result.placed) == {"SIU0001", "SIU0002"}


def test_files_in_root_and_inbox_both_count(job, write_files) -> None:
    write_files("A1.JPG", folder="")
    write_files("A2.JPG")
    result = scan(job, AppConfig().output_dir_names)
    assert set(result.candidates) == {"A1", "A2"}


def test_csv_candidates_only_from_two_shallow_layers(job, write_files, make_list) -> None:
    make_list([("X.JPG", "保留")], name="root.csv")
    make_list([("X.JPG", "保留")], name="inbox.csv", folder=INBOX_DIR_NAME)
    write_files("deep.csv", folder="子目录/更深")
    result = scan(job, AppConfig().output_dir_names)
    assert {path.name for path in result.csv_candidates} == {"root.csv", "inbox.csv"}


def test_generated_report_is_not_a_list_candidate(job, write_files, make_list) -> None:
    """程序自己写出的整理报告不能被当成第二份选片清单。"""
    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    (job / "整理报告_20260922_120000.csv").write_text(
        "序号,文件主干,分类,原文件名,原路径,目标路径,结果,说明\n"
        "1,A1,保留,A1.JPG,C:\\a,C:\\b\\A1.JPG,已移动,\n",
        encoding="utf-8-sig",
    )
    result = scan(job, AppConfig().output_dir_names)
    assert [path.name for path in result.csv_candidates] == ["选片清单.csv"]


def test_missing_work_root_raises(tmp_path: Path) -> None:
    with pytest.raises(WorkRootError):
        scan(tmp_path / "不存在", AppConfig().output_dir_names)


def test_group_files_sorts_files_by_name(tmp_path: Path) -> None:
    for name in ("A1.JPG", "A1.ARW", "A1.xmp"):
        (tmp_path / name).write_bytes(b"x")
    group = group_files(list(tmp_path.iterdir()))["A1"]
    assert [item.path.name for item in group.files] == ["A1.ARW", "A1.JPG", "A1.xmp"]


def test_scan_reads_media_behind_a_very_long_path(
    tmp_path: Path, deep_path, deny_long_plain_paths
) -> None:
    """素材躺在超长路径下也要扫得出来（未开长路径支持的机器同样）。"""
    root = deep_path(tmp_path / "long")
    inbox = root / INBOX_DIR_NAME
    Path(as_long_path(inbox)).mkdir(parents=True, exist_ok=True)
    Path(as_long_path(inbox / "SIU0001.JPG")).write_bytes(b"x")

    result = scan(root, AppConfig().output_dir_names)

    assert set(result.candidates) == {"SIU0001"}
    assert result.candidate_file_count == 1
