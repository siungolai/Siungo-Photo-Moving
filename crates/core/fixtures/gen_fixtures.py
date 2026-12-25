#!/usr/bin/env python3
# 重新生成（仓库根目录，pwsh7）：py -3.10 crates/core/fixtures/gen_fixtures.py
"""生成 ``crates/core/fixtures`` 下的全部黄金夹具。

- 只读仓库内 ``src/siungo_photo_moving/`` 非 GUI 模块，仅使用标准库。
- 确定性：无时间戳、无临时绝对路径、字典序排序；连续运行两次逐字节一致。
- 夹具契约见同目录 ``README.md``。
"""

from __future__ import annotations

import json
import sys
import tempfile
import threading
from datetime import datetime
from pathlib import Path

# ---------------------------------------------------------------- 路径与导入

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parents[2]
SRC = ROOT / "src"
sys.path.insert(0, str(SRC))

from siungo_photo_moving.config import AppConfig  # noqa: E402
from siungo_photo_moving.csv_reader import (  # noqa: E402
    DELIMITER_CANDIDATES,
    ENCODING_CANDIDATES,
    STATUS_SYNONYMS,
    apply_status_mapping,
    is_probable_list,
    parse_list,
    resolve_status,
    unknown_statuses,
)
from siungo_photo_moving.domain import (  # noqa: E402
    CATEGORY_ORDER,
    CSV_EXTENSION,
    IMAGE_EXTENSIONS,
    MEDIA_EXTENSIONS,
    OUTCOME_ORDER,
    RAW_EXTENSIONS,
    SIDECAR_EXTENSIONS,
    VIDEO_EXTENSIONS,
    AssetFile,
    Category,
    ListRow,
    Outcome,
    ParsedList,
    StemGroup,
    is_video_name,
    normalise_stem,
)
from siungo_photo_moving.errors import SiungoError  # noqa: E402
from siungo_photo_moving.executor import execute, human_size  # noqa: E402
from siungo_photo_moving.layout import ScanResult, WorkLayout  # noqa: E402
from siungo_photo_moving.matcher import TIME_FORMATS, match_rows  # noqa: E402
from siungo_photo_moving.planner import build_plan  # noqa: E402
from siungo_photo_moving.reporter import (  # noqa: E402
    REPORT_HEADER,
    build_rows,
    is_report_file,
    issues_detail_lines,
    summary_lines,
    write_report,
)

FIXTURES_DIR = SCRIPT_DIR
CSV_DIR = FIXTURES_DIR / "csv"

EPOCH = 1_700_000_000
TIME_FMT = "%Y-%m-%d %H:%M:%S"
DEFAULT_SIZE = 4


# ---------------------------------------------------------------- 基础工具


def local_of(epoch: float) -> str:
    return datetime.fromtimestamp(epoch).strftime(TIME_FMT)


def norm(text: str | Path, root: Path) -> str:
    """路径归一：工作根目录写作 ``<ROOT>``，反斜杠换成 ``/``。"""
    return str(text).replace(str(root), "<ROOT>").replace("\\", "/")


def rel(path: Path, root: Path) -> str:
    return path.relative_to(root).as_posix()


def write_json(path: Path, obj: object) -> None:
    text = json.dumps(obj, ensure_ascii=False, indent=2)
    with open(path, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text + "\n")


def write_csv_bytes(name: str, data: bytes) -> Path:
    target = CSV_DIR / name
    target.parent.mkdir(parents=True, exist_ok=True)
    target.write_bytes(data)
    return target


def row_dict(row: ListRow) -> dict:
    return {
        "line_no": row.line_no,
        "raw_name": row.raw_name,
        "stem": row.stem,
        "status_raw": row.status_raw,
        "category": row.category.value if row.category is not None else None,
        "shot_time": row.shot_time,
        "remark": row.remark,
    }


def make_asset(
    root: Path,
    rel_path: str,
    mtime_local: str,
    frac: float,
    size: int,
) -> AssetFile:
    path = root / rel_path
    mtime = datetime.strptime(mtime_local, TIME_FMT).timestamp() + frac
    return AssetFile(
        path=path,
        stem=normalise_stem(path.name),
        ext=path.suffix.lower(),
        is_video=is_video_name(path.name),
        mtime=mtime,
        size=size,
    )


def group_dict(root: Path, group: StemGroup) -> dict:
    return {
        "stem": group.stem,
        "files": [asset_dict(root, asset) for asset in group.files],
    }


def asset_dict(root: Path, asset: AssetFile) -> dict:
    frac = asset.mtime - int(asset.mtime)
    return {
        "name": asset.name,
        "path": rel(asset.path, root),
        "ext": asset.ext,
        "is_video": asset.is_video,
        "mtime_local": datetime.fromtimestamp(asset.mtime).strftime(TIME_FMT),
        "mtime_frac": round(frac, 6),
        "size": asset.size,
    }


def make_row(
    line_no: int,
    raw_name: str,
    status_raw: str,
    shot_time: str = "",
    remark: str = "",
) -> ListRow:
    return ListRow(
        line_no=line_no,
        raw_name=raw_name,
        stem=normalise_stem(raw_name),
        status_raw=status_raw,
        category=resolve_status(status_raw),
        shot_time=shot_time,
        remark=remark,
    )


# ---------------------------------------------------------------- 1. domain.json


