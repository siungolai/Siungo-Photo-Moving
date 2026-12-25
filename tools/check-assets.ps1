#Requires -Version 7.0

<#
.SYNOPSIS
    仓内资产 / 隐私门检查（PIPE-CI-004 / PIPE-CI-005）。
.DESCRIPTION
    本脚本是本仓库自带的资产/隐私门实现，供 pre-commit 钩子（-Staged）与 CI 全量检查（-All）双兜底调用。
    拒绝清单（PIPE-CI-005，固定不可放宽）：
      - 二进制/签名类扩展名：apk/exe/dll/jks/keystore/aab/rlib/rmeta/lib/pdb
      - 日志文件：*.log
      - 截图类扩展名：png/jpg/jpeg（仅可由 tools/asset-allowlist.txt 逐文件登记豁免）
      - 单文件 > 512 KiB
      - 文本内容命中手机号、车牌、非白名单域名、群号模式
    允许清单登记在同目录 tools/asset-allowlist.txt（格式：仓库相对路径 理由 YYYY-MM-DD），
    命中仅豁免「截图类扩展名」这一项拒绝；缺日期或格式非法一律 fail closed。
    本脚本为独立实现，不依赖、也不引用本地 _dev\pipeline-spec 下的任何脚本路径。
.PARAMETER Repo
    仓库目录，默认当前目录。
.PARAMETER Staged
    只检查暂存区（供 pre-commit 钩子调用）。
.PARAMETER All
    检查全部已跟踪文件。
.PARAMETER Quiet
    减少非违规输出。
#>
param(
    [string]$Repo,
    [switch]$Staged,
    [switch]$All,
    [switch]$Quiet
)

$maxBytes = 512 * 1024
$violations = 0

$hardExt = @('apk', 'exe', 'dll', 'jks', 'keystore', 'aab', 'rlib', 'rmeta', 'lib', 'pdb')
$logExt = @('log')
$shotExt = @('png', 'jpg', 'jpeg')

$phoneRegex = '1[3-9]\d{9}'
$plateRegex = '[京津沪渝冀豫云辽黑湘皖鲁新苏浙赣鄂桂甘晋蒙陕吉闽贵粤青藏川宁琼][A-Z][A-Z0-9]{5}'
$urlRegex = 'https?://[^\s"''<>]+'
$groupRegex = '(?:群号|QQ群|qq群|QQ群号|group\s*id)\s*[:：]?\s*\d{5,12}'
$urlWhitelist = @('github.com', 'gitee.com', 'localhost', '127.0.0.1', 'example.com', 'w3.org', 'openxmlformats.org')

# ---------- 解析仓库根 ----------
if (-not $Repo) { $Repo = (Get-Location).Path }
$rootOutput = & git -C $Repo rev-parse --show-toplevel 2>&1
if ($LASTEXITCODE -ne 0) {
    Write-Error "目录不是 git 仓库：$Repo"
    exit 1
}
$repoRoot = ($rootOutput | Select-Object -First 1).ToString().Trim()

