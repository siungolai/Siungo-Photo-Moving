# 黄金夹具（crates/core/fixtures）

这些 JSON / CSV 文件历史上由 Python 参考实现（`src/siungo_photo_moving/`，已于 #22 移除，
历史见 git）生成，曾作为 Rust `siungo_core` 与 Python 参考实现等价的判据（见 issue #20）。

- 生成脚本：`crates/core/fixtures/gen_fixtures.py`（已于 #22 移除，历史见 git）
- 重新生成：Python 参考实现已随 #22 移除，仓库内不再提供可重跑的生成入口；需要对照时见 git
  历史中的 `gen_fixtures.py` 与 `src/siungo_photo_moving/`。
- 运行期 Rust 测试只读本目录，不依赖 Python。
- 夹具内容是确定性的：连续运行两次输出逐字节一致（无时间戳、无临时绝对路径、无哈希顺序）。

> 下文出现的 `tests/test_*.py`、`config.py`、`theme.py`、`app.py` 等路径均指向已随 #22
> 移除的历史 Python 参考实现，仅作为夹具语义的来源记录；当前对照基准是 `crates/core/src/`
> 下的 Rust 单测。

## 约定

- **路径归一**：夹具里出现的路径一律相对工作根目录、用 `/` 分隔；工作根目录自身写作 `<ROOT>`。
  生成时用 `norm(text)`：`text.replace(str(root), "<ROOT>").replace("\\", "/")`。
  错误信息里的【文件名】只写 `path.name`（与 Python 报错原文一致），不写临时目录。
- **时间**：夹具不编码“生成机器的本地时区”，只记本地墙钟字符串。
  - `mtime_local` = `datetime.fromtimestamp(epoch).strftime("%Y-%m-%d %H:%M:%S")`，`mtime_frac` ∈ [0, 1)。
    Rust 侧换算：`local_to_epoch(mtime_local) + mtime_frac`（按测试机本地时区）。
  - 清单里的 `shot_time` 文本一律写同一墙钟字符串（如 `local_of(EPOCH)`），
    这样任何时区下“清单时间解析结果 == int(mtime)”都成立。
- **JSON 写法**：`json.dumps(obj, ensure_ascii=False, indent=2)`，文件末尾补一个 `\n`，
  写文件用 `newline="\n"`、`encoding="utf-8"`（Windows 上也不产生 CRLF）。
- **CSV 输入**：放 `fixtures/csv/`，保持原始字节（含 GB18030 编码、有无 BOM），由 JSON 用例按相对路径引用。

下文 `EPOCH = 1_700_000_000`；`local_of(epoch)` 同上。

---

## 1. `domain.json`

```jsonc
{
  "category_order": ["精修", "保留", "不保留", "视频"],          // CATEGORY_ORDER 的 .value
  "category_is_classification": [{"category": "精修", "expected": true}, ...4 项], // Category.is_classification
  "outcome_order": ["目标同名，跳过", ...],                      // OUTCOME_ORDER 的 .value（8 项）
  "outcome_values": [{"value": "已移动", "order": 9}, ...],      // Outcome 声明顺序 9 项 + .order
  "video_extensions": [排序后的".mp4", ...],                     // frozenset sorted()
  "image_extensions": [...],
  "raw_extensions": [...],
  "media_extensions": [...],
  "sidecar_extensions": [...],
  "csv_extension": ".csv",
  "normalise_stem": [{"raw": "IMG_0001.JPG", "expected": "IMG_0001"}, ...],
  "is_video_name": [{"raw": "a.mov", "expected": true}, ...]
}
```

`normalise_stem` 至少覆盖 `tests/test_domain.py` 的 7 组参数，另加：`"a.tar.gz"`、`"file"`、
`"  文件名.JPG  "`、`"ＡＢＣ.JPG"`（全角，Python `Path().stem.upper()` 不转半角，期望以 Python 输出为准）。
`is_video_name` 覆盖测试的 5 组参数，另加 `".mp4"`（Python `Path(".mp4").suffix == ""` → false）、
`"a.b.MP4"`（true）、`"A.MTS"`（true）。

## 2. `csv_reader.json` + `csv/*.csv`

