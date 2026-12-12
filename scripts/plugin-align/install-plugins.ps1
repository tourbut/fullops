#Requires -Version 7
<#
초기화 뒤 fullops 하나를 설치해 모든 계정을 같은 플러그인 환경으로 맞춘다. Windows·Linux·macOS의 PowerShell 7.
reset-plugins.ps1 다음에, 모든 Claude 세션을 닫은 채 실행한다.
  pwsh -File install-plugins.ps1 -WhatIf
  pwsh -File install-plugins.ps1 [-ConfigDir <폴더,...>] [-OrcaDir <폴더>]
마지막에 계정마다 claude plugin list를 기대값과 비교해 표로 낸다(-WhatIf에서도 지금 상태로 낸다).
#>
[CmdletBinding(SupportsShouldProcess)]
param([string[]]$ConfigDir, [string]$OrcaDir)
$DryRun = $WhatIfPreference
$ErrorActionPreference = 'Stop'
. (Join-Path $PSScriptRoot 'plugin-align-common.ps1')

# fullops 종속성. plugin/deps.toml이 바뀌면 함께 고친다
$Expected = @('fullops@fullops', 'ponytail@ponytail', 'eli5@claude-community', 'skill-creator@anthropic-plugin-directory')
$FixedBin = Join-Path $HOME ".fullops/bin/$(if ($IsWin) { 'fullops.exe' } else { 'fullops' })"

Stop-IfClaudeRunning -WarnOnly:$WhatIfPreference
$Accounts = Get-Accounts
Write-Host "계정: $(($Accounts.GetEnumerator() | ForEach-Object { "$($_.Key)=$($_.Value)" }) -join '; ')"

# 1. 기본 계정: fullops 마켓 추가, 최신 실행본으로 설치(실행본·플러그인·의존 플러그인·스킬)
Write-Host '== 1. 기본 계정: 마켓 추가와 fullops 설치'
Invoke-Claude -Account default -ClaudeArgs @('plugin', 'marketplace', 'add', 'tourbut/fullops') | Out-Null
if ($PSCmdlet.ShouldProcess('[default] npx --yes github:tourbut/fullops install --hosts claude', 'run')) {
    $env:CLAUDE_CONFIG_DIR = $null
    & npx --yes github:tourbut/fullops install --hosts claude
    if ($LASTEXITCODE -ne 0) { Write-Error "기본 계정 설치 실패(종료 코드 $LASTEXITCODE). 출력을 보고 다시 실행한다."; exit 1 }
}

# 2. 계정마다 fullops install(계정마다 마켓 등록과 켜짐 기록이 따로다)
Write-Host '== 2. 계정마다 fullops install --hosts claude'
foreach ($name in $Accounts.Keys) {
    $shown = "[$name] CLAUDE_CONFIG_DIR=$($Accounts[$name]) $FixedBin install --hosts claude"
    if (-not $PSCmdlet.ShouldProcess($shown, 'run')) { continue }
    $env:CLAUDE_CONFIG_DIR = if ($name -eq 'default') { $null } else { $Accounts[$name] }
    & $FixedBin install --hosts claude
    if ($LASTEXITCODE -ne 0) { Write-Warning "$shown 실패(종료 코드 $LASTEXITCODE). 계속한다." }
}
$env:CLAUDE_CONFIG_DIR = $null

# 3. 확인: 계정마다 켜진 플러그인을 기대값과 비교한다(@synced·@builtin은 claude.ai·내장이라 뺀다). 읽기만 한다
Write-Host '== 3. claude plugin list 비교'
$WhatIfPreference = $false  # 비교는 읽기만 한다. -WhatIf에서도 지금 상태를 보인다
$rows = foreach ($name in $Accounts.Keys) {
    $list = Get-ClaudeJson -Account $name -ClaudeArgs @('plugin', 'list', '--json')
    $on = @($list | Where-Object { $_.enabled -and $_.id -notmatch '@(synced|builtin)$' } | ForEach-Object id | Sort-Object -Unique)
    $missing = @($Expected | Where-Object { $_ -notin $on })
    $extra = @($on | Where-Object { $_ -notin $Expected })
    [pscustomobject]@{
        계정 = $name
        결과 = if ($missing.Count -eq 0 -and $extra.Count -eq 0) { 'OK' } else { '다름' }
        빠짐 = $missing -join ', '
        더있음 = $extra -join ', '
    }
}
$rows | Format-Table -AutoSize -Wrap | Out-String -Width 300 | Write-Host
if ($DryRun) { Write-Host '(-WhatIf: 위 표는 설치 전 지금 상태다)' }
