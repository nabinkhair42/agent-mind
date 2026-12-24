# Makes the Windows installer in <target folder>\windows. Needs Inno Setup 7 (iscc on the PATH).
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true # Stop when cargo or iscc fails. Needs PowerShell 7.4.
#Requires -Version 7.4
Set-Location "$PSScriptRoot\..\.."
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PWD\target" }

# Puts Microsoft's C runtime inside the programs, so nobody has to install it first.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --target x86_64-pc-windows-msvc -p agentmind-desktop -p agentmind-cli
$version = (cargo pkgid -p agentmind-desktop) -replace '.*[#@]'
$rust = "$(rustc --print sysroot)\share\doc\rust\COPYRIGHT-library.html"

iscc "/DVersion=$version" "/DPrograms=$target\x86_64-pc-windows-msvc\release" "/DRustNotice=$rust" "/O$target\windows" packaging\windows\agentmind.iss
