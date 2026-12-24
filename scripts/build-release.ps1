#requires -version 5
<#
================================================================================
  Arknights Live（明日方舟卫戍协议实时记录侧栏）— 交互式手动打包脚本
================================================================================

  【使用方式】
  1) 推荐：直接双击仓库根目录的 pack-release.bat
  2) 或在 PowerShell 终端运行：.\scripts\build-release.ps1
  3) 或运行：npm run release

  启动后会进入带详细中文说明的交互菜单，逐项选择打包选项，打包完成后会
  停留在结果界面展示产物清单与体积，按回车键才会关闭窗口（报错时同样停留，
  不会闪退）。

  （如后续需要在自动化脚本中静默调用，仍支持传参 + -NonInteractive -NoPause）
#>

param(
    [ValidateSet('zip', 'patch', 'dir', 'all')]
    [string]$Target = 'zip',
    [switch]$DevBuild,
    [switch]$CodeOnly,
    [string]$BaseManifest = '',
    [switch]$SyncSim,
    [string]$SpPath = '',
    [switch]$SkipTests,
    [switch]$FullRecordTests,
    [switch]$Clean,
    [switch]$OpenOutput,
    [switch]$NonInteractive,
    [switch]$NoPause,
    [switch]$Help
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$Root = Split-Path -Parent $PSScriptRoot
$ElectronExe = Join-Path $Root 'node_modules\electron\dist\electron.exe'
$ReleaseDir = Join-Path $Root 'release'
$UnpackedDir = Join-Path $ReleaseDir 'win-unpacked'
$PkgJson = Get-Content -Path (Join-Path $Root 'package.json') -Raw -Encoding UTF8 | ConvertFrom-Json
$AppVersion = $PkgJson.version

function Wait-ExitPause {
    if ($NoPause) { return }
    Write-Host ''
    Write-Host '--------------------------------------------------------------------' -ForegroundColor DarkGray
    Write-Host '已完成全部显示。按【回车键】关闭此窗口…' -ForegroundColor Cyan
    try {
        [void](Read-Host)
    } catch {
        # 非交互管道无更多输入时安全退出
    }
}

function Read-Choice([string]$Prompt, [string[]]$Valid, [string]$Default) {
    while ($true) {
        $raw = Read-Host $Prompt
        if ($null -eq $raw) { return $Default }
        $v = $raw.Trim().ToUpperInvariant()
        if ($v -eq '') { return $Default.ToUpperInvariant() }
        if ($Valid -contains $v) { return $v }
        Write-Host ("  输入无效，请输入：{0}（直接回车默认 {1}）" -f ($Valid -join ' / '), $Default) -ForegroundColor Yellow
    }
}

function Read-YesNo([string]$Prompt, [bool]$DefaultYes) {
    $def = if ($DefaultYes) { 'Y' } else { 'N' }
    $ans = Read-Choice $Prompt @('Y', 'N') $def
    return ($ans -eq 'Y')
}

function Get-UpstreamSummary {
    $upstreamFile = Join-Path $Root 'vendor\stronghold-sim\UPSTREAM.json'
    if (-not (Test-Path $upstreamFile)) {
        return '（未找到 vendor\stronghold-sim\UPSTREAM.json，建议开启同步）'
    }
    try {
        $up = Get-Content -Path $upstreamFile -Raw -Encoding UTF8 | ConvertFrom-Json
        $shortCommit = if ($up.commit -and $up.commit.Length -ge 8) { $up.commit.Substring(0, 8) } else { [string]$up.commit }
        $jsCount = if ($up.stats -and $null -ne $up.stats.jsFiles) { $up.stats.jsFiles } else { '?' }
        $dataCount = if ($up.stats -and $null -ne $up.stats.dataFiles) { $up.stats.dataFiles } else { '?' }
        $dateText = if ($up.commitDate) { " | $($up.commitDate)" } else { '' }
        $subjText = if ($up.commitSubject) { "`n      最近提交：$($up.commitSubject)" } else { '' }
        return ("commit {0} ({1} 个 JS / {2} 个版本数据{3}){4}" -f $shortCommit, $jsCount, $dataCount, $dateText, $subjText)
    } catch {
        return '（读取 UPSTREAM.json 失败）'
    }
}

function Show-InteractiveWizard {
    while ($true) {
        Write-Host ''
        Write-Host '========================================================================' -ForegroundColor Cyan
        Write-Host ("  Arknights Live v{0} — 手动发布打包向导" -f $AppVersion) -ForegroundColor Cyan
        Write-Host ("  项目目录：{0}" -f $Root) -ForegroundColor DarkGray
        Write-Host '========================================================================' -ForegroundColor Cyan
        Write-Host '提示：每个步骤直接按【回车】即可采用括号里的默认值。' -ForegroundColor DarkGray

        # 1) 打包产物类型
        Write-Host ''
        Write-Host '【步骤 1/6】请选择打包产物类型：' -ForegroundColor Yellow
        Write-Host '  [1] 完整便携包 (.zip) + 增量补丁包 (-patch.zip)  【发版推荐 / 默认】' -ForegroundColor Green
        Write-Host '      产出完整便携 .zip（供新玩家开箱即用）与约 1~4 MB 增量补丁包（供老玩家覆盖升级）。' -ForegroundColor DarkGray
        Write-Host '  [2] 仅增量补丁包 (-patch.zip，约 1~4 MB，供老玩家覆盖升级，最快)' -ForegroundColor White
        Write-Host '      更新免安装目录后仅压出轻量补丁包，老玩家直接解压覆盖旧版目录即可（耗时约 25 秒）。' -ForegroundColor DarkGray
        Write-Host '  [3] 仅免安装目录 (release\win-unpacked\)  【本地联调】' -ForegroundColor White
        Write-Host '      跳过 zip 压缩，仅更新可执行目录。适合自己本地快速验证改动（耗时约 20~30 秒）。' -ForegroundColor DarkGray
        Write-Host '  [4] 完整发版包（完整 .zip + 增量补丁 .zip + NSIS 安装程序）' -ForegroundColor White
        Write-Host '      同时产出便携完整包、增量补丁包与 Windows 安装向导，适合正式发布 Release。' -ForegroundColor DarkGray
        Write-Host '  [0] 退出打包' -ForegroundColor DarkGray
        $tChoice = Read-Choice '请输入编号 [1/2/3/4/0]（默认 1）' @('1', '2', '3', '4', '0') '1'
        if ($tChoice -eq '0') {
            return $null
        }
        $selTarget = switch ($tChoice) {
            '1' { 'zip' }
            '2' { 'patch' }
            '3' { 'dir' }
            '4' { 'all' }
        }
        $selTargetDesc = switch ($selTarget) {
            'zip'   { '完整便携包 (.zip) + 增量补丁包 (-patch.zip)' }
            'patch' { '仅增量补丁包 (-patch.zip)' }
            'dir'   { '仅免安装目录 (win-unpacked)' }
            'all'   { '完整发版包 (完整 .zip + 增量补丁 .zip + NSIS 安装程序)' }
        }

        # 2) 开发者开关（用户包剔除复盘攻略工作台与开发者调试入口）
        Write-Host ''
        Write-Host '【步骤 2/6】是否开启「开发者开关」（包含复盘攻略工作台与调试入口）？' -ForegroundColor Yellow
        Write-Host '  - 选 N：用户发行版（默认）— 不包含复盘攻略页面/按钮、开发者开关与 1080p 预览入口，界面最干净。' -ForegroundColor Green
        Write-Host '  - 选 Y：开发者版 — 保留复盘攻略工作台、森空岛导入、原始收包面板与预览调试入口。' -ForegroundColor DarkGray
        $selDevBuild = Read-YesNo '是否开启开发者开关？[Y/N]（默认 N）' $false

        # 3) 是否先同步推演引擎
        $upInfo = Get-UpstreamSummary
        Write-Host ''
        Write-Host '【步骤 3/6】是否先从外部 Stronghold-Protocol 同步最新战斗推演核心？' -ForegroundColor Yellow
        Write-Host ("  当前仓库内置：{0}" -f $upInfo) -ForegroundColor DarkGray
        Write-Host '  - 选 Y：先运行 sync-sim-engine.mjs，从本机外部 Stronghold-Protocol 重新提取最小推演核心。' -ForegroundColor DarkGray
        Write-Host '  - 选 N：直接沿用当前仓库内已有的 vendor\stronghold-sim\（默认）。' -ForegroundColor DarkGray
        $selSyncSim = Read-YesNo '是否同步最新推演核心？[Y/N]（默认 N）' $false
        $selSpPath = ''
        if ($selSyncSim) {
            Write-Host '  如外部仓库在默认同级目录（..\Stronghold-Protocol 或 ..\arknights\Stronghold-Protocol）可直接回车自动查找；' -ForegroundColor DarkGray
            Write-Host '  否则请粘贴完整目录路径：' -ForegroundColor DarkGray
            $rawSp = Read-Host '外部 Stronghold-Protocol 路径（直接回车自动查找）'
            if ($null -ne $rawSp) { $selSpPath = $rawSp.Trim().Trim('"') }
        }

        # 4) 是否运行打包前自检测试
        Write-Host ''
        Write-Host '【步骤 4/6】打包前是否运行自动化自检测试？' -ForegroundColor Yellow
        Write-Host '  - 选 Y：依次验证路径解析、持续监听状态机、24KB 抓包器、推演引擎与多视口 UI（默认，耗时约 20~40 秒）。' -ForegroundColor DarkGray
        Write-Host '  - 选 N：跳过自检直接编译打包（仅在刚跑完测试、加急微调重打时推荐）。' -ForegroundColor DarkGray
        $runTests = Read-YesNo '是否运行打包前自检测试？[Y/N]（默认 Y）' $true
        $selSkipTests = -not $runTests

        # 5) 是否清空旧的 release 目录
        Write-Host ''
        Write-Host '【步骤 5/6】打包前是否清空旧的 release\ 目录？' -ForegroundColor Yellow
        Write-Host '  - 选 Y：删除旧版 release\ 里的所有残留文件，保证输出目录只包含本次新产物。' -ForegroundColor DarkGray
        Write-Host '  - 选 N：保留旧文件并直接覆盖同名产物（默认）。' -ForegroundColor DarkGray
        $selClean = Read-YesNo '是否先清空旧 release\ 目录？[Y/N]（默认 N）' $false

        # 6) 完成后是否自动打开输出目录
        Write-Host ''
        Write-Host '【步骤 6/6】打包成功后是否自动打开 release\ 输出目录？' -ForegroundColor Yellow
        Write-Host '  - 选 Y：完成后自动弹出 Windows 资源管理器方便直接查看/发送压缩包（默认）。' -ForegroundColor DarkGray
        Write-Host '  - 选 N：仅在终端展示路径与体积汇总。' -ForegroundColor DarkGray
        $selOpenOutput = Read-YesNo '完成后自动打开 release\ 目录？[Y/N]（默认 Y）' $true

        # 汇总确认
        Write-Host ''
        Write-Host '------------------------------------------------------------------------' -ForegroundColor Cyan
        Write-Host '请确认本次打包配置：' -ForegroundColor Cyan
        Write-Host ("  1. 打包类型       ：{0}" -f $selTargetDesc)
        Write-Host ("  2. 开发者开关     ：{0}" -f $(if ($selDevBuild) { '开（开发者版，含复盘攻略与调试项）' } else { '关（用户发行版，不含复盘攻略与开发入口）' }))
        $syncDesc = if ($selSyncSim) { if ($selSpPath) { "是（路径：$selSpPath）" } else { '是（自动查找同级仓库）' } } else { '否（沿用当前内置核心）' }
        Write-Host ("  3. 同步推演核心   ：{0}" -f $syncDesc)
        Write-Host ("  4. 打包前自检测试 ：{0}" -f $(if ($selSkipTests) { '跳过' } else { '运行全部核心自检' }))
        Write-Host ("  5. 清空旧 release ：{0}" -f $(if ($selClean) { '是' } else { '否' }))
        Write-Host ("  6. 完成后打开目录 ：{0}" -f $(if ($selOpenOutput) { '是' } else { '否' }))
        Write-Host '------------------------------------------------------------------------' -ForegroundColor Cyan
        $confirm = Read-Choice '确认开始打包？[回车/Y=开始，R=重新选择，Q=取消退出]' @('Y', 'R', 'Q') 'Y'
        if ($confirm -eq 'Q') { return $null }
        if ($confirm -eq 'R') { continue }

        return [pscustomobject]@{
            Target     = $selTarget
            DevBuild   = $selDevBuild
            SyncSim    = $selSyncSim
            SpPath     = $selSpPath
            SkipTests  = $selSkipTests
            Clean      = $selClean
            OpenOutput = $selOpenOutput
        }
    }
}

function Write-Step([int]$Index, [int]$Total, [string]$Title) {
    Write-Host ''
    Write-Host ("[{0}/{1}] {2}" -f $Index, $Total, $Title) -ForegroundColor Cyan
    Write-Host ('-' * 68) -ForegroundColor DarkGray
}

function Invoke-ElectronNode([string]$ScriptFile, [string[]]$ScriptArgs = @(), [switch]$ClearSpRoot) {
    # electron.exe 属于 Windows GUI 子系统，PowerShell 直接 `& electron.exe` 不会等待它退出；
    # 通过控制台子系统的 node.exe 做 spawnSync(..., { stdio: 'inherit' }) 桥接，既保证严格同步等待、
    # 实时透传输出与精确退出码，又能让脚本运行在 Electron 内置的 Node 24 环境下。
    $prevSpRoot = $env:SP_ROOT
    try {
        if ($ClearSpRoot) {
            Remove-Item Env:SP_ROOT -ErrorAction SilentlyContinue
        }
        $bridge = "const { spawnSync } = require('child_process'); const env = Object.assign({}, process.env, { ELECTRON_RUN_AS_NODE: '1' }); delete env.ELECTRON_NO_ATTACH_CONSOLE; const r = spawnSync(process.argv[1], process.argv.slice(2), { stdio: 'inherit', env }); if (r.error) { console.error(r.error); process.exit(1); } process.exit(r.status == null ? 1 : r.status);"
        & node -e $bridge $ElectronExe $ScriptFile @ScriptArgs
        $code = $LASTEXITCODE
        if ($code -ne 0) {
            throw ("命令执行失败（exit {0}）：{1}" -f $code, (Split-Path -Leaf $ScriptFile))
        }
    } finally {
        if ($ClearSpRoot) {
            if ($null -eq $prevSpRoot) { Remove-Item Env:SP_ROOT -ErrorAction SilentlyContinue } else { $env:SP_ROOT = $prevSpRoot }
        }
    }
}

if ($Help) {
    Write-Host ''
    Write-Host 'Arknights Live — 交互式手动发布打包脚本' -ForegroundColor Cyan
    Write-Host '  直接双击根目录 pack-release.bat，或在 PowerShell 运行 .\scripts\build-release.ps1 即可进入交互选择菜单。'
    Write-Host '  打包结束（无论成功或失败）都会自动停留展示结果，按回车后退出。'
    Write-Host ''
    Write-Host '可选非交互参数（仅自动化调用时需要）：' -ForegroundColor Yellow
    Write-Host '  -NonInteractive -Target zip|patch|dir|all [-DevBuild] [-CodeOnly] [-BaseManifest <路径>] [-SyncSim] [-SpPath <路径>] [-SkipTests] [-Clean] [-OpenOutput] [-NoPause]'
    Write-Host ''
    Wait-ExitPause
    exit 0
}

$exitCode = 0
Push-Location $Root
try {
    # 未指定 -NonInteractive 且未显式传打包选项时，自动进入带中文说明的交互向导
    $hasActionParams = $PSBoundParameters.ContainsKey('Target') -or
        $PSBoundParameters.ContainsKey('DevBuild') -or
        $PSBoundParameters.ContainsKey('SyncSim') -or
        $PSBoundParameters.ContainsKey('SpPath') -or
        $PSBoundParameters.ContainsKey('SkipTests') -or
        $PSBoundParameters.ContainsKey('Clean') -or
        $PSBoundParameters.ContainsKey('OpenOutput')

    if (-not $NonInteractive -and -not $hasActionParams) {
        $chosen = Show-InteractiveWizard
        if ($null -eq $chosen) {
            Write-Host ''
            Write-Host '已取消打包。' -ForegroundColor Yellow
            return
        }
        $Target = $chosen.Target
        $DevBuild = [bool]$chosen.DevBuild
        $SyncSim = [bool]$chosen.SyncSim
        $SpPath = [string]$chosen.SpPath
        $SkipTests = [bool]$chosen.SkipTests
        $Clean = [bool]$chosen.Clean
        $OpenOutput = [bool]$chosen.OpenOutput
    }

    $sw = [System.Diagnostics.Stopwatch]::StartNew()
    $totalSteps = 6
    $channelLabel = if ($DevBuild) { '开发者版' } else { '用户发行版' }

    Write-Host ''
    Write-Host '====================================================================' -ForegroundColor Green
    Write-Host ("  开始执行 Arknights Live v{0} 打包  |  目标: {1}  |  模式: {2}" -f $AppVersion, $Target, $channelLabel) -ForegroundColor Green
    Write-Host ("  工作目录: {0}" -f $Root) -ForegroundColor DarkGray
    Write-Host '====================================================================' -ForegroundColor Green

    # ------------------------------------------------------------------
    # 第 1 步：环境与文件占用检查
    # ------------------------------------------------------------------
    Write-Step 1 $totalSteps '环境与进程占用检查'

    if (-not (Test-Path $ElectronExe)) {
        throw "未找到 $ElectronExe，请先在仓库根目录运行 npm install。"
    }

    $running = @(Get-Process -Name 'arknights-live' -ErrorAction SilentlyContinue)
    if ($running.Count -gt 0) {
        $pids = ($running | ForEach-Object { $_.Id }) -join ', '
        throw "检测到 arknights-live.exe 正在运行（PID: $pids），会锁死 release\win-unpacked 文件。请先关闭程序后重试。"
    }
    Write-Host '  [OK] Electron 运行时就绪，无进程占用冲突' -ForegroundColor Green

    $simEntry = Join-Path $Root 'vendor\stronghold-sim\server\data.js'
    if (-not $SyncSim -and -not (Test-Path $simEntry)) {
        throw '未找到内置推演核心 vendor\stronghold-sim\server\data.js。请重新运行并在步骤 2 选择同步推演核心。'
    }

    # ------------------------------------------------------------------
    # 第 2 步：可选同步上游最小战斗推演核心
    # ------------------------------------------------------------------
    Write-Step 2 $totalSteps '内置战斗推演核心检查 / 同步'
    if ($SyncSim) {
        $syncArgs = @()
        if ($SpPath) { $syncArgs += $SpPath }
        Write-Host '  正在从外部 Stronghold-Protocol 提取最小推演核心…'
        Invoke-ElectronNode (Join-Path $Root 'scripts\sync-sim-engine.mjs') $syncArgs
    } else {
        Write-Host '  沿用当前仓库内 vendor\stronghold-sim\（未重新同步上游）' -ForegroundColor DarkGray
    }

    $upstreamFile = Join-Path $Root 'vendor\stronghold-sim\UPSTREAM.json'
    if (Test-Path $upstreamFile) {
        $up = Get-Content -Path $upstreamFile -Raw -Encoding UTF8 | ConvertFrom-Json
        $shortCommit = if ($up.commit -and $up.commit.Length -ge 8) { $up.commit.Substring(0, 8) } else { [string]$up.commit }
        $jsCount = if ($up.stats -and $null -ne $up.stats.jsFiles) { $up.stats.jsFiles } else { '?' }
        $dataCount = if ($up.stats -and $null -ne $up.stats.dataFiles) { $up.stats.dataFiles } else { '?' }
        Write-Host ("  [OK] 推演核心来源: {0} ({1} 个 JS / {2} 个版本数据)" -f $shortCommit, $jsCount, $dataCount) -ForegroundColor Green
    }

    # ------------------------------------------------------------------
    # 第 3 步：编译 TypeScript 与内置原生工具（ak-cap.exe + ak-win.exe）
    # ------------------------------------------------------------------
    Write-Step 3 $totalSteps '编译 TypeScript 与内置原生工具 (ak-cap.exe / ak-win.exe / ak-updater.exe)'

    & npm run build
    if ($LASTEXITCODE -ne 0) { throw "TypeScript 编译失败（exit $LASTEXITCODE）" }

    & npm run build:native
    if ($LASTEXITCODE -ne 0) { throw "内置原生工具检查/编译失败（exit $LASTEXITCODE）" }

    $capExe = Join-Path $Root 'bin\ak-cap.exe'
    $winExe = Join-Path $Root 'bin\ak-win.exe'
    $updaterExe = Join-Path $Root 'bin\ak-updater.exe'
    if (-not (Test-Path $capExe)) {
        throw '缺少 bin\ak-cap.exe（请确认本机已安装 gcc/MinGW 或已保留预编译的 bin\ak-cap.exe）'
    }
    if (-not (Test-Path $winExe)) {
        throw '缺少 bin\ak-win.exe（请确认本机已安装 gcc/MinGW 或已保留预编译的 bin\ak-win.exe）'
    }
    if (-not (Test-Path $updaterExe)) {
        throw '缺少 bin\ak-updater.exe（请确认本机已安装 gcc/MinGW 或已保留预编译的 bin\ak-updater.exe）'
    }
    $capKb = [math]::Round((Get-Item $capExe).Length / 1KB, 1)
    $winKb = [math]::Round((Get-Item $winExe).Length / 1KB, 1)
    $updKb = [math]::Round((Get-Item $updaterExe).Length / 1KB, 1)
    Write-Host ("  [OK] dist/ 编译完成，bin\ak-cap.exe ({0} KB)、bin\ak-win.exe ({1} KB) 与 bin\ak-updater.exe ({2} KB) 就绪" -f $capKb, $winKb, $updKb) -ForegroundColor Green

    # ------------------------------------------------------------------
    # 第 4 步：打包前自动化自检测试
    # ------------------------------------------------------------------
    Write-Step 4 $totalSteps '打包前自动化自检测试'
    if ($SkipTests) {
        Write-Host '  已选择跳过打包前自检测试' -ForegroundColor Yellow
    } else {
        $tests = @(
            @{ Name = '路径与内置推演核心优先级'; Script = 'scripts\test-paths.js'; ClearSp = $true },
            @{ Name = '持续监听与纯 TCP 生命周期'; Script = 'scripts\test-lifecycle.js'; ClearSp = $false },
            @{ Name = '内置抓包器 ak-cap.exe 自检'; Script = 'scripts\test-capturer.js'; ClearSp = $false },
            @{ Name = '内置窗口与抓帧助手 ak-win.exe 自检'; Script = 'scripts\test-winhelper.js'; ClearSp = $false },
            @{ Name = '对局记录隐私脱敏与匿名化回归'; Script = 'scripts\test-privacy.js'; ClearSp = $false },
            @{ Name = '悬浮层 / 侧栏 / 开关 / 实时叠层回归'; Script = 'scripts\test-overlay-infra.mjs'; ClearSp = $true },
            @{ Name = '双源在线更新发布脚本回归'; Script = 'scripts\test-publish-update.mjs'; ClearSp = $false },
            @{ Name = '在线更新引擎与原生替换回滚回归'; Script = 'scripts\test-updater.mjs'; ClearSp = $false }
        )

        # 仅在显式传入 -FullRecordTests 且本地存在对局录包（records/*.jsonl）时，附加跑全量推演/归因/协防回归
        $hasRecords = (Test-Path (Join-Path $Root 'records')) -and (@(Get-ChildItem -Path (Join-Path $Root 'records') -Filter '*.jsonl' -ErrorAction SilentlyContinue).Count -gt 0)
        if ($FullRecordTests -and $hasRecords) {
            $tests += @{ Name = '内置推演核心全量对局回归'; Script = 'scripts\test-sim-service.mjs'; ClearSp = $true }
            $tests += @{ Name = '盟约归因全对局守恒回归'; Script = 'scripts\test-attribution.js'; ClearSp = $false }
            $tests += @{ Name = '协防统计全对局回归'; Script = 'scripts\test-assistance.js'; ClearSp = $false }
        } else {
            Write-Host '  [提示] 默认仅执行零录包依赖的核心自检（如需附加本地录包全量回归请加 -FullRecordTests）' -ForegroundColor DarkGray
        }

        foreach ($t in $tests) {
            Write-Host ("  -> 运行：{0} ({1})" -f $t.Name, $t.Script)
            Invoke-ElectronNode (Join-Path $Root $t.Script) @() -ClearSpRoot:([bool]$t.ClearSp)
        }
        Write-Host ("  [OK] 全部 {0} 项打包前自检通过" -f $tests.Count) -ForegroundColor Green
    }

    # ------------------------------------------------------------------
    # 第 5 步：调用 scripts/pack.js 执行 electron-builder 打包
    # ------------------------------------------------------------------
    Write-Step 5 $totalSteps ("执行 Windows 打包（目标 = {0}）" -f $Target)

    if ($Clean -and (Test-Path $ReleaseDir)) {
        Write-Host '  正在清理旧的 release\ 目录…'
        Remove-Item -Path $ReleaseDir -Recurse -Force
    }

    $packArgs = @()
    switch ($Target) {
        'dir'   { $packArgs = @('--dir') }
        'patch' { $packArgs = @('--dir') }
        'zip'   { $packArgs = @('--target', 'zip') }
        'all'   { $packArgs = @() }
    }
    if ($DevBuild) {
        $packArgs += '--dev'
    }
    Invoke-ElectronNode (Join-Path $Root 'scripts\pack.js') $packArgs

    if ($Target -in @('zip', 'patch', 'all')) {
        $patchArgs = @()
        if ($CodeOnly) { $patchArgs += '--code-only' }
        if ($BaseManifest) { $patchArgs += @('--base-manifest', $BaseManifest) }
        Write-Host '  正在生成增量补丁包 (-patch.zip)…'
        Invoke-ElectronNode (Join-Path $Root 'scripts\build-patch.js') $patchArgs
    }

    # ------------------------------------------------------------------
    # 第 6 步：交付物完整性校验与体积汇总
    # ------------------------------------------------------------------
    Write-Step 6 $totalSteps '交付物完整性校验与产物汇总'

    $requiredFiles = @(
        'arknights-live.exe',
        'resources\app\dist\main\main.js',
        'resources\app\dist\build-features.json',
        'resources\app\dist\ui\studio\index.html',
        'resources\app\dist\ui\overlay\index.html',
        'resources\app\dist\ui\rail\index.html',
        'resources\assets\app-icon.png',
        'resources\app-manifest.json',
        'resources\bin\ak-cap.exe',
        'resources\bin\ak-win.exe',
        'resources\bin\ak-updater.exe',
        'resources\scripts\sim-worker-host.mjs',
        'resources\vendor\stronghold-sim\server\data.js',
        'resources\LICENSE',
        'resources\ASSETS.md'
    )
    if ($DevBuild) {
        $requiredFiles += 'resources\app\renderer\review.html'
    }
    $missing = @()
    foreach ($rel in $requiredFiles) {
        $full = Join-Path $UnpackedDir $rel
        if (-not (Test-Path $full)) { $missing += $rel }
    }
    if ($missing.Count -gt 0) {
        throw ("打包产物缺失关键文件：`n  - " + ($missing -join "`n  - "))
    }
    if (-not $DevBuild -and (Test-Path (Join-Path $UnpackedDir 'resources\app\renderer'))) {
        throw '用户发行版中不应包含复盘攻略目录 resources\app\renderer'
    }
    if (Test-Path (Join-Path $UnpackedDir 'resources\app.asar.unpacked')) {
        throw '检测到残留的 resources\app.asar.unpacked（应已实现零原生 npm 运行时依赖）'
    }
    $ps1Leftovers = @(Get-ChildItem -Path (Join-Path $UnpackedDir 'resources') -Filter '*.ps1' -Recurse -ErrorAction SilentlyContinue)
    if ($ps1Leftovers.Count -gt 0) {
        throw ("发行包中不应包含任何 .ps1 脚本（防安全软件误报）：" + (($ps1Leftovers | ForEach-Object { $_.FullName }) -join ', '))
    }
    Invoke-ElectronNode (Join-Path $Root 'scripts\build-manifest.js') @((Join-Path $UnpackedDir 'resources'), '--verify')
    Write-Host ("  [OK] release\win-unpacked\ 全部 {0} 项核心运行文件与清单哈希校验通过" -f $requiredFiles.Count) -ForegroundColor Green

    $sw.Stop()
    Write-Host ''
    Write-Host '====================================================================' -ForegroundColor Green
    Write-Host ("  打包成功！总耗时 {0:N1} 秒" -f $sw.Elapsed.TotalSeconds) -ForegroundColor Green
    Write-Host '====================================================================' -ForegroundColor Green
    Write-Host '产物清单：' -ForegroundColor Yellow
    Write-Host ("  [免安装目录] {0}" -f $UnpackedDir)
    $artifacts = @(Get-ChildItem -Path $ReleaseDir -File -ErrorAction SilentlyContinue | Where-Object { $_.Extension -in '.zip', '.exe' } | Sort-Object LastWriteTime -Descending)
    foreach ($f in $artifacts) {
        $mb = [math]::Round($f.Length / 1MB, 2)
        Write-Host ("  [发布文件]   {0}  ({1:N2} MB)" -f $f.FullName, $mb)
    }
    Write-Host ''
    Write-Host '使用提示：' -ForegroundColor DarkGray
    Write-Host '  - 本地直接验证：双击 release\win-unpacked\arknights-live.exe' -ForegroundColor DarkGray
    Write-Host '  - 新玩家分发  ：发送完整便携 .zip（解压即用）或 -setup.exe 安装程序' -ForegroundColor DarkGray
    Write-Host '  - 老玩家热升  ：发送 -patch.zip，直接解压覆盖旧版根目录即可升级' -ForegroundColor DarkGray

    if ($OpenOutput -and (Test-Path $ReleaseDir)) {
        Start-Process explorer.exe $ReleaseDir
    }
} catch {
    $exitCode = 1
    Write-Host ''
    Write-Host '====================================================================' -ForegroundColor Red
    Write-Host '  打包未完成（发生错误）' -ForegroundColor Red
    Write-Host '====================================================================' -ForegroundColor Red
    Write-Host ("  原因：{0}" -f $_.Exception.Message) -ForegroundColor Red
    Write-Host ''
    Write-Host '常见排查：' -ForegroundColor Yellow
    Write-Host '  1. 若提示文件占用/EBUSY，请先关闭正在运行的 arknights-live.exe（或等 Windows 安全中心扫描结束后重试）。' -ForegroundColor DarkGray
    Write-Host '  2. 若编译或自检失败，请先查看上方红色报错行定位对应脚本或代码。' -ForegroundColor DarkGray
} finally {
    Pop-Location
    Wait-ExitPause
}

exit $exitCode
