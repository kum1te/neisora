# Prepare local link and runtime dependencies on a disposable x64 MSVC runner.
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:RUNNER_TEMP 'neisora-mpv'
New-Item -ItemType Directory -Force $root | Out-Null

function Get-VerifiedArchive($url, $name, $sha256) {
    $file = Join-Path $root $name
    curl.exe --fail --location --retry 3 --max-time 180 --output $file $url
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash $file -Algorithm SHA256).Hash -ne $sha256) {
        throw "Cannot verify $name"
    }
}

Get-VerifiedArchive 'https://github.com/shinchiro/mpv-winbuild-cmake/releases/download/20261210/mpv-dev-x86_64-20261210-git-afd386480c.7z' 'mpv.7z' '9f7cb0c52e4e1297aa5ab2e33fe59273b81646a8d93b9361042d8d4c875d3af5'
7z x -y "-o$root" "$root/mpv.7z" libmpv-2.dll
if ($LASTEXITCODE -ne 0) { throw 'Cannot extract libmpv' }

# The DLL imports the Vulkan loader even with null audio and video outputs.
Get-VerifiedArchive 'https://sdk.lunarg.com/sdk/download/1.4.363.0/windows/VulkanRT-X64-1.4.363.0-Components.zip' 'vulkan.zip' 'a25a927aa8b9f0371048f1861cf88ac3b9bc9b1fb332c42d897c8ab32695769a'
7z e -y "-o$root" "$root/vulkan.zip" 'VulkanRT-X64-1.4.363.0-Components/x64/vulkan-1.dll'
if ($LASTEXITCODE -ne 0) { throw 'Cannot extract Vulkan loader' }

# The archive supplies a GNU import library. Generate its MSVC equivalent.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$lib = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\lib.exe' | Select-Object -First 1
if (!$lib) { throw 'Missing MSVC librarian' }
$symbols = Select-String -Path src-tauri/crates/mpv-engine/src/lib.rs -Pattern '^\s*fn (mpv_\w+)\(' |
    ForEach-Object { $_.Matches[0].Groups[1].Value }
if (!$symbols) { throw 'No mpv imports found' }
@('LIBRARY libmpv-2.dll', 'EXPORTS') + $symbols | Set-Content "$root/mpv.def" -Encoding ascii
& $lib /nologo "/def:$root/mpv.def" /machine:x64 "/out:$root/mpv.lib"
if ($LASTEXITCODE -ne 0) { throw 'Cannot create mpv.lib' }
"MPV_LIB_DIR=$root" >> $env:GITHUB_ENV
$root >> $env:GITHUB_PATH
