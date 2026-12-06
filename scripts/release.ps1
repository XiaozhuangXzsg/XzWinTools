param(
    [Parameter(Mandatory = $true)]
    [ValidatePattern('^\d+\.\d+\.\d+(-[0-9A-Za-z.-]+)?$')]
    [string]$Version,
    [switch]$Offline,
    [switch]$Tag,
    [switch]$Push
)

$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

    # 1. 校验 CHANGELOG.md 是否已写入该版本条目
    $ChangelogPath = Join-Path $RepoRoot "CHANGELOG.md"
    $ChangelogText = Get-Content -Raw $ChangelogPath -Encoding UTF8
    if ($ChangelogText -notmatch "(?m)^## \[$([regex]::Escape($Version))\]") {
        throw "CHANGELOG.md 缺少 `## [$Version]` 更新日志段落，请先补充后再发版。"
    }

    # 2. 同步 Cargo.toml 与 packaging/installer.iss 版本号
    $CargoPath = Join-Path $RepoRoot "Cargo.toml"
    $CargoText = Get-Content -Raw $CargoPath -Encoding UTF8
    $UpdatedCargo = [regex]::Replace(
        $CargoText,
        '(?m)^version\s*=\s*"[^"]+"',
        "version = `"$Version`"",
        1
    )
    Set-Content -LiteralPath $CargoPath -Value $UpdatedCargo -Encoding UTF8 -NoNewline

    $IssPath = Join-Path $RepoRoot "packaging\installer.iss"
    $IssText = Get-Content -Raw $IssPath -Encoding UTF8
    $UpdatedIss = [regex]::Replace(
        $IssText,
        '(?m)^#define\s+MyAppVersion\s+"[^"]+"',
        "#define MyAppVersion `"$Version`"",
        1
    )
    Set-Content -LiteralPath $IssPath -Value $UpdatedIss -Encoding UTF8 -NoNewline

    Write-Host "==> 已同步版本号为 v$Version，开始运行质量门禁..." -ForegroundColor Cyan
    $offlineFlag = if ($Offline) { @("--offline") } else { @() }

    & cargo @offlineFlag fmt --check
    if ($LASTEXITCODE -ne 0) { throw "cargo fmt --check 失败" }

    & cargo clippy @offlineFlag --workspace --all-targets -- -D warnings
    if ($LASTEXITCODE -ne 0) { throw "cargo clippy 失败" }

    & cargo test --workspace @offlineFlag
    if ($LASTEXITCODE -ne 0) { throw "cargo test 失败" }

    # 3. 执行安装包 + 便携包打包
    & (Join-Path $PSScriptRoot "build-release.ps1") -Version $Version -Offline:$Offline

    if ($Tag) {
        & git tag -a "v$Version" -m "Release v$Version"
        if ($LASTEXITCODE -ne 0) { throw "git tag v$Version 失败" }
    }

    if ($Push) {
        & git push origin HEAD --tags
        if ($LASTEXITCODE -ne 0) { throw "git push 失败" }
    } else {
        Write-Host ""
        Write-Host "下一步发版命令（确认无误后执行，GitHub Actions 将自动发布 Release）：" -ForegroundColor Yellow
        Write-Host "  git add -A; git commit -m `"chore(release): v$Version`"; git tag -a v$Version -m `"Release v$Version`"; git push origin main --tags"
    }
}
finally {
    Pop-Location
}
