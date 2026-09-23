"""整理会话：一次整理任务的状态与迁移。

界面只负责把快照画出来、把动作转发进来、把该问人的问题问出去；
「换一份清单之后预览还算不算数」「什么时候该清掉上一份计划」「搬完要不要写报告」
这些规则全部住在这里（见 CONTEXT.md 的「预览」「整理报告」）。

线程纪律：迁移由工作线程发起，结果以 ``Snapshot`` 的形式经事件队列交给主线程；
主线程只读快照，不直接改会话内部。
"""

from __future__ import annotations

import logging
from collections.abc import Callable, Mapping
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from .config import AppConfig
from .domain import Category, ExecutionResult, MovePlan
from .errors import SiungoError, WorkRootError
from .executor import execute as execute_plan
from .layout import INBOX_DIR_NAME, ScanResult, WorkLayout
from .reporter import write_report as write_report_file
from .scanner import check_root as check_work_root
from .scanner import list_csv_candidates as list_csv_files
from .scanner import scan as scan_work_root
from .workflow import Task, choose_list, plan_for, prepare

log = logging.getLogger(__name__)


#: 会话要用的那几步。真实现（``Pipeline.real``）+ 测试替身 = 这个 seam 上真的有两个 adapter，
#: 所以它值得存在；会话因此可以在不碰磁盘、不开界面的情况下被测。
@dataclass(frozen=True)
class Pipeline:
    check_root: Callable[[WorkLayout], None]
    list_csv: Callable[[WorkLayout], list[Path]]
    scan: Callable[[WorkLayout], ScanResult]
    prepare: Callable[..., Task]
    plan: Callable[..., MovePlan]
    execute: Callable[..., ExecutionResult]
    write_report: Callable[..., Path]

    @classmethod
    def real(cls) -> Pipeline:
        return cls(
            check_root=check_work_root,
            list_csv=list_csv_files,
            scan=scan_work_root,
            prepare=prepare,
            plan=plan_for,
            execute=execute_plan,
            write_report=write_report_file,
        )


@dataclass(frozen=True)
class Snapshot:
    """界面渲染一次所需要的全部东西。只读。"""

    work_root: Path | None
    list_path: Path | None
    list_options: tuple[Path, ...]
    status: str
    plan: MovePlan | None
    result: ExecutionResult | None
    status_mapping: Mapping[str, Category]
    report_path: Path | None
    report_error: str
    #: 这份计划是否已经被执行过。执行过的计划不再重复执行（界面据此禁用按钮）。
    plan_spent: bool = False

    #: 下拉框要显示的条目。没有候选时给一个占位，免得界面空着。
    @property
    def list_names(self) -> tuple[str, ...]:
        if not self.list_options:
            return ("（没找到 CSV）",)
        return tuple(path.name for path in self.list_options)

    @property
    def can_preview(self) -> bool:
        return self.work_root is not None and self.list_path is not None

    @property
    def can_run(self) -> bool:
        return self.plan is not None and bool(self.plan.actions) and not self.plan_spent

    @property
    def can_report(self) -> bool:
        return self.plan is not None


