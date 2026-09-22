"""选片清单解析：编码探测、分隔符探测、列名同义词、状态映射。

设计依据见 CONTEXT.md 与 ADR-0001；本模块是纯逻辑，只依赖标准库。
"""

from __future__ import annotations

import csv
import io
import logging
import re
import unicodedata
from dataclasses import replace
from pathlib import Path

from .domain import Category, ListRow, ParsedList, normalise_stem
from .errors import CsvParseError

log = logging.getLogger(__name__)

#: 依次尝试的编码。中文 Windows 上 Excel 另存的 CSV 常见为 GB18030。
ENCODING_CANDIDATES = ("utf-8-sig", "utf-8", "gb18030", "cp936", "big5")

DELIMITER_CANDIDATES = (",", "\t", ";", "|")

#: 语义列 -> 可接受的表头写法（均已归一化后比较）。
COLUMN_SYNONYMS: dict[str, set[str]] = {
    "name": {
        "文件名", "文件名称", "名称", "文件", "档名", "图片名", "照片名", "原始文件名",
        "filename", "file", "name", "filenames",
    },
    "status": {
        "状态", "标记", "标志", "分类", "选片状态", "结果", "备注状态",
        "status", "mark", "flag", "tag", "state",
    },
    "time": {
        "拍摄时间", "拍摄日期", "时间", "日期", "拍摄时刻", "创建时间",
        "datetime", "date", "time", "shottime", "shot_time", "captured",
    },
    "remark": {
        "留言", "备注", "说明", "注释", "评价", "评语",
        "remark", "remarks", "note", "notes", "comment", "comments",
    },
}

#: 状态取值 -> 分类。归一化后精确匹配，不做模糊猜测。
STATUS_SYNONYMS: dict[Category, set[str]] = {
    Category.RETOUCH: {
        "精修", "精修片", "需精修", "修图", "需要精修", "后期", "后期处理",
        "retouch", "retouched", "edit", "edited", "select", "selected",
    },
    Category.KEEP: {
        "保留", "留", "留存", "保留片", "通过",
        "keep", "kept", "pass", "passed", "yes", "ok",
    },
    Category.REJECT: {
        "不保留", "不保留片", "删除", "删", "否", "不要", "弃", "淘汰", "废片", "废",
        "no", "del", "delete", "deleted", "reject", "rejected", "ng",
        "-", "--", "—", "×", "/",
    },
}

#: 未知状态在界面下拉里的默认预选项（仍需人确认后才生效）。
DEFAULT_UNKNOWN_CATEGORY = Category.KEEP


def _norm(value: str) -> str:
    """归一化：全角转半角、去空白、转小写。"""
    text = unicodedata.normalize("NFKC", value or "")
    return re.sub(r"\s+", "", text).strip().lower()


_STATUS_LOOKUP: dict[str, Category] = {
    _norm(word): category
    for category, words in STATUS_SYNONYMS.items()
    for word in words
}


def read_text(path: Path) -> tuple[str, str]:
    """按候选编码解码文件，返回 (文本, 实际编码)。"""
    try:
        raw = path.read_bytes()
    except OSError as exc:
        raise CsvParseError(f"无法读取选片清单：{exc}") from exc

    for encoding in ENCODING_CANDIDATES:
        try:
            text = raw.decode(encoding)
        except UnicodeDecodeError:
            continue
        return text, encoding
    return raw.decode("utf-8", errors="replace"), "utf-8(容错)"


def detect_delimiter(text: str) -> str:
    """在前几行里数分隔符，取出现最多的那个。"""
    lines = [line for line in text.splitlines() if line.strip()][:5]
    if not lines:
        return ","
    counts = {d: sum(line.count(d) for line in lines) for d in DELIMITER_CANDIDATES}
    best = max(counts, key=lambda key: counts[key])
    return best if counts[best] > 0 else ","


def map_columns(
    fieldnames: list[str],
    overrides: dict[str, str] | None = None,
) -> dict[str, str]:
    """把实际表头映射到语义列名（name / status / time / remark）。"""
    mapping: dict[str, str] = {}
    if overrides:
        for semantic, raw in overrides.items():
            if raw in fieldnames:
                mapping[semantic] = raw
    for semantic, synonyms in COLUMN_SYNONYMS.items():
        if semantic in mapping:
            continue
        for candidate in fieldnames:
            if candidate not in mapping.values() and _norm(candidate) in synonyms:
                mapping[semantic] = candidate
                break
    # 同义词没中的，再试一次子串包含（例如「文件名称(必填)」）
    for semantic, synonyms in COLUMN_SYNONYMS.items():
        if semantic in mapping:
            continue
        for candidate in fieldnames:
            if candidate in mapping.values():
                continue
            key = _norm(candidate)
            if key and any(word in key for word in synonyms if len(word) >= 2):
                mapping[semantic] = candidate
                break
    return mapping


