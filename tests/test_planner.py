"""计划：三分类、未提及素材、视频开关、重名跳过、重复运行幂等。"""

from __future__ import annotations

import datetime
import os

from siungo_photo_moving.domain import Category, Outcome
from siungo_photo_moving.workflow import plan_for, prepare

EPOCH = 1_700_000_000


def _stamp_for(epoch: float) -> str:
    return datetime.datetime.fromtimestamp(epoch).strftime("%Y-%m-%d %H:%M:%S")


def _plan(job, list_path, config, **kwargs):
    return plan_for(prepare(job, list_path, config), config, **kwargs)


def test_three_categories_split(job, write_files, make_list, config) -> None:
    write_files("A1.JPG", "A1.ARW", "A2.JPG", "A3.JPG", "A4.JPG")
    path = make_list([("A1.JPG", "精修"), ("A2.JPG", "保留")])
    plan = _plan(job, path, config)

    by_category: dict[Category, set[str]] = {}
    for action in plan.actions:
        by_category.setdefault(action.category, set()).add(action.stem)
    assert by_category[Category.RETOUCH] == {"A1"}
    assert by_category[Category.KEEP] == {"A2"}
    assert by_category[Category.REJECT] == {"A3", "A4"}
    assert plan.total_files == 5  # A1 的 JPG + ARW 一起走
    assert plan.issues == []


def test_targets_are_flat_under_work_root(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    path = make_list([("A1.JPG", "精修")])
    plan = _plan(job, path, config)
    assert plan.actions[0].target == job / "精修" / "A1.JPG"


def test_unlisted_media_defaults_to_reject(job, write_files, make_list, config) -> None:
    write_files("A1.JPG", "B9.JPG")
    path = make_list([("A1.JPG", "精修")])
    plan = _plan(job, path, config)
    rejects = {a.stem for a in plan.actions if a.category is Category.REJECT}
    assert rejects == {"B9"}


def test_non_media_files_are_never_touched(job, write_files, make_list, config) -> None:
    write_files(
        "SiungoPhotoMoving.exe", "README.md", "使用说明.txt", "config.json", folder=""
    )
    write_files("A1.JPG")
    path = make_list([("A1.JPG", "保留")])
    plan = _plan(job, path, config)
    assert {a.source.name for a in plan.actions} == {"A1.JPG"}


def test_sidecar_travels_with_its_group(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    write_files("A1.xmp", folder="")
    path = make_list([("A1.JPG", "精修")])
    plan = _plan(job, path, config)
    assert {a.source.name for a in plan.actions} == {"A1.JPG", "A1.xmp"}
    assert {a.target.parent.name for a in plan.actions} == {"精修"}


def test_video_extraction_on(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    write_files("CLIP.MP4")
    path = make_list([("A1.JPG", "保留")])
    plan = _plan(job, path, config, extract_videos=True)
    videos = {a.stem for a in plan.actions if a.category is Category.VIDEO}
    assert videos == {"CLIP"}


def test_video_extraction_off_leaves_in_place(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    write_files("CLIP.MP4")
    path = make_list([("A1.JPG", "保留")])
    plan = _plan(job, path, config, extract_videos=False)
    assert all(a.category is not Category.VIDEO for a in plan.actions)
    left = {i.stem for i in plan.issues if i.outcome is Outcome.LEFT_IN_PLACE}
    assert left == {"CLIP"}


def test_video_row_in_list_is_not_classified(job, write_files, make_list, config) -> None:
    write_files("CLIP.MP4")
    path = make_list([("CLIP.MP4", "精修")])
    plan = _plan(job, path, config, extract_videos=True)
    assert [(a.stem, a.category) for a in plan.actions] == [("CLIP", Category.VIDEO)]
    assert any(i.outcome is Outcome.NOTED for i in plan.issues)


def test_target_conflict_is_skipped(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    write_files("A1.JPG", folder="保留")
    path = make_list([("A1.JPG", "保留")])
    plan = _plan(job, path, config)
    assert plan.actions == []
    assert [i.outcome for i in plan.issues] == [Outcome.CONFLICT]


def test_rerun_is_idempotent(job, write_files, make_list, config) -> None:
    write_files("A1.JPG", "A1.ARW", folder="精修")
    path = make_list([("A1.JPG", "精修")])
    plan = _plan(job, path, config)
    assert plan.actions == []
    assert {i.outcome for i in plan.issues} == {Outcome.ALREADY_PLACED}


def test_file_in_wrong_folder_is_corrected(job, write_files, make_list, config) -> None:
    write_files("A1.JPG", folder="保留")
    path = make_list([("A1.JPG", "精修")])
    plan = _plan(job, path, config)
    assert len(plan.actions) == 1
    action = plan.actions[0]
    assert action.category is Category.RETOUCH
    assert action.source.parent.name == "保留"
    assert action.target.parent.name == "精修"


def test_ambiguous_files_stay_put(job, write_files, make_list, config) -> None:
    first = write_files("A1.JPG")
    second = write_files("A2.JPG")
    os.utime(first[0], (EPOCH + 0.4, EPOCH + 0.4))
    os.utime(second[0], (EPOCH + 0.8, EPOCH + 0.8))
    path = make_list([("X.JPG", "保留", "", _stamp_for(EPOCH))])
    plan = _plan(job, path, config, fallback_by_time=True)
    assert plan.actions == []
    ambiguous = [i for i in plan.issues if i.outcome is Outcome.AMBIGUOUS]
    assert len(ambiguous) == 3  # 清单那一行 + 被命中的两个素材


def test_unmatched_row_is_reported(job, write_files, make_list, config) -> None:
    write_files("A2.JPG")
    path = make_list([("A1.JPG", "保留")])
    plan = _plan(job, path, config)
    assert any(i.outcome is Outcome.UNMATCHED for i in plan.issues)
    assert {a.stem for a in plan.actions} == {"A2"}


def test_plan_bytes_and_counts(job, write_files, make_list, config) -> None:
    write_files("A1.JPG", content=b"1234567890")
    path = make_list([("A1.JPG", "保留")])
    plan = _plan(job, path, config)
    assert plan.total_bytes == 10
    assert plan.counts_by_category()[Category.KEEP] == (1, 1)


def test_unreadable_shot_time_gets_its_own_hint(job, write_files, make_list, config) -> None:
    """时间的写法认不出来时，提示要说清是这个原因，而不是「素材不见了」。"""
    write_files("A2.JPG")
    path = make_list([("A1.JPG", "保留", "", "21/09/2026 15:54")])
    plan = _plan(job, path, config)
    hints = [i for i in plan.issues if i.outcome is Outcome.TIME_UNREADABLE]
    assert len(hints) == 1
    assert "拍摄时间" in hints[0].detail
    assert hints[0].stem == "A1"
    assert not any(i.outcome is Outcome.UNMATCHED for i in plan.issues)


def test_placed_row_with_unreadable_time_is_still_already_placed(
    job, write_files, make_list, config
) -> None:
    """已就位的素材不该因为时间写法怪就被报成异常。"""
    write_files("A1.JPG", folder="保留")
    path = make_list([("A1.JPG", "保留", "", "21/09/2026 15:54")])
    plan = _plan(job, path, config)
    assert plan.actions == []
    assert {i.outcome for i in plan.issues} == {Outcome.ALREADY_PLACED}
