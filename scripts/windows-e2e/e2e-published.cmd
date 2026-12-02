@echo off
rem Runs in the interactive session of the Windows VM (scripts/e2e-published.sh starts it with schtasks, because a
rem window cannot be made from an ssh session). Downloads TacoSetup.exe from GitHub Releases like a user does, runs it,
rem takes a picture of the window it opens, installs the editor workload, starts the editor once, uninstalls.
rem Result lines go to C:\taco\e2e-pub-result.txt; the last line is "done".
rem
rem %1 is the release: "preview" or "latest" (the stable release).
setlocal
set REL=%1
if "%REL%"=="" set REL=preview
if "%REL%"=="latest" (set URL=https://github.com/object-pl/taco-installer/releases/latest/download/TacoSetup.exe) else (set URL=https://github.com/object-pl/taco-installer/releases/download/%REL%/TacoSetup.exe)
set D=C:\taco\e2e-pub
set R=C:\taco\e2e-pub-root
set OUT=C:\taco\e2e-pub-result.txt
rem Own settings folder: the settings and the group of the user are not touched.
set TACO_CONFIG_DIR=C:\taco\e2e-pub-config
del %OUT% 2>nul
rmdir /s /q %D% 2>nul
rmdir /s /q %R% 2>nul
rmdir /s /q %TACO_CONFIG_DIR% 2>nul
mkdir %D%
mkdir %TACO_CONFIG_DIR%

powershell -NoProfile -Command "$ProgressPreference='SilentlyContinue'; Invoke-WebRequest -UseBasicParsing -Uri '%URL%' -OutFile '%D%\TacoSetup.exe'; $f=Get-Item '%D%\TacoSetup.exe'; 'downloaded ' + $f.Length + ' bytes from %URL%'; (Get-FileHash '%D%\TacoSetup.exe' -Algorithm SHA256).Hash.ToLower()" > %OUT% 2>&1
if not exist %D%\TacoSetup.exe (echo FAIL download >> %OUT% & echo done >> %OUT% & exit /b 1)

rem The bootstrapper with no options: the way a user starts it. It follows the channel it was built for.
start "" %D%\TacoSetup.exe --root %R%
powershell -NoProfile -Command "for ($i=0; $i -lt 90; $i++) { if (Get-Process taco-installer-window -ErrorAction SilentlyContinue) { break }; Start-Sleep -Seconds 1 }; if (Get-Process taco-installer-window -ErrorAction SilentlyContinue) { 'window started' } else { 'FAIL no window' }" >> %OUT% 2>&1
rem Let the window read the feed and draw the Installed and Available screens.
timeout /t 12 /nobreak >nul
powershell -NoProfile -ExecutionPolicy Bypass -File C:\taco\e2e-screenshot.ps1 -ProcessName taco-installer-window -Path C:\taco\e2e-pub-window.png >> %OUT% 2>&1
powershell -NoProfile -Command "Get-Process taco-installer-window -ErrorAction SilentlyContinue | Where-Object { $_.Path -like 'C:\taco\e2e-pub-root\installer\*' } | ForEach-Object { 'window from ' + $_.Path; $_.CloseMainWindow() | Out-Null }" >> %OUT% 2>&1
timeout /t 3 /nobreak >nul
powershell -NoProfile -Command "Get-Process taco-installer-window -ErrorAction SilentlyContinue | Where-Object { $_.Path -like 'C:\taco\e2e-pub-root\installer\*' } | Stop-Process -Force" >nul 2>&1

for /d %%V in (%R%\installer\*) do set INSTALLERDIR=%%V
echo installer dir=%INSTALLERDIR% >> %OUT%
%INSTALLERDIR%\taco-installer.exe --version >> %OUT% 2>&1
%INSTALLERDIR%\taco-installer.exe --root %R% --quiet install --workload editor > C:\taco\e2e-pub-install.txt 2>&1
echo install=%errorlevel% >> %OUT%
%INSTALLERDIR%\taco-installer.exe --root %R% list >> %OUT% 2>&1
timeout /t 5 /nobreak >nul
powershell -NoProfile -Command "Get-Process | Where-Object { $_.Path -like 'C:\taco\e2e-pub-root\packages\*' } | ForEach-Object { 'running ' + $_.ProcessName } | Add-Content C:\taco\e2e-pub-result.txt"
reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco /v DisplayVersion >> %OUT% 2>&1

for /d %%V in (%R%\packages\taco-editor\*) do set EDITORDIR=%%V
set TACO_EXIT_AFTER=40
"%EDITORDIR%\taco.exe" 2> C:\taco\e2e-pub-editor.txt
echo editor=%errorlevel% >> %OUT%

%INSTALLERDIR%\taco-installer.exe --root %R% uninstall --all >> %OUT% 2>&1
echo uninstall=%errorlevel% >> %OUT%
timeout /t 3 /nobreak >nul
powershell -NoProfile -Command "Get-Process | Where-Object { $_.Path -like 'C:\taco\e2e-pub-root\*' } | ForEach-Object { 'still running ' + $_.ProcessName } | Add-Content C:\taco\e2e-pub-result.txt"
reg query HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\Taco >nul 2>&1 && echo left over: Uninstall key >> %OUT%
if exist %R%\packages echo left over: %R%\packages >> %OUT%
echo done >> %OUT%
