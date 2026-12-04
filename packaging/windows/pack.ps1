# Windows（x64）の tell.exe を Velopack のパッケージにする。
#
# cargo build --release で作った tell.exe を vpk pack で包み、インストーラー（tell-win-Setup.exe）・
# ポータブル版（tell-win-Portable.zip）・更新用のパッケージ（*.nupkg）・更新情報（releases.win.json）を作る。
# 署名はしない（#76 で対応する）。
#
# 使い方（PowerShell）:
#   cargo build --release --locked -p tell-app --target x86_64-pc-windows-msvc
#   $env:VERSION = '0.3.0'
#   ./packaging/windows/pack.ps1
#
# 環境変数:
#   VERSION      必須。パッケージの版。tell.exe に埋め込んだ版（ProductVersion）と同じでなければ失敗する
#   EXE_PATH     包む実行ファイル（既定: target/x86_64-pc-windows-msvc/release/tell.exe）
#   OUTPUT_DIR   出力先（既定: target/velopack/win）。前の版のパッケージがあれば差分も作る
#   BASE_URL     前の版の Release のダウンロードの URL
#                （例: https://github.com/pkshimizu/tell/releases/download/v0.3.0）。
#                指定すると、そこから前の版のパッケージを OUTPUT_DIR に取ってきて差分を作る
#   VPK          vpk のコマンド（既定: vpk。velopack クレートと同じ版にする）
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-Checked {
  param([string]$Command, [string[]]$Arguments)
  & $Command @Arguments
  if ($LASTEXITCODE -ne 0) {
    throw "$Command が失敗しました（終了コード ${LASTEXITCODE}）"
  }
}

if (-not $env:VERSION) {
  throw 'VERSION を指定してください（例: $env:VERSION = "0.3.0"）'
}
$Version = $env:VERSION
if ($Version -cnotmatch '^[0-9]+\.[0-9]+\.[0-9]+$') {
  throw "VERSION は 1.2.3 の形にしてください: $Version"
}
if ($env:BASE_URL -and $env:BASE_URL -cnotmatch '^https://[A-Za-z0-9_./-]+$') {
  throw "BASE_URL は https:// で始まる URL にしてください: $($env:BASE_URL)"
}

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$ExePath = if ($env:EXE_PATH) { $env:EXE_PATH } else { Join-Path $RepoRoot 'target/x86_64-pc-windows-msvc/release/tell.exe' }
$OutputDir = if ($env:OUTPUT_DIR) { $env:OUTPUT_DIR } else { Join-Path $RepoRoot 'target/velopack/win' }
$Vpk = if ($env:VPK) { $env:VPK } else { 'vpk' }
# Velopack の packId とチャンネル。.github/scripts/release-state.mjs の PACK_ID・CHANNELS と同じにする
$PackId = 'tell'
$Channel = 'win'
$AppName = 'tell'
$StageDir = Join-Path $RepoRoot 'target/velopack/stage-win'

if (-not (Test-Path -PathType Leaf $ExePath)) {
  throw "実行ファイルがありません: ${ExePath}（先に cargo build --release を実行する）"
}
# build.rs（winresource）が Cargo.toml の版を ProductVersion に埋め込む
$ProductVersion = (Get-Item $ExePath).VersionInfo.ProductVersion
if (-not $ProductVersion -or -not $ProductVersion.StartsWith($Version)) {
  throw "tell.exe の版（${ProductVersion}）が VERSION（${Version}）と違います"
}

Write-Host '==> 配布するファイルをそろえる'
if (Test-Path $StageDir) {
  Remove-Item -Recurse -Force $StageDir
}
New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
Copy-Item $ExePath (Join-Path $StageDir "$AppName.exe")
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

if ($env:BASE_URL) {
  Write-Host "==> 前の版のパッケージを取ってくる（$($env:BASE_URL)）"
  Invoke-Checked $Vpk @('download', 'http', '--url', $env:BASE_URL, '--channel', $Channel, '--outputDir', $OutputDir)
}

Write-Host '==> vpk pack'
Invoke-Checked $Vpk @(
  'pack',
  '--packId', $PackId,
  '--packVersion', $Version,
  '--packDir', $StageDir,
  '--packTitle', $AppName,
  '--mainExe', "$AppName.exe",
  '--icon', (Join-Path $RepoRoot 'assets/icon.ico'),
  '--runtime', 'win-x64',
  '--channel', $Channel,
  '--outputDir', $OutputDir
)

Write-Host "==> できたもの（${OutputDir}）"
Get-ChildItem $OutputDir | Format-Table Name, Length