```jsonc
{
  "encoding_candidates": ["utf-8-sig", "utf-8", "gb18030", "cp936", "big5"],
  "delimiter_candidates": [",", "\t", ";", "|"],
  "default_unknown_category": "保留",
  "status_lookup": [{"input": " KEEP ", "expected": "保留"}, ...],   // resolve_status(input) 的 .value 或 null
  "column_cases": [
    {
      "id": "std",
      "file": "csv/std.csv",
      "overrides": null,                     // dict[str,str] 或 null
      "error": null,                         // 成功为 null；失败为 str(exc)（CsvParseError 的原文）
      "expected": {                          // error 非 null 时为 null
        "encoding": "utf-8-sig",
        "delimiter": ",",
        "column_map": {"name": "文件名", "status": "状态", "time": "拍摄时间", "remark": "留言"},
        "rows": [{"line_no": 2, "raw_name": "A1.JPG", "stem": "A1", "status_raw": "保留",
                  "category": "保留", "shot_time": "", "remark": ""}],
        "unknown_statuses": [],
        "unique_stems": 1
      }
    }
  ],
  "mapping_cases": [
    {"id": "m1", "file": "csv/unknown_status.csv", "mapping": {"待定": "精修"},
     "expected_categories": ["精修", "保留", null, "精修"], "unknown_statuses_after": ["再看看"]}, ...
  ],
  "probable_cases": [{"id": "good", "file": "csv/std.csv", "expected": true}, ...]
}
```

- `status_lookup` 输入 = `STATUS_SYNONYMS` 的全部词 + 变体：`" KEEP "`、`"Keep"`、`"NO"`、`"×"`、`"否"`、`"删除"`、`"-"`、
  `"　精修　"`（全角空格）、`"ＫＥＥＰ"`（全角）、`"待定"`、`""`、`"／"`。期望值取 Python `resolve_status`。
- `column_cases` 至少覆盖：
  1. `csv/std.csv`：utf-8-sig，`文件名,状态,留言,拍摄时间`，三行 保留/精修/不保留（`SIU0001.JPG` 等）。
  2. `csv/gb18030.csv`：GB18030 编码，`文件名,状态`，一行 `A1.JPG,保留`。
  3. `csv/tab.csv`：制表符分隔。
  4. `csv/semicolon.csv`：`;` 分隔。
  5. `csv/pipe.csv`：`|` 分隔。
  6. `csv/header_synonyms.csv`：`文件名称,标记`。
  7. `csv/custom_columns.csv`：`照片编号,结论` → 无 overrides 报错；再加一条同文件带
     `overrides={"name":"照片编号","status":"结论"}` 的成功用例。
  8. `csv/missing_status.csv`：`文件名,形容` → 报错。
  9. `csv/missing_name.csv`：`状态,留言` → 报错。
  10. `csv/unknown_status.csv`：行 `待定`、`保留`、`再看看`、`待定`。
  11. `csv/empty.csv`：0 字节 → 报错。
  12. `csv/blank_rows.csv`：有效行之间夹空行。
  13. `csv/header_only.csv`：只有表头 → 报错。
  14. `csv/not_a_list.csv`：`a,b,c` / `1,2,3` → 作为 column_case 报错，同时 probable=false。
  15. `csv/no_bom_utf8.csv`：无 BOM 的 UTF-8（期望 encoding `"utf-8-sig"`：编码候选按序探测，`utf-8-sig` 先试且能解无 BOM 的 UTF-8，故命中它而不是 `"utf-8"`）。
  16. `csv/row_too_short.csv`：短行（后面列缺失给空串）+ 空名行（`,保留`、` ,保留`）被跳过。
  17. `csv/substring_header.csv`：`文件名称(必填),选片状态(必填),拍摄日期(可选)`（子串包含匹配）。
  18. `csv/mapping_unknown.csv`：`待定`、` 待定 `、`保留`，供 `mapping_cases` 用。
  19. `csv/extra_columns.csv`：`文件名,状态,乱七八糟`。
  20. `csv/status_variants.csv`：状态列依次 ` KEEP `、`Keep`、`NO`、`×`、`否`、`删除`、`-`、`精修`。
- `probable_cases` 覆盖（期望取 Python `is_probable_list` 实际输出）：`csv/std.csv` true（标准清单）；
  `csv/not_a_list.csv` false；**`csv/header_only.csv` true**（只有表头、无有效数据行：`is_probable_list`
  只看表头列能否认出 name/status，不查数据行，所以与 `column_cases` 里该文件的报错并存）；
  `csv/empty.csv` false；`csv/custom_columns.csv` false（表头认不出 name/status）。
