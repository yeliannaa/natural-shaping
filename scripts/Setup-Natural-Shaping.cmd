@echo off
setlocal
"%~dp0natural-shaping-core.exe" photocraft-bundle --bundle "%~dp0." install %*
set "NS_SETUP_RESULT=%ERRORLEVEL%"
if "%~1"=="" pause
exit /b %NS_SETUP_RESULT%
