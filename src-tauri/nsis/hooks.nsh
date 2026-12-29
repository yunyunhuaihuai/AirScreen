!macro NSIS_HOOK_PREINSTALL
  RMDir /r "$TEMP\airscreen-upgrade-backup"
  IfFileExists "$INSTDIR\core\config\*.*" 0 +3
    CreateDirectory "$TEMP\airscreen-upgrade-backup\config"
    CopyFiles /SILENT "$INSTDIR\core\config\*.*" "$TEMP\airscreen-upgrade-backup\config"
  IfFileExists "$INSTDIR\data\*.*" 0 +3
    CreateDirectory "$TEMP\airscreen-upgrade-backup\data"
    CopyFiles /SILENT "$INSTDIR\data\*.*" "$TEMP\airscreen-upgrade-backup\data"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  IfFileExists "$TEMP\airscreen-upgrade-backup\config\*.*" 0 +3
    CreateDirectory "$INSTDIR\core\config"
    CopyFiles /SILENT "$TEMP\airscreen-upgrade-backup\config\*.*" "$INSTDIR\core\config"
  IfFileExists "$TEMP\airscreen-upgrade-backup\data\*.*" 0 +3
    CreateDirectory "$INSTDIR\data"
    CopyFiles /SILENT "$TEMP\airscreen-upgrade-backup\data\*.*" "$INSTDIR\data"
  RMDir /r "$TEMP\airscreen-upgrade-backup"
!macroend
