param(
    [string]$Version = "",
    [switch]$Offline
)

$ErrorActionPreference = "Stop"

$RepoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $RepoRoot
try {
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

    if ([string]::IsNullOrWhiteSpace($Version)) {
        $cargoToml = Get-Content -Raw (Join-Path $RepoRoot "Cargo.toml") -Encoding UTF8
        $m = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"([^"]+)"')
        if (-not $m.Success) {
            throw "无法从 Cargo.toml 解析 [workspace.package].version"
        }
        $Version = $m.Groups[1].Value
    }

    Write-Host "==> 构建 XzIsland Native v$Version Release..." -ForegroundColor Cyan
    $cargoArgs = @("build", "--release", "-p", "xz-app")
    if ($Offline) {
        $cargoArgs = @("build", "--offline", "--release", "-p", "xz-app")
    }
    & cargo @cargoArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build --release -p xz-app 失败 (exit=$LASTEXITCODE)"
    }

    $TargetRoot = if ([string]::IsNullOrWhiteSpace($env:CARGO_TARGET_DIR)) {
        Join-Path $RepoRoot "target"
    } else {
        $env:CARGO_TARGET_DIR
    }
    $ExeSource = Join-Path $TargetRoot "release\xz-island.exe"
    if (-not (Test-Path $ExeSource)) {
        throw "未找到编译产物: $ExeSource"
    }

    $DistRoot = Join-Path $RepoRoot "dist"
    $StageDir = Join-Path $DistRoot "XzIsland-v$Version-x64"
    $SetupName = "XzIsland-Setup-v$Version-x64"
    $SetupExe = Join-Path $DistRoot "$SetupName.exe"
    $PortableZip = Join-Path $DistRoot "XzIsland-Portable-v$Version-x64.zip"
    $ChecksumsFile = Join-Path $DistRoot "SHA256SUMS.txt"

    if (Test-Path $StageDir) {
        Remove-Item -LiteralPath $StageDir -Recurse -Force
    }
    New-Item -ItemType Directory -Path $StageDir -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $StageDir "data\lyrics") -Force | Out-Null
    New-Item -ItemType Directory -Path (Join-Path $StageDir "docs") -Force | Out-Null

    # 1. 主程序与自包含层级目录
    Copy-Item -LiteralPath $ExeSource -Destination (Join-Path $StageDir "xz-island.exe") -Force
    Copy-Item -Path (Join-Path $RepoRoot "packaging\bundle\plugins") -Destination $StageDir -Recurse -Force
    Copy-Item -Path (Join-Path $RepoRoot "packaging\bundle\ai") -Destination $StageDir -Recurse -Force
    if (Test-Path (Join-Path $RepoRoot "packaging\browser-companion")) {
        Copy-Item -Path (Join-Path $RepoRoot "packaging\browser-companion") -Destination $StageDir -Recurse -Force
    }

    foreach ($doc in @("LICENSE", "README.md", "CHANGELOG.md")) {
        $src = Join-Path $RepoRoot $doc
        if (Test-Path $src) {
            Copy-Item -LiteralPath $src -Destination (Join-Path $StageDir "docs\$doc") -Force
        }
    }

    # 2. 绿色便携压缩包
    if (Test-Path $PortableZip) {
        Remove-Item -LiteralPath $PortableZip -Force
    }
    Write-Host "==> 打包绿色便携版: $PortableZip" -ForegroundColor Cyan
    Compress-Archive -Path (Join-Path $StageDir "*") -DestinationPath $PortableZip -CompressionLevel Optimal

    # 3. 查找 Inno Setup 6 编译器并构建安装程序
    $IsccCandidates = @(
        (Get-Command iscc -ErrorAction SilentlyContinue | ForEach-Object { $_.Source }),
        "${env:LOCALAPPDATA}\Programs\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "${env:ProgramFiles}\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) }

    $IsccExe = $IsccCandidates | Select-Object -First 1
    if (-not $IsccExe) {
        throw "未找到 Inno Setup 6 (ISCC.exe)。请先执行: winget install --id JRSoftware.InnoSetup -e"
    }

    if (Test-Path $SetupExe) {
        Remove-Item -LiteralPath $SetupExe -Force
    }
    Write-Host "==> 编译 Inno Setup 安装包: $SetupExe (ISCC: $IsccExe)" -ForegroundColor Cyan
    $IssPath = Join-Path $RepoRoot "packaging\installer.iss"
    & $IsccExe "/DMyAppVersion=$Version" "/DStageDir=$StageDir" "/DOutputDir=$DistRoot" "/DOutputBaseName=$SetupName" $IssPath
    if ($LASTEXITCODE -ne 0) {
        throw "ISCC 编译安装包失败 (exit=$LASTEXITCODE)"
    }
    if (-not (Test-Path -LiteralPath $SetupExe)) {
        throw "发版强校验失败：未生成 Windows 安装包 $SetupExe"
    }
    $SetupSize = (Get-Item -LiteralPath $SetupExe).Length
    if ($SetupSize -lt 1048576) {
        throw "发版强校验失败：安装包体积异常 ($SetupSize bytes): $SetupExe"
    }

    # 4. 生成 SHA256SUMS.txt
    $SumLines = @()
    foreach ($artifact in @($SetupExe, $PortableZip)) {
        if (Test-Path $artifact) {
            $hash = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
            $leaf = Split-Path -Leaf $artifact
            $SumLines += "$hash  $leaf"
        }
    }
    Set-Content -LiteralPath $ChecksumsFile -Value $SumLines -Encoding UTF8

    Write-Host ""
    Write-Host "打包完成，产物清单：" -ForegroundColor Green
    Get-ChildItem -LiteralPath $DistRoot | Select-Object Name, Length | Format-Table -AutoSize
}
finally {
    Pop-Location
}
