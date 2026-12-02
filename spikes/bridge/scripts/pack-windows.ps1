# Windows（x64）用の、ブリッジの試作のパッケージを作る（#226 / #209）。
#
# cargo build --release → vpk pack（Velopack の Setup.exe と更新用のファイル）
# → ブリッジ用インストーラー（windows/bridge.nsi。Setup.exe を中に入れる）→ Electron 版が読む更新情報。
# 更新情報は 2 通り作る（#209 で、どちらを Release に置くかで試し分ける）:
#   <OUTPUT_DIR>/latest.yml         ブリッジ用インストーラー（tell-{版}-bridge-win-setup.exe）を指す
#   <OUTPUT_DIR>/direct/latest.yml  Velopack の Setup.exe（tell-win-Setup.exe）をそのまま指す
# 署名はしない（今の Electron 版も Windows は署名していない）。
#
# 環境変数:
#   VERSION           必須。パッケージの版（例: 0.0.2）。Electron の試験版より大きくする
#   TELL_UPDATE_REPO  必須。Rust 版が Velopack の更新を取るリポジトリ（owner/name）
#   OUTPUT_DIR        出力先（既定: spikes/bridge/out/releases）
#   VPK               vpk のコマンド（既定: vpk）
#   MAKENSIS          makensis のコマンド（既定: makensis）
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-Checked {
  param([string]$Command, [string[]]$Arguments)
  & $Command @Arguments
  if ($LASTEXITCODE -ne 0) {
    throw "$Command が失敗しました（終了コード $LASTEXITCODE）"
  }
}

function Assert-File {
  param([string]$Path)
  if (-not (Test-Path -PathType Leaf $Path)) {
    throw "$Path ができていません"
  }
}

if (-not $env:VERSION) {
  throw 'VERSION を指定してください（例: $env:VERSION = "0.0.2"）'
}
if (-not $env:TELL_UPDATE_REPO) {
  throw 'TELL_UPDATE_REPO を指定してください（例: $env:TELL_UPDATE_REPO = "owner/tell-bridge-test"）'
}
$Version = $env:VERSION
# 使う前に形を確かめる。
if ($Version -cnotmatch '^[0-9]+\.[0-9]+\.[0-9]+$') {
  throw "VERSION は 1.2.3 の形にしてください: $Version"
}
if ($env:TELL_UPDATE_REPO -cnotmatch '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$') {
  throw "TELL_UPDATE_REPO は owner/name の形にしてください: $($env:TELL_UPDATE_REPO)"
}

$SpikeDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$RepoRoot = (Resolve-Path (Join-Path $SpikeDir '../..')).Path
$OutputDir = if ($env:OUTPUT_DIR) { $env:OUTPUT_DIR } else { Join-Path $SpikeDir 'out/releases' }
$Vpk = if ($env:VPK) { $env:VPK } else { 'vpk' }
$MakeNsis = if ($env:MAKENSIS) { $env:MAKENSIS } else { 'makensis' }
$Channel = 'win'
$PackId = 'tell'
$AppName = 'tell'
$Target = 'x86_64-pc-windows-msvc'
$PublishDir = Join-Path $SpikeDir 'out/stage-windows'
$SetupName = "$PackId-$Channel-Setup.exe"
$BridgeName = "$PackId-$Version-bridge-win-setup.exe"

Write-Host "==> ビルド（$Target、更新の取得元: $($env:TELL_UPDATE_REPO)）"
Invoke-Checked 'cargo' @('build', '--release', '--locked', '--manifest-path', (Join-Path $SpikeDir 'Cargo.toml'), '--target', $Target)

Write-Host '==> 配布するファイルをそろえる'
if (Test-Path $PublishDir) {
  Remove-Item -Recurse -Force $PublishDir
}
New-Item -ItemType Directory -Force -Path $PublishDir | Out-Null
Copy-Item (Join-Path $SpikeDir "target/$Target/release/$AppName.exe") (Join-Path $PublishDir "$AppName.exe")
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

Write-Host '==> vpk pack'
Invoke-Checked $Vpk @(
  'pack',
  '--packId', $PackId,
  '--packVersion', $Version,
  '--packDir', $PublishDir,
  '--packTitle', $AppName,
  '--mainExe', "$AppName.exe",
  '--icon', (Join-Path $RepoRoot 'build/icon.ico'),
  '--runtime', 'win-x64',
  '--channel', $Channel,
  '--outputDir', $OutputDir
)
$Setup = Join-Path $OutputDir $SetupName
# nupkg などのファイル名は vpk が決める（チャンネル名が付かないこともある）ので、
# vpk が書く assets.{channel}.json から読んで確かめる。
$AssetsPath = Join-Path $OutputDir "assets.$Channel.json"
foreach ($Path in @($Setup, $AssetsPath, (Join-Path $OutputDir "releases.$Channel.json"))) {
  Assert-File $Path
}
$Assets = Get-Content -Raw -Encoding utf8 $AssetsPath | ConvertFrom-Json
foreach ($Type in @('Installer', 'Full')) {
  $Asset = @($Assets | Where-Object { $_.Type -eq $Type })
  if ($Asset.Count -eq 0) {
    Get-ChildItem $OutputDir | Format-Table Name, Length
    throw "assets.$Channel.json に $Type がありません"
  }
  foreach ($Item in $Asset) {
    Assert-File (Join-Path $OutputDir $Item.RelativeFileName)
  }
}

Write-Host "==> ブリッジ用インストーラー（$BridgeName）"
$Bridge = Join-Path $OutputDir $BridgeName
Invoke-Checked $MakeNsis @(
  '-V2',
  "-DVERSION=$Version",
  "-DSETUP_EXE=$Setup",
  "-DOUTFILE=$Bridge",
  "-DICON=$(Join-Path $RepoRoot 'build/icon.ico')",
  (Join-Path $SpikeDir 'windows/bridge.nsi')
)
Assert-File $Bridge

Write-Host '==> latest.yml（ブリッジ用インストーラーを指す）'
$UpdateInfo = Join-Path $SpikeDir 'scripts/update-info.mjs'
Invoke-Checked 'node' @($UpdateInfo, 'win', $Version, $Bridge)
Assert-File (Join-Path $OutputDir 'latest.yml')

Write-Host '==> direct/latest.yml（Velopack の Setup.exe をそのまま指す）'
$DirectDir = Join-Path $OutputDir 'direct'
New-Item -ItemType Directory -Force -Path $DirectDir | Out-Null
Invoke-Checked 'node' @($UpdateInfo, 'win', $Version, $Setup, $DirectDir)
Assert-File (Join-Path $DirectDir 'latest.yml')

Write-Host '==> できたもの'
Get-ChildItem -Recurse $OutputDir | Format-Table FullName, Length