def build_domain() -> dict:
    normalise_cases = [
        ("IMG_0001.JPG",),
        ("img_0001.arw",),
        ("  IMG_0001.JPG  ",),
        ("a.b.jpg",),
        ("DSC_0001",),
        ("",),
        ("   ",),
        ("a.tar.gz",),
        ("file",),
        ("  文件名.JPG  ",),
        ("ＡＢＣ.JPG",),
    ]
    normalise_stem_cases = [
        {"raw": raw, "expected": normalise_stem(raw)} for (raw,) in normalise_cases
    ]

    video_cases = [
        ("20260921_C0108.MP4",),
        ("a.mov",),
        ("a.JPG",),
        ("a.arw",),
        ("",),
        (".mp4",),
        ("a.b.MP4",),
        ("A.MTS",),
    ]
    is_video_cases = [
        {"raw": raw, "expected": is_video_name(raw)} for (raw,) in video_cases
    ]

    return {
        "category_order": [category.value for category in CATEGORY_ORDER],
        "category_is_classification": [
            {"category": category.value, "expected": category.is_classification}
            for category in CATEGORY_ORDER
        ],
        "outcome_order": [outcome.value for outcome in OUTCOME_ORDER],
        "outcome_values": [
            {"value": outcome.value, "order": outcome.order} for outcome in Outcome
        ],
        "video_extensions": sorted(VIDEO_EXTENSIONS),
        "image_extensions": sorted(IMAGE_EXTENSIONS),
        "raw_extensions": sorted(RAW_EXTENSIONS),
        "media_extensions": sorted(MEDIA_EXTENSIONS),
        "sidecar_extensions": sorted(SIDECAR_EXTENSIONS),
        "csv_extension": CSV_EXTENSION,
        "normalise_stem": normalise_stem_cases,
        "is_video_name": is_video_cases,
    }


# ---------------------------------------------------------------- 2. csv_reader.json


CSV_SPECS: list[dict] = [
    {
        "id": "std",
        "file": "csv/std.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "状态", "留言", "拍摄时间"],
        "rows": [
            ["SIU0001.JPG", "保留", "", ""],
            ["SIU0002.JPG", "精修", "", ""],
            ["SIU0003.JPG", "不保留", "", ""],
        ],
        "overrides": None,
    },
    {
        "id": "gb18030",
        "file": "csv/gb18030.csv",
        "encoding": "gb18030",
        "header": ["文件名", "状态"],
        "rows": [["A1.JPG", "保留"]],
        "overrides": None,
    },
    {
        "id": "tab",
        "file": "csv/tab.csv",
        "encoding": "utf-8-sig",
        "delimiter": "\t",
        "header": ["文件名", "状态"],
        "rows": [["A1.JPG", "精修"]],
        "overrides": None,
    },
    {
        "id": "semicolon",
        "file": "csv/semicolon.csv",
        "encoding": "utf-8-sig",
        "delimiter": ";",
        "header": ["文件名", "状态"],
        "rows": [["A1.JPG", "保留"]],
        "overrides": None,
    },
    {
        "id": "pipe",
        "file": "csv/pipe.csv",
        "encoding": "utf-8-sig",
        "delimiter": "|",
        "header": ["文件名", "状态"],
        "rows": [["A1.JPG", "保留"]],
        "overrides": None,
    },
    {
        "id": "header_synonyms",
        "file": "csv/header_synonyms.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名称", "标记"],
        "rows": [["A1.JPG", "保留"]],
        "overrides": None,
    },
    {
        "id": "custom_columns_no_override",
        "file": "csv/custom_columns.csv",
        "encoding": "utf-8-sig",
        "header": ["照片编号", "结论"],
        "rows": [["A1.JPG", "保留"]],
        "overrides": None,
    },
    {
        "id": "custom_columns_override",
        "file": "csv/custom_columns.csv",
        "encoding": "utf-8-sig",
        "header": ["照片编号", "结论"],
        "rows": [["A1.JPG", "保留"]],
        "overrides": {"name": "照片编号", "status": "结论"},
    },
    {
        "id": "missing_status",
        "file": "csv/missing_status.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "形容"],
        "rows": [["A1.JPG", "保留"]],
        "overrides": None,
    },
    {
        "id": "missing_name",
        "file": "csv/missing_name.csv",
        "encoding": "utf-8-sig",
        "header": ["状态", "留言"],
        "rows": [["保留", "留言"]],
        "overrides": None,
    },
    {
        "id": "unknown_status",
        "file": "csv/unknown_status.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "状态"],
        "rows": [
            ["A1.JPG", "待定"],
            ["A2.JPG", "保留"],
            ["A3.JPG", "再看看"],
            ["A4.JPG", "待定"],
        ],
        "overrides": None,
    },
    {
        "id": "empty",
        "file": "csv/empty.csv",
        "raw": b"",
        "overrides": None,
    },
    {
        "id": "blank_rows",
        "file": "csv/blank_rows.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "状态"],
        "rows": [["A1.JPG", "保留"], [], ["A2.JPG", "保留"]],
        "overrides": None,
    },
    {
        "id": "header_only",
        "file": "csv/header_only.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "状态"],
        "rows": [],
        "overrides": None,
    },
    {
        "id": "not_a_list",
        "file": "csv/not_a_list.csv",
        "encoding": "utf-8-sig",
        "header": ["a", "b", "c"],
        "rows": [["1", "2", "3"]],
        "overrides": None,
    },
    {
        "id": "no_bom_utf8",
        "file": "csv/no_bom_utf8.csv",
        "encoding": "utf-8",
        "header": ["文件名", "状态"],
        "rows": [["A1.JPG", "保留"]],
        "overrides": None,
    },
    {
        "id": "row_too_short",
        "file": "csv/row_too_short.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "状态"],
        "rows": [[], [" ", "保留"], ["A1.JPG"]],
        "overrides": None,
    },
    {
        "id": "substring_header",
        "file": "csv/substring_header.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名称(必填)", "选片状态(必填)", "拍摄日期(可选)"],
        "rows": [["A1.JPG", "保留", "2026-09-21 15:54:00"]],
        "overrides": None,
    },
    {
        "id": "mapping_unknown",
        "file": "csv/mapping_unknown.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "状态"],
        "rows": [
            ["A1.JPG", "待定"],
            ["A2.JPG", "  待定  "],
            ["A3.JPG", "保留"],
        ],
        "overrides": None,
    },
    {
        "id": "extra_columns",
        "file": "csv/extra_columns.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "状态", "乱七八糟"],
        "rows": [["A1.JPG", "保留", "额外备注"]],
        "overrides": None,
    },
    {
        "id": "status_variants",
        "file": "csv/status_variants.csv",
        "encoding": "utf-8-sig",
        "header": ["文件名", "状态"],
        "rows": [
            ["V1.JPG", " KEEP "],
            ["V2.JPG", "Keep"],
            ["V3.JPG", "NO"],
            ["V4.JPG", "×"],
            ["V5.JPG", "否"],
            ["V6.JPG", "删除"],
            ["V7.JPG", "-"],
            ["V8.JPG", "精修"],
        ],
        "overrides": None,
    },
]


