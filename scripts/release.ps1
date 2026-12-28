param(
    [Parameter(Mandatory = $true)]
    [string]$Version
)

$ErrorActionPreference = "Stop"
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$utf8 = New-Object System.Text.UTF8Encoding $false

$ver = $Version.Trim() -replace '^v', ''
if ($ver -notmatch '^\d+\.\d+\.\d+$') {
    throw "Podaj wersje w formacie X.Y.Z, np. .\scripts\release.ps1 0.3.8"
}
$tag = "v$ver"

$repoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $repoRoot
[Environment]::CurrentDirectory = (Get-Location).Path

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

function Update-ChangelogFromCommits {
    param([string]$RepoRoot, [string]$NewVer)

    $prevTag = @(git tag --merged HEAD --sort=-v:refname | Where-Object { $_ -match '^v\d+\.\d+\.\d+$' }) | Select-Object -First 1
    if ($LASTEXITCODE -ne 0) {
        throw "Nie udalo sie odczytac listy tagow git."
    }

    $range = if ($prevTag) { "$prevTag..HEAD" } else { "HEAD" }
    $commits = @(git -c i18n.logOutputEncoding=UTF-8 log $range --no-merges --pretty=format:"%s" |
        Where-Object { $_ -and $_ -notmatch '^release:\s*v?\d+\.\d+\.\d+\s*$' })
    if ($LASTEXITCODE -ne 0) {
        throw "Nie udalo sie odczytac historii commitow dla zakresu $range."
    }

    $added = New-Object System.Collections.Generic.List[string]
    $fixed = New-Object System.Collections.Generic.List[string]
    $changed = New-Object System.Collections.Generic.List[string]

    foreach ($msg in $commits) {
        $line = $msg.Trim()
        if (-not $line) { continue }
        if ($line -match '^feat(?:\([^)]*\))?:\s*(.+)$') {
            $added.Add("- " + $Matches[1].Trim())
        } elseif ($line -match '^fix(?:\([^)]*\))?:\s*(.+)$') {
            $fixed.Add("- " + $Matches[1].Trim())
        } elseif ($line -match '^(?:build|chore|ci|docs|perf|refactor|style|test|revert)(?:\([^)]*\))?:\s*(.+)$') {
            $changed.Add("- " + $Matches[1].Trim())
        } else {
            $changed.Add("- " + $line)
        }
    }

    $date = Get-Date -Format "yyyy-MM-dd"
    $entryLines = New-Object System.Collections.Generic.List[string]
    $entryLines.Add("## [$NewVer] - $date")
    $entryLines.Add("")

    if ($added.Count -gt 0) {
        $entryLines.Add("### Added")
        foreach ($item in $added) { $entryLines.Add($item) }
        $entryLines.Add("")
    }
    if ($fixed.Count -gt 0) {
        $entryLines.Add("### Fixed")
        foreach ($item in $fixed) { $entryLines.Add($item) }
        $entryLines.Add("")
    }
    if ($changed.Count -gt 0) {
        $entryLines.Add("### Changed")
        foreach ($item in $changed) { $entryLines.Add($item) }
        $entryLines.Add("")
    }
    if ($added.Count -eq 0 -and $fixed.Count -eq 0 -and $changed.Count -eq 0) {
        $entryLines.Add("### Changed")
        $entryLines.Add("- Maintenance release.")
        $entryLines.Add("")
    }

    $entry = ($entryLines -join "`n") + "`n"
    $clPath = Join-Path $RepoRoot "CHANGELOG.md"

    if (Test-Path $clPath) {
        $raw = [IO.File]::ReadAllText($clPath, [Text.Encoding]::UTF8)
        $eol = if ($raw.Contains("`r`n")) { "`r`n" } else { "`n" }
        $cl = ($raw.TrimStart([char]0xFEFF)) -replace "`r`n", "`n"

        $rxExisting = '(?ms)^## \[' + [regex]::Escape($NewVer) + '\][^\n]*(?:\n.*?)?(?=^## \[|\z)'
        if ($cl -match $rxExisting) {
            $cl = [regex]::Replace($cl, $rxExisting, { param($m) $entry })
            Write-Host "[OK] CHANGELOG.md (podmieniono sekcje $NewVer)" -ForegroundColor Green
        } elseif ($cl -match '(?m)^## \[') {
            $rxFirst = [regex]'(?m)^## \['
            $cl = $rxFirst.Replace($cl, { param($m) $entry + '## [' }, 1)
            Write-Host "[OK] CHANGELOG.md (dodano sekcje $NewVer, zakres: $range)" -ForegroundColor Green
        } elseif ($cl.Trim().Length -gt 0) {
            $cl = $cl.TrimEnd() + "`n`n" + $entry
            Write-Host "[OK] CHANGELOG.md (dopisano sekcje $NewVer, zakres: $range)" -ForegroundColor Green
        } else {
            $cl = "# Changelog`n`n" + $entry
            Write-Host "[OK] CHANGELOG.md (utworzono sekcje $NewVer)" -ForegroundColor Green
        }
        [IO.File]::WriteAllText($clPath, ($cl -replace "`n", $eol), $utf8)
    } else {
        $content = "# Changelog`n`n" + $entry
        [IO.File]::WriteAllText($clPath, ($content -replace "`n", "`r`n"), $utf8)
        Write-Host "[OK] CHANGELOG.md (utworzono nowy plik, zakres: $range)" -ForegroundColor Green
    }

    Write-Host "--- Podglad wpisu ---" -ForegroundColor DarkGray
    foreach ($l in $entryLines) { Write-Host $l -ForegroundColor DarkGray }
    Write-Host "---------------------" -ForegroundColor DarkGray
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

Write-Host "=== 3. Aktualizacja CHANGELOG.md ===" -ForegroundColor Cyan
Update-ChangelogFromCommits -RepoRoot $repoRoot -NewVer $ver

Write-Host "=== 4. cargo check ===" -ForegroundColor Cyan
cargo check -p client-gui
if ($LASTEXITCODE -ne 0) {
    throw "cargo check nie przeszedl - przerywam przed commitem."
}

$untracked = git ls-files --others --exclude-standard | Where-Object { $_ -notmatch '^\.vs/' -and $_ -ne 'CHANGELOG.md' }
if ($untracked) {
    Write-Host "Uwaga - nowe pliki poza gitem (nie trafia do commita):" -ForegroundColor Yellow
    $untracked | ForEach-Object { Write-Host "  $_" -ForegroundColor Yellow }
}

Write-Host "=== 5. Commit, tag $tag i push ===" -ForegroundColor Cyan
if (Test-Path (Join-Path $repoRoot "CHANGELOG.md")) {
    git add CHANGELOG.md
}
git add -u
git commit -m "release: $tag"
if ($LASTEXITCODE -ne 0) { throw "Commit nie przeszedl." }

git tag $tag
if ($LASTEXITCODE -ne 0) { throw "Blad tworzenia tagu $tag." }

git push origin main
if ($LASTEXITCODE -ne 0) { throw "Push na main nie przeszedl." }

git push origin $tag
if ($LASTEXITCODE -ne 0) { throw "Push tagu $tag nie przeszedl." }

Write-Host "`nGotowe! CHANGELOG.md zaktualizowany, GitHub Actions buduje release $tag." -ForegroundColor Green