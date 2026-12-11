!macro NSIS_HOOK_POSTINSTALL
    ; Tell Explorer to reload cached shell icons before the new app starts.
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0x1000, p 0, p 0)'
!macroend
