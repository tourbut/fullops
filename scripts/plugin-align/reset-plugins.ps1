#Requires -Version 7
<#
Claude 계정(설정 폴더)마다 마켓 플러그인·마켓플레이스를 초기화한다. Windows·Linux·macOS의 PowerShell 7.
모든 Claude 세션·Orca 터미널·Claude 앱을 닫고 실행한다.
  pwsh -File reset-plugins.ps1 -WhatIf                     # 바꾸지 않고 할 일만 보여 준다
  pwsh -File reset-plugins.ps1                             # 실행
  -ConfigDir <폴더,...>   계정 설정 폴더를 직접 준다(기본: ~/.claude, CLAUDE_CONFIG_DIR, Orca 프로필 자동 탐색)
  -OrcaDir <폴더>         Orca 데이터 폴더(기본: Windows %APPDATA%\orca, Linux ~/.config/orca)
  -ProjectDir <폴더,...>  project·local 범위 플러그인을 지울 레포(기본: 홈)
  -BackupRoot <폴더>      백업을 둘 곳(기본: ~/fullops-plugin-align)
되돌리기: restore-plugins.ps1
#>
[CmdletBinding(SupportsShouldProcess)]
param([string[]]$ConfigDir, [string]$OrcaDir, [string[]]$ProjectDir = @($HOME), [string]$BackupRoot)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'plugin-align-common.ps1')

Stop-IfClaudeRunning -WarnOnly:$WhatIfPreference
$Accounts = Get-Accounts
$Targets = Get-SettingsTargets -Accounts $Accounts -Projects $ProjectDir
Write-Host "계정: $(($Accounts.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; ')"
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'
$keep = '@(synced|builtin)$'  # claude.ai 동기화·내장 플러그인은 조직 설정 몫이라 건드리지 않는다

# 0. 지금 상태를 백업한다(되돌리기의 정본). manifest.json이 백업 파일 -> 원래 경로를 적는다
$bak = Join-Path $BackupRoot "backup-reset-$stamp"
Write-Host "== 0. 백업 -> $bak"
if ($PSCmdlet.ShouldProcess($bak, "settings 파일 $($Targets.Count)개, 계정마다 plugin list 복사")) {
    New-Item -ItemType Directory -Force $bak | Out-Null
    $manifest = [ordered]@{}
    foreach ($k in $Targets.Keys) {
        if (-not (Test-Path $Targets[$k])) { continue }
        Copy-Item $Targets[$k] (Join-Path $bak $k)
        $manifest[$k] = $Targets[$k]
    }
    $manifest | ConvertTo-Json | Set-Content -Encoding utf8NoBOM (Join-Path $bak 'manifest.json')
    foreach ($n in $Accounts.Keys) {
        Invoke-Claude -Account $n -ClaudeArgs @('plugin', 'list', '--json') -Read -WhatIf:$false |
            Where-Object { $_ -is [string] } | Set-Content -Encoding utf8NoBOM (Join-Path $bak "plugin-list.$n.json")
    }
}

# 1. project·local 범위
Write-Host '== 1. project·local 범위 uninstall'
foreach ($p in $ProjectDir) {
    foreach ($n in $Accounts.Keys) {
        foreach ($pl in Get-ClaudeJson -Account $n -Cwd $p -ClaudeArgs @('plugin', 'list', '--json')) {
            if ($pl.scope -notin 'project', 'local' -or $pl.id -match $keep) { continue }
            Invoke-Claude -Account $n -Cwd $p -ClaudeArgs @('plugin', 'uninstall', $pl.id, '--scope', $pl.scope, '-y') | Out-Null
        }
    }
}

# 2. user 범위(설치본을 링크로 함께 쓰는 계정은 첫 계정에서 지워지고 나머지는 경고만 낸다)
Write-Host '== 2. user 범위 uninstall'
foreach ($n in $Accounts.Keys) {
    foreach ($pl in Get-ClaudeJson -Account $n -ClaudeArgs @('plugin', 'list', '--json')) {
        if ($pl.scope -ne 'user' -or $pl.id -match $keep) { continue }
        Invoke-Claude -Account $n -ClaudeArgs @('plugin', 'uninstall', $pl.id, '--scope', 'user', '-y') | Out-Null
    }
}

# 3. 마켓플레이스(내장 anthropic-plugin-directory는 남긴다. 로컬 마켓 폴더는 지우지 않는다)
Write-Host '== 3. marketplace remove'
foreach ($n in $Accounts.Keys) {
    foreach ($m in Get-ClaudeJson -Account $n -ClaudeArgs @('plugin', 'marketplace', 'list', '--json')) {
        if ($m.name -eq 'anthropic-plugin-directory') { continue }
        Invoke-Claude -Account $n -ClaudeArgs @('plugin', 'marketplace', 'remove', $m.name) | Out-Null
    }
}

# 4. settings 파일의 두 키를 비운다
Write-Host '== 4. settings의 enabledPlugins·extraKnownMarketplaces 비우기'
foreach ($k in $Targets.Keys) { Set-PluginKeys -SettingsPath $Targets[$k] -Values $null }

# 5. 계정의 실제 plugins 폴더 이름만 바꾼다(링크는 대상 경로를 가리키므로 그대로 둔다)
Write-Host '== 5. plugins 폴더 이름 바꾸기'
foreach ($n in $Accounts.Keys) {
    $dir = Join-Path $Accounts[$n] 'plugins'
    $item = Get-Item $dir -Force -ErrorAction SilentlyContinue
    if (-not $item) { continue }
    if ($item.LinkType) { Write-Host "  건너뜀(링크 $($item.LinkType)): $dir"; continue }
    if ($PSCmdlet.ShouldProcess($dir, "이름을 plugins.bak-${stamp}로 바꿈")) {
        Rename-Item $dir "plugins.bak-$stamp"
        Write-Host "  ok: $dir -> plugins.bak-$stamp"
    }
}

Write-Host "끝. 다음: install-plugins.ps1. 되돌리기: restore-plugins.ps1 -BackupDir $bak"
