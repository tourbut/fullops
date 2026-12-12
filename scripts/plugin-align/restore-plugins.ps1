#Requires -Version 7
<#
reset-plugins.ps1 이전으로 되돌린다. 모든 Claude 세션을 닫고 실행한다. Windows·Linux·macOS의 PowerShell 7.
  pwsh -File restore-plugins.ps1 -WhatIf
  pwsh -File restore-plugins.ps1 [-BackupDir <backup-reset-… 폴더>] [-ConfigDir <폴더,...>] [-OrcaDir <폴더>]
-BackupDir를 주지 않으면 -BackupRoot(기본 ~/fullops-plugin-align)의 가장 최근 backup-reset-*을 쓴다.
#>
[CmdletBinding(SupportsShouldProcess)]
param([string]$BackupDir, [string[]]$ConfigDir, [string]$OrcaDir, [string]$BackupRoot)
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'plugin-align-common.ps1')

Stop-IfClaudeRunning -WarnOnly:$WhatIfPreference
if (-not $BackupDir) {
    $latest = Get-ChildItem $BackupRoot -Directory -Filter 'backup-reset-*' -ErrorAction SilentlyContinue | Sort-Object Name | Select-Object -Last 1
    if ($latest) { $BackupDir = $latest.FullName }
}
$manifestPath = if ($BackupDir) { Join-Path $BackupDir 'manifest.json' }
if (-not $manifestPath -or -not (Test-Path $manifestPath)) { Write-Error "manifest.json이 있는 백업 폴더가 없다: '$BackupDir'. -BackupDir로 준다."; exit 1 }
Write-Host "백업: $BackupDir"
$Accounts = Get-Accounts
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss'

# 1. 계정마다 plugins 폴더: 지금 것을 plugins.new-<시각>으로 비키고, 가장 최근 plugins.bak-*을 되돌린다
Write-Host '== 1. plugins 폴더 되돌리기'
foreach ($n in $Accounts.Keys) {
    $dir = Join-Path $Accounts[$n] 'plugins'
    # reset은 실제 폴더만 이름을 바꾸므로 링크인 plugins.bak-*은 되돌리지 않는다
    $bakDir = Get-ChildItem $Accounts[$n] -Directory -Force -Filter 'plugins.bak-*' -ErrorAction SilentlyContinue |
        Where-Object { -not $_.LinkType } | Sort-Object Name | Select-Object -Last 1
    if (-not $bakDir) { continue }
    if ((Test-Path $dir) -and $PSCmdlet.ShouldProcess($dir, "이름을 plugins.new-${stamp}로 바꿈")) { Rename-Item $dir "plugins.new-$stamp" }
    if ($PSCmdlet.ShouldProcess($bakDir.FullName, '이름을 plugins로 바꿈')) { Rename-Item $bakDir.FullName 'plugins'; Write-Host "  ok: $($bakDir.FullName) -> plugins" }
}

# 2. 백업한 settings 파일마다 두 키만 백업 값으로 되돌린다(다른 키는 지금 값을 둔다)
Write-Host '== 2. settings의 enabledPlugins·extraKnownMarketplaces 되돌리기'
$manifest = Get-Content -Raw -Encoding utf8 $manifestPath | ConvertFrom-Json
foreach ($p in $manifest.PSObject.Properties) {
    $src = Join-Path $BackupDir $p.Name
    if (-not (Test-Path $src)) { Write-Warning "백업에 없음: $src"; continue }
    $values = Get-Content -Raw -Encoding utf8 $src | ConvertFrom-Json
    Set-PluginKeys -SettingsPath $p.Value -Values $values
}

Write-Host '끝. 새 세션에서 claude plugin list로 백업의 plugin-list.<계정>.json과 같은지 본다.'