def _render_csv(spec: dict) -> Path:
    if "raw" in spec:
        return write_csv_bytes(spec["file"].split("/")[-1], spec["raw"])
    delimiter = spec.get("delimiter", ",")
    encoding = spec["encoding"]
    lines = [delimiter.join(spec["header"])]
    for row in spec["rows"]:
        cells = list(row)
        while len(cells) < len(spec["header"]):
            cells.append("")
        lines.append(delimiter.join(cells))
    text = "\n".join(lines) + "\n"
    if encoding == "gb18030":
        data = text.encode("gb18030")
    elif encoding == "utf-8-sig":
        data = b"\xef\xbb\xbf" + text.encode("utf-8")
    else:
        data = text.encode("utf-8")
    return write_csv_bytes(spec["file"].split("/")[-1], data)


def build_csv_reader() -> dict:
    for spec in CSV_SPECS:
        _render_csv(spec)

    status_lookup_inputs: list[str] = []
    for words in STATUS_SYNONYMS.values():
        status_lookup_inputs.extend(sorted(words))
    status_lookup_inputs.extend(
        [
            " KEEP ",
            "Keep",
            "NO",
            "×",
            "否",
            "删除",
            "-",
            "　精修　",
            "ＫＥＥＰ",
            "待定",
            "",
            "／",
        ]
    )
    seen: set[str] = set()
    status_lookup: list[dict] = []
    for raw in status_lookup_inputs:
        if raw in seen:
            continue
        seen.add(raw)
        category = resolve_status(raw)
        status_lookup.append(
            {"input": raw, "expected": category.value if category else None}
        )

    column_cases: list[dict] = []
    for spec in CSV_SPECS:
        path = FIXTURES_DIR / spec["file"]
        entry: dict = {
            "id": spec["id"],
            "file": spec["file"],
            "overrides": spec["overrides"],
        }
        try:
            parsed = parse_list(path, overrides=spec["overrides"])
        except SiungoError as exc:
            entry["error"] = str(exc)
            entry["expected"] = None
        else:
            entry["error"] = None
            entry["expected"] = {
                "encoding": parsed.encoding,
                "delimiter": parsed.delimiter,
                "column_map": dict(parsed.column_map),
                "rows": [row_dict(row) for row in parsed.rows],
                "unknown_statuses": unknown_statuses(parsed),
                "unique_stems": parsed.unique_stems,
            }
        column_cases.append(entry)

    mapping_cases = [
        {
            "id": "m1",
            "file": "csv/unknown_status.csv",
            "mapping": {"待定": "精修"},
        },
        {
            "id": "m2",
            "file": "csv/mapping_unknown.csv",
            "mapping": {"待定": "精修"},
        },
    ]
    for case in mapping_cases:
        parsed = parse_list(FIXTURES_DIR / case["file"])
        mapped = apply_status_mapping(
            parsed,
            {key: Category(value) for key, value in case["mapping"].items()},
        )
        case["expected_categories"] = [
            row.category.value if row.category else None for row in mapped.rows
        ]
        case["unknown_statuses_after"] = unknown_statuses(mapped)

    probable_specs = [
        ("good", "csv/std.csv"),
        ("not_a_list", "csv/not_a_list.csv"),
        ("header_only", "csv/header_only.csv"),
        ("empty", "csv/empty.csv"),
        ("custom_columns", "csv/custom_columns.csv"),
    ]
    probable_cases = [
        {"id": case_id, "file": file, "expected": is_probable_list(FIXTURES_DIR / file)}
        for case_id, file in probable_specs
    ]

    return {
        "encoding_candidates": list(ENCODING_CANDIDATES),
        "delimiter_candidates": list(DELIMITER_CANDIDATES),
        "default_unknown_category": "保留",
        "status_lookup": status_lookup,
        "column_cases": column_cases,
        "mapping_cases": mapping_cases,
        "probable_cases": probable_cases,
    }


# ---------------------------------------------------------------- 3. matcher.json


def _parse_shot_time_local(text: str) -> str | None:
    value = (text or "").strip()
    if not value:
        return None
    for fmt in TIME_FORMATS:
        try:
            return datetime.strptime(value, fmt).strftime(TIME_FMT)
        except ValueError:
            continue
    return None


