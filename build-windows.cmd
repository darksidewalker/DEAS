@echo off
REM Windows build: frontend + release binary + NSIS installer.
REM Output: artifacts\deas-windows-x86_64.exe or artifacts\deas-windows-arm64.exe, plus the installer.
REM --release stages a fresh Windows-only versioned release folder; Linux writes its own BUILD-MANIFEST.json.
REM Needs: Node.js, Rust (MSVC toolchain), Visual Studio Build Tools, WebView2 runtime.
REM Arguments (any order, composable): --arch x64|x86_64|arm64|aarch64, --bundle, --release.
REM --arch overrides host auto-detection; a triple different from the host cross-builds with cargo --target.
setlocal
set S=
pushd "%~dp0" || (endlocal & exit /b 1)

REM ---- parse arguments (any order, composable) ----
set "ARCH_ARG="
set "BUNDLE="
set "RELEASE="
:parse_args
if "%~1"=="" goto args_done
if /i "%~1"=="--bundle" (
  set "BUNDLE=1"
  shift
  goto parse_args
)
if /i "%~1"=="--release" (
  set "RELEASE=1"
  shift
  goto parse_args
)
if /i "%~1"=="--arch" (
  if "%~2"=="" goto arch_missing_value
  set "ARCH_ARG=%~2"
  shift
  shift
  goto parse_args
)
echo build-windows.cmd: unknown argument "%~1" 1>&2
goto usage_error
:arch_missing_value
echo build-windows.cmd: --arch requires a value 1>&2
:usage_error
echo usage: build-windows.cmd [--arch x64^|x86_64^|arm64^|aarch64] [--bundle] [--release] 1>&2
popd
endlocal
exit /b 1
:args_done

if defined RELEASE (call :preflight || goto build_error)

REM ---- resolve host and target architecture ----
call :detect_host_arch
set "ARCH="
if not defined ARCH_ARG goto use_host_arch
if /i "%ARCH_ARG%"=="x64" set "ARCH=x86_64"
if /i "%ARCH_ARG%"=="x86_64" set "ARCH=x86_64"
if /i "%ARCH_ARG%"=="arm64" set "ARCH=arm64"
if /i "%ARCH_ARG%"=="aarch64" set "ARCH=arm64"
if defined ARCH goto arch_resolved
echo build-windows.cmd: unknown architecture "%ARCH_ARG%" 1>&2
goto usage_error
:use_host_arch
set "ARCH=%HOST_ARCH%"
:arch_resolved

REM ---- map architecture to target triple and artifact names ----
if "%ARCH%"=="x86_64" (
  set "RUST_TARGET=x86_64-pc-windows-msvc"
  set "OUT_EXE=artifacts\deas-windows-x86_64.exe"
  set "INSTALLER_ARCH=x64"
  set "RELEASE_RAW_EXE=deas.exe"
) else (
  set "RUST_TARGET=aarch64-pc-windows-msvc"
  set "OUT_EXE=artifacts\deas-windows-arm64.exe"
  set "INSTALLER_ARCH=arm64"
  set "RELEASE_RAW_EXE=deas-windows-arm64.exe"
)

REM ---- cross-target only when --arch differs from the detected host ----
set "CARGO_TARGET_ARG="
set "TARGET_DIR=release"
if not defined ARCH_ARG goto native_build
if "%ARCH%"=="%HOST_ARCH%" goto native_build
set "CARGO_TARGET_ARG=--target %RUST_TARGET%"
set "TARGET_DIR=%RUST_TARGET%\release"
:native_build

if not defined CARGO_TARGET_DIR set "CARGO_TARGET_DIR=%CD%\src-tauri\target"
for %%I in ("%CARGO_TARGET_DIR%") do set "CARGO_TARGET_DIR=%%~fI"
if /i "%ARCH%"=="arm64" (call :ensure_arm64_clang || goto build_error)
if not exist node_modules (call npm ci || goto build_error)
call npm run build || goto build_error
cargo build --manifest-path src-tauri\Cargo.toml --locked --release %CARGO_TARGET_ARG% || goto build_error
if not exist artifacts mkdir artifacts
copy /y "%CARGO_TARGET_DIR%\%TARGET_DIR%\deas.exe" "%OUT_EXE%" >nul || goto build_error
if defined RELEASE (
  call :bundle || goto build_error
  call :release || goto build_error
) else if defined BUNDLE (
  call :bundle || goto build_error
)
echo built: %OUT_EXE%
popd
endlocal
exit /b 0