# ---------- 允许清单（tools/asset-allowlist.txt） ----------
$allowlist = @{}
$allowlistPath = Join-Path $PSScriptRoot 'asset-allowlist.txt'
if (Test-Path -LiteralPath $allowlistPath) {
    $allowlistLines = Get-Content -LiteralPath $allowlistPath
    for ($i = 0; $i -lt $allowlistLines.Count; $i++) {
        $raw = $allowlistLines[$i].Trim()
        if (-not $raw -or $raw.StartsWith('#')) { continue }
        $parts = $raw -split '\s+'
        # 格式：<仓库相对路径> <理由...> <YYYY-MM-DD>；路径、理由、日期缺一不可，日期必须合法。
        if ($parts.Count -lt 3) {
            Write-Output "POLICY: tools/asset-allowlist.txt: 第 $($i + 1) 行格式非法（需 路径 理由 YYYY-MM-DD）: $raw"
            $violations++
            continue
        }
        $alPath = $parts[0]
        $alDate = $parts[$parts.Count - 1]
        $alReason = ($parts[1..($parts.Count - 2)] -join ' ')
        $alDateOk = $false
        try { $null = [datetime]::ParseExact($alDate, 'yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture); $alDateOk = $true } catch { }
        if (-not $alDateOk) {
            Write-Output "POLICY: tools/asset-allowlist.txt: 第 $($i + 1) 行日期非法（需 YYYY-MM-DD）: $raw"
            $violations++
            continue
        }
        $allowlist[$alPath] = [pscustomobject]@{ Reason = $alReason; Date = $alDate }
    }
}

# ---------- 收集待检文件 ----------
Push-Location -LiteralPath $repoRoot
try {
    if ($All) {
        $files = & git ls-files 2>$null
    }
    else {
        $files = & git diff --cached --name-only 2>$null
        # 未显式指定 -Staged 且暂存区为空时，回退到已跟踪文件（与钩子/CI 口径一致）。
        if (-not $Staged.IsPresent -and @($files).Count -eq 0) {
            $files = & git ls-files 2>$null
        }
    }
}
finally {
    Pop-Location
}

if (-not $Quiet) {
    Write-Output "待检文件: $(@($files).Count) 个；仓库: $repoRoot"
}

foreach ($rel in $files) {
    $rel = $rel.Trim()
    if (-not $rel) { continue }
    $full = Join-Path $repoRoot $rel

    if (-not (Test-Path -LiteralPath $full)) { continue }

    $ext = [System.IO.Path]::GetExtension($rel).TrimStart('.').ToLowerInvariant()

    # 点文件在 Unix 下被标 Hidden，必须 -Force 才能读取；读取失败 fail closed。
    try {
        $item = Get-Item -LiteralPath $full -Force -ErrorAction Stop
    }
    catch {
        Write-Output "POLICY: ${rel}: 无法读取（$($_.Exception.Message)）"
        $violations++
        continue
    }

    # 扩展名硬拒绝
    if ($ext -in $hardExt) {
        Write-Output "POLICY: ${rel}: 拒绝二进制/签名类文件（.$ext）"
        $violations++
        continue
    }
    if ($ext -in $logExt) {
        Write-Output "POLICY: ${rel}: 拒绝日志文件（*.log）"
        $violations++
        continue
    }
    if ($ext -in $shotExt) {
        $al = $null
        if ($allowlist.ContainsKey($rel)) { $al = $allowlist[$rel] }
        if ($al) {
            Write-Output "跳过 | ${rel} | 允许清单: $($al.Reason) ($($al.Date))"
            continue
        }
        Write-Output "POLICY: ${rel}: 拒绝截图类文件（.$ext）；如需放行请在 tools/asset-allowlist.txt 登记理由与日期"
        $violations++
        continue
    }

    # 体积上限
    if ($item.Length -gt $maxBytes) {
        $sizeKiB = [math]::Round($item.Length / 1024, 1)
        Write-Output "POLICY: ${rel}: 单文件 $sizeKiB KiB，超过 512 KiB 上限"
        $violations++
        continue
    }

    # 内容隐私扫描；二进制（前 4096 字节含 NUL）跳过；读取失败 fail closed。
    try {
        $bytes = [System.IO.File]::ReadAllBytes($full)
    }
    catch {
        Write-Output "POLICY: ${rel}: 无法读取（$($_.Exception.Message)）"
        $violations++
        continue
    }
    if ($bytes.Count -eq 0) { continue }
    $hasNull = $false
    foreach ($b in $bytes[0..([math]::Min($bytes.Count - 1, 4095))]) {
        if ($b -eq 0) { $hasNull = $true; break }
    }
    if ($hasNull) { continue }

    $text = [System.Text.Encoding]::UTF8.GetString($bytes)

    # 先遮蔽 64 位十六进制哈希，避免证据包 SHA256SUMS 类清单误报手机号。
    $scanText = [regex]::Replace($text, '\b[0-9a-fA-F]{64}\b', '<sha256>')

    if ($scanText -match $phoneRegex) {
        Write-Output "POLICY: ${rel}: 内容命中手机号模式"
        $violations++
    }
    if ($scanText -match $plateRegex) {
        Write-Output "POLICY: ${rel}: 内容命中车牌模式"
        $violations++
    }
    foreach ($m in [regex]::Matches($text, $urlRegex)) {
        $url = $m.Value.TrimEnd('.', ',', ';')
        $hostOk = $false
        foreach ($wl in $urlWhitelist) {
            if ($url -match [regex]::Escape($wl)) { $hostOk = $true; break }
        }
        if (-not $hostOk) {
            Write-Output "POLICY: ${rel}: 内容命中非白名单域名: $url"
            $violations++
            break
        }
    }
    if ($scanText -match $groupRegex) {
        Write-Output "POLICY: ${rel}: 内容命中群号模式"
        $violations++
    }
}

if ($violations -gt 0) {
    Write-Output "检查结束: $violations 条违规。"
    exit 1
}
if (-not $Quiet) {
    Write-Output "检查结束: 未发现违规。"
}
exit 0