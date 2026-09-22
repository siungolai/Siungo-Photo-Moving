"""程序入口：``python -m siungo_photo_moving`` 或打包后的 exe。"""

from __future__ import annotations

import sys


def main() -> int:
    from .app import main as run_app

    return run_app()


if __name__ == "__main__":
    sys.exit(main())
