"""选片清单解析：编码、分隔符、列名、状态映射。"""

from __future__ import annotations

from pathlib import Path

import pytest

from siungo_photo_moving.csv_reader import (
    apply_status_mapping,
    is_probable_list,
    parse_list,
    unknown_statuses,
)
from siungo_photo_moving.domain import Category
from siungo_photo_moving.errors import CsvParseError


def test_parse_standard_list(make_list) -> None:
    path = make_list(
        [
            ("SIU0001.JPG", "保留"),
            ("SIU0002.JPG", "精修"),
            ("SIU0003.JPG", "不保留"),
        ]
    )
    parsed = parse_list(path)
    assert [row.category for row in parsed.rows] == [
        Category.KEEP,
        Category.RETOUCH,
        Category.REJECT,
    ]
    assert [row.stem for row in parsed.rows] == ["SIU0001", "SIU0002", "SIU0003"]
    assert parsed.column_map["name"] == "文件名"
    assert parsed.column_map["status"] == "状态"
    assert parsed.column_map["time"] == "拍摄时间"


def test_gbk_encoded_list(make_list) -> None:
    path = make_list([("A1.JPG", "保留")], encoding="gb18030")
    parsed = parse_list(path)
    assert parsed.rows[0].category is Category.KEEP
    assert parsed.encoding != "utf-8-sig"


def test_tab_delimited_list(make_list) -> None:
    path = make_list([("A1.JPG", "精修")], delimiter="\t")
    parsed = parse_list(path)
    assert parsed.delimiter == "\t"
    assert parsed.rows[0].category is Category.RETOUCH


def test_header_synonyms(make_list) -> None:
    path = make_list([("A1.JPG", "保留")], header=("文件名称", "标记"))
    parsed = parse_list(path)
    assert parsed.column_map["name"] == "文件名称"
    assert parsed.column_map["status"] == "标记"
    assert parsed.rows[0].category is Category.KEEP


def test_custom_column_override(make_list) -> None:
    path = make_list([("A1.JPG", "保留")], header=("照片编号", "结论"))
    with pytest.raises(CsvParseError):
        parse_list(path)
    parsed = parse_list(path, overrides={"name": "照片编号", "status": "结论"})
    assert parsed.rows[0].category is Category.KEEP


def test_missing_required_column_raises(make_list) -> None:
    path = make_list([("A1.JPG", "保留")], header=("文件名", "形容"))
    with pytest.raises(CsvParseError):
        parse_list(path)


def test_unknown_status_is_not_guessed(make_list) -> None:
    path = make_list([("A1.JPG", "待定"), ("A2.JPG", "保留")])
    parsed = parse_list(path)
    assert parsed.rows[0].category is None
    assert parsed.rows[1].category is Category.KEEP
    assert unknown_statuses(parsed) == ["待定"]


def test_apply_status_mapping(make_list) -> None:
    path = make_list([("A1.JPG", "待定")])
    parsed = parse_list(path)
    mapped = apply_status_mapping(parsed, {"待定": Category.RETOUCH})
    assert mapped.rows[0].category is Category.RETOUCH
    assert unknown_statuses(mapped) == []


@pytest.mark.parametrize(
    ("status", "expected"),
    [
        ("保留", Category.KEEP),
        (" KEEP ", Category.KEEP),
        ("Keep", Category.KEEP),
        ("精修", Category.RETOUCH),
        ("不保留", Category.REJECT),
        ("删除", Category.REJECT),
        ("-", Category.REJECT),
        ("×", Category.REJECT),
        ("否", Category.REJECT),
        ("NO", Category.REJECT),
    ],
)
def test_status_synonyms(make_list, status: str, expected: Category) -> None:
    path = make_list([("A1.JPG", status)])
    assert parse_list(path).rows[0].category is expected


def test_empty_status_is_unknown(make_list) -> None:
    path = make_list([("A1.JPG", "")])
    assert parse_list(path).rows[0].category is None


def test_empty_file_raises(tmp_path: Path) -> None:
    path = tmp_path / "empty.csv"
    path.write_text("", encoding="utf-8")
    with pytest.raises(CsvParseError):
        parse_list(path)


def test_blank_rows_are_skipped(make_list) -> None:
    path = make_list([("A1.JPG", "保留"), ("", ""), ("A2.JPG", "保留")])
    parsed = parse_list(path)
    assert len(parsed.rows) == 2


def test_is_probable_list(make_list, tmp_path: Path) -> None:
    good = make_list([("A1.JPG", "保留")], name="good.csv")
    bad = tmp_path / "other.csv"
    bad.write_text("a,b,c\n1,2,3\n", encoding="utf-8")
    assert is_probable_list(good) is True
    assert is_probable_list(bad) is False
