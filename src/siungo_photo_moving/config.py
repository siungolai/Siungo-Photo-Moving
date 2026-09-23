"""运行配置：存在 %APPDATA%\\SiungoPhotoMoving\\config.json。

这里也是**唯一**做「字符串 ↔ Category」适配的地方：``config.json`` 的键只能是字符串，
代码里一律用 ``Category`` 成员当键。适配只允许发生在这一个 module 的读写边界上。
"""

from __future__ import annotations

import json
import logging
from dataclasses import asdict, dataclass, field
from pathlib import Path

from .domain import Category
from .layout import DEFAULT_OUTPUT_DIR_NAMES, WorkLayout
from .paths import app_data_dir

log = logging.getLogger(__name__)

CONFIG_FILE_NAME = "config.json"


@dataclass
class AppConfig:
    """跨次运行记住的东西。"""

    last_work_dir: str = ""
    extract_videos: bool = True
    fallback_by_time: bool = True
    write_report: bool = False
    appearance: str = "light"  # light | dark | system
    output_dir_names: dict[Category, str] = field(
        default_factory=lambda: dict(DEFAULT_OUTPUT_DIR_NAMES)
    )
    window_geometry: str = ""

    # ---------------------------------------------------------------- I/O

    @classmethod
    def load(cls, path: Path | None = None) -> AppConfig:
        target = path or (app_data_dir() / CONFIG_FILE_NAME)
        if not target.exists():
            return cls()
        try:
            raw = json.loads(target.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError) as exc:
            log.warning("配置文件无法读取，改用默认配置：%s", exc)
            return cls()
        if not isinstance(raw, dict):
            return cls()
        known = set(cls.__dataclass_fields__)
        data = {key: value for key, value in raw.items() if key in known}
        config = cls(**data)  # type: ignore[arg-type]
        config.output_dir_names = _names_from_json(config.output_dir_names)
        return config

    def save(self, path: Path | None = None) -> None:
        target = path or (app_data_dir() / CONFIG_FILE_NAME)
        try:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(
                json.dumps(self.to_json(), ensure_ascii=False, indent=2),
                encoding="utf-8",
            )
        except OSError as exc:
            log.warning("配置无法保存：%s", exc)

    def to_json(self) -> dict:
        """给 ``json.dumps`` 的纯数据：分类键在这一步落回字符串。"""
        data = asdict(self)
        data["output_dir_names"] = {
            category.value: name for category, name in self.output_dir_names.items()
        }
        return data

    # ---------------------------------------------------------------- 派生

    def layout_for(self, root: Path) -> WorkLayout:
        """按当前设置描述一个工作目录。工作目录的形状由 ``layout`` 拥有，这里只提供名字。"""
        return WorkLayout(root=Path(root), output_names=dict(self.output_dir_names))


def _names_from_json(raw: object) -> dict[Category, str]:
    """把 config.json 里的输出目录名读成 ``Category`` 键的字典。

    config.json 是人可以手改的，改坏了不能把程序打挂：只认「认识的分类名 + 非空字符串」，
    其余一律回退默认。
    """
    names = dict(DEFAULT_OUTPUT_DIR_NAMES)
    if not isinstance(raw, dict):
        if raw not in (None, {}, ""):
            log.warning("配置里的输出目录名不是字典，改用默认值：%r", raw)
        return names
    for key, value in raw.items():
        if not isinstance(value, str) or not value:
            continue
        try:
            category = Category(key)
        except ValueError:
            log.warning("配置里的输出目录名有未知分类，忽略：%r", key)
            continue
        names[category] = value
    return names
