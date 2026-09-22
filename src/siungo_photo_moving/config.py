"""运行配置：存在 %APPDATA%\\SiungoPhotoMoving\\config.json。"""

from __future__ import annotations

import json
import logging
from dataclasses import asdict, dataclass, field
from pathlib import Path

from .domain import DEFAULT_OUTPUT_DIR_NAMES
from .paths import app_data_dir

log = logging.getLogger(__name__)

CONFIG_FILE_NAME = "config.json"


@dataclass
class AppConfig:
    """跨次运行记住的东西。"""

    last_work_dir: str = ""
    last_list_path: str = ""
    extract_videos: bool = True
    fallback_by_time: bool = True
    write_report: bool = False
    appearance: str = "light"  # light | dark | system
    output_dir_names: dict[str, str] = field(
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
        # config.json 是人可以手改的，改坏了不能把程序打挂：目录名只认非空字符串。
        raw_names = config.output_dir_names
        if not isinstance(raw_names, dict):
            log.warning("配置里的输出目录名不是字典，改用默认值：%r", raw_names)
            raw_names = {}
        config.output_dir_names = {
            **DEFAULT_OUTPUT_DIR_NAMES,
            **{
                key: value
                for key, value in raw_names.items()
                if isinstance(value, str) and value
            },
        }
        return config

    def save(self, path: Path | None = None) -> None:
        target = path or (app_data_dir() / CONFIG_FILE_NAME)
        try:
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(
                json.dumps(asdict(self), ensure_ascii=False, indent=2),
                encoding="utf-8",
            )
        except OSError as exc:
            log.warning("配置无法保存：%s", exc)

    # ---------------------------------------------------------------- 派生

    def dir_name(self, category_key: str) -> str:
        return self.output_dir_names.get(category_key) or DEFAULT_OUTPUT_DIR_NAMES[category_key]
