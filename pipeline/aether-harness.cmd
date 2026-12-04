@echo off
setlocal
if exist "%~dp0..\.venv312\Scripts\python.exe" (
    "%~dp0..\.venv312\Scripts\python.exe" "%~dp0harness\aether_harness.py" %*
) else if exist "%~dp0..\..\.venv312\Scripts\python.exe" (
    "%~dp0..\..\.venv312\Scripts\python.exe" "%~dp0harness\aether_harness.py" %*
) else (
    python "%~dp0harness\aether_harness.py" %*
)
exit /b %errorlevel%
