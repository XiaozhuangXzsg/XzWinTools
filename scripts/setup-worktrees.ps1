param(
    [string]$CoreWorktreePath = "D:\Project\XzWinTools-core"
)

$ErrorActionPreference = "Stop"

if (-not (Test-Path ".git")) {
    Write-Error "请在 d:\Project\XzWinTools 仓库根目录运行此脚本。"
}

$hasCommit = git rev-parse --verify HEAD 2>$null
if (-not $hasCommit) {
    Write-Error "main 分支尚无提交记录，请先提交 Phase 0 初始 commit 后再创建并行 Worktree。"
}

# 创建 feat/core 独立 Worktree 给 Codex
if (Test-Path $CoreWorktreePath) {
    Write-Host "已存在 core worktree: $CoreWorktreePath" -ForegroundColor Yellow
} else {
    $coreBranchExists = git branch --list "feat/core"
    if ($coreBranchExists) {
        git worktree add $CoreWorktreePath feat/core
    } else {
        git worktree add -b feat/core $CoreWorktreePath main
    }
    Write-Host "已创建 Codex 专用 core worktree: $CoreWorktreePath (branch: feat/core)" -ForegroundColor Green
}

# 创建 feat/ui 分支给 Antigravity
$uiBranchExists = git branch --list "feat/ui"
if (-not $uiBranchExists) {
    git checkout -b feat/ui
    Write-Host "已切换到 Antigravity 专用分支: feat/ui" -ForegroundColor Green
} else {
    Write-Host "分支 feat/ui 已存在，当前分支: $(git branch --show-current)" -ForegroundColor Cyan
}

Write-Host ""
Write-Host "下一步（Pebrel + Codex 联动推荐命令）：" -ForegroundColor Cyan
Write-Host "1. 在 Pebrel 中新建窗格进入 $CoreWorktreePath"
Write-Host "2. 启动轻量/主力 Codex（Plus 省额度模式）："
Write-Host "   codex -m gpt-6.2-sol -c model_reasoning_effort=`"medium`""
Write-Host "3. Antigravity 可通过下面命令向 Codex 派发 docs/HANDOFF.md："
Write-Host "   pebrel agent list"
Write-Host "   pebrel agent paste codex --from-file docs/HANDOFF.md --wait"
