"""生成应用图标（印章样式 .ico）。

只在需要改图标时手动运行：``python tools/make_icon.py``
产物：src/siungo_photo_moving/assets/icon.ico
"""

from __future__ import annotations

import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "src" / "siungo_photo_moving" / "assets" / "icon.ico"

ORANGE = (194, 65, 12, 255)
CREAM = (250, 248, 244, 255)

FONT_CANDIDATES = (
    "C:/Windows/Fonts/simkai.ttf",
    "C:/Windows/Fonts/msyh.ttc",
    "C:/Windows/Fonts/msyhbd.ttc",
    "C:/Windows/Fonts/simsun.ttc",
    "C:/Windows/Fonts/simhei.ttf",
)

SIZES = (16, 24, 32, 48, 64, 128, 256)


def load_font(size: int) -> ImageFont.FreeTypeFont:
    for candidate in FONT_CANDIDATES:
        if Path(candidate).exists():
            try:
                return ImageFont.truetype(candidate, size)
            except OSError:
                continue
    raise SystemExit("找不到可用的中文字体，无法生成图标")


def draw_icon(canvas: int) -> Image.Image:
    scale = canvas / 256
    image = Image.new("RGBA", (canvas, canvas), (0, 0, 0, 0))
    draw = ImageDraw.Draw(image)

    draw.rounded_rectangle(
        [0, 0, canvas - 1, canvas - 1], radius=int(48 * scale), fill=ORANGE
    )
    inset = int(16 * scale)
    draw.rounded_rectangle(
        [inset, inset, canvas - 1 - inset, canvas - 1 - inset],
        radius=int(36 * scale),
        outline=CREAM,
        width=max(1, int(7 * scale)),
    )

    text = "选"
    font = load_font(int(140 * scale))
    box = draw.textbbox((0, 0), text, font=font)
    draw.text(
        (
            (canvas - (box[2] - box[0])) / 2 - box[0],
            (canvas - (box[3] - box[1])) / 2 - box[1] - int(6 * scale),
        ),
        text,
        font=font,
        fill=CREAM,
    )
    return image


def main() -> int:
    OUT.parent.mkdir(parents=True, exist_ok=True)
    # 以最大尺寸作图，交给 Pillow 生成各档尺寸（ICO 只接受一个源图 + sizes 列表）。
    base = draw_icon(max(SIZES))
    base.save(OUT, format="ICO", sizes=[(size, size) for size in SIZES])
    print("图标已生成：", OUT)
    return 0


if __name__ == "__main__":
    sys.exit(main())
