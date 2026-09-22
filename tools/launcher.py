"""PyInstaller 入口脚本。

打包时不能直接把包内的 ``__main__.py`` 当脚本跑（相对导入会失效），
所以用一个顶层启动脚本把包导入进来。
"""

from __future__ import annotations

import sys

from siungo_photo_moving.__main__ import main

if __name__ == "__main__":
    sys.exit(main())
