"""计划：三分类、未提及素材、视频开关、重名跳过、重复运行幂等。"""

from __future__ import annotations

import datetime
import os
from pathlib import Path

import pytest

from siungo_photo_moving.csv_reader import parse_list
from siungo_photo_moving.domain import Category, Outcome
from siungo_photo_moving.errors import SiungoError
from siungo_photo_moving.layout import INBOX_DIR_NAME, WorkLayout
from siungo_photo_moving.paths import as_long_path
from siungo_photo_moving.planner import build_plan
from siungo_photo_moving.scanner import scan
from siungo_photo_moving.workflow import plan_for, prepare

EPOCH = 1_700_000_000


def _stamp_for(epoch: float) -> str:
    return datetime.datetime.fromtimestamp(epoch).strftime("%Y-%m-%d %H:%M:%S")


def _plan(job, list_path, config, **kwargs):
    return plan_for(prepare(scan(WorkLayout(job)), list_path), **kwargs)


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
    """同一个主干在待分类与目标文件夹各有一份：一份重名跳过，一份已经在位。

    以前只会报「重名跳过」，已经在位的那一份一句都不提——因为按主干命中之后，
    另一半根本没被看过（同主群被拆开的那个缺口）。
    """
    write_files("A1.JPG")
    write_files("A1.JPG", folder="保留")
    path = make_list([("A1.JPG", "保留")])
    plan = _plan(job, path, config)

    assert plan.actions == []
    assert [i.outcome for i in plan.issues] == [Outcome.CONFLICT, Outcome.ALREADY_PLACED]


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


# ---------------------------------------------------------------- 同主群不可拆分


def test_a_split_group_is_reunited(job, write_files, make_list, config) -> None:
    """同主群被拆到两处时，整群一起走去同一个分类（CONTEXT.md：「不可拆分」）。

    以前只有候选位置的那一半会走，已经躺在输出文件夹里的另一半原地不动、
    而且一条提示都没有——一个文件主干被永久留在两个分类文件夹里。
    """
    write_files("A1.ARW")  # 候选位置
    write_files("A1.JPG", folder="精修")  # 错分类的那一半
    path = make_list([("A1.JPG", "保留")])

    plan = _plan(job, path, config)

    assert sorted((a.source.name, a.target.parent.name) for a in plan.actions) == [
        ("A1.ARW", "保留"),
        ("A1.JPG", "保留"),
    ]
    assert plan.issues == []


def test_a_stray_half_in_a_wrong_folder_is_corrected_too(
    job, write_files, make_list, config
) -> None:
    """候选那一半在待分类、另一半在错的输出文件夹：两个都要被搬到对的分类。"""
    write_files("A1.JPG")
    write_files("A1.ARW", folder="不保留")
    path = make_list([("A1.JPG", "精修")])

    plan = _plan(job, path, config)

    assert {a.target.parent.name for a in plan.actions} == {"精修"}
    assert {a.source.name for a in plan.actions} == {"A1.JPG", "A1.ARW"}


def test_a_group_already_whole_in_the_right_folder_stays_put(
    job, write_files, make_list, config
) -> None:
    write_files("A1.JPG", "A1.ARW", folder="精修")
    path = make_list([("A1.JPG", "精修")])

    plan = _plan(job, path, config)

    assert plan.actions == []
    assert {i.outcome for i in plan.issues} == {Outcome.ALREADY_PLACED}


# ---------------------------------------------------------------- 视频只有一个去向


def test_a_second_run_does_not_drag_a_video_back_out_of_the_video_folder(
    job, write_files, make_list, config
) -> None:
    """视频不参与三分类：清单里就算写了「精修」，已经进 视频/ 的视频也不该被拖走。

    少了这条，重复运行会把视频从 视频/ 搬回三分类文件夹——既不幂等，也违反
    README 里「视频不参与三分类」的承诺。
    """
    write_files("CLIP.MP4", folder="视频")
    path = make_list([("CLIP.MP4", "精修")])

    plan = _plan(job, path, config, extract_videos=True)

    assert plan.actions == []
    assert {i.outcome for i in plan.issues} == {Outcome.ALREADY_PLACED}


