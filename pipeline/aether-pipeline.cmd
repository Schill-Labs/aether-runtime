@echo off
setlocal
if exist "%~dp0..\.venv312\Scripts\python.exe" (
    "%~dp0..\.venv312\Scripts\python.exe" "%~dp0aether_pipeline.py" %*
    exit /b %errorlevel%
)
if exist "%~dp0..\..\.venv312\Scripts\python.exe" (
    "%~dp0..\..\.venv312\Scripts\python.exe" "%~dp0aether_pipeline.py" %*
    exit /b %errorlevel%
)
where python >nul 2>&1
if %errorlevel%==0 (
    python "%~dp0aether_pipeline.py" %*
    exit /b %errorlevel%
)
where py >nul 2>&1
if %errorlevel%==0 (
    py -3 "%~dp0aether_pipeline.py" %*
    exit /b %errorlevel%
)
echo [aether-pipeline] Error: Python 3 not found on PATH. Install Python 3.12+ from https://www.python.org/downloads/
exit /b 1
