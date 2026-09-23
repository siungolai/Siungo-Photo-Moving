"""领域规则：文件主干、视频判定。"""

from __future__ import annotations

import pytest

from siungo_photo_moving.domain import (
    CATEGORY_ORDER,
    MEDIA_EXTENSIONS,
    Category,
    Outcome,
    StemGroup,
    is_video_name,
    normalise_stem,
)


@pytest.mark.parametrize(
    ("raw", "expected"),
    [
        ("IMG_0001.JPG", "IMG_0001"),
        ("img_0001.arw", "IMG_0001"),
        ("  IMG_0001.JPG  ", "IMG_0001"),
        ("a.b.jpg", "A.B"),
        ("DSC_0001", "DSC_0001"),
        ("", ""),
        ("   ", ""),
    ],
)
def test_normalise_stem(raw: str, expected: str) -> None:
    assert normalise_stem(raw) == expected


@pytest.mark.parametrize(
    ("raw", "expected"),
    [
        ("20260921_C0108.MP4", True),
        ("a.mov", True),
        ("a.JPG", False),
        ("a.arw", False),
        ("", False),
    ],
)
def test_is_video_name(raw: str, expected: bool) -> None:
    assert is_video_name(raw) is expected


def test_media_extensions_cover_jpg_arw_mp4() -> None:
    assert {".jpg", ".arw", ".mp4"} <= MEDIA_EXTENSIONS


def test_category_classification_flag() -> None:
    assert Category.RETOUCH.is_classification
    assert Category.REJECT.is_classification
    assert not Category.VIDEO.is_classification


def test_category_order_comes_from_one_place() -> None:
    """分类的先后只有 ``CATEGORY_ORDER`` 一处定义，枚举成员从它取号。"""
    assert [category.order for category in CATEGORY_ORDER] == [0, 1, 2, 3]
    assert Category.RETOUCH.order < Category.KEEP.order < Category.REJECT.order
    assert Category.VIDEO.order == 3


def test_outcome_order_puts_actionable_ones_first() -> None:
    """需要人动手的排在提示前面。"""
    assert Outcome.CONFLICT.order < Outcome.AMBIGUOUS.order < Outcome.UNMATCHED.order
    assert Outcome.UNMATCHED.order < Outcome.NOTED.order
    assert Outcome.NOTED.order < Outcome.ALREADY_PLACED.order


def test_stem_group_is_video_only_when_all_media_are_video(tmp_path) -> None:
    from siungo_photo_moving.scanner import group_files

    (tmp_path / "a.mp4").write_bytes(b"x")
    assert group_files([tmp_path / "a.mp4"])["A"].is_video is True

    (tmp_path / "b.jpg").write_bytes(b"x")
    (tmp_path / "b.mp4").write_bytes(b"x")
    assert group_files([tmp_path / "b.jpg", tmp_path / "b.mp4"])["B"].is_video is False


def test_stem_group_totals(tmp_path) -> None:
    from siungo_photo_moving.scanner import group_files

    (tmp_path / "c.jpg").write_bytes(b"12345")
    (tmp_path / "c.arw").write_bytes(b"1234567890")
    group = group_files(list(tmp_path.iterdir()))["C"]
    assert isinstance(group, StemGroup)
    assert len(group.files) == 2
    assert group.total_size == 15
