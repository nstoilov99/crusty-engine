# Gives a hosted Windows runner a Vulkan device (M11.5): the loader and the
# validation layer from the LunarG SDK, and Mesa's lavapipe as the driver.
# Both are fixed versions, checked against their SHA-256 before they run.
#
# For CI only. It installs machine-wide and registers the driver in HKLM:
# the loader ignores VK_DRIVER_FILES in an elevated process, which is what
# a hosted runner's steps are.
$ErrorActionPreference = "Stop"

$Sdk = "1.4.363.1"
$SdkSha = "c02932bd9a968b22d404536108adaacac908c081cd6b0113f5bfefc523dd0a6a"
# The Mesa of the reference platform (tests/visual/golden/reference.json).
$Mesa = "25.2.8"
$MesaSha = "e47cfe0be35f0c40c3d488c0e965d10656154ed55cfdfe4f4d79d4395672dc02"

# Downloads into $Downloads, which the job caches, so that most runs do not
# depend on the SDK's site being up. A cached file is checked like a new
# one.
function Fetch($Url, $Sha, $To) {
    if (-not (Test-Path $To) -or (Get-FileHash $To -Algorithm SHA256).Hash -ne $Sha) {
        curl.exe --fail --location --silent --show-error --retry 3 --retry-all-errors --output $To $Url
        if ($LASTEXITCODE -ne 0) { throw "could not download $Url" }
    }
    $got = (Get-FileHash $To -Algorithm SHA256).Hash
    if ($got -ne $Sha) { throw "${Url}: SHA-256 is $got, expected $Sha" }
}

$Downloads = Join-Path $env:RUNNER_TEMP "vulkan-downloads"
New-Item -ItemType Directory -Force $Downloads | Out-Null
$SdkRoot = "C:\VulkanSDK\$Sdk"
Fetch "https://sdk.lunarg.com/sdk/download/$Sdk/windows/vulkansdk-windows-X64-$Sdk.exe" $SdkSha "$Downloads\vulkansdk.exe"
$install = Start-Process "$Downloads\vulkansdk.exe" -Wait -PassThru -ArgumentList `
    "--root", $SdkRoot, "--accept-licenses", "--default-answer", "--confirm-command", "install"
if ($install.ExitCode -ne 0) { throw "the Vulkan SDK installer stopped with $($install.ExitCode)" }
# Where the tests of the shader reload find glslc.
"VULKAN_SDK=$SdkRoot" | Add-Content $env:GITHUB_ENV

$MesaRoot = "C:\mesa-$Mesa"
Fetch "https://github.com/pal1000/mesa-dist-win/releases/download/$Mesa/mesa3d-$Mesa-release-msvc.7z" $MesaSha "$Downloads\mesa.7z"
7z x "$Downloads\mesa.7z" "-o$MesaRoot" "x64\vulkan_lvp.dll" "x64\lvp_icd.x86_64.json" -y | Out-Null
if ($LASTEXITCODE -ne 0) { throw "could not unpack lavapipe" }
reg add "HKLM\SOFTWARE\Khronos\Vulkan\Drivers" /v "$MesaRoot\x64\lvp_icd.x86_64.json" /t REG_DWORD /d 0 /f | Out-Null
if ($LASTEXITCODE -ne 0) { throw "could not register lavapipe" }

# What the engine will find. Every test that needs a device skips quietly
# without one, and counters match on any device, so the job stops here
# unless there is exactly lavapipe, the validation layer, and a loader
# where a program that is not part of the SDK finds it.
$summary = (& "$SdkRoot\Bin\vulkaninfoSDK.exe" --summary) -join "`n"
if ($LASTEXITCODE -ne 0) { throw "vulkaninfo found no Vulkan device" }
Write-Host $summary
$devices = @([regex]::Matches($summary, "deviceName\s*=\s*(.*)") | ForEach-Object { $_.Groups[1].Value.Trim() })
if ($devices.Count -ne 1 -or -not $devices[0].StartsWith("llvmpipe")) { throw "expected lavapipe alone, found: $($devices -join ', ')" }
if ($summary -notmatch "VK_LAYER_KHRONOS_validation") { throw "the validation layer is not installed" }
if (-not (Test-Path "$env:SystemRoot\System32\vulkan-1.dll")) { throw "the installer left no vulkan-1.dll in System32" }