- 生成脚本直接调用 `parse_list(path, overrides)`、`unknown_statuses`、`apply_status_mapping`、
  `is_probable_list`、`resolve_status`。

## 3. `matcher.json`

```jsonc
{
  "shot_time_cases": [{"input": "2026-09-21 15:54:00", "local": "2026-09-21 15:54:00"}, {"input": "", "local": null}, ...],
  "cases": [
    {
      "id": "stem_priority",
      "candidates": [
        {"stem": "SIU0001", "files": [
          {"name": "SIU0001.JPG", "path": "待分类/SIU0001.JPG", "ext": ".jpg", "is_video": false,
           "mtime_local": "2023-11-15 06:13:20", "mtime_frac": 0.4, "size": 4}
        ]}
      ],
      "placed": [],
      "rows": [{"line_no": 2, "raw_name": "siu0001.jpg", "stem": "SIU0001", "status_raw": "保留",
                "category": "保留", "shot_time": "", "remark": ""}],
      "fallback_by_time": true,
      "expected": {
        "by_stem": {"SIU0001": 2},          // stem -> ListRow.line_no
        "by_stem_suffix": {},
        "by_time": {},
        "matched": {"SIU0001": 2},          // MatchOutcome.matched：{**by_stem, **by_stem_suffix, **by_time}
        "unmatched": [3],                   // ListRow.line_no 列表，顺序同 Python
        "ambiguous": [{"line_no": 2, "stems": ["A1", "A2"]}],
        "unreadable_time_stems": []
      }
    }
  ]
}
```

- `shot_time_cases`：8 种格式各一条（`"%Y-%m-%d %H:%M:%S"`、`"%Y/%m/%d %H:%M:%S"`、`"%Y.%m.%d %H:%M:%S"`、
  `"%Y-%m-%dT%H:%M:%S"`、`"%Y-%m-%d %H:%M"`、`"%Y/%m/%d %H:%M"`、`"%Y%m%d_%H%M%S"`、`"%Y%m%d%H%M%S"`），
  加：带首尾空格的合法值、`"2026-9-1 5:4:3"`（不补零）、`""`、`"不是时间"`、`"21/09/2026 15:54"`、
  `"2026-02-30 10:00:00"`、`"2026-13-01 10:00:00"`、`"2026-09-21 24:00:00"`、`"2026-09-21 15:54:60"`、
  `"2026-09-21 15:54:00 extra"`、`"2026-09-21"`、`"0000-01-01 00:00:00"`。
  `local` 取 `datetime.strptime(input.strip(), fmt).strftime("%Y-%m-%d %H:%M:%S")`，解析失败为 null。
- `cases` 的 `rows` / `candidates` 是输入（生成时直接用这些字段构造 `ListRow` / `StemGroup` / `AssetFile`，
  mtime = `datetime.strptime(mtime_local, fmt).timestamp() + mtime_frac`），`expected` 取自 Python `match_rows`。
- 用例至少覆盖（对应 `tests/test_matcher.py`）：
  `stem_priority`（大小写/扩展名无关，双文件同主群）、`time_fallback_single`（EPOCH+0.4 vs local_of(EPOCH)）、
  `time_fallback_ambiguity`（EPOCH+0.4 / EPOCH+0.8 两个素材）、`two_rows_same_time`（单素材两行同时间）、
  `fallback_off`（同 single 但 fallback_by_time=false → unmatched）、`video_excluded`（CLIP.MP4，时间兜底排除视频）、
  `unreadable_time_flagged`（`"21/09/2026 15:54"`）、`parsed_time_not_flagged`、`empty_time_not_flagged`（空时间只进 unmatched）、
  `duplicate_stem_keeps_first`、`suffix_stem_match`（`siu0001_烧鹅濑酱.jpg`）、`suffix_without_fallback`、
  `suffix_yields_to_exact`、`suffix_requires_unique_prefix`（候选 `A`、`A_B`，行 `A_B_C`）、
  `suffix_two_rows_one_base`（`A_甲`、`A_乙`，候选 `A`，EPOCH）、`suffix_two_rows_fallback_off`（同上但 false → unmatched 两行）、
  `suffix_multi_underscore`（候选 `A_B`，行 `A_B_C_D`）。

