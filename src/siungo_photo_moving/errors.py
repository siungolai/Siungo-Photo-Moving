"""异常类型：凡是能被人看懂并需要人处理的失败。"""

from __future__ import annotations


class SiungoError(Exception):
    """本程序所有可预期错误的基类，界面直接把消息显示给人看。"""


class CsvParseError(SiungoError):
    """选片清单无法解析。"""


class StatusMappingRequired(SiungoError):
    """选片清单里出现了未识别的状态取值，必须先由人指定归属。

    ``unknown`` 按出现顺序给出；默认归属由 ``csv_reader.DEFAULT_UNKNOWN_CATEGORY`` 说了算。
    """

    def __init__(self, unknown: list[str]) -> None:
        self.unknown = unknown
        super().__init__("选片清单中存在未识别的状态取值：" + "、".join(unknown))


class WorkRootError(SiungoError):
    """工作目录不合法。"""


class ListNotFoundError(SiungoError):
    """没找到可用的选片清单。"""

    def __init__(self, searched: list[str], found: list[str] | None = None) -> None:
        self.searched = searched
        self.found = found or []
        if self.found:
            message = "工作目录下找到多份选片清单，请手动指定一份：\n" + "\n".join(self.found)
        else:
            message = "在以下位置没有找到选片清单（.csv）：\n" + "\n".join(self.searched)
        super().__init__(message)
