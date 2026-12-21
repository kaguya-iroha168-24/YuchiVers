!macro NSIS_HOOK_POSTINSTALL
  ; Register custom .yui file icon & double-click association (currentUser / HKCU)
  WriteRegStr HKCU "Software\Classes\.yui" "" "YuchiVers.yui"
  WriteRegStr HKCU "Software\Classes\.yui" "Content Type" "application/x-yuchivers-project"
  WriteRegStr HKCU "Software\Classes\YuchiVers.yui" "" "YuchiVers Manga Project"
  WriteRegStr HKCU "Software\Classes\YuchiVers.yui\DefaultIcon" "" '"$INSTDIR\icons\yui-file.ico",0'
  WriteRegStr HKCU "Software\Classes\YuchiVers.yui\shell\open\command" "" '"$INSTDIR\YuchiVers.exe" "%1"'
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  DeleteRegKey HKCU "Software\Classes\YuchiVers.yui"
  DeleteRegKey HKCU "Software\Classes\.yui"
  System::Call 'shell32.dll::SHChangeNotify(i 0x08000000, i 0, i 0, i 0)'
!macroend
