"""打包元数据：版本号只有一个真源。"""

from __future__ import annotations

import re
from pathlib import Path

import pytest

from siungo_photo_moving import __version__

ROOT = Path(__file__).resolve().parents[1]


def test_pyproject_does_not_hardcode_a_version() -> None:
    """pyproject 不该自己写版本号，否则会和包里的对不上。"""
    text = (ROOT / "pyproject.toml").read_text(encoding="utf-8")
    assert 'dynamic = ["version"]' in text
    assert 'version = { attr = "siungo_photo_moving.__version__" }' in text
    assert not re.search(r'^version\s*=\s*"', text, re.MULTILINE)


def test_installed_distribution_reports_the_package_version() -> None:
    from importlib.metadata import PackageNotFoundError
    from importlib.metadata import version as distribution_version

    try:
        installed = distribution_version("siungo-photo-moving")
    except PackageNotFoundError:
        pytest.skip("本包没有以可编辑模式安装，跳过")
    assert installed == __version__
