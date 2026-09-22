"""匹配：文件主干优先，拍摄时间兜底，歧义绝不猜（ADR-0001）。"""

from __future__ import annotations

import logging
from dataclasses import dataclass, field
from datetime import datetime

from .domain import ListRow, ParsedList, StemGroup

log = logging.getLogger(__name__)

#: 清单里拍摄时间的可能写法。
TIME_FORMATS = (
    "%Y-%m-%d %H:%M:%S",
    "%Y/%m/%d %H:%M:%S",
    "%Y.%m.%d %H:%M:%S",
    "%Y-%m-%dT%H:%M:%S",
    "%Y-%m-%d %H:%M",
    "%Y/%m/%d %H:%M",
    "%Y%m%d_%H%M%S",
    "%Y%m%d%H%M%S",
)


def parse_shot_time(text: str) -> int | None:
    """把清单里的拍摄时间转成「截断到秒的 Unix 时间戳」，与磁盘 mtime 同口径。"""
    value = (text or "").strip()
    if not value:
        return None
    for fmt in TIME_FORMATS:
        try:
            return int(datetime.strptime(value, fmt).timestamp())
        except ValueError:
            continue
    return None


@dataclass
class MatchOutcome:
    """匹配结果。``by_stem`` 与 ``by_time`` 的键都是文件主干。"""

    by_stem: dict[str, ListRow] = field(default_factory=dict)
    by_time: dict[str, ListRow] = field(default_factory=dict)
    unmatched: list[ListRow] = field(default_factory=list)
    ambiguous: list[tuple[ListRow, list[str]]] = field(default_factory=list)
    #: 「拍摄时间」写法认不出来的行（按文件主干）。时间兜底对它们不可用，
    #: 界面要据此说清原因，别让用户以为素材丢了。
    unreadable_time_stems: set[str] = field(default_factory=set)

    @property
    def matched(self) -> dict[str, ListRow]:
        return {**self.by_stem, **self.by_time}

    @property
    def ambiguous_rows(self) -> list[ListRow]:
        return [row for row, _ in self.ambiguous]


def match_rows(
    parsed: ParsedList,
    candidates: dict[str, StemGroup],
    *,
    fallback_by_time: bool = True,
) -> MatchOutcome:
    """把清单的每一行对到磁盘上的同主群。"""
    outcome = MatchOutcome()
    pending: list[ListRow] = []

    for row in parsed.rows:
        if row.stem in candidates:
            if row.stem in outcome.by_stem:
                log.warning("清单里文件主干 %s 出现多次，只采用第一行", row.stem)
                continue
            outcome.by_stem[row.stem] = row
        else:
            pending.append(row)

    if not pending:
        return outcome

    if not fallback_by_time:
        outcome.unmatched.extend(pending)
        return outcome

    # 时间兜底只在「按主干没匹配上」的素材里找，且排除视频。
    available = {
        stem: group
        for stem, group in candidates.items()
        if stem not in outcome.by_stem and not group.is_video
    }
    time_index: dict[int, list[str]] = {}
    for stem, group in available.items():
        time_index.setdefault(int(group.mtime), []).append(stem)
    for stems in time_index.values():
        stems.sort()

    rows_by_time: dict[int, list[ListRow]] = {}
    without_time: list[ListRow] = []
    for row in pending:
        key = parse_shot_time(row.shot_time)
        if key is None:
            without_time.append(row)
            # 列是空的 = 清单没填时间；填了但认不出来 = 要单独报出来。
            if (row.shot_time or "").strip():
                outcome.unreadable_time_stems.add(row.stem)
        else:
            rows_by_time.setdefault(key, []).append(row)

    for key in sorted(rows_by_time):
        rows = rows_by_time[key]
        stems = time_index.get(key, [])
        if not stems:
            outcome.unmatched.extend(rows)
        elif len(stems) == 1 and len(rows) == 1:
            outcome.by_time[stems[0]] = rows[0]
        else:
            # 一个时间对应多个素材，或一行时间对应多行清单：两种都不猜。
            for row in rows:
                outcome.ambiguous.append((row, list(stems)))

    outcome.unmatched.extend(without_time)

    if outcome.by_time:
        log.info("时间兜底命中 %d 行", len(outcome.by_time))
    if outcome.ambiguous:
        log.warning("时间兜底出现 %d 行歧义", len(outcome.ambiguous))

    return outcome
