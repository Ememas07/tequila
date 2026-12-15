@echo off
rem Opens the mods folder beside tequila.exe, creating it if needed.
rem Keep this file beside tequila.exe.
if exist "%~dp0game_scarlett_master.exe" (
  echo This is the game folder. Tequila never writes there.
  pause
  exit /b 1
)
if not exist "%~dp0mods\" mkdir "%~dp0mods"
explorer "%~dp0mods"
