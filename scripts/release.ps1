param(
    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = "Stop"
$utf8 = New-Object System.Text.UTF8Encoding $false

$ver = $Version.Trim() -replace '^v', ''
if ($ver -notmatch '^\d+\.\d+\.\d+$') {
    throw "Podaj wersje w formacie X.Y.Z, np. .\scripts\release.ps1 0.3.8"
}
$tag = "v$ver"

$repoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $repoRoot

Write-Host "=== 1. Pull z GitHuba ===" -ForegroundColor Cyan
git pull --rebase --autostash origin main
if ($LASTEXITCODE -ne 0) {
    throw "Blad podczas pull. Rozwiaz konflikt i sprobuj ponownie."
}

if (git tag -l $tag) {
    throw "Tag $tag juz istnieje lokalnie."
}
$remoteTag = git ls-remote --tags origin "refs/tags/$tag"
if ($LASTEXITCODE -ne 0) {
    throw "Nie udalo sie polaczyc z GitHubem."
}
if ($remoteTag) {
    throw "Tag $tag juz istnieje na GitHubie."
}

function Update-CargoVersion {
    param([string]$Path, [string]$NewVer)
    $raw = [IO.File]::ReadAllText($Path, [Text.Encoding]::UTF8)
    $eol = if ($raw.Contains("`r`n")) { "`r`n" } else { "`n" }
    $lines = ($raw -replace "`r`n", "`n") -split "`n"
    $inSection = $false
    $changed = $false
    for ($i = 0; $i -lt $lines.Count; $i++) {
        if ($lines[$i] -match '^\[([^\]]+)\]\s*$') {
            $sec = $Matches[1]
            $inSection = ($sec -eq 'package' -or $sec -eq 'workspace.package')
            continue
        }
        if ($inSection -and $lines[$i] -match '^(version\s*=\s*")\d+\.\d+\.\d+(".*)$') {
            $newLine = $Matches[1] + $NewVer + $Matches[2]
            if ($newLine -ne $lines[$i]) {
                $lines[$i] = $newLine
                $changed = $true
            }
        }
    }
    if ($changed) {
        [IO.File]::WriteAllText($Path, ($lines -join $eol), $utf8)
        Write-Host "[OK] $(Resolve-Path -Relative $Path)" -ForegroundColor Green
    }
}

Write-Host "=== 2. Podmiana wersji -> $ver ===" -ForegroundColor Cyan
$tomls = @("Cargo.toml") + (Get-ChildItem "crates" -Directory | ForEach-Object { "crates\$($_.Name)\Cargo.toml" })
foreach ($rel in $tomls) {
    $full = Join-Path $repoRoot $rel
    if (Test-Path $full) { Update-CargoVersion -Path $full -NewVer $ver }
}

foreach ($rel in @("crates\client-gui\tauri.conf.json", "crates\client-gui\src-tauri\tauri.conf.json")) {
    $full = Join-Path $repoRoot $rel
    if (Test-Path $full) {
        $raw = [IO.File]::ReadAllText($full, [Text.Encoding]::UTF8)
        $upd = ([regex]'("version"\s*:\s*")\d+\.\d+\.\d+(")').Replace($raw, ('${1}' + $ver + '${2}'), 1)
        if ($upd -ne $raw) {
            [IO.File]::WriteAllText($full, $upd, $utf8)
            Write-Host "[OK] $rel" -ForegroundColor Green
        }
    }
}

foreach ($rel in @("crates\client-gui\ui\index.html", "crates\client-gui\ui\settings.html")) {
    $full = Join-Path $repoRoot $rel
    if (Test-Path $full) {
        $raw = [IO.File]::ReadAllText($full, [Text.Encoding]::UTF8)
        $upd = [regex]::Replace($raw, '(id="(?:app-version-badge|settings-app-version)"[^>]*>)v?\d+\.\d+\.\d+', ('${1}v' + $ver))
        if ($upd -ne $raw) {
            [IO.File]::WriteAllText($full, $upd, $utf8)
            Write-Host "[OK] $rel" -ForegroundColor Green
        }
    }
}

Write-Host "=== 3. cargo check ===" -ForegroundColor Cyan
cargo check -p client-gui
if ($LASTEXITCODE -ne 0) {
    throw "cargo check nie przeszedl - przerywam przed commitem."
}

$untracked = git ls-files --others --exclude-standard | Where-Object { $_ -notmatch '^\.vs/' }
if ($untracked) {
    Write-Host "Uwaga - nowe pliki poza gitem (nie trafia do commita):" -ForegroundColor Yellow
    $untracked | ForEach-Object { Write-Host "  $_" -ForegroundColor Yellow }
}

Write-Host "=== 4. Commit, tag $tag i push ===" -ForegroundColor Cyan
git add -u
git commit -m "release: $tag"
if ($LASTEXITCODE -ne 0) { throw "Commit nie przeszedl." }

git tag $tag
if ($LASTEXITCODE -ne 0) { throw "Blad tworzenia tagu $tag." }

git push origin main
if ($LASTEXITCODE -ne 0) { throw "Push na main nie przeszedl." }

git push origin $tag
if ($LASTEXITCODE -ne 0) { throw "Push tagu $tag nie przeszedl." }

Write-Host "`nGotowe! GitHub Actions buduje release $tag." -ForegroundColor Green