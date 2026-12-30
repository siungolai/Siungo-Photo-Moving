# HANDOFF

> 本文件是静态指针（PIPE-HO-006），不缓存交接单内容；活交接信息以 handoff issue 为准。

## 查找活交接单

仓库当前开放的交接单（handoff）通过 GitHub issue 查询，标签 `handoff`，状态 open：

```powershell
gh issue list --label handoff --state open
```

- 输出应当恰有一行；该行对应的 open handoff issue 即当前活交接单。
- 活交接单的基线、遗留、下一步等信息，以对应 handoff issue 正文为准，本文件不记录其摘要。

## 口径

- 本文件只做静态指针：不写入 issue 号、commit、日期、版本号等易过期字段（PIPE-HO-006）。
- 规则口径见 `_dev/pipeline-spec/spec/11-handoff.md` §3.4（根目录 HANDOFF.md）与 PIPE-HO-006。
- 交接单的建立、换代与前驱衔接按规范在 handoff issue 链路中处理，不在本文件范围。
