@echo off
setlocal
"%~dp0natural-shaping-core.exe" photocraft-bundle --bundle "%~dp0." launch -- %*
set "NS_LAUNCH_RESULT=%ERRORLEVEL%"
if not "%NS_LAUNCH_RESULT%"=="0" if "%~1"=="" pause
exit /b %NS_LAUNCH_RESULT%
