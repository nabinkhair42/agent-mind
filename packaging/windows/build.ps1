# Makes the Windows installer in <target folder>\windows. Needs NSIS 3 (makensis on the PATH).
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true # Stop when cargo or makensis fails. Needs PowerShell 7.4.
#Requires -Version 7.4
Set-Location "$PSScriptRoot\..\.."
$target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PWD\target" }

sh packaging/licenses.sh # The sh of Git for Windows.
# Puts Microsoft's C runtime inside the programs, so nobody has to install it first.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
cargo build --release --locked --target x86_64-pc-windows-msvc -p agentmind-desktop -p agentmind-cli
$version = (cargo pkgid -p agentmind-desktop) -replace '.*[#@]'

$out = "$target\windows"
$app = "$out\AgentMind"
if (Test-Path $app) { Remove-Item -Recurse -Force $app }
New-Item -ItemType Directory "$app\claude-mod" | Out-Null
Copy-Item "$target\x86_64-pc-windows-msvc\release\agentmind-desktop.exe", "$target\x86_64-pc-windows-msvc\release\agentmind.exe" $app
Copy-Item -Recurse crates\messaging\claude-mod\.claude-plugin, crates\messaging\claude-mod\hooks, crates\messaging\claude-mod\skills "$app\claude-mod"
Copy-Item LICENSE, "$target\THIRD-PARTY-LICENSES.html", crates\desktop\fonts\*-OFL.txt, "$(rustc --print sysroot)\share\doc\rust\COPYRIGHT-library.html" $app
makensis /V2 /WX "/DVERSION=$version" "/DAPP=$app" "/DOUT=$out\AgentMind-$version-x64-setup.exe" packaging\windows\agentmind.nsi