def test_video_extraction_off_leaves_a_split_video_alone(
    job, write_files, make_list, config
) -> None:
    write_files("CLIP.MP4")
    path = make_list([("CLIP.MP4", "精修")])

    plan = _plan(job, path, config, extract_videos=False)

    assert plan.actions == []
    assert Outcome.LEFT_IN_PLACE in {i.outcome for i in plan.issues}


# ---------------------------------------------------------------- 不变量有落点


def test_every_candidate_stem_is_covered(job, write_files, make_list, config) -> None:
    """扫描范围内的每个素材，要么进了计划、要么带着原因留下。

    覆盖性原本只是「最后一步排在最后」这条次序纪律，没有任何地方断言。
    """
    write_files("A1.JPG", "A2.JPG", "A3.DNG", "CLIP.MP4", "MIX.MOV", "MIX.JPG")
    write_files("A2.JPG", folder="保留")  # 同名两处
    path = make_list([("A1.JPG", "精修"), ("A2.JPG", "保留"), ("CLIP.MP4", "保留")])

    task = prepare(scan(WorkLayout(job)), path)
    plan = plan_for(task, extract_videos=True, fallback_by_time=True)

    candidates = set(scan(WorkLayout(job)).candidates)

    assert plan.covered_stems() >= candidates


def test_unresolved_status_is_refused_instead_of_faked_as_missing(
    job, write_files, make_list, config
) -> None:
    """状态还没定的清单，planner 直接拒绝——不该伪造一条「清单有行、未见素材」。

    对素材明明就在磁盘上的行来说，那句话是假的（CONTEXT.md 的「未匹配行」）。
    正常路径上 ``workflow.prepare`` 会先拦住并让人指定归属；这里测的是它被绕过时的表现。
    """
    write_files("A3.DNG")
    path = make_list([("A3.DNG", "待定")])
    parsed = parse_list(path)
    assert parsed.rows[0].category is None  # 确认这一行确实没被识别

    with pytest.raises(SiungoError) as excinfo:
        build_plan(scan(WorkLayout(job)), parsed)

    assert "待定" in str(excinfo.value)
    assert Outcome.UNMATCHED.value not in str(excinfo.value)


# ---------------------------------------------------------------- 长路径纪律


def test_total_bytes_is_a_pure_calculation(job, write_files, make_list, config) -> None:
    """体积用扫描时量好的大小，计划不该再碰一次磁盘。

    以前 ``total_bytes`` 会重新 stat，而且失败时静默跳过——长路径下界面就这么打印
    「预计搬运体积：0」，一个不报错的错数字。
    """
    write_files("A1.JPG", content=b"1234567890")
    path = make_list([("A1.JPG", "保留")])
    plan = _plan(job, path, config)
    assert plan.total_bytes == 10

    (job / INBOX_DIR_NAME / "A1.JPG").unlink()  # 素材没了，计划里的数字不该变

    assert plan.total_bytes == 10


def test_plan_survives_a_machine_without_long_path_support(
    tmp_path, deny_long_plain_paths, deep_path
) -> None:
    """素材躺在超长路径下时，计划照样算得出来、体积照样是对的。

    planner 与 domain 曾经绕过 ``paths`` 直接碰磁盘（``target.exists()`` /
    ``resolve()`` / ``stat()``），在没开长路径支持的机器上预览会直接抛错失败。
    """
    root = deep_path(tmp_path / "long")
    inbox = root / INBOX_DIR_NAME
    material = inbox / "A1.JPG"
    assert len(str(material)) > 240, "路径没超过阈值，这条测试就没意义了"
    with pytest.raises(OSError):
        material.exists()  # 证明这台「机器」真的不支持长路径

    Path(as_long_path(inbox)).mkdir(parents=True, exist_ok=True)
    Path(as_long_path(inbox / "A1.JPG")).write_bytes(b"x" * 10000)
    Path(as_long_path(root / "选片清单.csv")).write_text(
        "文件名,状态\nA1.JPG,保留\n", encoding="utf-8"
    )

    plan = plan_for(prepare(scan(WorkLayout(root)), None))

    assert [action.target.parent.name for action in plan.actions] == ["保留"]
    assert plan.total_bytes == 10000
