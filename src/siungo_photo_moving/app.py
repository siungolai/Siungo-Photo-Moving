"""图形界面：选片整理主窗口。

这里只做三件事：把 :class:`~siungo_photo_moving.session.Snapshot` 画出来、
把用户的动作转发给 :class:`~siungo_photo_moving.session.TaskSession`、
把该问人的问题（确认执行、未识别状态的归属、保存报告）问出去。
任务状态与迁移规则都在 ``session.py``，界面不自己判断对错。
"""

from __future__ import annotations

import contextlib
import logging
import os
import queue
import subprocess
import threading
from pathlib import Path
from tkinter import filedialog, messagebox, ttk

import customtkinter as ctk

from . import APP_DISPLAY_NAME, __version__
from .config import AppConfig
from .csv_reader import DEFAULT_UNKNOWN_CATEGORY
from .domain import Category
from .errors import SiungoError, StatusMappingRequired
from .executor import human_size
from .logging_setup import setup_logging
from .paths import executable_dir
from .reporter import issues_detail_lines, summary_lines
from .session import Snapshot, TaskSession
from .theme import apply_appearance, fonts, icon_path, style_treeview
from .theme import palette as make_palette

log = logging.getLogger(__name__)

POLL_MS = 80

#: 分类 -> 搬运清单里的行标签色。
_TREE_TAGS = {
    Category.RETOUCH: "retouch",
    Category.KEEP: "keep",
    Category.REJECT: "reject",
    Category.VIDEO: "video",
}


class _QueueLogHandler(logging.Handler):
    """把日志送进界面的事件队列。"""

    def __init__(self, events: queue.Queue[tuple]) -> None:
        super().__init__()
        self.events = events
        self.setFormatter(logging.Formatter("%(asctime)s %(levelname)s %(message)s", "%H:%M:%S"))

    def emit(self, record: logging.LogRecord) -> None:
        # 界面已经关掉时日志也不能把程序炸了（Tk 会抛各种异常）。
        with contextlib.suppress(Exception):
            self.events.put(("log", self.format(record)))


