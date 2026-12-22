@echo off
setlocal
pushd "%~dp0..\.." || exit /b 1
if exist "target\debug\luro-editor.exe" (
    "target\debug\luro-editor.exe" examples/world3d/sanctuary/scenes/duel.lscene
) else (
    cargo run --locked -p luro-editor -- examples/world3d/sanctuary/scenes/duel.lscene
)
set "result=%errorlevel%"
popd
if not "%result%"=="0" pause
exit /b %result%
