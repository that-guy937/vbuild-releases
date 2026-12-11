@echo off
rem Builds VBuild. With no arguments this makes a release build; otherwise the
rem arguments go to cargo, e.g.  build.cmd test   or   build.cmd run --release
setlocal

rem Use the newest Visual Studio that really has the x64 C++ libraries. Without
rem this, Rust may pick a newer, partial install and fail to find msvcrt.lib.
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
set "VSDIR="
if exist "%VSWHERE%" for /f "usebackq delims=" %%i in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSDIR=%%i"
if defined VSDIR call "%VSDIR%\VC\Auxiliary\Build\vcvars64.bat" >nul 2>nul

where cargo >nul 2>nul
if errorlevel 1 if defined CARGO_HOME set "PATH=%CARGO_HOME%\bin;%PATH%"

cd /d "%~dp0"
if not "%~1"=="" (
    cargo %*
) else (
    cargo build --release || exit /b 1
    rem The program reads its version from this file beside it.
    copy /y vbuild.version target\release\ >nul
)
