param(
    [Parameter(Mandatory = $true)]
    [string]$Version,
    [string]$Message = ""
)

$ErrorActionPreference = "Stop"
$utf8 = New-Object System.Text.UTF8Encoding $false

$v = $Version.TrimStart('v', 'V')
$tag = "v$v"
if ($v -notmatch '^\d+\.\d+\.\d+(\.\d+)?(-[a-zA-Z0-9\.-]+)?$') {
    throw "Nieprawidlowy format wersji: '$Version'. Uzyj np. 0.4.18 lub 0.4.182"
}

Write-Host "=== Aktualizacja do $tag ===" -ForegroundColor Cyan

$branch = (git rev-parse --abbrev-ref HEAD 2>$null).Trim()
if ($branch -eq "HEAD" -or [string]::IsNullOrWhiteSpace($branch)) {
    git checkout -B main
}

# 1. Cargo.toml
$cPath = (Resolve-Path "Cargo.toml").Path
$cRaw = [IO.File]::ReadAllText($cPath, [Text.Encoding]::UTF8)
$cNew = $cRaw -replace '(?m)^version\s*=\s*"[^"]+"', "version = `"$v`""
if ($cNew -ne $cRaw -and $cNew.Length -gt 50) {
    [IO.File]::WriteAllText($cPath, $cNew, $utf8)
    Write-Host "[OK] Cargo.toml -> $v" -ForegroundColor Green
}

# 2. tauri.conf.json
$tPath = "crates\client-gui\tauri.conf.json"
if (Test-Path $tPath) {
    $tFull = (Resolve-Path $tPath).Path
    $tRaw = [IO.File]::ReadAllText($tFull, [Text.Encoding]::UTF8)
    if ($tRaw -match '"version"\s*:\s*"[^"]+"') {
        $tNew = $tRaw -replace '"version"\s*:\s*"[^"]+"', "`"version`": `"$v`""
        if ($tNew -ne $tRaw -and $tNew.Length -gt 50) {
            [IO.File]::WriteAllText($tFull, $tNew, $utf8)
            Write-Host "[OK] tauri.conf.json -> $v" -ForegroundColor Green
        }
    }
}

# 3. CHANGELOG.md (bez duplikatow)
$clPath = "CHANGELOG.md"
if (Test-Path $clPath) {
    $clFull = (Resolve-Path $clPath).Path
    $clRaw = [IO.File]::ReadAllText($clFull, [Text.Encoding]::UTF8)
    $clRaw = [regex]::Replace($clRaw, 'r+enderBottom\(\)', 'renderBottom()')

    $hasSection = [regex]::IsMatch($clRaw, "(?m)^##\s+\[?v?$([regex]::Escape($v))\]?(\s+-|\s*$)")
    if (-not $hasSection) {
        $date = Get-Date -Format "yyyy-MM-dd"
        $prevTag = (git describe --tags --abbrev=0 2>$null)
        if (-not [string]::IsNullOrWhiteSpace($Message)) {
            $body = ($Message -split '\r?\n' | ForEach-Object {
                $line = $_.Trim()
                if ($line -and -not $line.StartsWith("- ")) { "- $line" } else { $line }
            }) -join "`n"
        } elseif ($prevTag) {
            $body = (git log "$prevTag..HEAD" --pretty=format:"- %s") -join "`n"
        } else {
            $body = (git log -n 10 --pretty=format:"- %s") -join "`n"
        }
        if ([string]::IsNullOrWhiteSpace($body)) { $body = "- Release $tag" }

        $section = "## [$v] - $date`n`n### Changes`n$body`n`n"
        if ($clRaw -match "(?m)^##\s+") {
            $clNew = [regex]::Replace($clRaw, "(?m)(^##\s+)", "$section`$1", 1)
        } else {
            $clNew = $clRaw.TrimEnd() + "`n`n" + $section
        }
        [IO.File]::WriteAllText($clFull, $clNew, $utf8)
        Write-Host "[OK] CHANGELOG.md -> dodano sekcje [$v]" -ForegroundColor Green
    } else {
        [IO.File]::WriteAllText($clFull, $clRaw, $utf8)
        Write-Host "[INFO] CHANGELOG.md ma juz sekcje dla $v" -ForegroundColor DarkGray
    }
}

# 4. Commit wszystkiego + force push main i tagu
git add -A
$status = git status --porcelain
if ($status) {
    $commitMsg = if ($Message) { "chore(release): $v - $Message" } else { "chore(release): bump version to $v" }
    git commit -m $commitMsg
}
git push --force origin main

$tagMsg = if ($Message) { "Release $tag`: $Message" } else { "Release $tag" }
git tag -fa $tag -m $tagMsg
git push origin $tag --force

# 5. Opcjonalna synchronizacja notatek GitHub Release z CHANGELOG.md
if (Get-Command gh -ErrorAction SilentlyContinue) {
    try {
        $notesOut = Join-Path $env:TEMP "squadtalk-$tag-notes.md"
        $clText = [IO.File]::ReadAllText((Resolve-Path "CHANGELOG.md").Path, [Text.Encoding]::UTF8)
        $m = [regex]::Match($clText, "(?ms)^##\s+\[?v?$([regex]::Escape($v))\]?.*?(?=^##\s+|\z)")
        if ($m.Success) {
            [IO.File]::WriteAllText($notesOut, $m.Value.Trim(), $utf8)
            gh release edit $tag --notes-file $notesOut 2>$null
            Write-Host "[OK] Zsynchronizowano notatki GitHub Release dla $tag" -ForegroundColor Green
        }
    } catch {
        Write-Host "[WARN] Pominieto synchronizacje Release przez gh: $_" -ForegroundColor Yellow
    }
}

Write-Host "`n[SUKCES] Wypchnieto $tag" -ForegroundColor Green