REM ---- LLVM/Clang lookup for Windows ARM64 (required by ring's aarch64 assembly) ----
:ensure_arm64_clang
where clang >nul 2>&1 && exit /b 0
set "LLVM_BIN="
set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%VSWHERE%" set "VSWHERE=%ProgramFiles%\Microsoft Visual Studio\Installer\vswhere.exe"
if exist "%VSWHERE%" (
  for /f "usebackq delims=" %%r in (`"%VSWHERE%" -all -products * -property installationPath 2^>nul`) do (
    call :try_llvm "%%r\VC\Tools\Llvm\ARM64\bin"
    call :try_llvm "%%r\VC\Tools\Llvm\x64\bin"
    call :try_llvm "%%r\VC\Tools\Llvm\bin"
  )
)
call :try_llvm "%ProgramFiles%\LLVM\bin"
if defined LLVM_BIN (
  set "PATH=%LLVM_BIN%;%PATH%"
  exit /b 0
)
echo build-windows.cmd: Windows ARM64 builds require clang on PATH ^(install Visual Studio's C++ Clang tools or LLVM^). 1>&2
exit /b 1

:try_llvm
if defined LLVM_BIN exit /b 0
if exist "%~1\clang.exe" set "LLVM_BIN=%~1"
exit /b 0

REM ---- host architecture detection ----
REM PROCESSOR_ARCHITEW6432 first, then PROCESSOR_ARCHITECTURE; emulated shells can
REM report AMD64, so fall back to the Rust host triple and then node's process.arch.
:detect_host_arch
set "HOST_ARCH="
if /i "%PROCESSOR_ARCHITEW6432%"=="ARM64" set "HOST_ARCH=arm64"
if defined HOST_ARCH exit /b 0
if /i "%PROCESSOR_ARCHITECTURE%"=="ARM64" set "HOST_ARCH=arm64"
if defined HOST_ARCH exit /b 0
set "HOST_TRIPLE="
for /f "tokens=1,2 delims=: " %%a in ('rustc -vV 2^>nul') do if /i "%%a"=="host" set "HOST_TRIPLE=%%b"
if /i "%HOST_TRIPLE%"=="aarch64-pc-windows-msvc" set "HOST_ARCH=arm64"
if defined HOST_ARCH exit /b 0
set "NODE_ARCH="
for /f "delims=" %%a in ('node -p "process.arch" 2^>nul') do set "NODE_ARCH=%%a"
if /i "%NODE_ARCH%"=="arm64" set "HOST_ARCH=arm64"
if defined HOST_ARCH exit /b 0
set "HOST_ARCH=x86_64"
exit /b 0

:preflight
git rev-parse --is-inside-work-tree >nul 2>&1 || exit /b 1
for /f "delims=" %%f in ('git status --porcelain --untracked-files^=all') do (
  echo release requires a clean tracked and untracked source tree 1>&2
  exit /b 1
)
set V=
for /f %%v in ('node -p "require(\"./package.json\").version"') do set V=%%v
if "%V%"=="" (
  echo release: could not read version from package.json 1>&2
  exit /b 1
)
set D=artifacts\releases\v%V%
if exist "%D%" (
  echo release destination already exists: %D% 1>&2
  exit /b 1
)
set STAGING=%D%.staging-%RANDOM%-%RANDOM%
if exist "%STAGING%" exit /b 1
mkdir "%STAGING%" || exit /b 1
set S=%STAGING%
exit /b 0

:bundle
if defined S (
  set BUILD_START=
  for /f %%t in ('powershell -NoProfile -Command "[DateTime]::UtcNow.ToFileTimeUtc()"') do set BUILD_START=%%t
  if not defined BUILD_START exit /b 1
)
call npx tauri build --bundles nsis %CARGO_TARGET_ARG% || exit /b 1
copy /y "%CARGO_TARGET_DIR%\%TARGET_DIR%\bundle\nsis\*_%INSTALLER_ARCH%-setup.exe" artifacts\ >nul || exit /b 1
exit /b 0

:release
copy /y "%CARGO_TARGET_DIR%\%TARGET_DIR%\deas.exe" "%S%\%RELEASE_RAW_EXE%" >nul || exit /b 1
powershell -NoProfile -Command "$ErrorActionPreference='Stop'; $files=@(Get-ChildItem -LiteralPath (Join-Path $env:CARGO_TARGET_DIR '%TARGET_DIR%\bundle\nsis') -Filter '*_%INSTALLER_ARCH%-setup.exe' -File | Where-Object { $_.LastWriteTimeUtc.ToFileTimeUtc() -ge %BUILD_START% }); if ($files.Count -ne 1) { throw 'release requires exactly one new Windows installer' }; Copy-Item -LiteralPath $files[0].FullName -Destination '%S%\DEAS_%V%_%INSTALLER_ARCH%-setup.exe'" || exit /b 1
powershell -NoProfile -Command "$ErrorActionPreference='Stop'; Compress-Archive -Path '%S%\%RELEASE_RAW_EXE%' -DestinationPath '%S%\DEAS_%V%_windows_%INSTALLER_ARCH%-portable.zip'" || exit /b 1
powershell -NoProfile -Command "$ErrorActionPreference='Stop'; $d='%S%\'; [IO.File]::WriteAllText($d+'SHA256SUMS', ((Get-ChildItem -File $d | %% { (Get-FileHash $_.FullName).Hash.ToLower()+'  '+$_.Name }) -join \"`n\")+\"`n\")" || exit /b 1
if exist "%D%" exit /b 1
REM Rename within the parent, never merge into an existing directory.
ren "%S%" "v%V%" || exit /b 1
set S=
echo release staged: %D%
exit /b 0

:build_error
if defined S rmdir /s /q "%S%"
popd
endlocal
exit /b 1