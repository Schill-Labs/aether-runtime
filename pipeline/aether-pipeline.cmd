@echo off
setlocal
if exist "%~dp0..\.venv312\Scripts\python.exe" (
    "%~dp0..\.venv312\Scripts\python.exe" "%~dp0aether_pipeline.py" %*
) else if exist "%~dp0..\..\.venv312\Scripts\python.exe" (
    "%~dp0..\..\.venv312\Scripts\python.exe" "%~dp0aether_pipeline.py" %*
) else (
    python "%~dp0aether_pipeline.py" %*
)
exit /b %errorlevel%
