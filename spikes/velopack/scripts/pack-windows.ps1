# Windows（x64）用の Velopack のパッケージを作る（#228 の試作）。
#
# cargo build --release → vpk pack → Setup.exe とポータブル版（Portable.zip）。
# 署名の環境変数が無ければ、署名なしで作る。
#
# 環境変数:
#   VERSION                     必須。パッケージの版（例: 0.0.1）
#   OUTPUT_DIR                  出力先（既定: spikes/velopack/out/releases）
#   CHANNEL                     Velopack のチャンネル（既定: win）
#   PREVIOUS_REPO               前の版を取ってくる GitHub のリポジトリ（owner/name）。
#                               指定すると、その最新の Release を OUTPUT_DIR に取ってきて差分を作る
#   GITHUB_TOKEN                PREVIOUS_REPO から取るときのトークン（任意）
#   TELL_UPDATE_REPO            アプリが更新を取るリポジトリ（owner/name。既定: pkshimizu/tell）
#   TELL_UPDATE_SOURCE          アプリの更新の取得元（http / github。既定: http）
#   WINDOWS_PFX_PATH            署名に使うコード署名証明書（.pfx）のパス（任意。無ければ署名しない）
#   WINDOWS_PFX_PASSWORD        .pfx のパスワード
#   WINDOWS_TIMESTAMP_URL       タイムスタンプのサーバー（既定: http://timestamp.digicert.com）
#   VPK                         vpk のコマンド（既定: vpk）
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest

function Invoke-Checked {
  param([string]$Command, [string[]]$Arguments)
  & $Command @Arguments
  if ($LASTEXITCODE -ne 0) {
    throw "$Command が失敗しました（終了コード $LASTEXITCODE）"
  }
}

if (-not $env:VERSION) {
  throw 'VERSION を指定してください（例: $env:VERSION = "0.0.1"）'
}

$Version = $env:VERSION
# workflow の入力から来る値は、使う前に形を確かめる。
if ($Version -cnotmatch '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$') {
  throw "VERSION は 1.2.3 や 1.2.3-beta.1 の形にしてください: $Version"
}
if ($env:PREVIOUS_REPO -and $env:PREVIOUS_REPO -cnotmatch '^[A-Za-z0-9_.-]+/[A-Za-z0-9_.-]+$') {
  throw "PREVIOUS_REPO は owner/name の形にしてください: $($env:PREVIOUS_REPO)"
}
$SpikeDir = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$RepoRoot = (Resolve-Path (Join-Path $SpikeDir '../..')).Path
$OutputDir = if ($env:OUTPUT_DIR) { $env:OUTPUT_DIR } else { Join-Path $SpikeDir 'out/releases' }
$Channel = if ($env:CHANNEL) { $env:CHANNEL } else { 'win' }
$Vpk = if ($env:VPK) { $env:VPK } else { 'vpk' }
$PackId = 'tell'
$AppName = 'tell'
$Target = 'x86_64-pc-windows-msvc'
$PublishDir = Join-Path $SpikeDir 'out/stage-windows'

Write-Host "==> ビルド（$Target）"
# 更新の取得元はビルドのときに埋め込む（src/update.rs の option_env!）。
Write-Host "更新の取得元: TELL_UPDATE_SOURCE=$($env:TELL_UPDATE_SOURCE) TELL_UPDATE_REPO=$($env:TELL_UPDATE_REPO)"
Invoke-Checked 'cargo' @('build', '--release', '--locked', '--manifest-path', (Join-Path $SpikeDir 'Cargo.toml'), '--target', $Target)

Write-Host '==> 配布するファイルをそろえる'
if (Test-Path $PublishDir) {
  Remove-Item -Recurse -Force $PublishDir
}
New-Item -ItemType Directory -Force -Path $PublishDir | Out-Null
Copy-Item (Join-Path $SpikeDir "target/$Target/release/$AppName.exe") (Join-Path $PublishDir "$AppName.exe")
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

if ($env:PREVIOUS_REPO) {
  Write-Host "==> 前の版を取ってくる（$($env:PREVIOUS_REPO)）"
  $DownloadArgs = @('download', 'github', '--repoUrl', "https://github.com/$($env:PREVIOUS_REPO)", '--channel', $Channel, '--outputDir', $OutputDir)
  if ($env:GITHUB_TOKEN) {
    $DownloadArgs += @('--token', $env:GITHUB_TOKEN)
  }
  Invoke-Checked $Vpk $DownloadArgs
}

$PackArgs = @(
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
if ($env:WINDOWS_PFX_PATH) {
  if (-not $env:WINDOWS_PFX_PASSWORD) {
    throw 'WINDOWS_PFX_PATH を指定したときは WINDOWS_PFX_PASSWORD も指定してください'
  }
  # --signParams は 1 つの文字列で渡すので、" が入ると引数が壊れる。
  if ($env:WINDOWS_PFX_PASSWORD.Contains('"') -or $env:WINDOWS_PFX_PATH.Contains('"')) {
    throw 'WINDOWS_PFX_PATH / WINDOWS_PFX_PASSWORD に " を含められません（--signParams の引数が壊れるため）'
  }
  $TimestampUrl = if ($env:WINDOWS_TIMESTAMP_URL) { $env:WINDOWS_TIMESTAMP_URL } else { 'http://timestamp.digicert.com' }
  Write-Host '==> 署名する（signtool）'
  # --signParams は Windows の vpk にだけある（signtool.exe に渡す引数）。
  $SignParams = "/fd sha256 /td sha256 /tr $TimestampUrl /f `"$($env:WINDOWS_PFX_PATH)`" /p `"$($env:WINDOWS_PFX_PASSWORD)`""
  $PackArgs += @('--signParams', $SignParams)
} else {
  Write-Host '::warning::WINDOWS_PFX_PATH が無いため、署名しません'
}

Write-Host '==> vpk pack'
Invoke-Checked $Vpk $PackArgs

Write-Host '==> できたもの'
Get-ChildItem $OutputDir | Format-Table Name, Length

# 期待する成果物がそろっているかを確かめる（無ければ失敗させる）。
# ファイル名は vpk が決めるので、vpk が書く assets.{channel}.json から読む。
$AssetsPath = Join-Path $OutputDir "assets.$Channel.json"
foreach ($Path in @($AssetsPath, (Join-Path $OutputDir "releases.$Channel.json"))) {
  if (-not (Test-Path -PathType Leaf $Path)) {
    throw "$Path ができていません"
  }
}
$Assets = Get-Content -Raw -Encoding utf8 $AssetsPath | ConvertFrom-Json
foreach ($Type in @('Installer', 'Portable', 'Full')) {
  $Asset = @($Assets | Where-Object { $_.Type -eq $Type })
  if ($Asset.Count -eq 0) {
    throw "assets.$Channel.json に $Type がありません"
  }
  foreach ($Item in $Asset) {
    $Path = Join-Path $OutputDir $Item.RelativeFileName
    if (-not (Test-Path -PathType Leaf $Path)) {
      throw "$Path ができていません"
    }
  }
}
