"""执行：搬运、跳过、单个失败不中断、可取消。"""

from __future__ import annotations

import threading

from siungo_photo_moving.domain import Category, MoveAction, MovePlan, Outcome
from siungo_photo_moving.executor import execute, human_size
from siungo_photo_moving.paths import path_exists


def _plan(job, actions) -> MovePlan:
    return MovePlan(work_root=job, list_path=job / "清单.csv", actions=list(actions))


def _action(stem, source, target, category=Category.KEEP) -> MoveAction:
    return MoveAction(stem=stem, category=category, source=source, target=target)


def test_execute_moves_files(job, write_files) -> None:
    paths = write_files("A1.JPG", "A1.ARW")
    target_dir = job / "保留"
    plan = _plan(job, [_action("A1", path, target_dir / path.name) for path in paths])

    result = execute(plan)

    assert result.moved_count == 2
    assert result.failed_count == 0
    assert (target_dir / "A1.JPG").exists()
    assert (target_dir / "A1.ARW").exists()
    assert not paths[0].exists()


def test_target_folder_is_created(job, write_files) -> None:
    path = write_files("A1.JPG")[0]
    target_dir = job / "精修"
    assert not target_dir.exists()

    execute(_plan(job, [_action("A1", path, target_dir / "A1.JPG")]))

    assert target_dir.is_dir()


def test_existing_target_is_skipped_not_overwritten(job, write_files) -> None:
    source = write_files("A1.JPG")[0]
    target_dir = job / "保留"
    target_dir.mkdir()
    occupied = target_dir / "A1.JPG"
    occupied.write_bytes(b"existing")

    result = execute(_plan(job, [_action("A1", source, occupied)]))

    assert result.moved_count == 0
    assert len(result.skipped) == 1
    assert result.skipped[0].outcome is Outcome.CONFLICT
    assert occupied.read_bytes() == b"existing"
    assert source.exists()


def test_single_failure_does_not_stop_the_rest(job, write_files, monkeypatch) -> None:
    import siungo_photo_moving.executor as executor_module

    first = write_files("A1.JPG")[0]
    second = write_files("A2.JPG")[0]
    real_move = executor_module.shutil.move

    def flaky(src, dst):
        if str(src).endswith("A1.JPG"):
            raise OSError("文件被占用")
        return real_move(src, dst)

    monkeypatch.setattr(executor_module.shutil, "move", flaky)
    target_dir = job / "保留"
    plan = _plan(
        job,
        [
            _action("A1", first, target_dir / "A1.JPG"),
            _action("A2", second, target_dir / "A2.JPG"),
        ],
    )

    result = execute(plan)

    assert result.failed_count == 1
    assert result.moved_count == 1
    assert "文件被占用" in result.failed[0].detail
    assert (target_dir / "A2.JPG").exists()
    assert first.exists()


def test_cancel_stops_remaining_files(job, write_files) -> None:
    paths = write_files("A1.JPG", "A2.JPG", "A3.JPG")
    target_dir = job / "保留"
    plan = _plan(job, [_action(path.stem, path, target_dir / path.name) for path in paths])

    cancel = threading.Event()
    seen: list[int] = []

    def on_progress(index: int, total: int, record) -> None:
        seen.append(index)
        if index == 1:
            cancel.set()

    result = execute(plan, cancel_event=cancel, on_progress=on_progress)

    assert result.cancelled is True
    assert result.moved_count == 1
    assert seen == [1]
    assert not (target_dir / "A2.JPG").exists()


def test_progress_reports_index_and_total(job, write_files) -> None:
    paths = write_files("A1.JPG", "A2.JPG")
    target_dir = job / "保留"
    plan = _plan(job, [_action(path.stem, path, target_dir / path.name) for path in paths])

    seen: list[tuple[int, int]] = []
    execute(plan, on_progress=lambda index, total, record: seen.append((index, total)))

    assert seen == [(1, 2), (2, 2)]


def test_execution_result_keeps_timestamps(job, write_files) -> None:
    result = execute(_plan(job, []))
    assert result.started_at and result.finished_at


def test_human_size() -> None:
    assert human_size(512) == "512 B"
    assert human_size(2048) == "2.0 KB"
    assert human_size(5 * 1024 * 1024) == "5.0 MB"


def test_move_into_a_very_long_target_path(job, write_files, deep_path, deny_long_plain_paths) -> None:
    """目标在超长路径下也要能搬——不能只有 shutil.move 走了长路径形式。"""
    source = write_files("A1.JPG")[0]
    target_dir = deep_path(job / "deep")
    assert len(str(target_dir)) >= 240
    target = target_dir / "A1.JPG"

    result = execute(_plan(job, [_action("A1", source, target)]))

    assert result.moved_count == 1
    assert result.failed_count == 0
    assert path_exists(target)
    assert not source.exists()
