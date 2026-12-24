; Updates install over the previous version. Versions up to 0.7 left the libraries of the
; Python engine in this folder.
!macro NSIS_HOOK_PREINSTALL
  RMDir /r "$INSTDIR\engine\_internal"
!macroend
