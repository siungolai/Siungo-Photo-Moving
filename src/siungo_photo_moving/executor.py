"""执行：真的把文件搬走。单个文件失败不中断，随时可取消。"""

from __future__ import annotations

import logging
import shutil
from collections.abc import Callable
from datetime import datetime

from .domain import ExecutionResult, MoveAction, MovePlan, MoveRecord, Outcome
from .paths import as_long_path, ensure_parent_dir, path_exists

log = logging.getLogger(__name__)

ProgressCallback = Callable[[int, int, MoveRecord], None]


def execute(
    plan: MovePlan,
    *,
    cancel_event: object | None = None,
    on_progress: ProgressCallback | None = None,
) -> ExecutionResult:
    """按计划搬运。``cancel_event`` 是 threading.Event，置位后在下一个文件前停下。"""
    started = datetime.now()
    result = ExecutionResult(started_at=started.strftime("%Y-%m-%d %H:%M:%S"))
    total = len(plan.actions)
    log.info("开始执行：共 %d 个文件", total)

    for index, action in enumerate(plan.actions, start=1):
        if cancel_event is not None and getattr(cancel_event, "is_set", lambda: False)():
            result.cancelled = True
            log.info("已取消：剩余 %d 个文件未处理", total - index + 1)
            break

        record = _move_one(action)
        if record.outcome is Outcome.MOVED:
            result.moved.append(record)
        elif record.outcome is Outcome.FAILED:
            result.failed.append(record)
            log.warning("搬运失败 %s：%s", action.source, record.detail)
        else:
            result.skipped.append(record)
            log.info("跳过 %s：%s", action.source, record.detail)

        if on_progress is not None:
            try:
                on_progress(index, total, record)
            except Exception:  # 回调出错不影响搬运
                log.exception("进度回调出错")

    result.finished_at = datetime.now().strftime("%Y-%m-%d %H:%M:%S")
    log.info(
        "执行结束：移动 %d / 跳过 %d / 失败 %d%s",
        result.moved_count,
        len(result.skipped),
        result.failed_count,
        "（已取消）" if result.cancelled else "",
    )
    return result


def _move_one(action: MoveAction) -> MoveRecord:
    target = action.target
    try:
        # 建目录、判断存在、真正搬运必须用同一套长路径口径，
        # 否则超长路径下会出现「能搬却因为建不了目录而失败」。
        ensure_parent_dir(target)
        if path_exists(target):
            return MoveRecord(
                stem=action.stem,
                category=action.category,
                source=action.source,
                target=target,
                outcome=Outcome.CONFLICT,
                detail="目标已存在同名文件，跳过",
            )
        shutil.move(as_long_path(action.source), as_long_path(target))
        return MoveRecord(
            stem=action.stem,
            category=action.category,
            source=action.source,
            target=target,
            outcome=Outcome.MOVED,
        )
    except Exception as exc:  # noqa: BLE001 - 权限 / 占用 / 磁盘满 / 路径过长都只影响这一个文件
        return MoveRecord(
            stem=action.stem,
            category=action.category,
            source=action.source,
            target=target,
            outcome=Outcome.FAILED,
            detail=f"{type(exc).__name__}: {exc}",
        )


def human_size(num_bytes: int) -> str:
    size = float(num_bytes)
    for unit in ("B", "KB", "MB", "GB", "TB"):
        if size < 1024 or unit == "TB":
            return f"{size:.0f} {unit}" if unit == "B" else f"{size:.1f} {unit}"
        size /= 1024
    return f"{size:.1f} TB"
