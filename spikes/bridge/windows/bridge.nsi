; Windows のブリッジ用インストーラーの試作（#226 / #209）。本番のコードではない。#223 で spikes/ ごと消す。
;
; Electron 版（electron-updater）が latest.yml から取ってきて、サイレント実行の引数
; （--updated /S --force-run）を付けて起動するインストーラー。次のことを順に行う。
;   1. 中に入れた Velopack の Setup.exe を --silent で実行し、Rust 版を %LocalAppData%\tell に入れる
;      （失敗したら Electron 版を残したまま終わる。--force-run が付いていれば Electron 版を起動し直す）
;   2. Electron 版（%LocalAppData%\Programs\tell）を、そのアンインストーラーでサイレントに消す。
;      設定フォルダ（%APPDATA%\tell）は消さない（--delete-app-data を付けない。tell は
;      deleteAppDataOnUninstall も指定していない）
;   3. --force-run が付いていれば、Rust 版を起動する
; 経過は %TEMP%\tell-bridge.log に追記する。
;
; ビルド（makensis 3.x。spikes/bridge/scripts/pack-windows.ps1 が呼ぶ）:
;   makensis -DVERSION=0.0.2 -DSETUP_EXE=path\to\tell-win-Setup.exe -DOUTFILE=path\to\out.exe bridge.nsi

Unicode true

!ifndef VERSION
  !error "-DVERSION=<版> を指定してください"
!endif
!ifndef SETUP_EXE
  !error "-DSETUP_EXE=<Velopack の Setup.exe のパス> を指定してください"
!endif
!ifndef OUTFILE
  !error "-DOUTFILE=<出力するファイルのパス> を指定してください"
!endif

!include LogicLib.nsh
!include FileFunc.nsh

; Electron 版（electron-builder の NSIS、one-click・ユーザーごと）の入れ先とアンインストーラー。
!define ELECTRON_DIR "$LOCALAPPDATA\Programs\tell"
!define ELECTRON_UNINSTALLER "Uninstall tell.exe"
!define ELECTRON_EXE "${ELECTRON_DIR}\tell.exe"
; Velopack が Rust 版を入れる先（packId = tell）。tell.exe はそこにある起動用の実行ファイル。
!define VELOPACK_EXE "$LOCALAPPDATA\tell\tell.exe"
!define LOG_FILE "$TEMP\tell-bridge.log"

Name "tell"
OutFile "${OUTFILE}"
!ifdef ICON
  Icon "${ICON}"
!endif
; 画面を出さない。管理者の権限も求めない（Electron 版も Velopack もユーザーごとに入れる）。
SilentInstall silent
RequestExecutionLevel user

Var Log
Var Params

!macro Log text
  FileWrite $Log "${text}$\r$\n"
!macroend

Section
  SetShellVarContext current
  ${GetParameters} $Params

  FileOpen $Log "${LOG_FILE}" a
  FileSeek $Log 0 END
  !insertmacro Log "== tell のブリッジ ${VERSION}"
  !insertmacro Log "引数: $Params"

  ; 1. Velopack の Setup.exe をサイレントで実行する（--silent は、入れたあとに起動しない）。
  InitPluginsDir
  File "/oname=$PLUGINSDIR\tell-Setup.exe" "${SETUP_EXE}"
  ClearErrors
  ExecWait '"$PLUGINSDIR\tell-Setup.exe" --silent' $0
  ${If} ${Errors}
    !insertmacro Log "Setup.exe を起動できませんでした。Electron 版は残します"
    Goto fail
  ${EndIf}
  !insertmacro Log "Setup.exe の終了コード: $0"
  ${If} $0 != 0
    !insertmacro Log "Setup.exe が失敗しました。Electron 版は残します"
    Goto fail
  ${EndIf}
  ${IfNot} ${FileExists} "${VELOPACK_EXE}"
    !insertmacro Log "${VELOPACK_EXE} がありません。Electron 版は残します"
    Goto fail
  ${EndIf}

  ; 2. Electron 版をサイレントで消す。
  ;    _?= を付けると、アンインストーラーが一時フォルダに自分を写さずにその場で動き、終わるまで待てる
  ;    （その代わり、アンインストーラー自身とフォルダは残るので、あとで消す）。
  ;    --keep-shortcuts: Velopack が先に作った同じ名前のショートカット（tell.lnk）を消させない。
  ${If} ${FileExists} "${ELECTRON_DIR}\${ELECTRON_UNINSTALLER}"
    ClearErrors
    ExecWait '"${ELECTRON_DIR}\${ELECTRON_UNINSTALLER}" /S /currentuser --keep-shortcuts _?=${ELECTRON_DIR}' $0
    ${If} ${Errors}
      !insertmacro Log "Electron 版のアンインストーラーを起動できませんでした"
    ${Else}
      !insertmacro Log "Electron 版のアンインストーラーの終了コード: $0"
      Delete "${ELECTRON_DIR}\${ELECTRON_UNINSTALLER}"
      RMDir "${ELECTRON_DIR}"
    ${EndIf}
  ${Else}
    !insertmacro Log "Electron 版が見つかりません（${ELECTRON_DIR}）。消すのを飛ばします"
  ${EndIf}

  ${If} ${FileExists} "$APPDATA\tell\*.*"
    !insertmacro Log "設定フォルダは残っています（$APPDATA\tell）"
  ${Else}
    !insertmacro Log "設定フォルダがありません（$APPDATA\tell）"
  ${EndIf}

  ; 3. electron-updater が --force-run を付けたとき（再起動して入れる）は、Rust 版を起動する。
  ClearErrors
  ${GetOptions} $Params "--force-run" $1
  ${IfNot} ${Errors}
    Exec '"${VELOPACK_EXE}"'
    !insertmacro Log "Rust 版を起動しました"
  ${EndIf}

  !insertmacro Log "完了"
  FileClose $Log
  Return

fail:
  ; electron-updater はインストーラーを起動したあとに Electron 版を終わらせるので、--force-run が
  ; 付いていれば、残した Electron 版を起動し直す（アプリが消えたように見えないようにする）。
  ClearErrors
  ${GetOptions} $Params "--force-run" $1
  ${IfNot} ${Errors}
  ${AndIf} ${FileExists} "${ELECTRON_EXE}"
    Exec '"${ELECTRON_EXE}"'
    !insertmacro Log "Electron 版を起動し直しました"
  ${EndIf}
  FileClose $Log
  SetErrorLevel 1
SectionEnd
