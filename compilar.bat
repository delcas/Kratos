@echo off
rem Compila Kratos en Windows. Los requisitos estan en README.md.
setlocal
cd /d "%~dp0"
where cargo >nul 2>nul || (echo Falta Rust. Instalalo desde https://rustup.rs y abre otra terminal. & exit /b 1)
cargo build --release --locked || exit /b 1
echo.
echo Programas listos en target\release
set "NSIS=%ProgramFiles(x86)%\NSIS\makensis.exe"
if not exist "%NSIS%" (
  echo NSIS no esta instalado: se omite el instalador.
  exit /b 0
)
"%NSIS%" /V2 /INPUTCHARSET UTF8 instalador\kratos.nsi || exit /b 1
echo Instalador listo en instalador\Instalar-Kratos.exe
