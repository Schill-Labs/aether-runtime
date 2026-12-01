@echo off
powershell.exe -NoProfile -NonInteractive -ExecutionPolicy RemoteSigned -File "%~dp0run.ps1" %*
exit /b %ERRORLEVEL%