## 4. `planner.json`

- 该块是 `planner.json` 第 1 个用例 `three_categories_split` 的准确摘录（其余用例以夹具为准）：

```jsonc
{
  "cases": [
    {
      "id": "three_categories_split",
      "layout": {"root_name": "某次拍摄", "output_names": null},   // output_names 为 {分类值: 名字} 或 null=默认
      "files": ["待分类/A1.JPG", "待分类/A1.ARW", "待分类/A2.JPG", "待分类/A3.JPG", "待分类/A4.JPG"],
      "candidates": [ {stem, files:[{name,path,ext,is_video,mtime_local,mtime_frac,size}]} ],
      "placed": [],
      "csv_candidates": ["选片清单.csv"],
      "parsed": {"path": "选片清单.csv", "encoding": "utf-8", "delimiter": ",",
                 "column_map": {},
                 "rows": [{"line_no": 2, "raw_name": "A1.JPG", "stem": "A1", "status_raw": "精修",
                           "category": "精修", "shot_time": "", "remark": ""},
                          {"line_no": 3, "raw_name": "A2.JPG", "stem": "A2", "status_raw": "保留",
                           "category": "保留", "shot_time": "", "remark": ""}]},
      "extract_videos": true,
      "fallback_by_time": true,
      "expected_error": null,
      "expected": {
        "work_root": "<ROOT>",
        "list_path": "<ROOT>/选片清单.csv",
        "actions": [{"stem": "A1", "category": "精修", "source": "待分类/A1.ARW",
                     "target": "精修/A1.ARW", "size": 4},
                    {"stem": "A1", "category": "精修", "source": "待分类/A1.JPG",
                     "target": "精修/A1.JPG", "size": 4}, ...],
        "issues": [],
        "total_files": 5,
        "total_bytes": 20,
        "counts_by_category": [{"category": "精修", "stems": 1, "files": 2},
                               {"category": "保留", "stems": 1, "files": 1},
                               {"category": "不保留", "stems": 2, "files": 2}],
        "covered_stems": ["A1", "A2", "A3", "A4"]
      }
    }
  ]
}
```

- `issues` 里失败/提示项的形状（如 `target_conflict_skipped`）：
  `{"stem": "A1", "outcome": "目标同名，跳过", "path": "待分类/A1.JPG", "detail": "目标已有同名文件，跳过：<ROOT>/保留/A1.JPG", "line_no": null}`
  （`video_row_not_classified` 等提示项的 `path` 是目录相对路径 `"待分类"`；无路径时写 `null`）。
  `target_conflict_skipped` 还含第二条 `{"stem": "A1", "outcome": "已在目标位置", "path": "保留/A1.JPG", "detail": "已在 保留/，跳过", "line_no": null}`。
- 生成方式：建临时根 `tempfile.TemporaryDirectory()/layout.root_name`，按 `files` 建空文件；
  用 `layout`、`candidates`、`placed`、`csv_candidates` 手工构造 `ScanResult`（不调 `scan`，mtime 用夹具值），
  由 `parsed` 构造 `ParsedList`（直接取夹具字段，不再重新解析），调 `build_plan(scan_result, parsed, extract_videos=..., fallback_by_time=...)`。
  抛异常时 `expected_error = str(exc)`、`expected = null`。
- 归一：`expected.actions[].source/target`、`expected.issues[].path` 用相对路径；
  `expected.issues[].detail`、`expected.list_path`、`expected.work_root` 用 `norm()`（写成 `<ROOT>/…` / `"<ROOT>"`）；
  `path` 为 None 写 `null`。
- `parsed.path` 与 `csv_candidates[]` 写**裸相对文件名**（`"选片清单.csv"`，不套 `<ROOT>`；与 `expected.list_path`
  的 `<ROOT>/选片清单.csv` 不同）；`parsed.encoding` 为生成时给 `ParsedList` 的字段（如 `"utf-8"`），
  `parsed.column_map` 在夹具里写 `{}`（构造 `ParsedList` 时不放列映射），`rows` 按夹具原样传入。
  `size` 为 AssetFile.size；`line_no` 为 `int | null`。
