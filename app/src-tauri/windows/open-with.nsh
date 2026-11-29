; "Open with Siderea Show" for FITS and XISF files, and nothing more (SIDSHOW-16).
;
; Tauri's own `fileAssociations` would write the default value of `HKCR\.fits` (macro APP_ASSOCIATE of the Tauri template) and make
; Siderea Show the app that opens a double click, which takes the double click away from Siril or PixInsight (see docs/opening.md).
; So the installer does not use `fileAssociations` on Windows. This hook registers the app as one candidate of the "Open with"
; list instead:
;
;   Software\Classes\.<ext>\OpenWithProgids   value SidereaShow.<ext> (empty string; names the ProgID below)
;   Software\Classes\SidereaShow.<ext>         the ProgID: icon and the command that opens a file
;   Software\Classes\Applications\<exe>        the same for the "Open with > Choose another app" dialog
;
; The root is HKCU for a per-user install and HKLM for a per-machine one (SHCTX, as in the rest of the Tauri installer). The default
; value of `.<ext>` is never read or written. The uninstaller removes exactly what is written here.
; Hook names and the macros used (UPDATEFILEASSOC, MAINBINARYNAME, PRODUCTNAME) are those of the Tauri 2 NSIS template (checked in
; tauri-bundler 2.10.6, the version tauri-cli 2.12.6 uses, and 2.11.0).

!define SIDEREASHOW_PROGID "SidereaShow"

!macro SIDEREASHOW_OPENWITH_ADD EXT TYPENAME
  WriteRegStr SHCTX "Software\Classes\.${EXT}\OpenWithProgids" "${SIDEREASHOW_PROGID}.${EXT}" ""
  WriteRegStr SHCTX "Software\Classes\${SIDEREASHOW_PROGID}.${EXT}" "" "${TYPENAME}"
  WriteRegStr SHCTX "Software\Classes\${SIDEREASHOW_PROGID}.${EXT}\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr SHCTX "Software\Classes\${SIDEREASHOW_PROGID}.${EXT}\shell\open" "" "Open with ${PRODUCTNAME}"
  WriteRegStr SHCTX "Software\Classes\${SIDEREASHOW_PROGID}.${EXT}\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  WriteRegStr SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe\SupportedTypes" ".${EXT}" ""
!macroend

!macro SIDEREASHOW_OPENWITH_REMOVE EXT
  DeleteRegValue SHCTX "Software\Classes\.${EXT}\OpenWithProgids" "${SIDEREASHOW_PROGID}.${EXT}"
  DeleteRegKey SHCTX "Software\Classes\${SIDEREASHOW_PROGID}.${EXT}"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  WriteRegStr SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe" "FriendlyAppName" "${PRODUCTNAME}"
  WriteRegStr SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
  !insertmacro SIDEREASHOW_OPENWITH_ADD "fit" "FITS image"
  !insertmacro SIDEREASHOW_OPENWITH_ADD "fits" "FITS image"
  !insertmacro SIDEREASHOW_OPENWITH_ADD "fts" "FITS image"
  !insertmacro SIDEREASHOW_OPENWITH_ADD "fz" "FITS image"
  !insertmacro SIDEREASHOW_OPENWITH_ADD "xisf" "XISF image"
  ; Explorer reads the associations again, so the "Open with" list is right without a new sign-in.
  !insertmacro UPDATEFILEASSOC
!macroend

; After the files are gone, not before: the template asks to close a running app first, and an uninstall that is declined there must
; leave the entries in place for the app that stays installed.
!macro NSIS_HOOK_POSTUNINSTALL
  !insertmacro SIDEREASHOW_OPENWITH_REMOVE "fit"
  !insertmacro SIDEREASHOW_OPENWITH_REMOVE "fits"
  !insertmacro SIDEREASHOW_OPENWITH_REMOVE "fts"
  !insertmacro SIDEREASHOW_OPENWITH_REMOVE "fz"
  !insertmacro SIDEREASHOW_OPENWITH_REMOVE "xisf"
  DeleteRegKey SHCTX "Software\Classes\Applications\${MAINBINARYNAME}.exe"
  !insertmacro UPDATEFILEASSOC
!macroend
