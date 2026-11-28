@echo off
setlocal
if not defined NATURAL_SHAPING_DATA_DIR set "NATURAL_SHAPING_DATA_DIR=%~dp0..\natural-shaping-user-data"
for %%I in ("%NATURAL_SHAPING_DATA_DIR%") do set "PHOTOCRAFT_CONFIG_DIR=%%~fI"
set "NATURAL_SHAPING_CONFIG=%PHOTOCRAFT_CONFIG_DIR%\natural-shaping-settings.json"
for %%F in (photocraft.exe photocraft-cli.exe natural-shaping-core.exe) do (
    if not exist "%~dp0%%F" (
        echo Missing bundled file: %%F
        exit /b 2
    )
)
if not exist "%PHOTOCRAFT_CONFIG_DIR%\projects" mkdir "%PHOTOCRAFT_CONFIG_DIR%\projects"
if not exist "%PHOTOCRAFT_CONFIG_DIR%\projects" exit /b 2
start "" /d "%~dp0." "%~dp0photocraft.exe" --new-instance %*
