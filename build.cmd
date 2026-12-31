@echo off
setlocal
pushd "%~dp0"
call npm.cmd run build || exit /b 1
call tools\cargo.cmd build --release --features custom-protocol --manifest-path src-tauri\Cargo.toml -j 6 || exit /b 1
for /f "delims=" %%v in ('node -p "require('./package.json').version"') do set "VER=%%v"
if "%VER%"=="" exit /b 1
copy /y src-tauri\target\release\novashell.exe "NovaShell-%VER%.exe" || exit /b 1
copy /y src-tauri\target\release\novashell.exe NovaShell.exe || exit /b 1
popd