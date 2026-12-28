param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$')]
    [string]$Version,

    [switch]$CommitAndTag,
    [switch]$Push
)

Set-Location "C:\Users\mrgan\Desktop\voice-app"
[Environment]::CurrentDirectory = (Get-Location).Path
[Console]::OutputEncoding = [Text.Encoding]::UTF8
$utf8 = New-Object System.Text.UTF8Encoding $false
$root = (Get-Location).Path

$targets = @(
    (Join-Path $root "Cargo.toml"),
    (Join-Path $root "crates\server\Cargo.toml"),
    (Join-Path $root "crates\client-gui\Cargo.toml"),
    (Join-Path $root "crates\client-gui\tauri.conf.json"),
    (Join-Path $root "crates\client-gui\src-tauri\tauri.conf.json")
) | Where-Object { Test-Path -LiteralPath $_ }

foreach ($path in $targets) {
    $bak = "$path.bak"
    if (-not (Test-Path -LiteralPath $bak)) {
        Copy-Item -LiteralPath $path -Destination $bak
    }

    $raw = [IO.File]::ReadAllText($path, [Text.Encoding]::UTF8)
    $updated = $raw

    if ($path.EndsWith("Cargo.toml")) {
        # Podmienia tylko pierwsze wystapienie version = "..." w sekcji [package] lub [workspace.package]
        $updated = [regex]::Replace(
            $updated,
            '(?m)^version\s*=\s*"[^"]+"',
            "version = `"$Version`"",
            1
        )
    } elseif ($path.EndsWith("tauri.conf.json")) {
        $updated = [regex]::Replace(
            $updated,
            '("version"\s*:\s*")[^"]+(")',
            "`${1}$Version`${2}",
            1
        )
    }

    if ($updated -ne $raw) {
        [IO.File]::WriteAllText($path, $updated, $utf8)
        Write-Host "[OK] $path -> $Version"
    } else {
        Write-Host "[SKIP] Brak dopasowania w: $path"
    }
}

# Szybka kontrola, czy gdzies nie zostaly stare wersje w plikach konfiguracyjnych
Select-String -Path (Join-Path $root "Cargo.toml"), (Join-Path $root "crates\*\Cargo.toml"), (Join-Path $root "crates\client-gui\**\*tauri.conf.json") -Pattern '^\s*"?version"?\s*[:=]'

if ($CommitAndTag) {
    git add -A
    git commit -m "chore: bump release to v$Version"
    git tag "v$Version"
    Write-Host "[OK] Utworzono commit i tag v$Version"

    if ($Push) {
        git push origin main
        git push origin "v$Version"
        Write-Host "[OK] Wypchnieto main i v$Version"
    }
}