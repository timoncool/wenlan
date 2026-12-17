@echo off
setlocal
set "WENLAN_DATA_DIR=%~dp0studios-giga"
set "WENLAN_HOME=%~dp0home"
set "HF_HOME=%~dp0models"
set "PATH=%~dp0bin;%PATH%"
"%~dp0bin\wenlan-mcp.exe" --origin-url http://127.0.0.1:7878 %*