class App(ctk.CTk):
    def __init__(self) -> None:
        super().__init__()
        self.settings = AppConfig.load()
        self.session = TaskSession(self.settings)
        #: 配色与字体是值：拿在手上，不每次去问全局状态。
        self.palette = make_palette(self.settings.appearance)
        self.fonts = fonts()
        self.events: queue.Queue[tuple] = queue.Queue()
        self.log_path = setup_logging()
        logging.getLogger().addHandler(_QueueLogHandler(self.events))
        log.info("选片整理 v%s 启动", __version__)

        self.cancel_event = threading.Event()
        self.busy = False
        self._closing = False
        self._input_widgets: list = []
        self._shown_list_names: tuple[str, ...] = ()

        self._build_ui()
        self._apply_saved_state()
        self.after(POLL_MS, self._drain_events)

    # ------------------------------------------------------------ 界面搭建

    def _build_ui(self) -> None:
        self.title(f"{APP_DISPLAY_NAME} · Siungo Photo Moving v{__version__}")
        self.geometry(self.settings.window_geometry or "1040x780")
        self.minsize(900, 660)
        icon = icon_path()
        if icon is not None:
            try:
                self.iconbitmap(str(icon))
            except Exception:
                log.debug("图标加载失败", exc_info=True)

        self.grid_columnconfigure(0, weight=1)
        self.grid_rowconfigure(2, weight=1)

        self._build_header()
        self._build_settings_card()
        self._build_preview()
        self._build_action_bar()
        style_treeview(self, self.palette, self.fonts)
        # README 里让用户去 %APPDATA% 找日志，界面上就得有地方看到具体是哪一个文件。
        if self.log_path is not None:
            self._append(self.log_box, f"本次运行日志：{self.log_path}")
        else:
            self._append(self.log_box, "本次没能写出日志文件（目录不可写）")
        self._apply_snapshot(self.session.snapshot())

    def _build_header(self) -> None:
        header = ctk.CTkFrame(self, fg_color="transparent")
        header.grid(row=0, column=0, sticky="ew", padx=18, pady=(16, 10))
        header.grid_columnconfigure(1, weight=1)

        ctk.CTkLabel(header, text="选片整理", font=self.fonts.heading(24), anchor="w").grid(
            row=0, column=0, sticky="w"
        )
        ctk.CTkLabel(
            header,
            text="按选片清单，把一次拍摄的素材分到 精修 / 保留 / 不保留",
            font=self.fonts.body(12),
            text_color=self.palette.muted,
            anchor="w",
        ).grid(row=1, column=0, columnspan=2, sticky="w", pady=(2, 0))

        self.appearance_var = ctk.BooleanVar(value=self.settings.appearance == "dark")
        self.appearance_switch = ctk.CTkSwitch(
            header,
            text="夜间",
            variable=self.appearance_var,
            font=self.fonts.body(12),
            switch_width=46,
            command=self._on_appearance_toggle,
        )
        self.appearance_switch.grid(row=0, column=2, rowspan=2, sticky="e")

    def _build_settings_card(self) -> None:
        card = ctk.CTkFrame(self)
        card.grid(row=1, column=0, sticky="ew", padx=18, pady=(0, 10))
        card.grid_columnconfigure(1, weight=1)

        ctk.CTkLabel(card, text="工作目录", font=self.fonts.body(13, "bold"), anchor="w").grid(
            row=0, column=0, sticky="w", padx=(16, 10), pady=(16, 6)
        )
        self.work_dir_var = ctk.StringVar(value="")
        self.work_dir_entry = ctk.CTkEntry(
            card,
            textvariable=self.work_dir_var,
            placeholder_text="选择存有待分类素材的文件夹",
            font=self.fonts.body(12),
        )
        self.work_dir_entry.grid(row=0, column=1, sticky="ew", pady=(16, 6))
        self.choose_dir_button = ctk.CTkButton(
            card, text="选择文件夹…", width=110, font=self.fonts.body(12), command=self._choose_work_dir
        )
        self.choose_dir_button.grid(row=0, column=2, sticky="e", padx=(10, 16), pady=(16, 6))

        ctk.CTkLabel(card, text="选片清单", font=self.fonts.body(13, "bold"), anchor="w").grid(
            row=1, column=0, sticky="w", padx=(16, 10), pady=(0, 6)
        )
        self.list_option = ctk.CTkOptionMenu(
            card,
            values=["（尚未扫描）"],
            width=320,
            font=self.fonts.body(12),
            command=self._on_list_selected,
        )
        self.list_option.grid(row=1, column=1, sticky="w", pady=(0, 6))
        list_buttons = ctk.CTkFrame(card, fg_color="transparent")
        list_buttons.grid(row=1, column=2, sticky="e", padx=(10, 16), pady=(0, 6))
        self.rescan_button = ctk.CTkButton(
            list_buttons, text="重新扫描", width=94, font=self.fonts.body(12), command=self._refresh_lists
        )
        self.rescan_button.pack(side="left")
        self.browse_button = ctk.CTkButton(
            list_buttons,
            text="浏览…",
            width=78,
            font=self.fonts.body(12),
            command=self._browse_list,
            **self.palette.outline_button_kwargs(),
        )
        self.browse_button.pack(side="left", padx=(8, 0))

        options = ctk.CTkFrame(card, fg_color="transparent")
        options.grid(row=2, column=0, columnspan=3, sticky="w", padx=16, pady=(6, 16))
        self.video_var = ctk.BooleanVar(value=self.settings.extract_videos)
        self.video_check = ctk.CTkCheckBox(
            options,
            text="把视频提取到「视频」文件夹",
            variable=self.video_var,
            font=self.fonts.body(12),
            command=self._on_option_change,
        )
        self.video_check.pack(side="left")
        self.fallback_var = ctk.BooleanVar(value=self.settings.fallback_by_time)
        self.fallback_check = ctk.CTkCheckBox(
            options,
            text="文件名对不上时用拍摄时间兜底",
            variable=self.fallback_var,
            font=self.fonts.body(12),
            command=self._on_option_change,
        )
        self.fallback_check.pack(side="left", padx=(20, 0))
        self.report_var = ctk.BooleanVar(value=self.settings.write_report)
        self.report_check = ctk.CTkCheckBox(
            options,
            text="搬运后写出整理报告",
            variable=self.report_var,
            font=self.fonts.body(12),
            command=self._on_option_change,
        )
        self.report_check.pack(side="left", padx=(20, 0))

        #: 扫描 / 搬运期间要锁住的输入控件（见 _set_busy）。
        #: 搬运途中换目录或换清单，会让界面显示的东西和实际在搬的东西对不上。
        self._input_widgets = [
            self.work_dir_entry,
            self.choose_dir_button,
            self.list_option,
            self.rescan_button,
            self.browse_button,
            self.video_check,
            self.fallback_check,
            self.report_check,
        ]

    def _build_preview(self) -> None:
        frame = ctk.CTkFrame(self)
        frame.grid(row=2, column=0, sticky="nsew", padx=18, pady=(0, 10))
        frame.grid_columnconfigure(0, weight=1)
        frame.grid_rowconfigure(0, weight=1)

        self.tabs = ctk.CTkTabview(frame)
        self.tabs.grid(row=0, column=0, sticky="nsew", padx=10, pady=10)

        plan_tab = self.tabs.add("搬运清单")
        plan_tab.grid_columnconfigure(0, weight=1)
        plan_tab.grid_rowconfigure(0, weight=1)
        columns = ("category", "stem", "file", "target")
        self.tree = ttk.Treeview(
            plan_tab, columns=columns, show="headings", style="Siungo.Treeview", height=14
        )
        headings = {
            "category": ("分类", 90, "center"),
            "stem": ("文件主干", 150, "w"),
            "file": ("文件", 260, "w"),
            "target": ("去向", 300, "w"),
        }
        for key, (text, width, anchor) in headings.items():
            self.tree.heading(key, text=text, anchor=anchor)
            self.tree.column(key, width=width, anchor=anchor, stretch=(key in ("file", "target")))
        self.tree.grid(row=0, column=0, sticky="nsew")
        self._apply_tree_colors()
        scrollbar = ctk.CTkScrollbar(plan_tab, command=self.tree.yview)
        scrollbar.grid(row=0, column=1, sticky="ns")
        self.tree.configure(yscrollcommand=scrollbar.set)

        issues_tab = self.tabs.add("需要留意")
        issues_tab.grid_columnconfigure(0, weight=1)
        issues_tab.grid_rowconfigure(0, weight=1)
        self.issues_box = ctk.CTkTextbox(issues_tab, font=self.fonts.mono(12), wrap="none")
        self.issues_box.grid(row=0, column=0, sticky="nsew")
        self.issues_box.configure(state="disabled")

        summary_tab = self.tabs.add("摘要")
        summary_tab.grid_columnconfigure(0, weight=1)
        summary_tab.grid_rowconfigure(0, weight=1)
        self.summary_box = ctk.CTkTextbox(summary_tab, font=self.fonts.mono(12), wrap="none")
        self.summary_box.grid(row=0, column=0, sticky="nsew")
        self.summary_box.configure(state="disabled")

        log_tab = self.tabs.add("日志")
        log_tab.grid_columnconfigure(0, weight=1)
        log_tab.grid_rowconfigure(0, weight=1)
        self.log_box = ctk.CTkTextbox(log_tab, font=self.fonts.mono(12), wrap="none")
        self.log_box.grid(row=0, column=0, sticky="nsew")
        self.log_box.configure(state="disabled")

    def _build_action_bar(self) -> None:
        wrapper = ctk.CTkFrame(self, fg_color="transparent")
        wrapper.grid(row=3, column=0, sticky="ew", padx=18, pady=(0, 16))
        wrapper.grid_columnconfigure(0, weight=1)

        self.status_label = ctk.CTkLabel(
            wrapper, text="先选择工作目录", font=self.fonts.body(12), text_color=self.palette.muted, anchor="w"
        )
        self.status_label.grid(row=0, column=0, columnspan=2, sticky="ew", pady=(0, 6))

        self.progress = ctk.CTkProgressBar(wrapper, height=8)
        self.progress.grid(row=1, column=0, columnspan=2, sticky="ew", pady=(0, 12))
        self.progress.set(0)

        buttons = ctk.CTkFrame(wrapper, fg_color="transparent")
        buttons.grid(row=2, column=0, columnspan=2, sticky="ew")

        self.preview_button = ctk.CTkButton(
            buttons,
            text="预览",
            width=104,
            font=self.fonts.body(13),
            command=self._on_preview,
            **self.palette.outline_button_kwargs(),
        )
        self.preview_button.pack(side="left")

        self.run_button = ctk.CTkButton(
            buttons,
            text="开始搬运",
            width=120,
            font=self.fonts.body(13, "bold"),
            state="disabled",
            command=self._on_run,
        )
        self.run_button.pack(side="left", padx=(10, 0))

        self.cancel_button = ctk.CTkButton(
            buttons,
            text="取消",
            width=84,
            font=self.fonts.body(13),
            state="disabled",
            command=self._on_cancel,
            **self.palette.outline_button_kwargs(),
        )
        self.cancel_button.pack(side="left", padx=(10, 0))

        self.report_button = ctk.CTkButton(
            buttons,
            text="导出报告",
            width=100,
            font=self.fonts.body(13),
            state="disabled",
            command=self._on_export_report,
            **self.palette.outline_button_kwargs(),
        )
        self.report_button.pack(side="right")

        self.open_button = ctk.CTkButton(
            buttons,
            text="打开工作目录",
            width=120,
            font=self.fonts.body(13),
            command=self._open_work_dir,
            **self.palette.outline_button_kwargs(),
        )
        self.open_button.pack(side="right", padx=(0, 10))

    # ------------------------------------------------------------ 渲染

    def _apply_snapshot(self, snapshot: Snapshot) -> None:
        """把一份快照铺到界面上。界面不在这里做任何判断。"""
        names = snapshot.list_names
        if names != self._shown_list_names:
            self._shown_list_names = names
            self.list_option.configure(values=list(names))
            current = snapshot.list_path.name if snapshot.list_path else ""
            self.list_option.set(current if current in names else names[0])

        self._set_status(snapshot.status)
        self._render_plan_tab(snapshot)
        self._render_summary_tab(snapshot)
        self._render_issues_tab(snapshot)
        self._update_buttons(snapshot)

    def _render_plan_tab(self, snapshot: Snapshot) -> None:
        self.tree.delete(*self.tree.get_children())
        if snapshot.plan is None:
            return
        for action in snapshot.plan.actions:
            self.tree.insert(
                "",
                "end",
                values=(
                    action.category.value,
                    action.stem,
                    action.source.name,
                    action.target.parent.name,
                ),
                tags=(_TREE_TAGS[action.category],),
            )

    def _render_summary_tab(self, snapshot: Snapshot) -> None:
        self._clear(self.summary_box)
        plan = snapshot.plan
        if plan is None:
            return
        if snapshot.result is None:
            for line in summary_lines(plan):
                self._append(self.summary_box, line)
            self._append(self.summary_box, "")
            self._append(self.summary_box, f"预计搬运体积：{human_size(plan.total_bytes)}")
            return
        for line in summary_lines(plan, snapshot.result):
            self._append(self.summary_box, line)
        if snapshot.report_path is not None:
            self._append(self.summary_box, "")
            self._append(self.summary_box, f"整理报告已写出：{snapshot.report_path}")
        elif snapshot.report_error:
            self._append(self.summary_box, f"整理报告写出失败：{snapshot.report_error}")

    def _render_issues_tab(self, snapshot: Snapshot) -> None:
        self._clear(self.issues_box)
        plan = snapshot.plan
        if plan is None:
            return
        result = snapshot.result
        if result is not None and result.failed:
            self._append(self.issues_box, "以下文件搬运失败，仍留在原处：")
            for record in result.failed:
                self._append(self.issues_box, f"  {record.source}｜{record.detail}")
            return
        details = issues_detail_lines(plan)
        if details:
            for line in details:
                self._append(self.issues_box, line)
        else:
            self._append(self.issues_box, "没有需要特别留意的事项。")

    def _update_buttons(self, snapshot: Snapshot) -> None:
        self.preview_button.configure(state="disabled" if self.busy else "normal")
        self.run_button.configure(
            state="normal" if snapshot.can_run and not self.busy else "disabled"
        )
        self.cancel_button.configure(state="normal" if self.busy else "disabled")
        self.report_button.configure(state="normal" if snapshot.can_report else "disabled")

    # ------------------------------------------------------------ 初始状态

    def _apply_saved_state(self) -> None:
        self.appearance_var.set(self.settings.appearance == "dark")
        initial = self.settings.last_work_dir or str(executable_dir())
        self.work_dir_var.set(initial)
        if Path(initial).is_dir():
            self.after(120, self._refresh_lists)

    # ------------------------------------------------------------ 小工具

    def _set_status(self, text: str) -> None:
        self.status_label.configure(text=text)

    def _append(self, box: ctk.CTkTextbox, text: str) -> None:
        box.configure(state="normal")
        box.insert("end", text + "\n")
        box.see("end")
        box.configure(state="disabled")

    def _clear(self, box: ctk.CTkTextbox) -> None:
        box.configure(state="normal")
        box.delete("1.0", "end")
        box.configure(state="disabled")

    def _set_busy(self, busy: bool) -> None:
        self.busy = busy
        state = "disabled" if busy else "normal"
        for widget in self._input_widgets:
            try:
                widget.configure(state=state)
            except Exception:  # noqa: BLE001 - 锁不住也不能让流程挂掉
                log.debug("切换控件状态失败", exc_info=True)
        self._update_buttons(self.session.snapshot())

    def _stop_progress(self, value: float = 0.0) -> None:
        # 进度条被销毁等情况下不能把流程带崩，这里只求尽力复位。
        with contextlib.suppress(Exception):
            self.progress.stop()
        with contextlib.suppress(Exception):
            self.progress.configure(mode="determinate")
            self.progress.set(value)

    def _restore_option_widgets(self) -> None:
        """搬运途中无视改动时，把勾选框回读成真实值。"""
        self.video_var.set(self.settings.extract_videos)
        self.fallback_var.set(self.settings.fallback_by_time)
        self.report_var.set(self.settings.write_report)

    # ------------------------------------------------------------ 选择工作目录

    def _choose_work_dir(self) -> None:
        if self.busy:
            return
        initial = self.work_dir_var.get() or str(executable_dir())
        chosen = filedialog.askdirectory(title="选择工作目录", initialdir=initial)
        if not chosen:
            return
        self.work_dir_var.set(chosen)
        self._refresh_lists()

    def _refresh_lists(self) -> None:
        if self.busy:
            return
        raw = self.work_dir_var.get().strip()
        if not raw:
            self._set_status("请先选择工作目录")
            return
        self._apply_snapshot(self.session.open_work_dir(Path(raw)))

    def _on_list_selected(self, name: str) -> None:
        if self.busy:
            return
        self._apply_snapshot(self.session.use_list_name(name))

    def _browse_list(self) -> None:
        if self.busy:
            return
        initial = str(self.session.work_root or executable_dir())
        chosen = filedialog.askopenfilename(
            title="选择选片清单",
            initialdir=initial,
            filetypes=[("CSV 选片清单", "*.csv"), ("所有文件", "*.*")],
        )
        if not chosen:
            return
        self._apply_snapshot(self.session.use_list(Path(chosen)))

    def _on_option_change(self) -> None:
        if self.busy:
            # 搬运途中改选项会让预览与实际在搬的东西对不上，忽略并回读真实值。
            self._restore_option_widgets()
            return
        self._apply_snapshot(
            self.session.set_options(
                extract_videos=bool(self.video_var.get()),
                fallback_by_time=bool(self.fallback_var.get()),
                write_report=bool(self.report_var.get()),
            )
        )

    # ------------------------------------------------------------ 预览

    def _on_preview(self) -> None:
        if self.busy:
            return
        if not self.session.snapshot().can_preview:
            messagebox.showinfo(APP_DISPLAY_NAME, "请先选择工作目录和选片清单。")
            return
        # 上一份预览立刻作废：重算期间界面上不该留着旧的行。
        self._apply_snapshot(self.session.invalidate())
        self._clear(self.summary_box)
        self._set_status("正在扫描并比对清单……")
        self._set_busy(True)
        self.progress.configure(mode="indeterminate")
        self.progress.start()
        threading.Thread(target=self._preview_worker, daemon=True).start()

    def _preview_worker(self) -> None:
        try:
            self.events.put(("previewed", self.session.preview()))
        except StatusMappingRequired as exc:
            self.events.put(("need_status_mapping", None, exc.unknown))
        except SiungoError as exc:
            self.events.put(("error", str(exc)))
        except Exception as exc:  # noqa: BLE001 - 兜底，别让界面静默卡死
            log.exception("预览失败")
            self.events.put(("error", f"预览失败：{type(exc).__name__}: {exc}"))

    # ------------------------------------------------------------ 未识别状态

    def _ask_status_mapping(self, missing: list[str]) -> None:
        dialog = ctk.CTkToplevel(self)
        dialog.title("需要确认状态含义")
        dialog.geometry("520x" + str(200 + 44 * len(missing)))
        dialog.transient(self)
        dialog.grab_set()
        dialog.grid_columnconfigure(0, weight=1)

        ctk.CTkLabel(
            dialog,
            text="清单里有程序不认识的状态取值",
            font=self.fonts.heading(16),
            anchor="w",
        ).grid(row=0, column=0, columnspan=2, sticky="w", padx=18, pady=(16, 4))
        ctk.CTkLabel(
            dialog,
            text="请指定它们各属于哪一类，程序不会自己猜。",
            font=self.fonts.body(12),
            text_color=self.palette.muted,
            anchor="w",
        ).grid(row=1, column=0, columnspan=2, sticky="w", padx=18, pady=(0, 12))

        #: 参与三分类的类别（视频不在其中），顺序也来自 domain。
        choices = [category.value for category in Category if category.is_classification]
        variables: dict[str, ctk.StringVar] = {}

        for offset, value in enumerate(missing):
            row = 2 + offset
            ctk.CTkLabel(
                dialog, text=f"「{value}」", font=self.fonts.body(13), anchor="w"
            ).grid(row=row, column=0, sticky="w", padx=(18, 10), pady=4)
            variable = ctk.StringVar(value=DEFAULT_UNKNOWN_CATEGORY.value)
            variables[value] = variable
            ctk.CTkOptionMenu(
                dialog, values=choices, variable=variable, width=160, font=self.fonts.body(12)
            ).grid(row=row, column=1, sticky="e", padx=(0, 18), pady=4)

        def confirm() -> None:
            self.session.map_statuses(
                {value: Category(variable.get()) for value, variable in variables.items()}
            )
            dialog.destroy()
            self.after(30, self._on_preview)

        buttons = ctk.CTkFrame(dialog, fg_color="transparent")
        buttons.grid(row=2 + len(missing), column=0, columnspan=2, sticky="e", padx=18, pady=16)
        ctk.CTkButton(buttons, text="取消", width=88, font=self.fonts.body(12),
                      command=dialog.destroy, **self.palette.outline_button_kwargs()).pack(side="left")
        ctk.CTkButton(buttons, text="确认并继续", width=120, font=self.fonts.body(12),
                      command=confirm).pack(side="left", padx=(10, 0))

    # ------------------------------------------------------------ 执行

    def _on_run(self) -> None:
        if self.busy:
            return
        snapshot = self.session.snapshot()
        if snapshot.plan is None:
            return
        counts = snapshot.plan.counts_by_category()
        detail = "\n".join(
            f"  {category.value}：{stems} 群 / {files} 个文件"
            for category, (stems, files) in counts.items()
        )
        question = (
            f"即将搬运 {snapshot.plan.total_files} 个文件：\n{detail}\n\n"
            "文件只搬运、不删除、不覆盖；已就位或重名的会被跳过。\n确定现在执行吗？"
        )
        if not messagebox.askyesno(APP_DISPLAY_NAME, question):
            return

        self.cancel_event.clear()
        self._set_busy(True)
        self.progress.configure(mode="determinate")
        self.progress.set(0)
        self._set_status("正在搬运……")
        threading.Thread(target=self._run_worker, daemon=True).start()

    def _run_worker(self) -> None:
        try:
            def on_progress(index: int, total: int, record) -> None:
                self.events.put(("progress", index, total, record))

            snapshot = self.session.run(cancel_event=self.cancel_event, on_progress=on_progress)
            self.events.put(("executed", snapshot))
        except Exception as exc:  # noqa: BLE001
            log.exception("执行失败")
            self.events.put(("error", f"执行失败：{type(exc).__name__}: {exc}"))

    def _on_cancel(self) -> None:
        if self.busy:
            self.cancel_event.set()
            self._set_status("正在取消……")

    # ------------------------------------------------------------ 其它动作

    def _on_export_report(self) -> None:
        snapshot = self.session.snapshot()
        if snapshot.plan is None:
            return
        default = f"整理报告_{Path(snapshot.plan.list_path).stem}.csv"
        chosen = filedialog.asksaveasfilename(
            title="导出整理报告",
            initialdir=str(snapshot.plan.work_root),
            initialfile=default,
            defaultextension=".csv",
            filetypes=[("CSV 文件", "*.csv")],
        )
        if not chosen:
            return
        try:
            target = self.session.export_report(Path(chosen))
        except (OSError, SiungoError) as exc:
            messagebox.showerror(APP_DISPLAY_NAME, f"报告写出失败：{exc}")
            return
        messagebox.showinfo(APP_DISPLAY_NAME, f"报告已写出：\n{target}")

    def _open_work_dir(self) -> None:
        target = self.session.work_root
        if target is None or not Path(target).is_dir():
            messagebox.showinfo(APP_DISPLAY_NAME, "还没有可打开的工作目录。")
            return
        try:
            os.startfile(str(target))  # type: ignore[attr-defined]
        except Exception:  # noqa: BLE001 - Windows 各种 shell 调用失败都走 explorer 兜底
            try:
                subprocess.Popen(["explorer", str(target)])
            except Exception as exc:  # noqa: BLE001 - 连 explorer 都起不来，只能报给用户
                messagebox.showerror(APP_DISPLAY_NAME, f"打开失败：{exc}")

    def _on_appearance_toggle(self) -> None:
        appearance = "dark" if self.appearance_var.get() else "light"
        self.settings.appearance = appearance
        self.settings.save()
        self.palette = make_palette(appearance)
        apply_appearance(appearance)
        style_treeview(self, self.palette, self.fonts)
        self._apply_tree_colors()

    def _apply_tree_colors(self) -> None:
        """把分类色刷到表格标签上。

        分类清单只此一份（``_TREE_TAGS``）——以前这里还手抄了第二份四元素表，
        加一个分类时得同时记得改两处。
        """
        for category, tag in _TREE_TAGS.items():
            self.tree.tag_configure(tag, foreground=self.palette.category(category))

    # ------------------------------------------------------------ 事件泵

    def _drain_events(self) -> None:
        try:
            while True:
                event = self.events.get_nowait()
                self._handle_event(event)
        except queue.Empty:
            pass
        except Exception:  # noqa: BLE001 - 事件泵不许因为单个事件失败就停摆
            log.exception("处理界面事件失败")
        finally:
            if not self._closing:
                # 窗口正在销毁时 after() 会失败，这不值得报错。
                with contextlib.suppress(Exception):
                    self.after(POLL_MS, self._drain_events)

    def _handle_event(self, event: tuple) -> None:
        kind = event[0]
        if kind == "log":
            self._append(self.log_box, event[1])
        elif kind == "need_status_mapping":
            self._stop_progress()
            self._set_busy(False)
            self._ask_status_mapping(event[2])
        elif kind == "previewed":
            self._stop_progress()
            self._set_busy(False)
            self._apply_snapshot(event[1])
        elif kind == "progress":
            index, total, record = event[1], event[2], event[3]
            self.progress.set(index / total if total else 1.0)
            self._set_status(f"正在搬运 {index}/{total}：{record.source.name}")
        elif kind == "executed":
            self._set_busy(False)
            self._apply_snapshot(event[1])
            self.progress.set(1.0)
            self.tabs.set("摘要")
        elif kind == "error":
            self._stop_progress()
            self._set_busy(False)
            self._set_status("出错了")
            self._append(self.issues_box, event[1])
            self.tabs.set("需要留意")
            messagebox.showerror(APP_DISPLAY_NAME, event[1])

    # ------------------------------------------------------------ 关闭

    def destroy(self) -> None:
        self._closing = True
        try:
            self.settings.window_geometry = self.geometry()
            self.settings.save()
        except Exception:  # noqa: BLE001 - 退出路径，任何失败都不该挡着关窗
            log.debug("退出时保存配置失败", exc_info=True)
        super().destroy()


def main() -> int:
    from .theme import install_theme

    settings = AppConfig.load()
    install_theme(settings.appearance)
    app = App()
    app.mainloop()
    return 0
