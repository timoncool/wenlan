@echo off
setlocal
set "WENLAN_DATA_DIR=%~dp0studios-giga"
set "WENLAN_HOME=%~dp0home"
set "HF_HOME=%~dp0models"
set "PATH=%~dp0bin;%PATH%"
"%~dp0bin\wenlan.exe" %*
