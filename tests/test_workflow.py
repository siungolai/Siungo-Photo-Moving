"""流程：清单自动定位、未识别状态拦截。"""

from __future__ import annotations

import pytest

from siungo_photo_moving.config import AppConfig
from siungo_photo_moving.domain import Category
from siungo_photo_moving.errors import ListNotFoundError, StatusMappingRequired
from siungo_photo_moving.scanner import scan
from siungo_photo_moving.workflow import choose_list, find_list, prepare


def _scan(job):
    return scan(job, AppConfig().output_dir_names)


def test_find_list_when_there_is_exactly_one(job, make_list) -> None:
    path = make_list([("A1.JPG", "保留")])
    assert find_list(_scan(job)) == path


def test_find_list_when_there_is_none(job, write_files) -> None:
    write_files("A1.JPG")
    with pytest.raises(ListNotFoundError):
        find_list(_scan(job))


def test_find_list_prefers_the_probable_one(job, make_list) -> None:
    make_list([("A1.JPG", "保留")], name="清单.csv")
    (job / "无关.csv").write_text("a,b\n1,2\n", encoding="utf-8")
    assert find_list(_scan(job)).name == "清单.csv"


def test_find_list_with_two_probable_raises(job, make_list) -> None:
    make_list([("A1.JPG", "保留")], name="a.csv")
    make_list([("A1.JPG", "保留")], name="b.csv")
    with pytest.raises(ListNotFoundError) as excinfo:
        find_list(_scan(job))
    assert len(excinfo.value.found) == 2


def test_find_list_in_inbox(job, make_list) -> None:
    path = make_list([("A1.JPG", "保留")], folder="待分类")
    assert find_list(_scan(job)) == path


def test_prepare_rejects_unknown_status(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    path = make_list([("A1.JPG", "待定")])
    with pytest.raises(StatusMappingRequired) as excinfo:
        prepare(job, path, config)
    assert excinfo.value.unknown == ["待定"]


def test_prepare_autodetects_list(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    path = make_list([("A1.JPG", "保留")], folder="待分类")
    task = prepare(job, None, config)
    assert task.parsed.path == path
    assert task.work_root == job
    assert set(task.scan.candidates) == {"A1"}


# ---------------------------------------------------------------- 挑清单
# 界面和命令行共用同一套挑选规则，免得两边各写一份、日后跑偏。


def test_choose_list_with_a_single_candidate(job, make_list) -> None:
    path = make_list([("A1.JPG", "保留")])
    choice = choose_list(_scan(job).csv_candidates)
    assert choice.path == path
    assert choice.decided is True
    assert choice.options == (path,)


def test_choose_list_when_there_is_none(job, write_files) -> None:
    write_files("A1.JPG")
    choice = choose_list(_scan(job).csv_candidates)
    assert choice.path is None
    assert choice.decided is False
    assert choice.options == ()


def test_choose_list_prefers_the_only_probable_one(job, make_list) -> None:
    make_list([("A1.JPG", "保留")], name="清单.csv")
    other = job / "无关.csv"
    other.write_text("a,b\n1,2\n", encoding="utf-8")
    choice = choose_list(_scan(job).csv_candidates)
    assert choice.path.name == "清单.csv"
    assert choice.decided is True


def test_choose_list_asks_the_human_when_two_look_alike(job, make_list) -> None:
    first = make_list([("A1.JPG", "保留")], name="a.csv")
    second = make_list([("A1.JPG", "保留")], name="b.csv")
    choice = choose_list(_scan(job).csv_candidates)
    assert choice.decided is False
    assert choice.probable == (first, second)
    assert choice.path == first  # 预选一份，但等用户确认
    assert "确认" in choice.reason


def test_choose_list_asks_the_human_when_none_looks_like_a_list(job, write_files) -> None:
    write_files("A1.JPG")
    (job / "a.csv").write_text("a,b\n1,2\n", encoding="utf-8")
    (job / "b.csv").write_text("x,y\n3,4\n", encoding="utf-8")
    choice = choose_list(_scan(job).csv_candidates)
    assert choice.decided is False
    assert choice.probable == ()
    assert len(choice.options) == 2


# ---------------------------------------------------------------- 状态映射


def test_prepare_accepts_a_human_made_status_mapping(job, write_files, make_list, config) -> None:
    """人工指定过归属的状态，不该再拦一次。"""
    write_files("A1.JPG")
    path = make_list([("A1.JPG", "待定")])
    task = prepare(job, path, config, {"待定": Category.KEEP})
    assert task.parsed.rows[0].category is Category.KEEP


def test_prepare_raises_only_for_statuses_left_unmapped(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    path = make_list([("A1.JPG", "待定"), ("A2.JPG", "再看看")])
    with pytest.raises(StatusMappingRequired) as excinfo:
        prepare(job, path, config, {"待定": Category.KEEP})
    assert excinfo.value.unknown == ["再看看"]
