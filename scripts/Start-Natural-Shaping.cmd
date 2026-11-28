@echo off
setlocal
if exist "%~dp0photocraft-cli.exe" goto launch
"%~dp0natural-shaping-core.exe" photocraft-bundle --bundle "%~dp0." install
if errorlevel 2 goto failed
if errorlevel 1 exit /b 1
:launch
call "%~dp0Launch-Natural-Shaping.cmd" %*
exit /b %ERRORLEVEL%
:failed
if "%~1"=="" pause
exit /b 2
