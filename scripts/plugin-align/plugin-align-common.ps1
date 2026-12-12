# reset/install/restore-plugins.ps1이 함께 쓰는 값과 함수. 직접 실행하지 않는다(dot-source).
# Windows·Linux·macOS의 PowerShell 7에서 돈다. 호출하는 스크립트의 param에 $ConfigDir, $OrcaDir, $BackupRoot가 있다.

$IsWin = $IsWindows -or $PSVersionTable.PSEdition -eq 'Desktop'
$PluginKeys = @('enabledPlugins', 'extraKnownMarketplaces')
if (-not $BackupRoot) { $BackupRoot = Join-Path $HOME 'fullops-plugin-align' }

# Orca의 Electron userData: Windows %APPDATA%\orca, Linux ${XDG_CONFIG_HOME:-~/.config}/orca, macOS ~/Library/Application Support/orca
function Get-OrcaDir {
    if ($IsWin) { return Join-Path $env:APPDATA 'orca' }
    if ($IsMacOS) { return Join-Path $HOME 'Library/Application Support/orca' }
    $base = if ($env:XDG_CONFIG_HOME) { $env:XDG_CONFIG_HOME } else { Join-Path $HOME '.config' }
    return Join-Path $base 'orca'
}

# 이름 -> 설정 폴더. 'default'는 CLAUDE_CONFIG_DIR 없이 부르는 ~/.claude다.
# -ConfigDir를 주면 그 폴더들만 쓰고, 안 주면 ~/.claude, 지금의 CLAUDE_CONFIG_DIR, Orca 프로필(claude-profiles/*/home)을 찾는다.
function Get-Accounts {
    $acc = [ordered]@{ 'default' = (Join-Path $HOME '.claude') }
    $dirs = @()
    if ($ConfigDir) { $dirs = $ConfigDir }
    else {
        if ($env:CLAUDE_CONFIG_DIR) { $dirs += $env:CLAUDE_CONFIG_DIR }
        $orca = if ($OrcaDir) { $OrcaDir } else { Get-OrcaDir }
        $profiles = Join-Path $orca 'claude-profiles'
        if (Test-Path $profiles) { $dirs += @(Get-ChildItem $profiles -Directory | ForEach-Object { Join-Path $_.FullName 'home' } | Where-Object { Test-Path $_ }) }
    }
    foreach ($d in $dirs) {
        $full = [IO.Path]::GetFullPath($d).TrimEnd('\', '/')
        if ($full -in @($acc.Values)) { continue }
        if (-not (Test-Path $full)) { Write-Warning "없는 설정 폴더라 뺀다: $full"; continue }
        # 이름: Orca 프로필은 프로필 폴더 이름, 그 밖은 폴더 이름
        $leaf = Split-Path $full -Leaf
        $name = if ($leaf -eq 'home') { Split-Path (Split-Path $full -Parent) -Leaf } else { $leaf }
        if ($acc.Contains($name)) { $name = "$name-$($acc.Count)" }
        $acc[$name] = $full
    }
    return $acc
}

function Stop-IfClaudeRunning {
    param([switch]$WarnOnly)
    # npm 설치본은 node 프로세스라 명령줄로도 찾는다
    $procs = @(Get-Process -ErrorAction SilentlyContinue | Where-Object {
            $_.ProcessName -match '^claude' -or (-not $IsWin -and $_.CommandLine -match '@anthropic-ai[\\/]claude-code') })
    if ($procs.Count -eq 0) { return }
    $list = ($procs | ForEach-Object { "$($_.ProcessName)($($_.Id))" }) -join ', '
    $msg = "Claude 프로세스가 떠 있다: $list. 모든 Claude 세션·Orca 터미널·Claude 앱을 닫고 다시 실행한다."
    if ($WarnOnly) { Write-Warning "$msg (미리 보기라 계속 보여 준다)"; return }
    Write-Error $msg
    exit 1
}

# 계정 하나로 claude CLI를 부른다. -WhatIf면 명령만 보여 준다. 실패해도 멈추지 않고 경고한다.
# -Read는 읽기만 하는 호출이라 -WhatIf에서도 실행한다.
function Invoke-Claude {
    [CmdletBinding(SupportsShouldProcess)]
    param([string]$Account, [string[]]$ClaudeArgs, [string]$Cwd = $HOME, [switch]$Read)
    $shown = "[$Account] (cwd $Cwd) claude $($ClaudeArgs -join ' ')"
    if (-not $Read -and -not $PSCmdlet.ShouldProcess($shown, 'run')) { return $null }
    $old = $env:CLAUDE_CONFIG_DIR
    try {
        $env:CLAUDE_CONFIG_DIR = if ($Account -eq 'default') { $null } else { $Accounts[$Account] }
        Push-Location $Cwd
        $out = & claude @ClaudeArgs 2>&1
        if ($LASTEXITCODE -ne 0) { Write-Warning "$shown 실패(무시하고 계속): $(($out | Select-Object -Last 2) -join ' ')" }
        elseif (-not $Read) { Write-Host "  ok: $shown" }
        return $out
    }
    finally {
        Pop-Location
        $env:CLAUDE_CONFIG_DIR = $old
    }
}

# claude ... --json 출력을 객체로 읽는다. 실패하면 빈 배열.
function Get-ClaudeJson {
    param([string]$Account, [string[]]$ClaudeArgs, [string]$Cwd = $HOME)
    $WhatIfPreference = $false  # 읽기만 한다
    $out = Invoke-Claude -Account $Account -ClaudeArgs $ClaudeArgs -Cwd $Cwd -Read -WhatIf:$false
    try { return @(($out | Where-Object { $_ -is [string] }) -join "`n" | ConvertFrom-Json) } catch { return @() }
}

# 바꿀 settings 파일 목록: 계정마다 settings.json, -ProjectDir마다 .claude/settings.json·settings.local.json
function Get-SettingsTargets {
    param($Accounts, [string[]]$Projects)
    $t = [ordered]@{}
    foreach ($n in $Accounts.Keys) { $t["$n.settings.json"] = Join-Path $Accounts[$n] 'settings.json' }
    $i = 0
    foreach ($p in $Projects) {
        $i++
        foreach ($f in 'settings.json', 'settings.local.json') {
            $path = Join-Path (Join-Path $p '.claude') $f
            if ((Test-Path $path) -and ($path -notin $t.Values)) { $t["project$i.$f"] = $path }
        }
    }
    return $t
}

# settings 파일의 두 플러그인 키를 바꾼다. 다른 키는 그대로 둔다. $Values가 $null이면 빈 객체로 비운다.
function Set-PluginKeys {
    [CmdletBinding(SupportsShouldProcess)]
    param([string]$SettingsPath, $Values)
    if (-not (Test-Path $SettingsPath)) { Write-Warning "없음: $SettingsPath"; return }
    $json = Get-Content -Raw -Encoding utf8 $SettingsPath | ConvertFrom-Json
    $changed = $false
    foreach ($k in $PluginKeys) {
        $v = if ($null -eq $Values) { [pscustomobject]@{} } elseif ($Values.PSObject.Properties[$k]) { $Values.$k } else { $null }
        $what = if ($null -eq $Values) { '{}로 비움' } else { '백업 값으로 되돌림' }
        if (-not $PSCmdlet.ShouldProcess("$SettingsPath :: $k", $what)) { continue }
        if ($json.PSObject.Properties[$k]) { $json.PSObject.Properties.Remove($k) }
        if ($null -ne $v) { $json | Add-Member -NotePropertyName $k -NotePropertyValue $v }
        $changed = $true
    }
    if (-not $changed) { return }
    $json | ConvertTo-Json -Depth 100 | Set-Content -Encoding utf8NoBOM $SettingsPath
    Write-Host "  ok: $SettingsPath"
}
