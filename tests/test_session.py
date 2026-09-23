"""整理会话：状态与迁移。

这些规则以前住在 Tk 回调里（换清单之后预览还算不算数、什么时候清掉上一份计划、
按钮什么时候可点、搬完要不要写报告），所以只能靠手点界面验证。现在它们在这一个
interface 上，测试不需要 Tk、也不需要起线程。
"""

from __future__ import annotations

from dataclasses import replace
from pathlib import Path

import pytest

from siungo_photo_moving.config import AppConfig
from siungo_photo_moving.domain import Category, Outcome
from siungo_photo_moving.errors import SiungoError, StatusMappingRequired
from siungo_photo_moving.session import Pipeline, TaskSession


@pytest.fixture(autouse=True)
def _no_config_writes(monkeypatch) -> None:
    """会话会顺手记住上次的工作目录；测试里别真去写 %APPDATA%。"""
    monkeypatch.setattr(AppConfig, "save", lambda self, path=None: None)


def _session(config: AppConfig | None = None, **pipeline_overrides) -> TaskSession:
    pipeline = Pipeline.real()
    if pipeline_overrides:
        pipeline = replace(pipeline, **pipeline_overrides)
    return TaskSession(config if config is not None else AppConfig(), pipeline)


# ---------------------------------------------------------------- 认下工作目录


def test_open_work_dir_adopts_the_only_list(job, write_files, make_list) -> None:
    write_files("A1.JPG")
    path = make_list([("A1.JPG", "保留")])

    snap = _session().open_work_dir(job)

    assert snap.work_root == job
    assert snap.list_path == path
    assert snap.list_names == (path.name,)
    assert snap.can_preview is True
    assert "自动选中" in snap.status


def test_open_work_dir_without_a_csv_says_where_it_looked(job, write_files) -> None:
    write_files("A1.JPG")

    snap = _session().open_work_dir(job)

    assert snap.list_path is None
    assert snap.can_preview is False
    assert "待分类" in snap.status
    assert snap.list_names == ("（没找到 CSV）",)


def test_open_work_dir_on_a_bad_root_explains_and_clears_the_preview(
    job, write_files, make_list
) -> None:
    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    session = _session()
    session.open_work_dir(job)
    assert session.preview().plan is not None

    snap = session.open_work_dir(job / "并不存在")

    assert snap.work_root is None
    assert snap.can_preview is False
    assert snap.plan is None  # 换了目录，上一份预览不能留着
    assert "并不存在" in snap.status


# ---------------------------------------------------------------- 选片清单


def test_list_selection_rules(job, write_files, make_list) -> None:
    write_files("A1.JPG")
    first = make_list([("A1.JPG", "保留")], name="a.csv")
    second = make_list([("A1.JPG", "保留")], name="b.csv")

    session = _session()
    snap = session.open_work_dir(job)
    assert set(snap.list_names) == {"a.csv", "b.csv"}
    assert snap.list_path == first  # 两份都像清单：预选第一份，等用户确认

    assert session.use_list_name("c.csv").list_path == first  # 不认识的名字：不动

    assert session.use_list_name("b.csv").list_path == second

    # 手动浏览一份（可能在工作目录之外）：下拉框只留这一份
    browsed = session.use_list(Path("D:/别处/清单.csv"))
    assert browsed.list_names == ("清单.csv",)
    assert browsed.status == "已选择清单：清单.csv"


def test_switching_list_forgets_the_human_status_mapping(job, write_files, make_list) -> None:
    write_files("A1.JPG", "A2.JPG")
    make_list([("A1.JPG", "待定")], name="a.csv")
    second = make_list([("A2.JPG", "保留")], name="b.csv")

    session = _session()
    session.open_work_dir(job)
    session.map_statuses({"待定": Category.KEEP})
    assert session.snapshot().status_mapping == {"待定": Category.KEEP}

    session.use_list(second)

    assert session.snapshot().status_mapping == {}


# ---------------------------------------------------------------- 开关


def test_set_options_invalidates_only_when_something_changed(
    job, write_files, make_list
) -> None:
    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    session = _session()
    session.open_work_dir(job)
    session.preview()
    assert session.snapshot().plan is not None

    # 值没变：没有理由作废已经算好的预览
    session.set_options(extract_videos=session.settings.extract_videos)
    assert session.snapshot().plan is not None

    # 值变了：预览作废，按钮跟着熄掉
    session.set_options(fallback_by_time=not session.settings.fallback_by_time)
    snap = session.snapshot()
    assert snap.plan is None
    assert snap.can_run is False