- `rows` 的 `category` 写 Python `resolve_status(status_raw)` 的 `.value`（认不出写 null，用于「未识别状态被拒绝」用例）。

用例至少覆盖（对应 `tests/test_planner.py`）：
`three_categories_split`、`targets_flat_under_root`、`unlisted_media_reject`、`non_media_untouched`（root 下额外放 `README.md`/`使用说明.txt`/`config.json` + `待分类/A1.JPG`；**没有** `SiungoPhotoMoving.exe` 诱饵——资产门禁止仓库内出现该扩展名内容）、
`sidecar_follows_group`（`待分类/A1.JPG` + 根下 `A1.xmp` 同属 candidates 的 A1）、`video_extraction_on`、`video_extraction_off`、
`video_row_not_classified`（清单里写视频「精修」→ 只进视频 + NOTED 提示）、`target_conflict_skipped`（候选与 `保留/` 各一份）、
`rerun_idempotent`（`精修/` 下已有 A1.JPG + A1.ARW）、`file_in_wrong_folder_corrected`（`保留/A1.JPG` → 精修）、
`ambiguous_stay_put`（A1.JPG EPOCH+0.4、A2.JPG EPOCH+0.8，行 X.JPG local_of(EPOCH) → 3 条 AMBIGUOUS）、
`unmatched_row_reported`、`plan_bytes_and_counts`（size 10 字节）、`unreadable_shot_time_hint`、
`placed_row_unreadable_time`（`保留/A1.JPG` 已就位 + 清单时间认不出 → 仍 ALREADY_PLACED）、
`split_group_reunited`（候选 `待分类/A1.ARW` + `精修/A1.JPG`，清单 A1 保留）、
`stray_half_corrected`（候选 `待分类/A1.JPG` + `不保留/A1.ARW`，清单 A1 精修）、
`group_whole_in_right_folder`、`second_run_video_not_dragged`（`视频/CLIP.MP4` + 清单 CLIP 精修）、
`video_off_split_video_alone`（候选 CLIP.MP4 + 清单 精修 + extract_videos=false）、
`every_candidate_covered`（A1.JPG、A2.JPG、A3.DNG、CLIP.MP4、MIX.MOV、MIX.JPG；placed A2 保留/A2.JPG；行 A1 精修、A2 保留、CLIP.MP4 保留）、
`unresolved_status_refused`（A3.DNG 行状态「待定」→ expected_error）、`renamed_output_folder`（output_names `{"精修":"Retouch"}` → target Retouch/A1.JPG）。

## 5. `executor.json`

```jsonc
{
  "human_size": [{"bytes": 512, "expected": "512 B"}, {"bytes": 2048, "expected": "2.0 KB"}, ...],
  "cases": [
    {"id": "moves_files",
     "files": {"待分类/A1.JPG": 4, "待分类/A1.ARW": 4},        // 相对路径 -> 字节数（内容用 b"x"*n）
     "actions": [{"stem": "A1", "category": "保留", "source": "待分类/A1.JPG", "target": "保留/A1.JPG"}],
     "cancel_after": null,                                     // int：on_progress 第 N 次后置位 cancel；null=不取消
     "expected": {"cancelled": false, "moved": [MoveRecord...], "skipped": [], "failed": [],
                  "remaining_files": ["保留/A1.JPG", "保留/A1.ARW"], "progress": [[1, 2], [2, 2]]}}
  ]
}
```

- `MoveRecord` 归一为 `{"stem", "category": value, "source": rel, "target": rel, "outcome": value, "detail"}`。
- 生成方式：临时目录建 `files`，构造 `MovePlan`，`cancel_event` 为 `threading.Event()`（on_progress 到 `cancel_after` 时 set），
  调 `execute(plan, cancel_event=..., on_progress=...)`，记录 `started_at/finished_at` 非空即可（不入夹具）。
  `remaining_files` = 执行后临时目录下实际存在的全部文件（排序、相对路径）。
- 用例：`moves_files`、`target_folder_created`、`existing_target_skipped`（`保留/A1.JPG` 预置，期望 skipped 1 条 CONFLICT、moved 0、两个文件都在）、
  `cancel_after_first`（3 个文件，cancel_after=1）、`empty_plan`。
- 失败用例（`failed`）不进夹具：Python 的 detail 含 Python 异常类名，由 Rust 单测覆盖。