def build_matcher() -> dict:
    shot_time_inputs = [
        "2026-09-21 15:54:00",
        "2026/09/21 15:54:00",
        "2026.09.21 15:54:00",
        "2026-09-21T15:54:00",
        "2026-09-21 15:54",
        "2026/09/21 15:54",
        "20260921_155400",
        "20260921155400",
        " 2026-09-21 15:54:00 ",
        "2026-9-1 5:4:3",
        "",
        "不是时间",
        "21/09/2026 15:54",
        "2026-02-30 10:00:00",
        "2026-13-01 10:00:00",
        "2026-09-21 24:00:00",
        "2026-09-21 15:54:60",
        "2026-09-21 15:54:00 extra",
        "2026-09-21",
        "0000-01-01 00:00:00",
    ]
    shot_time_cases = [
        {"input": text, "local": _parse_shot_time_local(text)}
        for text in shot_time_inputs
    ]

    epoch_local = local_of(EPOCH)
    cases_spec: list[dict] = [
        {
            "id": "stem_priority",
            "fallback_by_time": True,
            "candidates": [
                ("SIU0001", [("待分类/SIU0001.JPG", epoch_local, 0.4, DEFAULT_SIZE),
                             ("待分类/SIU0001.ARW", epoch_local, 0.4, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "siu0001.jpg", "保留")],
        },
        {
            "id": "time_fallback_single",
            "fallback_by_time": True,
            "candidates": [
                ("RENAMED", [("待分类/RENAMED.JPG", epoch_local, 0.4, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "SIU9999.JPG", "保留", epoch_local)],
        },
        {
            "id": "time_fallback_ambiguity",
            "fallback_by_time": True,
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.4, DEFAULT_SIZE)]),
                ("A2", [("待分类/A2.JPG", epoch_local, 0.8, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "X.JPG", "保留", epoch_local)],
        },
        {
            "id": "two_rows_same_time",
            "fallback_by_time": True,
            "candidates": [
                ("ONLY", [("待分类/ONLY.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [
                make_row(2, "X1.JPG", "保留", epoch_local),
                make_row(3, "X2.JPG", "精修", epoch_local),
            ],
        },
        {
            "id": "fallback_off",
            "fallback_by_time": False,
            "candidates": [
                ("RENAMED", [("待分类/RENAMED.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "SIU9999.JPG", "保留", epoch_local)],
        },
        {
            "id": "video_excluded",
            "fallback_by_time": True,
            "candidates": [
                ("CLIP", [("待分类/CLIP.MP4", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "X.JPG", "保留", epoch_local)],
        },
        {
            "id": "unreadable_time_flagged",
            "fallback_by_time": True,
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "X.JPG", "保留", "21/09/2026 15:54")],
        },
        {
            "id": "parsed_time_not_flagged",
            "fallback_by_time": True,
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "X.JPG", "保留", epoch_local)],
        },
        {
            "id": "empty_time_not_flagged",
            "fallback_by_time": True,
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "X.JPG", "保留", "")],
        },
        {
            "id": "duplicate_stem_keeps_first",
            "fallback_by_time": True,
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [
                make_row(2, "A1.JPG", "精修"),
                make_row(3, "a1.jpg", "不保留"),
            ],
        },
        {
            "id": "suffix_stem_match",
            "fallback_by_time": True,
            "candidates": [
                ("SIU0001", [("待分类/SIU0001.JPG", epoch_local, 0.0, DEFAULT_SIZE),
                             ("待分类/SIU0001.ARW", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "siu0001_烧鹅濑酱.jpg", "保留")],
        },
        {
            "id": "suffix_without_fallback",
            "fallback_by_time": False,
            "candidates": [
                ("SIU0001", [("待分类/SIU0001.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "siu0001_后缀.jpg", "精修", "")],
        },
        {
            "id": "suffix_yields_to_exact",
            "fallback_by_time": True,
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [
                make_row(2, "A1.JPG", "精修"),
                make_row(3, "A1_后缀.JPG", "保留"),
            ],
        },
        {
            "id": "suffix_requires_unique_prefix",
            "fallback_by_time": True,
            "candidates": [
                ("A", [("待分类/A.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("A_B", [("待分类/A_B.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "A_B_C.JPG", "保留")],
        },
        {
            "id": "suffix_two_rows_one_base",
            "fallback_by_time": True,
            "candidates": [
                ("A", [("待分类/A.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [
                make_row(2, "A_甲.JPG", "保留", epoch_local),
                make_row(3, "A_乙.JPG", "精修", epoch_local),
            ],
        },
        {
            "id": "suffix_two_rows_fallback_off",
            "fallback_by_time": False,
            "candidates": [
                ("A", [("待分类/A.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [
                make_row(2, "A_甲.JPG", "保留", epoch_local),
                make_row(3, "A_乙.JPG", "精修", epoch_local),
            ],
        },
        {
            "id": "suffix_multi_underscore",
            "fallback_by_time": True,
            "candidates": [
                ("A_B", [("待分类/A_B.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "A_B_C_D.JPG", "保留")],
        },
    ]

    cases: list[dict] = []
    for spec in cases_spec:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            candidates = {
                stem: StemGroup(
                    stem=stem,
                    files=[make_asset(root, *item) for item in files],
                )
                for stem, files in spec["candidates"]
            }
            parsed = ParsedList(
                path=root / "选片清单.csv",
                encoding="utf-8",
                delimiter=",",
                column_map={},
                rows=tuple(spec["rows"]),
            )
            outcome = match_rows(
                parsed, candidates, fallback_by_time=spec["fallback_by_time"]
            )
            cases.append(
                {
                    "id": spec["id"],
                    "candidates": [group_dict(root, group) for group in candidates.values()],
                    "placed": [],
                    "rows": [row_dict(row) for row in spec["rows"]],
                    "fallback_by_time": spec["fallback_by_time"],
                    "expected": {
                        "by_stem": {s: r.line_no for s, r in outcome.by_stem.items()},
                        "by_stem_suffix": {
                            s: r.line_no for s, r in outcome.by_stem_suffix.items()
                        },
                        "by_time": {s: r.line_no for s, r in outcome.by_time.items()},
                        "matched": {s: r.line_no for s, r in outcome.matched.items()},
                        "unmatched": [r.line_no for r in outcome.unmatched],
                        "ambiguous": [
                            {"line_no": row.line_no, "stems": stems}
                            for row, stems in outcome.ambiguous
                        ],
                        "unreadable_time_stems": sorted(outcome.unreadable_time_stems),
                    },
                }
            )

    return {"shot_time_cases": shot_time_cases, "cases": cases}


# ---------------------------------------------------------------- 4. planner.json


def _build_scan(
    root: Path,
    spec: dict,
) -> tuple[ScanResult, ParsedList]:
    layout_kwargs: dict = {"root": root}
    if spec.get("output_names"):
        layout_kwargs["output_names"] = dict(spec["output_names"])
    layout = WorkLayout(**layout_kwargs)
    candidates = {
        stem: StemGroup(
            stem=stem,
            files=[make_asset(root, *item) for item in files],
        )
        for stem, files in spec["candidates"]
    }
    placed = {
        stem: StemGroup(
            stem=stem,
            files=[make_asset(root, *item) for item in files],
        )
        for stem, files in spec["placed"]
    }
    scan_result = ScanResult(
        layout=layout,
        candidates=candidates,
        placed=placed,
        csv_candidates=[root / "选片清单.csv"],
    )
    parsed = ParsedList(
        path=root / "选片清单.csv",
        encoding="utf-8",
        delimiter=",",
        column_map={},
        rows=tuple(spec["rows"]),
    )
    return scan_result, parsed


def _plan_expected(root: Path, plan) -> dict:
    actions = [
        {
            "stem": action.stem,
            "category": action.category.value,
            "source": rel(action.source, root),
            "target": rel(action.target, root),
            "size": action.size,
        }
        for action in plan.actions
    ]
    issues = [
        {
            "stem": issue.stem,
            "outcome": issue.outcome.value,
            "path": rel(issue.path, root) if issue.path is not None else None,
            "detail": norm(issue.detail, root),
            "line_no": issue.line_no,
        }
        for issue in plan.issues
    ]
    counts = [
        {"category": category.value, "stems": stems, "files": files}
        for category, (stems, files) in plan.counts_by_category().items()
    ]
    return {
        "work_root": "<ROOT>",
        "list_path": norm(plan.list_path, root),
        "actions": actions,
        "issues": issues,
        "total_files": plan.total_files,
        "total_bytes": plan.total_bytes,
        "counts_by_category": counts,
        "covered_stems": sorted(plan.covered_stems()),
    }


def build_planner() -> dict:
    epoch_local = local_of(EPOCH)
    specs: list[dict] = [
        {
            "id": "three_categories_split",
            "output_names": None,
            "files": ["待分类/A1.JPG", "待分类/A1.ARW", "待分类/A2.JPG",
                      "待分类/A3.JPG", "待分类/A4.JPG"],
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE),
                        ("待分类/A1.ARW", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("A2", [("待分类/A2.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("A3", [("待分类/A3.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("A4", [("待分类/A4.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "精修"), make_row(3, "A2.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "targets_flat_under_root",
            "output_names": None,
            "files": ["待分类/A1.JPG"],
            "candidates": [("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "unlisted_media_reject",
            "output_names": None,
            "files": ["待分类/A1.JPG", "待分类/B9.JPG"],
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("B9", [("待分类/B9.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "non_media_untouched",
            "output_names": None,
            "files": ["README.md", "使用说明.txt", "config.json", "待分类/A1.JPG"],
            "candidates": [("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "sidecar_follows_group",
            "output_names": None,
            "files": ["待分类/A1.JPG", "A1.xmp"],
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE),
                        ("A1.xmp", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "video_extraction_on",
            "output_names": None,
            "files": ["待分类/A1.JPG", "待分类/CLIP.MP4"],
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("CLIP", [("待分类/CLIP.MP4", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "video_extraction_off",
            "output_names": None,
            "files": ["待分类/A1.JPG", "待分类/CLIP.MP4"],
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("CLIP", [("待分类/CLIP.MP4", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "保留")],
            "extract_videos": False,
            "fallback_by_time": True,
        },
        {
            "id": "video_row_not_classified",
            "output_names": None,
            "files": ["待分类/CLIP.MP4"],
            "candidates": [("CLIP", [("待分类/CLIP.MP4", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "CLIP.MP4", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "target_conflict_skipped",
            "output_names": None,
            "files": ["待分类/A1.JPG", "保留/A1.JPG"],
            "candidates": [("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [("A1", [("保留/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [make_row(2, "A1.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "rerun_idempotent",
            "output_names": None,
            "files": ["精修/A1.JPG", "精修/A1.ARW"],
            "candidates": [],
            "placed": [
                ("A1", [("精修/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE),
                        ("精修/A1.ARW", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "file_in_wrong_folder_corrected",
            "output_names": None,
            "files": ["保留/A1.JPG"],
            "candidates": [],
            "placed": [("A1", [("保留/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "ambiguous_stay_put",
            "output_names": None,
            "files": ["待分类/A1.JPG", "待分类/A2.JPG"],
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.4, DEFAULT_SIZE)]),
                ("A2", [("待分类/A2.JPG", epoch_local, 0.8, DEFAULT_SIZE)]),
            ],
            "placed": [],
            "rows": [make_row(2, "X.JPG", "保留", epoch_local)],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "unmatched_row_reported",
            "output_names": None,
            "files": ["待分类/A2.JPG"],
            "candidates": [("A2", [("待分类/A2.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "plan_bytes_and_counts",
            "output_names": None,
            "files": ["待分类/A1.JPG"],
            "candidates": [("A1", [("待分类/A1.JPG", epoch_local, 0.0, 10)])],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "unreadable_shot_time_hint",
            "output_names": None,
            "files": ["待分类/A2.JPG"],
            "candidates": [("A2", [("待分类/A2.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "保留", "21/09/2026 15:54")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "placed_row_unreadable_time",
            "output_names": None,
            "files": ["保留/A1.JPG"],
            "candidates": [],
            "placed": [("A1", [("保留/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [make_row(2, "A1.JPG", "保留", "21/09/2026 15:54")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "split_group_reunited",
            "output_names": None,
            "files": ["待分类/A1.ARW", "精修/A1.JPG"],
            "candidates": [("A1", [("待分类/A1.ARW", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [("A1", [("精修/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [make_row(2, "A1.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "stray_half_corrected",
            "output_names": None,
            "files": ["待分类/A1.JPG", "不保留/A1.ARW"],
            "candidates": [("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [("A1", [("不保留/A1.ARW", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "group_whole_in_right_folder",
            "output_names": None,
            "files": ["精修/A1.JPG", "精修/A1.ARW"],
            "candidates": [],
            "placed": [
                ("A1", [("精修/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE),
                        ("精修/A1.ARW", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "second_run_video_not_dragged",
            "output_names": None,
            "files": ["视频/CLIP.MP4"],
            "candidates": [],
            "placed": [("CLIP", [("视频/CLIP.MP4", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [make_row(2, "CLIP.MP4", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "video_off_split_video_alone",
            "output_names": None,
            "files": ["待分类/CLIP.MP4"],
            "candidates": [("CLIP", [("待分类/CLIP.MP4", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "CLIP.MP4", "精修")],
            "extract_videos": False,
            "fallback_by_time": True,
        },
        {
            "id": "every_candidate_covered",
            "output_names": None,
            "files": [
                "待分类/A1.JPG", "待分类/A2.JPG", "待分类/A3.DNG",
                "待分类/CLIP.MP4", "待分类/MIX.MOV", "待分类/MIX.JPG",
                "保留/A2.JPG",
            ],
            "candidates": [
                ("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("A2", [("待分类/A2.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("A3", [("待分类/A3.DNG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("CLIP", [("待分类/CLIP.MP4", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("MIX", [("待分类/MIX.MOV", epoch_local, 0.0, DEFAULT_SIZE),
                         ("待分类/MIX.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [("A2", [("保留/A2.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [
                make_row(2, "A1.JPG", "精修"),
                make_row(3, "A2.JPG", "保留"),
                make_row(4, "CLIP.MP4", "保留"),
            ],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "unresolved_status_refused",
            "output_names": None,
            "files": ["待分类/A3.DNG"],
            "candidates": [("A3", [("待分类/A3.DNG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "A3.DNG", "待定")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
        {
            "id": "renamed_output_folder",
            "output_names": {"精修": "Retouch"},
            "files": ["待分类/A1.JPG"],
            "candidates": [("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
        },
    ]

    cases: list[dict] = []
    for spec in specs:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / spec.get("root_name", "某次拍摄")
            root.mkdir(parents=True, exist_ok=True)
            for rel_path in spec["files"]:
                target = root / rel_path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(b"")
            scan_result, parsed = _build_scan(root, spec)
            try:
                plan = build_plan(
                    scan_result,
                    parsed,
                    extract_videos=spec["extract_videos"],
                    fallback_by_time=spec["fallback_by_time"],
                )
            except SiungoError as exc:
                cases.append(
                    {
                        "id": spec["id"],
                        "layout": {
                            "root_name": spec.get("root_name", "某次拍摄"),
                            "output_names": spec["output_names"],
                        },
                        "files": spec["files"],
                        "candidates": [
                            group_dict(root, group) for group in scan_result.candidates.values()
                        ],
                        "placed": [
                            group_dict(root, group) for group in scan_result.placed.values()
                        ],
                        "csv_candidates": ["选片清单.csv"],
                        "parsed": {
                            "path": "选片清单.csv",
                            "encoding": "utf-8",
                            "delimiter": ",",
                            "column_map": {},
                            "rows": [row_dict(row) for row in parsed.rows],
                        },
                        "extract_videos": spec["extract_videos"],
                        "fallback_by_time": spec["fallback_by_time"],
                        "expected_error": str(exc),
                        "expected": None,
                    }
                )
            else:
                cases.append(
                    {
                        "id": spec["id"],
                        "layout": {
                            "root_name": spec.get("root_name", "某次拍摄"),
                            "output_names": spec["output_names"],
                        },
                        "files": spec["files"],
                        "candidates": [
                            group_dict(root, group) for group in scan_result.candidates.values()
                        ],
                        "placed": [
                            group_dict(root, group) for group in scan_result.placed.values()
                        ],
                        "csv_candidates": ["选片清单.csv"],
                        "parsed": {
                            "path": "选片清单.csv",
                            "encoding": "utf-8",
                            "delimiter": ",",
                            "column_map": {},
                            "rows": [row_dict(row) for row in parsed.rows],
                        },
                        "extract_videos": spec["extract_videos"],
                        "fallback_by_time": spec["fallback_by_time"],
                        "expected_error": None,
                        "expected": _plan_expected(root, plan),
                    }
                )
    return {"cases": cases}


# ---------------------------------------------------------------- 5. executor.json


def _record_dict(root: Path, record) -> dict:
    return {
        "stem": record.stem,
        "category": record.category.value,
        "source": rel(record.source, root),
        "target": rel(record.target, root),
        "outcome": record.outcome.value,
        "detail": record.detail,
    }


def build_executor() -> dict:
    human_size_cases = [
        {"bytes": 512, "expected": human_size(512)},
        {"bytes": 2048, "expected": human_size(2048)},
        {"bytes": 5 * 1024 * 1024, "expected": human_size(5 * 1024 * 1024)},
    ]

    specs: list[dict] = [
        {
            "id": "moves_files",
            "files": {"待分类/A1.JPG": 4, "待分类/A1.ARW": 4},
            "actions": [
                {"stem": "A1", "category": "保留", "source": "待分类/A1.JPG",
                 "target": "保留/A1.JPG"},
                {"stem": "A1", "category": "保留", "source": "待分类/A1.ARW",
                 "target": "保留/A1.ARW"},
            ],
            "cancel_after": None,
        },
        {
            "id": "target_folder_created",
            "files": {"待分类/A1.JPG": 4},
            "actions": [
                {"stem": "A1", "category": "精修", "source": "待分类/A1.JPG",
                 "target": "精修/A1.JPG"},
            ],
            "cancel_after": None,
        },
        {
            "id": "existing_target_skipped",
            "files": {"待分类/A1.JPG": 4, "保留/A1.JPG": 4},
            "actions": [
                {"stem": "A1", "category": "保留", "source": "待分类/A1.JPG",
                 "target": "保留/A1.JPG"},
            ],
            "cancel_after": None,
        },
        {
            "id": "cancel_after_first",
            "files": {"待分类/A1.JPG": 4, "待分类/A2.JPG": 4, "待分类/A3.JPG": 4},
            "actions": [
                {"stem": "A1", "category": "保留", "source": "待分类/A1.JPG",
                 "target": "保留/A1.JPG"},
                {"stem": "A2", "category": "保留", "source": "待分类/A2.JPG",
                 "target": "保留/A2.JPG"},
                {"stem": "A3", "category": "保留", "source": "待分类/A3.JPG",
                 "target": "保留/A3.JPG"},
            ],
            "cancel_after": 1,
        },
        {
            "id": "empty_plan",
            "files": {},
            "actions": [],
            "cancel_after": None,
        },
    ]

    cases: list[dict] = []
    for spec in specs:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel_path, size in spec["files"].items():
                target = root / rel_path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(b"x" * size)

            from siungo_photo_moving.domain import MoveAction, MovePlan

            actions = [
                MoveAction(
                    stem=action["stem"],
                    category=Category(action["category"]),
                    source=root / action["source"],
                    target=root / action["target"],
                )
                for action in spec["actions"]
            ]
            plan = MovePlan(work_root=root, list_path=root / "清单.csv", actions=actions)

            cancel_event = threading.Event()
            progress: list[list[int]] = []

            def on_progress(index: int, total: int, _record) -> None:
                progress.append([index, total])
                if spec["cancel_after"] is not None and index == spec["cancel_after"]:
                    cancel_event.set()

            result = execute(
                plan, cancel_event=cancel_event, on_progress=on_progress
            )

            remaining: list[str] = []
            for path in sorted(root.rglob("*")):
                if path.is_file():
                    remaining.append(rel(path, root))

            cases.append(
                {
                    "id": spec["id"],
                    "files": spec["files"],
                    "actions": spec["actions"],
                    "cancel_after": spec["cancel_after"],
                    "expected": {
                        "cancelled": result.cancelled,
                        "moved": [_record_dict(root, r) for r in result.moved],
                        "skipped": [_record_dict(root, r) for r in result.skipped],
                        "failed": [_record_dict(root, r) for r in result.failed],
                        "remaining_files": remaining,
                        "progress": progress,
                    },
                }
            )

    return {"human_size": human_size_cases, "cases": cases}


# ---------------------------------------------------------------- 6. reporter.json


def build_reporter() -> dict:
    is_report_specs = [
        ("整理报告_20260922_120000.csv", True),
        ("整理报告_20260922_120000_2.csv", True),
        ("整理报告_20260922_120000.CSV", True),
        ("选片清单.csv", False),
        ("整理报告_20260922_120000.txt", False),
        ("我的整理报告_20260922_120000.csv", False),
    ]
    is_report_cases = [
        {"name": name, "expected": is_report_file(Path(name))}
        for name, expected in is_report_specs
    ]

    epoch_local = local_of(EPOCH)
    specs: list[dict] = [
        {
            "id": "plan_without_result",
            "files": ["待分类/A1.JPG"],
            "candidates": [("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "精修"), make_row(3, "ZZ.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
            "executed": False,
            "cancel_after": None,
        },
        {
            "id": "plan_after_execution",
            "files": ["待分类/A1.JPG"],
            "candidates": [("A1", [("待分类/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "placed": [],
            "rows": [make_row(2, "A1.JPG", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
            "executed": True,
            "cancel_after": None,
        },
        {
            "id": "empty_plan_summary",
            "files": ["保留/A1.JPG"],
            "candidates": [],
            "placed": [("A1", [("保留/A1.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [make_row(2, "A1.JPG", "保留")],
            "extract_videos": True,
            "fallback_by_time": True,
            "executed": False,
            "cancel_after": None,
        },
        {
            "id": "issues_priority_order",
            "files": ["待分类/A2.JPG", "保留/A2.JPG", "待分类/CLIP.MP4"],
            "candidates": [
                ("A2", [("待分类/A2.JPG", epoch_local, 0.0, DEFAULT_SIZE)]),
                ("CLIP", [("待分类/CLIP.MP4", epoch_local, 0.0, DEFAULT_SIZE)]),
            ],
            "placed": [("A2", [("保留/A2.JPG", epoch_local, 0.0, DEFAULT_SIZE)])],
            "rows": [make_row(2, "A2.JPG", "保留"), make_row(3, "CLIP.MP4", "精修")],
            "extract_videos": True,
            "fallback_by_time": True,
            "executed": False,
            "cancel_after": None,
        },
    ]

    cases: list[dict] = []
    for spec in specs:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for rel_path in spec["files"]:
                target = root / rel_path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(b"")
            scan_result, parsed = _build_scan(root, spec)
            plan = build_plan(
                scan_result,
                parsed,
                extract_videos=spec["extract_videos"],
                fallback_by_time=spec["fallback_by_time"],
            )

            result = None
            if spec["executed"]:
                cancel_event = threading.Event()
                result = execute(plan, cancel_event=cancel_event)

            rows = [[norm(cell, root) for cell in row] for row in build_rows(plan, result)]
            summary = [norm(line, root) for line in summary_lines(plan, result)]
            issues = [norm(line, root) for line in issues_detail_lines(plan)]

            report_path = root / "golden_report.csv"
            write_report(plan, result, report_path)
            report_csv = norm(report_path.read_bytes().decode("utf-8"), root)

            cases.append(
                {
                    "id": spec["id"],
                    "layout": {"root_name": "某次拍摄", "output_names": None},
                    "files": spec["files"],
                    "candidates": [
                        group_dict(root, group) for group in scan_result.candidates.values()
                    ],
                    "placed": [
                        group_dict(root, group) for group in scan_result.placed.values()
                    ],
                    "csv_candidates": ["选片清单.csv"],
                    "parsed": {
                        "path": "选片清单.csv",
                        "encoding": "utf-8",
                        "delimiter": ",",
                        "column_map": {},
                        "rows": [row_dict(row) for row in parsed.rows],
                    },
                    "extract_videos": spec["extract_videos"],
                    "fallback_by_time": spec["fallback_by_time"],
                    "executed": spec["executed"],
                    "cancel_after": spec["cancel_after"],
                    "expected": {
                        "rows": rows,
                        "summary_lines": summary,
                        "issues_detail_lines": issues,
                        "report_csv": report_csv,
                    },
                }
            )

    return {
        "report_header": REPORT_HEADER,
        "is_report_file": is_report_cases,
        "cases": cases,
    }


# ---------------------------------------------------------------- 7. config.json

BOOL_SWITCHES = ("extract_videos", "fallback_by_time", "write_report")


def _effective_config(config: AppConfig) -> dict:
    """`AppConfig.load` 之后的「生效取值」：`to_json()` 基础上把三个布尔开关按 Python 真值归一成 bool。

    Python `load` 用 `cls(**data)` 把手改 JSON 里的值原样存进 dataclass（`"write_report": "no"`
    会原样保留、`to_json()` 也原样回写），读取处一律按真值判断（`if not extract_videos:`、
    `if self.settings.write_report:`）。Rust `AppConfig` 的字段是 `bool`，按同一 `bool(value)`
    真值语义在 load 时归一，所以夹具的 `expected` 记归一后的生效值。
    """
    data = config.to_json()
    for key in BOOL_SWITCHES:
        data[key] = bool(data[key])
    return data


def build_config() -> dict:
    defaults = AppConfig().to_json()

    load_specs: list[dict] = [
        {
            "id": "missing_file",
            "raw": None,
        },
        {
            "id": "roundtrip",
            "raw": json.dumps(
                {
                    "last_work_dir": "W:/某次拍摄",
                    "appearance": "dark",
                    "write_report": True,
                    "window_geometry": "1040x780+10+10",
                },
                ensure_ascii=False,
            ),
        },
        {"id": "broken_json", "raw": "{这不是 JSON"},
        {"id": "non_object_json", "raw": json.dumps(["不该是这样"], ensure_ascii=False)},
        {
            "id": "unknown_keys_ignored",
            "raw": json.dumps(
                {"appearance": "dark", "上个版本留下的键": 1}, ensure_ascii=False
            ),
        },
        {
            "id": "output_dir_names_merge",
            "raw": json.dumps(
                {"output_dir_names": {"精修": "01_精修", "保留": ""}},
                ensure_ascii=False,
            ),
        },
        {
            "id": "unknown_category_ignored",
            "raw": json.dumps(
                {"output_dir_names": {"上个版本的分类": "X", "精修": "01_精修"}},
                ensure_ascii=False,
            ),
        },
        {
            "id": "broken_output_dir_names",
            "raw": json.dumps({"output_dir_names": "坏了"}, ensure_ascii=False),
        },
        {"id": "empty_object", "raw": "{}"},
        {
            "id": "non_string_name_ignored",
            "raw": json.dumps(
                {"output_dir_names": {"精修": 5, "保留": "Keep"}},
                ensure_ascii=False,
            ),
        },
        # 布尔开关的手改非布尔值：Python 原样保留、读取处按真值判断（见 _effective_config）。
        # 非空字符串 "no" / "false" / "0" 与非空对象都是真值；"" / 0 / 0.0 / -0.0 / [] / null 是假值。
        {
            "id": "truthy_non_bool_switches",
            "raw": json.dumps(
                {
                    "write_report": "no",
                    "extract_videos": "false",
                    "fallback_by_time": {"a": 1},
                },
                ensure_ascii=False,
            ),
        },
        {
            "id": "falsy_non_bool_switches",
            "raw": json.dumps(
                {"write_report": "", "extract_videos": 0, "fallback_by_time": []},
                ensure_ascii=False,
            ),
        },
        {
            "id": "falsy_null_and_float_switches",
            "raw": json.dumps(
                {"write_report": -0.0, "extract_videos": None, "fallback_by_time": 0.0},
            ),
        },
        {
            "id": "truthy_string_number_switches",
            "raw": json.dumps({"extract_videos": "0", "write_report": "false"}),
        },
    ]

    load_cases: list[dict] = []
    with tempfile.TemporaryDirectory() as tmp:
        for spec in load_specs:
            path = Path(tmp) / "config.json"
            if spec["raw"] is None:
                if path.exists():
                    path.unlink()
            else:
                path.write_text(spec["raw"], encoding="utf-8")
            config = AppConfig.load(path)
            load_cases.append(
                {
                    "id": spec["id"],
                    "raw": spec["raw"],
                    "expected": _effective_config(config),
                }
            )

    default_config = AppConfig()
    custom_config = AppConfig()
    custom_config.last_work_dir = "W:/某次拍摄"
    custom_config.output_dir_names[Category.RETOUCH] = "01_精修"
    custom_config.output_dir_names[Category.KEEP] = "Keep"

    save_cases = [
        {
            "id": "default_save",
            "config": default_config.to_json(),
            "expected_text": json.dumps(
                default_config.to_json(), ensure_ascii=False, indent=2
            ),
        },
        {
            "id": "custom_save",
            "config": custom_config.to_json(),
            "expected_text": json.dumps(
                custom_config.to_json(), ensure_ascii=False, indent=2
            ),
        },
    ]

    return {"defaults": defaults, "load_cases": load_cases, "save_cases": save_cases}


# ---------------------------------------------------------------- 主入口


def main() -> None:
    CSV_DIR.mkdir(parents=True, exist_ok=True)

    write_json(FIXTURES_DIR / "domain.json", build_domain())
    write_json(FIXTURES_DIR / "csv_reader.json", build_csv_reader())
    write_json(FIXTURES_DIR / "matcher.json", build_matcher())
    write_json(FIXTURES_DIR / "planner.json", build_planner())
    write_json(FIXTURES_DIR / "executor.json", build_executor())
    write_json(FIXTURES_DIR / "reporter.json", build_reporter())
    write_json(FIXTURES_DIR / "config.json", build_config())


if __name__ == "__main__":
    main()