# ---------------------------------------------------------------- 预览


def test_preview_needs_a_work_dir_and_a_list(job) -> None:
    with pytest.raises(SiungoError):
        _session().preview()


def test_unknown_status_blocks_preview_until_a_human_maps_it(
    job, write_files, make_list
) -> None:
    write_files("A1.JPG")
    make_list([("A1.JPG", "待定")])
    session = _session()
    session.open_work_dir(job)

    with pytest.raises(StatusMappingRequired) as excinfo:
        session.preview()
    assert excinfo.value.unknown == ["待定"]
    assert session.snapshot().plan is None

    session.map_statuses({"待定": Category.RETOUCH})

    snap = session.preview()
    assert [action.category for action in snap.plan.actions] == [Category.RETOUCH]


def test_preview_exposes_issues_for_the_view(job, write_files, make_list) -> None:
    write_files("A2.JPG")
    make_list([("A1.JPG", "保留")])

    session = _session()
    session.open_work_dir(job)
    snap = session.preview()

    assert any(issue.outcome is Outcome.UNMATCHED for issue in snap.plan.issues)


# ---------------------------------------------------------------- 执行与报告


def test_can_run_follows_the_plan_and_is_spent_after_running(
    job, write_files, make_list
) -> None:
    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    session = _session()
    session.open_work_dir(job)
    assert session.snapshot().can_run is False  # 还没有预览

    assert session.preview().can_run is True

    snap = session.run()

    assert snap.result is not None and snap.result.moved_count == 1
    assert snap.can_run is False  # 执行过的计划不再重复执行
    assert snap.can_report is True
    assert (job / "保留" / "A1.JPG").exists()


def test_an_empty_plan_can_be_reported_but_not_run(job, write_files, make_list) -> None:
    write_files("A1.JPG", folder="保留")  # 已就位
    make_list([("A1.JPG", "保留")])

    session = _session()
    session.open_work_dir(job)
    snap = session.preview()

    assert snap.plan.actions == []
    assert snap.can_run is False
    assert snap.can_report is True


def test_run_writes_the_report_when_asked(job, write_files, make_list, config) -> None:
    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    session = _session(config)
    session.open_work_dir(job)
    session.set_options(write_report=True)
    session.preview()

    snap = session.run()

    assert snap.report_path is not None
    assert snap.report_path.exists()
    assert snap.report_path.parent == job
    assert snap.report_error == ""


def test_a_failed_report_does_not_swallow_the_result(
    job, write_files, make_list, config
) -> None:
    def boom(plan, result, path=None):
        raise OSError("磁盘满了")

    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    session = _session(config, write_report=boom)
    session.open_work_dir(job)
    session.set_options(write_report=True)
    session.preview()

    snap = session.run()

    # 文件确实搬了，报告没写出来只是记一笔——不能把结果吞掉
    assert snap.result is not None and snap.result.moved_count == 1
    assert snap.report_path is None
    assert "磁盘满了" in snap.report_error


def test_export_report_needs_a_plan_and_honours_the_given_path(
    job, write_files, make_list
) -> None:
    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    session = _session()
    session.open_work_dir(job)

    with pytest.raises(SiungoError):
        session.export_report()

    session.preview()

    target = session.export_report(job / "报告.csv")
    assert target == job / "报告.csv"
    assert target.exists()


def test_invalidate_clears_the_preview(job, write_files, make_list) -> None:
    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    session = _session()
    session.open_work_dir(job)
    session.preview()

    snap = session.invalidate()

    assert snap.plan is None
    assert snap.can_run is False
    assert snap.can_report is False


# ---------------------------------------------------------------- 只扫一次


def test_one_full_scan_per_preview(job, write_files, make_list) -> None:
    """选目录只列 CSV（便宜），一次预览只完整扫一遍。

    以前「选目录」与「预览」各做一次完整扫描：同一次拍摄被逐文件 stat 两遍。
    """
    write_files("A1.JPG")
    make_list([("A1.JPG", "保留")])
    real = Pipeline.real()
    scanned: list[Path] = []
    listed: list[Path] = []

    def counting_scan(layout):
        scanned.append(layout.root)
        return real.scan(layout)

    def counting_list(layout):
        listed.append(layout.root)
        return real.list_csv(layout)

    session = TaskSession(
        AppConfig(), replace(real, scan=counting_scan, list_csv=counting_list)
    )

    session.open_work_dir(job)
    assert listed == [job]  # 列下拉框走的是便宜那条路
    assert scanned == []  # 没有完整扫描

    session.preview()
    assert scanned == [job]  # 全程只完整扫一遍