## 6. `reporter.json`

```jsonc
{
  "report_header": ["序号", "文件主干", "分类", "原文件名", "原路径", "目标路径", "结果", "说明"],
  "is_report_file": [{"name": "整理报告_20260922_120000.csv", "expected": true}, ...],
  "cases": [
    {"id": "plan_without_result",
     "layout": ..., "files": [...], "candidates": [...], "placed": [...], "csv_candidates": [...], "parsed": {...},
     "extract_videos": true, "fallback_by_time": true,
     "executed": false, "cancel_after": null,
     "expected": {
       "rows": [["1", "A1", "精修", "A1.JPG", "<ROOT>/待分类/A1.JPG", "<ROOT>/精修/A1.JPG", "未执行", ""], ...],
       "summary_lines": ["选片清单：选片清单.csv", "工作目录：<ROOT>", ...],
       "issues_detail_lines": ["清单有行、未见素材｜ZZ｜清单里有这一行，但扫描范围内没有对应素材", ...],
       "report_csv": "\ufeff序号,文件主干,...,\r\n1,A1,...,\r\n"
     }}
  ]
}
```

- 生成方式：按 `planner.json` 同样的方法在临时根构造 `plan`；若 `executed=true` 则调 `execute(plan, cancel_event...)`（`cancel_after` 语义同 executor）。
  `rows = build_rows(plan, result)`、`summary_lines(plan, result)`、`issues_detail_lines(plan)` 全部逐字符串做 `norm()`；
  `write_report(plan, result, root/"golden_report.csv")` 后读回字节、`decode("utf-8")`（保留 `\ufeff`）、再做 `norm()` → `report_csv`。
- `is_report_file` 覆盖：`整理报告_20260922_120000.csv` true、`整理报告_20260922_120000_2.csv` true、`整理报告_20260922_120000.CSV` true、
  `选片清单.csv` false、`整理报告_20260922_120000.txt` false、`我的整理报告_20260922_120000.csv` false。
- 用例：`plan_without_result`（清单 A1 精修 + ZZ 保留，磁盘只有 A1 → 未执行 + 未匹配）、
  `plan_after_execution`（A1 精修，执行后 → 已移动）、`empty_plan_summary`（已就位 → 没有需要搬运的文件）、
  `issues_priority_order`（`待分类/A2.JPG` + `保留/A2.JPG` + `CLIP.MP4`，清单 A2 保留、CLIP 精修 → summary_lines 里「目标同名，跳过」在「提示」前）。

## 7. `config.json`

```jsonc
{
  "defaults": {"last_work_dir": "", "extract_videos": true, "fallback_by_time": true, "write_report": false,
               "appearance": "light", "output_dir_names": {"精修": "精修", "保留": "保留", "不保留": "不保留", "视频": "视频"},
               "window_geometry": ""},
  "load_cases": [{"id": "missing_file", "raw": null, "expected": {...}}, ...],
  "save_cases": [{"id": "default_save", "config": {...}, "expected_text": "..."}, ...]
}
```

- `load_cases` 的 `raw`：写文件前的完整文本（null=文件不存在），以 utf-8 写入临时文件后调 `AppConfig.load(path)`，
  `expected` 是 **load 后的生效取值** `_effective_config(config)`：在 `config.to_json()` 基础上把三个布尔开关
  （`extract_videos` / `fallback_by_time` / `write_report`）按 Python `bool()` 真值归一成 `bool` 其余字段与
  `to_json()` 相同。原因：Python `load` 是 `cls(**data)`，手改 JSON 里的非布尔值原样保留（`"write_report": "no"`），
  读取处一律按真值判断；Rust `AppConfig` 字段是 `bool`，按同一真值语义在 load 时归一，所以夹具记归一后的值。
