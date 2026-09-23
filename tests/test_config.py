"""配置：读写往返、坏文件兜底、输出目录名合并、以及唯一的字符串适配。"""

from __future__ import annotations

import json
from pathlib import Path

from siungo_photo_moving.config import AppConfig
from siungo_photo_moving.domain import Category


def test_defaults_when_there_is_no_file(tmp_path: Path) -> None:
    config = AppConfig.load(tmp_path / "还不存在.json")
    assert config.extract_videos is True
    assert config.fallback_by_time is True
    assert config.write_report is False
    assert config.appearance == "light"
    assert config.output_dir_names[Category.RETOUCH] == "精修"


def test_roundtrip(tmp_path: Path) -> None:
    path = tmp_path / "config.json"
    config = AppConfig.load(path)
    config.last_work_dir = "W:/某次拍摄"
    config.appearance = "dark"
    config.write_report = True
    config.window_geometry = "1040x780+10+10"

    config.save(path)
    again = AppConfig.load(path)

    assert again.last_work_dir == "W:/某次拍摄"
    assert again.appearance == "dark"
    assert again.write_report is True
    assert again.window_geometry == "1040x780+10+10"


def test_broken_json_falls_back_to_defaults(tmp_path: Path) -> None:
    path = tmp_path / "config.json"
    path.write_text("{这不是 JSON", encoding="utf-8")
    assert AppConfig.load(path).appearance == "light"


def test_non_object_json_falls_back_to_defaults(tmp_path: Path) -> None:
    path = tmp_path / "config.json"
    path.write_text(json.dumps(["不该是这样"]), encoding="utf-8")
    assert AppConfig.load(path).appearance == "light"


def test_keys_from_older_versions_are_ignored(tmp_path: Path) -> None:
    path = tmp_path / "config.json"
    path.write_text(
        json.dumps({"appearance": "dark", "上个版本留下的键": 1}), encoding="utf-8"
    )
    config = AppConfig.load(path)
    assert config.appearance == "dark"


def test_output_dir_names_merge_with_defaults(tmp_path: Path) -> None:
    path = tmp_path / "config.json"
    path.write_text(
        json.dumps({"output_dir_names": {"精修": "01_精修", "保留": ""}}, ensure_ascii=False),
        encoding="utf-8",
    )
    config = AppConfig.load(path)
    assert config.output_dir_names[Category.RETOUCH] == "01_精修"
    assert config.output_dir_names[Category.KEEP] == "保留"  # 空值回退默认
    assert config.output_dir_names[Category.VIDEO] == "视频"  # 缺的键补默认


def test_unknown_category_name_in_config_is_ignored(tmp_path: Path) -> None:
    path = tmp_path / "config.json"
    path.write_text(
        json.dumps({"output_dir_names": {"上个版本的分类": "X", "精修": "01_精修"}}),
        encoding="utf-8",
    )

    config = AppConfig.load(path)

    assert config.output_dir_names[Category.RETOUCH] == "01_精修"
    assert set(config.output_dir_names) == set(Category)


def test_broken_output_dir_names_does_not_crash(tmp_path: Path) -> None:
    """手改坏的 config.json 不能把程序打挂。"""
    path = tmp_path / "config.json"
    path.write_text(json.dumps({"output_dir_names": "坏了"}), encoding="utf-8")

    config = AppConfig.load(path)

    assert config.output_dir_names[Category.RETOUCH] == "精修"


def test_saved_json_uses_plain_string_keys(tmp_path: Path) -> None:
    """config.json 的键只能是字符串——适配只发生在 config 的读写边界上。"""
    path = tmp_path / "config.json"
    config = AppConfig()
    config.output_dir_names[Category.RETOUCH] = "01_精修"

    config.save(path)

    written = json.loads(path.read_text(encoding="utf-8"))["output_dir_names"]
    assert written == {"精修": "01_精修", "保留": "保留", "不保留": "不保留", "视频": "视频"}


def test_output_dir_names_survive_a_roundtrip(tmp_path: Path) -> None:
    path = tmp_path / "config.json"
    config = AppConfig()
    config.output_dir_names[Category.KEEP] = "Keep"

    config.save(path)
    again = AppConfig.load(path)

    assert again.output_dir_names[Category.KEEP] == "Keep"
    assert again.layout_for(tmp_path).output_name(Category.KEEP) == "Keep"


def test_save_failure_is_swallowed(tmp_path: Path) -> None:
    """存不下（目录只读、盘满）也不该炸——配置丢了可以再设，程序不能崩。"""
    blocker = tmp_path / "是个文件"
    blocker.write_text("x", encoding="utf-8")

    AppConfig().save(blocker / "config.json")  # 不抛异常即通过

    assert blocker.read_text(encoding="utf-8") == "x"
