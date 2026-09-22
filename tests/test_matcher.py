"""匹配：主干优先、时间兜底、歧义绝不猜。"""

from __future__ import annotations

import datetime
import os

from siungo_photo_moving.config import AppConfig
from siungo_photo_moving.csv_reader import parse_list
from siungo_photo_moving.matcher import match_rows, parse_shot_time
from siungo_photo_moving.scanner import scan

EPOCH = 1_700_000_000


def _stamp_for(epoch: float) -> str:
    """把时间戳写成清单里的本机时间写法（与 mtime 同口径）。"""
    return datetime.datetime.fromtimestamp(epoch).strftime("%Y-%m-%d %H:%M:%S")


def _candidates(job):
    return scan(job, AppConfig().output_dir_names).candidates


def test_parse_shot_time_roundtrip() -> None:
    assert parse_shot_time(_stamp_for(EPOCH)) == EPOCH


def test_parse_shot_time_rejects_garbage() -> None:
    assert parse_shot_time("") is None
    assert parse_shot_time("不是时间") is None


def test_match_by_stem_ignores_case_and_extension(job, write_files, make_list) -> None:
    write_files("SIU0001.JPG", "SIU0001.ARW")
    parsed = parse_list(make_list([("siu0001.jpg", "保留")]))
    outcome = match_rows(parsed, _candidates(job))
    assert set(outcome.by_stem) == {"SIU0001"}
    assert outcome.unmatched == []
    assert outcome.ambiguous == []


def test_time_fallback_matches_single_renamed_file(job, write_files, make_list) -> None:
    paths = write_files("RENAMED.JPG")
    os.utime(paths[0], (EPOCH + 0.4, EPOCH + 0.4))
    parsed = parse_list(make_list([("SIU9999.JPG", "保留", "", _stamp_for(EPOCH))]))
    outcome = match_rows(parsed, _candidates(job), fallback_by_time=True)
    assert set(outcome.by_time) == {"RENAMED"}
    assert outcome.unmatched == []
    assert outcome.ambiguous == []


def test_time_fallback_reports_ambiguity(job, write_files, make_list) -> None:
    first = write_files("A1.JPG")
    second = write_files("A2.JPG")
    os.utime(first[0], (EPOCH + 0.4, EPOCH + 0.4))
    os.utime(second[0], (EPOCH + 0.8, EPOCH + 0.8))
    parsed = parse_list(make_list([("X.JPG", "保留", "", _stamp_for(EPOCH))]))
    outcome = match_rows(parsed, _candidates(job), fallback_by_time=True)
    assert outcome.by_time == {}
    assert len(outcome.ambiguous) == 1
    assert outcome.ambiguous[0][1] == ["A1", "A2"]


def test_two_rows_same_time_are_ambiguous(job, write_files, make_list) -> None:
    paths = write_files("ONLY.JPG")
    os.utime(paths[0], (EPOCH, EPOCH))
    parsed = parse_list(
        make_list(
            [
                ("X1.JPG", "保留", "", _stamp_for(EPOCH)),
                ("X2.JPG", "精修", "", _stamp_for(EPOCH)),
            ]
        )
    )
    outcome = match_rows(parsed, _candidates(job), fallback_by_time=True)
    assert outcome.by_time == {}
    assert len(outcome.ambiguous) == 2


def test_fallback_can_be_turned_off(job, write_files, make_list) -> None:
    paths = write_files("RENAMED.JPG")
    os.utime(paths[0], (EPOCH, EPOCH))
    parsed = parse_list(make_list([("SIU9999.JPG", "保留", "", _stamp_for(EPOCH))]))
    outcome = match_rows(parsed, _candidates(job), fallback_by_time=False)
    assert outcome.by_time == {}
    assert len(outcome.unmatched) == 1


def test_video_is_excluded_from_time_fallback(job, write_files, make_list) -> None:
    paths = write_files("CLIP.MP4")
    os.utime(paths[0], (EPOCH, EPOCH))
    parsed = parse_list(make_list([("X.JPG", "保留", "", _stamp_for(EPOCH))]))
    outcome = match_rows(parsed, _candidates(job), fallback_by_time=True)
    assert outcome.by_time == {}
    assert len(outcome.unmatched) == 1


def test_unparsable_shot_time_is_flagged(job, write_files, make_list) -> None:
    """拍摄时间认不出来的行要被标记出来，好让界面说清「不是素材丢了」。"""
    write_files("A1.JPG")
    parsed = parse_list(make_list([("X.JPG", "保留", "", "21/09/2026 15:54")]))
    outcome = match_rows(parsed, _candidates(job), fallback_by_time=True)
    assert outcome.unreadable_time_stems == {"X"}
    assert [row.stem for row in outcome.unmatched] == ["X"]


def test_parsable_shot_time_is_not_flagged(job, write_files, make_list) -> None:
    write_files("A1.JPG")
    parsed = parse_list(make_list([("X.JPG", "保留", "", _stamp_for(EPOCH))]))
    outcome = match_rows(parsed, _candidates(job), fallback_by_time=True)
    assert outcome.unreadable_time_stems == set()


def test_duplicate_stem_in_list_keeps_first_row(job, write_files, make_list) -> None:
    write_files("A1.JPG")
    parsed = parse_list(
        make_list([("A1.JPG", "精修"), ("a1.jpg", "不保留")])
    )
    outcome = match_rows(parsed, _candidates(job))
    assert outcome.by_stem["A1"].status_raw == "精修"
