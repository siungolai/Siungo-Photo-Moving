"""图形界面：选片整理主窗口。"""

from __future__ import annotations

import contextlib
import logging
import os
import queue
import subprocess
import threading
from dataclasses import dataclass
from pathlib import Path
from tkinter import filedialog, messagebox, ttk

import customtkinter as ctk

from . import APP_DISPLAY_NAME, __version__
from .config import AppConfig
from .domain import Category, ExecutionResult, MovePlan
from .errors import SiungoError, StatusMappingRequired, WorkRootError
from .executor import execute, human_size
from .logging_setup import setup_logging
from .paths import executable_dir
from .reporter import issues_detail_lines, summary_lines, write_report
from .scanner import scan
from .theme import (
    MUTED_DARK,
    MUTED_LIGHT,
    apply_appearance,
    body_font,
    category_color,
    heading_font,
    icon_path,
    mono_font,
    outline_button_kwargs,
    style_treeview,
)
from .workflow import choose_list, plan_for, prepare

log = logging.getLogger(__name__)

MUTED = (MUTED_LIGHT, MUTED_DARK)
POLL_MS = 80


@dataclass(frozen=True)
class _PreviewOptions:
    """预览要用的界面选项。

    Tk 变量只能在主线程读，所以开工前先把值取好，再交给工作线程。
    """

    extract_videos: bool
    fallback_by_time: bool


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
        self.events: queue.Queue[tuple] = queue.Queue()
        self.log_path = setup_logging()
        logging.getLogger().addHandler(_QueueLogHandler(self.events))
        log.info("选片整理 v%s 启动", __version__)

        self.work_root: Path | None = None
        self.list_path: Path | None = None
        self.status_mapping: dict[str, Category] = {}
        self.plan: MovePlan | None = None
        self.result: ExecutionResult | None = None
        self.cancel_event = threading.Event()
        self.busy = False
        self._closing = False
        self._input_widgets: list = []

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
        style_treeview(self)
        # README 里让用户去 %APPDATA% 找日志，界面上就得有地方看到具体是哪一个文件。
        if self.log_path is not None:
            self._append(self.log_box, f"本次运行日志：{self.log_path}")
        else:
            self._append(self.log_box, "本次没能写出日志文件（目录不可写）")

    def _build_header(self) -> None:
        header = ctk.CTkFrame(self, fg_color="transparent")
        header.grid(row=0, column=0, sticky="ew", padx=18, pady=(16, 10))
        header.grid_columnconfigure(1, weight=1)

        ctk.CTkLabel(header, text="选片整理", font=heading_font(24), anchor="w").grid(
            row=0, column=0, sticky="w"
        )
        ctk.CTkLabel(
            header,
            text="按选片清单，把一次拍摄的素材分到 精修 / 保留 / 不保留",
            font=body_font(12),
            text_color=MUTED,
            anchor="w",
        ).grid(row=1, column=0, columnspan=2, sticky="w", pady=(2, 0))

        self.appearance_var = ctk.BooleanVar(value=self.settings.appearance == "dark")
        self.appearance_switch = ctk.CTkSwitch(
            header,
            text="夜间",
            variable=self.appearance_var,
            font=body_font(12),
            switch_width=46,
            command=self._on_appearance_toggle,
        )
        self.appearance_switch.grid(row=0, column=2, rowspan=2, sticky="e")

    def _build_settings_card(self) -> None:
        card = ctk.CTkFrame(self)
        card.grid(row=1, column=0, sticky="ew", padx=18, pady=(0, 10))
        card.grid_columnconfigure(1, weight=1)

        ctk.CTkLabel(card, text="工作目录", font=body_font(13, "bold"), anchor="w").grid(
            row=0, column=0, sticky="w", padx=(16, 10), pady=(16, 6)
        )
        self.work_dir_var = ctk.StringVar(value="")
        self.work_dir_entry = ctk.CTkEntry(
            card,
            textvariable=self.work_dir_var,
            placeholder_text="选择存有待分类素材的文件夹",
            font=body_font(12),
        )
        self.work_dir_entry.grid(row=0, column=1, sticky="ew", pady=(16, 6))
        self.choose_dir_button = ctk.CTkButton(
            card, text="选择文件夹…", width=110, font=body_font(12), command=self._choose_work_dir
        )
        self.choose_dir_button.grid(row=0, column=2, sticky="e", padx=(10, 16), pady=(16, 6))

        ctk.CTkLabel(card, text="选片清单", font=body_font(13, "bold"), anchor="w").grid(
            row=1, column=0, sticky="w", padx=(16, 10), pady=(0, 6)
        )
        self.list_option = ctk.CTkOptionMenu(
            card,
            values=["（尚未扫描）"],
            width=320,
            font=body_font(12),
            command=self._on_list_selected,
        )
        self.list_option.grid(row=1, column=1, sticky="w", pady=(0, 6))
        list_buttons = ctk.CTkFrame(card, fg_color="transparent")
        list_buttons.grid(row=1, column=2, sticky="e", padx=(10, 16), pady=(0, 6))
        self.rescan_button = ctk.CTkButton(
            list_buttons, text="重新扫描", width=94, font=body_font(12), command=self._refresh_lists
        )
        self.rescan_button.pack(side="left")
        self.browse_button = ctk.CTkButton(
            list_buttons,
            text="浏览…",
            width=78,
            font=body_font(12),
            command=self._browse_list,
            **outline_button_kwargs(),
        )
        self.browse_button.pack(side="left", padx=(8, 0))

        options = ctk.CTkFrame(card, fg_color="transparent")
        options.grid(row=2, column=0, columnspan=3, sticky="w", padx=16, pady=(6, 16))
        self.video_var = ctk.BooleanVar(value=self.settings.extract_videos)
        self.video_check = ctk.CTkCheckBox(
            options,
            text="把视频提取到「视频」文件夹",
            variable=self.video_var,
            font=body_font(12),
            command=self._on_option_change,
        )
        self.video_check.pack(side="left")
        self.fallback_var = ctk.BooleanVar(value=self.settings.fallback_by_time)
        self.fallback_check = ctk.CTkCheckBox(
            options,
            text="文件名对不上时用拍摄时间兜底",
            variable=self.fallback_var,
            font=body_font(12),
            command=self._on_option_change,
        )
        self.fallback_check.pack(side="left", padx=(20, 0))
        self.report_var = ctk.BooleanVar(value=self.settings.write_report)
        self.report_check = ctk.CTkCheckBox(
            options,
            text="搬运后写出整理报告",
            variable=self.report_var,
            font=body_font(12),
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
        self.tree.tag_configure("retouch", foreground=category_color("精修"))
        self.tree.tag_configure("keep", foreground=category_color("保留"))
        self.tree.tag_configure("reject", foreground=category_color("不保留"))
        self.tree.tag_configure("video", foreground=category_color("视频"))
        scrollbar = ctk.CTkScrollbar(plan_tab, command=self.tree.yview)
        scrollbar.grid(row=0, column=1, sticky="ns")
        self.tree.configure(yscrollcommand=scrollbar.set)

        issues_tab = self.tabs.add("需要留意")
        issues_tab.grid_columnconfigure(0, weight=1)
        issues_tab.grid_rowconfigure(0, weight=1)
        self.issues_box = ctk.CTkTextbox(issues_tab, font=mono_font(12), wrap="none")
        self.issues_box.grid(row=0, column=0, sticky="nsew")
        self.issues_box.configure(state="disabled")

        summary_tab = self.tabs.add("摘要")
        summary_tab.grid_columnconfigure(0, weight=1)
        summary_tab.grid_rowconfigure(0, weight=1)
        self.summary_box = ctk.CTkTextbox(summary_tab, font=mono_font(12), wrap="none")
        self.summary_box.grid(row=0, column=0, sticky="nsew")
        self.summary_box.configure(state="disabled")

        log_tab = self.tabs.add("日志")
        log_tab.grid_columnconfigure(0, weight=1)
        log_tab.grid_rowconfigure(0, weight=1)
        self.log_box = ctk.CTkTextbox(log_tab, font=mono_font(12), wrap="none")
        self.log_box.grid(row=0, column=0, sticky="nsew")
        self.log_box.configure(state="disabled")

    def _build_action_bar(self) -> None:
        wrapper = ctk.CTkFrame(self, fg_color="transparent")
        wrapper.grid(row=3, column=0, sticky="ew", padx=18, pady=(0, 16))
        wrapper.grid_columnconfigure(0, weight=1)

        self.status_label = ctk.CTkLabel(
            wrapper, text="先选择工作目录", font=body_font(12), text_color=MUTED, anchor="w"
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
            font=body_font(13),
            command=self._on_preview,
            **outline_button_kwargs(),
        )
        self.preview_button.pack(side="left")

        self.run_button = ctk.CTkButton(
            buttons,
            text="开始搬运",
            width=120,
            font=body_font(13, "bold"),
            state="disabled",
            command=self._on_run,
        )
        self.run_button.pack(side="left", padx=(10, 0))

        self.cancel_button = ctk.CTkButton(
            buttons,
            text="取消",
            width=84,
            font=body_font(13),
            state="disabled",
            command=self._on_cancel,
            **outline_button_kwargs(),
        )
        self.cancel_button.pack(side="left", padx=(10, 0))

        self.report_button = ctk.CTkButton(
            buttons,
            text="导出报告",
            width=100,
            font=body_font(13),
            state="disabled",
            command=self._on_export_report,
            **outline_button_kwargs(),
        )
        self.report_button.pack(side="right")

        self.open_button = ctk.CTkButton(
            buttons,
            text="打开工作目录",
            width=120,
            font=body_font(13),
            command=self._open_work_dir,
            **outline_button_kwargs(),
        )
        self.open_button.pack(side="right", padx=(0, 10))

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
        self.preview_button.configure(state=state)
        self.run_button.configure(
            state="disabled" if busy or self.plan is None else "normal"
        )
        self.cancel_button.configure(state="normal" if busy else "disabled")
        self.report_button.configure(
            state="normal" if self.plan is not None else "disabled"
        )

    def _stop_progress(self, value: float = 0.0) -> None:
        # 进度条被销毁等情况下不能把流程带崩，这里只求尽力复位。
        with contextlib.suppress(Exception):
            self.progress.stop()
        with contextlib.suppress(Exception):
            self.progress.configure(mode="determinate")
            self.progress.set(value)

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
        root = Path(raw)
        try:
            scan_result = scan(root, self.settings.output_dir_names)
        except WorkRootError as exc:
            self.work_root = None
            self.list_path = None
            self._set_status(str(exc))
            return

        self.work_root = scan_result.work_root
        self.settings.last_work_dir = str(scan_result.work_root)
        self.settings.save()

        choice = choose_list(scan_result.csv_candidates)
        self._list_paths = {path.name: path for path in choice.options}

        if not choice.options:
            self.list_option.configure(values=["（没找到 CSV）"])
            self.list_option.set("（没找到 CSV）")
            self.list_path = None
            self._set_status(
                f"在 {scan_result.work_root.name} 和 待分类 两层里都没找到 CSV"
            )
            self._invalidate_plan()
            return

        self.list_option.configure(values=[path.name for path in choice.options])
        self.list_path = choice.path
        self.list_option.set(choice.path.name if choice.path else choice.options[0].name)
        self.status_mapping = {}
        self._set_status(choice.reason)
        self._invalidate_plan()

    def _on_list_selected(self, name: str) -> None:
        if self.busy:
            return
        path = getattr(self, "_list_paths", {}).get(name)
        if path is None:
            return
        self.list_path = path
        self.status_mapping = {}
        self._invalidate_plan()
        self._set_status(f"已选择清单：{name}")

    def _browse_list(self) -> None:
        if self.busy:
            return
        initial = str(self.work_root or executable_dir())
        chosen = filedialog.askopenfilename(
            title="选择选片清单",
            initialdir=initial,
            filetypes=[("CSV 选片清单", "*.csv"), ("所有文件", "*.*")],
        )
        if not chosen:
            return
        self.list_path = Path(chosen)
        self.status_mapping = {}
        self.list_option.configure(values=[self.list_path.name])
        self.list_option.set(self.list_path.name)
        self._invalidate_plan()
        self._set_status(f"已选择清单：{self.list_path.name}")

    def _on_option_change(self) -> None:
        if self.busy:
            # 搬运途中改选项会让预览与实际在搬的东西对不上，忽略并回读真实值。
            self.video_var.set(self.settings.extract_videos)
            self.fallback_var.set(self.settings.fallback_by_time)
            self.report_var.set(self.settings.write_report)
            return
        self.settings.extract_videos = bool(self.video_var.get())
        self.settings.fallback_by_time = bool(self.fallback_var.get())
        self.settings.write_report = bool(self.report_var.get())
        self.settings.save()
        self._invalidate_plan()

    def _invalidate_plan(self) -> None:
        self.plan = None
        self.result = None
        self.run_button.configure(state="disabled")
        self.report_button.configure(state="disabled")
        self.tree.delete(*self.tree.get_children())
        self.progress.set(0)

    # ------------------------------------------------------------ 预览

    def _on_preview(self) -> None:
        if self.busy:
            return
        if self.work_root is None or self.list_path is None:
            messagebox.showinfo(APP_DISPLAY_NAME, "请先选择工作目录和选片清单。")
            return
        self._invalidate_plan()
        self._clear(self.issues_box)
        self._clear(self.summary_box)
        self._set_busy(True)
        self.progress.configure(mode="indeterminate")
        self.progress.start()
        self._set_status("正在扫描并比对清单……")
        options = _PreviewOptions(
            extract_videos=bool(self.video_var.get()),
            fallback_by_time=bool(self.fallback_var.get()),
        )
        threading.Thread(target=self._preview_worker, args=(options,), daemon=True).start()

    def _preview_worker(self, options: _PreviewOptions) -> None:
        try:
            work_root = self.work_root
            list_path = self.list_path
            if work_root is None or list_path is None:
                self.events.put(("error", "请先选择工作目录和选片清单。"))
                return
            try:
                task = prepare(work_root, list_path, self.settings, self.status_mapping)
            except StatusMappingRequired as exc:
                self.events.put(("need_status_mapping", None, exc.unknown))
                return
            plan = plan_for(
                task,
                self.settings,
                extract_videos=options.extract_videos,
                fallback_by_time=options.fallback_by_time,
            )
            self.events.put(("plan", plan))
        except SiungoError as exc:
            self.events.put(("error", str(exc)))
        except Exception as exc:  # noqa: BLE001 - 兜底，别让界面静默卡死
            log.exception("预览失败")
            self.events.put(("error", f"预览失败：{type(exc).__name__}: {exc}"))

    def _render_plan(self, plan: MovePlan) -> None:
        self.plan = plan
        self.result = None
        self.tree.delete(*self.tree.get_children())
        tag_for = {
            Category.RETOUCH: "retouch",
            Category.KEEP: "keep",
            Category.REJECT: "reject",
            Category.VIDEO: "video",
        }
        for action in plan.actions:
            self.tree.insert(
                "",
                "end",
                values=(
                    action.category.value,
                    action.stem,
                    action.source.name,
                    action.target.parent.name,
                ),
                tags=(tag_for[action.category],),
            )

        self._clear(self.summary_box)
        for line in summary_lines(plan):
            self._append(self.summary_box, line)
        self._append(self.summary_box, "")
        self._append(self.summary_box, f"预计搬运体积：{human_size(plan.total_bytes)}")

        self._clear(self.issues_box)
        details = issues_detail_lines(plan)
        if details:
            for line in details:
                self._append(self.issues_box, line)
        else:
            self._append(self.issues_box, "没有需要特别留意的事项。")

        self._set_status(
            f"预览完成：{plan.total_files} 个文件待搬运，{len(plan.issues)} 条提示"
            if plan.actions
            else "预览完成：没有任何文件需要搬运"
        )
        self.run_button.configure(state="normal" if plan.actions else "disabled")
        self.report_button.configure(state="normal")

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
            font=heading_font(16),
            anchor="w",
        ).grid(row=0, column=0, columnspan=2, sticky="w", padx=18, pady=(16, 4))
        ctk.CTkLabel(
            dialog,
            text="请指定它们各属于哪一类，程序不会自己猜。",
            font=body_font(12),
            text_color=MUTED,
            anchor="w",
        ).grid(row=1, column=0, columnspan=2, sticky="w", padx=18, pady=(0, 12))

        choices = [category.value for category in (Category.RETOUCH, Category.KEEP, Category.REJECT)]
        variables: dict[str, ctk.StringVar] = {}

        for offset, value in enumerate(missing):
            row = 2 + offset
            ctk.CTkLabel(
                dialog, text=f"「{value}」", font=body_font(13), anchor="w"
            ).grid(row=row, column=0, sticky="w", padx=(18, 10), pady=4)
            variable = ctk.StringVar(value=Category.KEEP.value)
            variables[value] = variable
            ctk.CTkOptionMenu(
                dialog, values=choices, variable=variable, width=160, font=body_font(12)
            ).grid(row=row, column=1, sticky="e", padx=(0, 18), pady=4)

        def confirm() -> None:
            self.status_mapping.update(
                {value: Category(variable.get()) for value, variable in variables.items()}
            )
            dialog.destroy()
            self.after(30, self._on_preview)

        buttons = ctk.CTkFrame(dialog, fg_color="transparent")
        buttons.grid(row=2 + len(missing), column=0, columnspan=2, sticky="e", padx=18, pady=16)
        ctk.CTkButton(buttons, text="取消", width=88, font=body_font(12),
                      command=dialog.destroy, **outline_button_kwargs()).pack(side="left")
        ctk.CTkButton(buttons, text="确认并继续", width=120, font=body_font(12),
                      command=confirm).pack(side="left", padx=(10, 0))

    # ------------------------------------------------------------ 执行

    def _on_run(self) -> None:
        if self.busy or self.plan is None:
            return
        counts = self.plan.counts_by_category()
        detail = "\n".join(
            f"  {category.value}：{stems} 群 / {files} 个文件"
            for category, (stems, files) in counts.items()
        )
        question = (
            f"即将搬运 {self.plan.total_files} 个文件：\n{detail}\n\n"
            "文件只搬运、不删除、不覆盖；已就位或重名的会被跳过。\n确定现在执行吗？"
        )
        if not messagebox.askyesno(APP_DISPLAY_NAME, question):
            return

        self.cancel_event.clear()
        self._set_busy(True)
        self.progress.configure(mode="determinate")
        self.progress.set(0)
        self._set_status("正在搬运……")
        threading.Thread(target=self._run_worker, args=(self.plan,), daemon=True).start()

    def _run_worker(self, plan: MovePlan) -> None:
        try:
            def on_progress(index: int, total: int, record) -> None:
                self.events.put(("progress", index, total, record))

            result = execute(plan, cancel_event=self.cancel_event, on_progress=on_progress)
            self.events.put(("executed", plan, result))
        except Exception as exc:  # noqa: BLE001
            log.exception("执行失败")
            self.events.put(("error", f"执行失败：{type(exc).__name__}: {exc}"))

    def _on_cancel(self) -> None:
        if self.busy:
            self.cancel_event.set()
            self._set_status("正在取消……")

    def _after_execution(self, plan: MovePlan, result: ExecutionResult) -> None:
        self.result = result
        self._clear(self.summary_box)
        for line in summary_lines(plan, result):
            self._append(self.summary_box, line)

        if result.failed:
            self._clear(self.issues_box)
            self._append(self.issues_box, "以下文件搬运失败，仍留在原处：")
            for record in result.failed:
                self._append(self.issues_box, f"  {record.source}｜{record.detail}")

        if self.report_var.get():
            try:
                target = write_report(plan, result)
                self._append(self.summary_box, "")
                self._append(self.summary_box, f"整理报告已写出：{target}")
            except OSError as exc:
                self._append(self.summary_box, f"整理报告写出失败：{exc}")

        self._set_status(
            f"完成：移动 {result.moved_count} 个 / 跳过 {len(result.skipped)} 个 / 失败 {result.failed_count} 个"
            + ("（已取消）" if result.cancelled else "")
        )
        self.progress.set(1.0)
        self.run_button.configure(state="disabled")
        self.tabs.set("摘要")

    # ------------------------------------------------------------ 其它动作

    def _on_export_report(self) -> None:
        if self.plan is None:
            return
        default = f"整理报告_{Path(self.plan.list_path).stem}.csv"
        chosen = filedialog.asksaveasfilename(
            title="导出整理报告",
            initialdir=str(self.plan.work_root),
            initialfile=default,
            defaultextension=".csv",
            filetypes=[("CSV 文件", "*.csv")],
        )
        if not chosen:
            return
        try:
            target = write_report(self.plan, self.result, Path(chosen))
        except OSError as exc:
            messagebox.showerror(APP_DISPLAY_NAME, f"报告写出失败：{exc}")
            return
        messagebox.showinfo(APP_DISPLAY_NAME, f"报告已写出：\n{target}")

    def _open_work_dir(self) -> None:
        target = self.work_root or (Path(self.work_dir_var.get()) if self.work_dir_var.get() else None)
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
        apply_appearance(appearance)
        style_treeview(self)
        for tag, category in (
            ("retouch", "精修"),
            ("keep", "保留"),
            ("reject", "不保留"),
            ("video", "视频"),
        ):
            self.tree.tag_configure(tag, foreground=category_color(category))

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
        elif kind == "plan":
            self._stop_progress()
            self._set_busy(False)
            self._render_plan(event[1])
        elif kind == "progress":
            index, total, record = event[1], event[2], event[3]
            self.progress.set(index / total if total else 1.0)
            self._set_status(f"正在搬运 {index}/{total}：{record.source.name}")
        elif kind == "executed":
            self._set_busy(False)
            self._after_execution(event[1], event[2])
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