def resolve_status(raw_status: str) -> Category | None:
    """把一个状态取值翻成分类；认不出来就返回 None（绝不猜）。"""
    return _STATUS_LOOKUP.get(_norm(raw_status))


def parse_list(
    path: Path,
    overrides: dict[str, str] | None = None,
) -> ParsedList:
    """解析选片清单。列名认不出来或有歧义时抛 CsvParseError。"""
    text, encoding = read_text(path)
    if not text.strip():
        raise CsvParseError(f"选片清单是空文件：{path.name}")

    delimiter = detect_delimiter(text)
    reader = csv.reader(io.StringIO(text), delimiter=delimiter)
    try:
        raw_rows = list(reader)
    except csv.Error as exc:
        raise CsvParseError(f"选片清单解析失败（分隔符 {delimiter!r}）：{exc}") from exc

    raw_rows = [row for row in raw_rows if any((cell or "").strip() for cell in row)]
    if not raw_rows:
        raise CsvParseError(f"选片清单没有内容：{path.name}")

    fieldnames = [(cell or "").strip() for cell in raw_rows[0]]
    column_map = map_columns(fieldnames, overrides)

    missing = [key for key in ("name", "status") if key not in column_map]
    if missing:
        readable = {"name": "文件名", "status": "状态"}
        raise CsvParseError(
            "选片清单的表头无法识别，缺少必需的列："
            + "、".join(readable[key] for key in missing)
            + f"\n实际表头：{' | '.join(fieldnames)}"
        )

    index = {semantic: fieldnames.index(raw) for semantic, raw in column_map.items()}

    rows: list[ListRow] = []
    for offset, raw_row in enumerate(raw_rows[1:], start=2):
        raw_name = _cell(raw_row, index, "name")
        if not raw_name:
            continue
        stem = normalise_stem(raw_name)
        if not stem:
            continue
        status_raw = _cell(raw_row, index, "status")
        rows.append(
            ListRow(
                line_no=offset,
                raw_name=raw_name,
                stem=stem,
                status_raw=status_raw,
                category=resolve_status(status_raw),
                shot_time=_cell(raw_row, index, "time"),
                remark=_cell(raw_row, index, "remark"),
            )
        )

    if not rows:
        raise CsvParseError(f"选片清单里没有有效数据行：{path.name}")

    duplicate = _first_duplicate_stem(rows)
    if duplicate:
        log.warning("选片清单里出现重复的文件主干：%s", duplicate)

    return ParsedList(
        path=path,
        encoding=encoding,
        delimiter=delimiter,
        column_map=column_map,
        rows=tuple(rows),
    )


def _cell(row: list[str], index: dict[str, int], semantic: str) -> str:
    """取一行里某个语义列的值；列不存在或这一行太短都给空串。"""
    position = index.get(semantic)
    if position is None or position >= len(row):
        return ""
    return (row[position] or "").strip()


def _first_duplicate_stem(rows: list[ListRow]) -> str | None:
    seen: set[str] = set()
    for row in rows:
        if row.stem in seen:
            return row.stem
        seen.add(row.stem)
    return None


def unknown_statuses(parsed: ParsedList) -> list[str]:
    """按出现顺序给出未识别的状态取值。"""
    result: list[str] = []
    for row in parsed.rows:
        if row.category is None and row.status_raw not in result:
            result.append(row.status_raw)
    return result


def apply_status_mapping(
    parsed: ParsedList,
    mapping: dict[str, Category],
) -> ParsedList:
    """把人工指定的状态映射写回清单。"""
    lookup = {_norm(key): value for key, value in mapping.items()}
    rows = tuple(
        row
        if row.category is not None
        else replace(row, category=lookup.get(_norm(row.status_raw)))
        for row in parsed.rows
    )
    return replace(parsed, rows=rows)


def is_probable_list(path: Path) -> bool:
    """快速判断一个 CSV 是否像选片清单（只看表头）。"""
    try:
        text, _ = read_text(path)
        first_line = next((line for line in text.splitlines() if line.strip()), "")
    except (CsvParseError, StopIteration, OSError):
        return False
    if not first_line:
        return False
    delimiter = detect_delimiter(text)
    header = [cell.strip() for cell in next(csv.reader([first_line], delimiter=delimiter))]
    column_map = map_columns(header)
    return "name" in column_map and "status" in column_map
