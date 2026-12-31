@echo off
setlocal
pushd "%~dp0.."
if exist ".tools\cargo\bin\cargo.exe" set "CARGO_HOME=%CD%\.tools\cargo"
if exist ".tools\rustup" set "RUSTUP_HOME=%CD%\.tools\rustup"
if defined CARGO_HOME set "PATH=%CARGO_HOME%\bin;%PATH%"
for /f "usebackq tokens=*" %%v in (`"%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath`) do set "VSROOT=%%v"
if defined VSROOT call "%VSROOT%\VC\Auxiliary\Build\vcvars64.bat"
set "LIBS=%CD%\.tools\microsoft.windows.sdk.cpp.x64\c"
set "LIB=%LIBS%\um\x64;%LIBS%\ucrt\x64;%LIB%"
set "SDK=%CD%\.tools\microsoft.windows.sdk.cpp\c"
for /d %%d in ("%SDK%\bin\10.*") do set "PATH=%%d\x64;%PATH%"
for /d %%d in ("%SDK%\Include\10.*") do set "INCLUDE=%%d\ucrt;%%d\um;%%d\shared;%%d\winrt;%INCLUDE%"
call npx.cmd tauri build --bundles nsis %*
set "RESULT=%ERRORLEVEL%"
popd
exit /b %RESULT%