@dataclass
class TaskSession:
    """一次整理任务。构造一次，用一个工作目录喂到底。"""

    settings: AppConfig
    pipeline: Pipeline = field(default_factory=Pipeline.real)

    work_root: Path | None = None
    list_path: Path | None = None
    list_options: tuple[Path, ...] = ()
    status_mapping: dict[str, Category] = field(default_factory=dict)
    plan: MovePlan | None = None
    result: ExecutionResult | None = None
    status: str = "先选择工作目录"
    report_path: Path | None = None
    report_error: str = ""
    plan_spent: bool = False

    # ---------------------------------------------------------------- 读

    def snapshot(self) -> Snapshot:
        return Snapshot(
            work_root=self.work_root,
            list_path=self.list_path,
            list_options=self.list_options,
            status=self.status,
            plan=self.plan,
            result=self.result,
            status_mapping=dict(self.status_mapping),
            report_path=self.report_path,
            report_error=self.report_error,
            plan_spent=self.plan_spent,
        )

    # ---------------------------------------------------------------- 迁移

    def open_work_dir(self, root: Path) -> Snapshot:
        """认下一个工作目录，并顺手挑一份选片清单。

        这一步只做便宜的事：确认目录在、列出两层里的 CSV。
        逐文件 stat 的完整扫描留给 :meth:`preview`——列个下拉框不该付整次扫描的代价。
        """
        layout = self.settings.layout_for(Path(root))
        try:
            self.pipeline.check_root(layout)
            found = self.pipeline.list_csv(layout)
        except WorkRootError as exc:
            self.work_root = None
            self.list_path = None
            self.list_options = ()
            self._invalidate()
            self.status = str(exc)
            return self.snapshot()

        self.work_root = layout.root
        self.settings.last_work_dir = str(layout.root)
        self.settings.save()

        choice = choose_list(found)
        self.list_options = choice.options
        self.status_mapping = {}
        self._invalidate()

        if not choice.options:
            self.list_path = None
            self.status = f"在 {layout.root.name} 和 {INBOX_DIR_NAME} 两层里都没找到 CSV"
            return self.snapshot()

        self.list_path = choice.path
        self.status = choice.reason
        return self.snapshot()

    def use_list(self, path: Path) -> Snapshot:
        """人手动指定了一份清单（可能在工作目录之外）。输入框只留这一份。"""
        self.list_options = (Path(path),)
        return self._adopt_list(Path(path))

    def use_list_name(self, name: str) -> Snapshot:
        """从扫描出来的候选里选一份。"""
        path = next((item for item in self.list_options if item.name == name), None)
        if path is None:
            return self.snapshot()
        return self._adopt_list(path)

    def set_options(
        self,
        *,
        extract_videos: bool | None = None,
        fallback_by_time: bool | None = None,
        write_report: bool | None = None,
    ) -> Snapshot:
        """记下界面上的开关。真的变了才作废上一份预览。"""
        changed = False
        for name, value in (
            ("extract_videos", extract_videos),
            ("fallback_by_time", fallback_by_time),
            ("write_report", write_report),
        ):
            if value is None or getattr(self.settings, name) == bool(value):
                continue
            setattr(self.settings, name, bool(value))
            changed = True
        if changed:
            self.settings.save()
            self._invalidate()
        return self.snapshot()

    def preview(self) -> Snapshot:
        """按清单与当前开关算出搬运计划。

        清单里有不认识的「状态映射」时抛 ``StatusMappingRequired``，
        由界面问人之后走 :meth:`map_statuses`。
        """
        if self.work_root is None or self.list_path is None:
            raise SiungoError("请先选择工作目录和选片清单。")

        self._invalidate()
        layout = self.settings.layout_for(self.work_root)
        scan_result = self.pipeline.scan(layout)
        task = self.pipeline.prepare(scan_result, self.list_path, self.status_mapping)
        plan = self.pipeline.plan(
            task,
            extract_videos=self.settings.extract_videos,
            fallback_by_time=self.settings.fallback_by_time,
        )
        self.plan = plan
        self.plan_spent = False
        self.status = (
            f"预览完成：{plan.total_files} 个文件待搬运，{len(plan.issues)} 条提示"
            if plan.actions
            else "预览完成：没有任何文件需要搬运"
        )
        return self.snapshot()

    def map_statuses(self, mapping: Mapping[str, Category]) -> Snapshot:
        """人指定了未识别状态的归属。上一份预览作废。"""
        self.status_mapping.update(mapping)
        self._invalidate()
        return self.snapshot()

    def run(
        self,
        *,
        cancel_event: Any = None,
        on_progress: Callable[..., None] | None = None,
    ) -> Snapshot:
        """执行当前计划；勾了「搬运后写出整理报告」就顺带写一份。"""
        if self.plan is None:
            raise SiungoError("还没有可执行的预览。")

        result = self.pipeline.execute(
            self.plan, cancel_event=cancel_event, on_progress=on_progress
        )
        self.result = result
        self.plan_spent = True
        self.status = (
            f"完成：移动 {result.moved_count} 个 / 跳过 {len(result.skipped)} 个 "
            f"/ 失败 {result.failed_count} 个" + ("（已取消）" if result.cancelled else "")
        )
        if self.settings.write_report:
            # 报告是附带产物：写不出来不能把已经搬完的结果吞掉，只记下来。
            try:
                self._write_report(None)
            except OSError as exc:
                log.warning("整理报告写出失败：%s", exc)
        return self.snapshot()

    def export_report(self, path: Path | None = None) -> Path:
        """把报告写到指定位置（``None`` 表示用工作目录下的默认名）。"""
        if self.plan is None:
            raise SiungoError("还没有可导出的预览。")
        return self._write_report(path)

    def invalidate(self) -> Snapshot:
        """作废当前预览（界面在重新算之前可以先清干净）。"""
        self._invalidate()
        return self.snapshot()

    # ---------------------------------------------------------------- 内部

    def _adopt_list(self, path: Path) -> Snapshot:
        self.list_path = path
        self.status_mapping = {}
        self._invalidate()
        self.status = f"已选择清单：{path.name}"
        return self.snapshot()

    def _invalidate(self) -> None:
        self.plan = None
        self.result = None
        self.report_path = None
        self.report_error = ""
        self.plan_spent = False

    def _write_report(self, path: Path | None) -> Path:
        assert self.plan is not None  # 由调用方保证
        try:
            target = self.pipeline.write_report(self.plan, self.result, path)
        except OSError as exc:
            self.report_error = str(exc)
            raise
        self.report_path = target
        self.report_error = ""
        return target
