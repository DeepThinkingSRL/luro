@echo off
setlocal
pushd "%~dp0..\.." || exit /b 1
if exist "target\debug\luro.exe" (
    "target\debug\luro.exe" play examples/world3d/sanctuary/scenes/main.lscene
) else (
    cargo run --locked -p luro-cli -- play examples/world3d/sanctuary/scenes/main.lscene
)
set "result=%errorlevel%"
popd
if not "%result%"=="0" pause
exit /b %result%