- 覆盖（`load_cases` 共 14 条）：`missing_file`、`roundtrip`（last_work_dir `W:/某次拍摄`、appearance dark、write_report true、window_geometry `1040x780+10+10`）、
  `broken_json`（`{这不是 JSON`）、`non_object_json`（`["不该是这样"]`）、`unknown_keys_ignored`（`{"appearance": "dark", "上个版本留下的键": 1}`）、
  `output_dir_names_merge`（`{"output_dir_names": {"精修": "01_精修", "保留": ""}}`）、
  `unknown_category_ignored`（`{"output_dir_names": {"上个版本的分类": "X", "精修": "01_精修"}}`）、
  `broken_output_dir_names`（`{"output_dir_names": "坏了"}`）、`empty_object`（`{}`）、
  `non_string_name_ignored`（`{"output_dir_names": {"精修": 5, "保留": "Keep"}}`），
  以及布尔开关非布尔值的 4 条（期望为真值归一后的 `expected`）：
  `truthy_non_bool_switches`（`{"write_report": "no", "extract_videos": "false", "fallback_by_time": {"a": 1}}` → 三开关全 true：
  非空字符串 `"no"` / `"false"` 与非空对象都是真值）、
  `falsy_non_bool_switches`（`{"write_report": "", "extract_videos": 0, "fallback_by_time": []}` → 全 false）、
  `falsy_null_and_float_switches`（`{"write_report": -0.0, "extract_videos": null, "fallback_by_time": 0.0}` → 全 false）、
  `truthy_string_number_switches`（`{"extract_videos": "0", "write_report": "false"}` → 全 true）。
- **不入夹具的已登记边界（issue #24）**：见下文「已接受的等价例外（#24）」小节；这些边界不放进夹具作为“Python 期望”，
  由 `crates/core/src/config.rs` 的 Rust 单测覆盖。
- `save_cases`：`config` 是 `to_json()` 形状；生成时用 `AppConfig.load` 或直接构造后 `save(tmp)`，读回文本作为 `expected_text`
  （即 `json.dumps(config.to_json(), ensure_ascii=False, indent=2)`，无末尾换行）。至少 `default_save` 与 `custom_save`（`精修`→`01_精修`、`保留`→`Keep`、last_work_dir 非空）。

### 已接受的等价例外（#24）

以下三类边界是历史 Python 参考实现（`src/siungo_photo_moving/`，#22 已移除）的未捕获异常 /
非标准解析行为。Owner 已在 issue #24 评论（2026-12-25T11:04:22Z）决定按**选项 A** 接受 Rust
侧行为为等价例外：Rust 不复制该崩溃路径，统一「不崩溃 + 回退默认 + `warn`」。登记理由：这些崩溃都只在人手改写入畸形 `config.json` 时才触发，
复制崩溃路径不带来可用价值。互链：issue #24、PR #23、issue #20 评论
https://github.com/siungolai/Siungo-Photo-Moving/issues/20#issuecomment-8063030763 。

1. **`config.json` 非 UTF-8 字节**
   - Python：`AppConfig.load`（`config.py:44-48`）只捕获 `OSError` / `json.JSONDecodeError`；`UnicodeDecodeError` 继承
     `ValueError`，不在捕获范围内，直接抛出，程序起不来。
   - Rust 等价例外：读取失败 → `warn` + 回退默认配置（不崩溃）。对应单测
     `config::tests::test_non_utf8_config_falls_back_to_defaults_without_panicking`。

2. **字符串字段（`appearance` / `last_work_dir` / `window_geometry`）给了非字符串**
   - Python：`config.py:49-54` 的 `cls(**data)` 原样保留非字符串值，界面层崩溃：`theme.py:377` `install_theme` →
     `ctk.set_appearance_mode(123)` 抛 `AttributeError: ... has no attribute 'lower'`；`app.py:435-437`
     `Path(123)` 抛 `TypeError: argument should be a str or an os.PathLike ...`；`app.py:89`
     `self.geometry(123)` 由 Tk 报错。
   - Rust 等价例外：该字段回退默认值 + `warn`。对应单测
     `config::tests::test_non_string_string_fields_fall_back_to_defaults`。

3. **非标准字面量 `NaN` / `Infinity` / `-Infinity`（含溢出为 `inf` 的 `1e400`）**
   - Python：`json.loads` 默认接受这些字面量并保留（实测 `{"appearance": "dark", "write_report": NaN}` →
     `appearance='dark'`、`write_report=nan`，为真值）。
   - Rust 等价例外：`serde_json` 拒绝这些字面量 → 整份配置回退默认（上例会丢 `appearance='dark'`）。影响仅限
     手改写入非标准字面量的场景。

收敛：#22 移除 Python 实现后，上述 Python 侧行为不再作为对照基准，本例外自然收敛。