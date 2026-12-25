# Packs the built app (the unzipped Gume folder) for the Microsoft Store:
#   build.ps1 -App dist\Gume -Version 0.12.0 -Out dist
# The Store signs the package, so it leaves here unsigned.
param(
  [Parameter(Mandatory)] [string] $App,
  [Parameter(Mandatory)] [string] $Version,
  [Parameter(Mandatory)] [string] $Out,
  # The next four are in Partner Center, under Product identity.
  [string] $Identity = "GumeTest",
  [string] $Publisher = "CN=Gume Test",
  [string] $PublisherDisplay = "Gume Test",
  [string] $Display = "Gume"
)
$ErrorActionPreference = "Stop"
$here = $PSScriptRoot

# The Store refuses versions that start with 0 and keeps the last number for
# itself: 0.12.0 becomes 1.12.0.0, and 1.0.0 will be 2.0.0.0.
$parts = $Version.Split(".") | ForEach-Object { [int] $_ }
$storeVersion = "$($parts[0] + 1).$($parts[1]).$($parts[2]).0"

$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" |
  Sort-Object { [version] $_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $sdk) { throw "Install the Windows SDK: makeappx.exe was not found" }
$tools = $sdk.Directory.FullName

New-Item -ItemType Directory -Force $Out | Out-Null
$work = Join-Path ([IO.Path]::GetTempPath()) "gume-store-$PID"
$layout = Join-Path $work "layout"
New-Item -ItemType Directory -Force $layout | Out-Null
Copy-Item "$App\*" $layout -Recurse
Copy-Item "$here\Assets" $layout -Recurse

$manifest = Get-Content "$here\AppxManifest.xml" -Raw
$values = @{
  __IDENTITY__ = $Identity; __PUBLISHER__ = $Publisher; __VERSION__ = $storeVersion
  __DISPLAY__ = $Display; __PUBLISHER_DISPLAY__ = $PublisherDisplay
}
foreach ($name in $values.Keys) {
  $manifest = $manifest.Replace($name, [Security.SecurityElement]::Escape($values[$name]))
}
[IO.File]::WriteAllText("$layout\AppxManifest.xml", $manifest)

# The index that lets Windows pick the icon in the right size.
& "$tools\makepri.exe" createconfig /cf "$work\pri.xml" /dq en-US /o | Out-Null
if ($LASTEXITCODE) { throw "makepri createconfig failed" }
& "$tools\makepri.exe" new /pr $layout /cf "$work\pri.xml" /mn "$layout\AppxManifest.xml" /of "$layout\resources.pri" /o | Out-Null
if ($LASTEXITCODE) { throw "makepri new failed" }

$package = Join-Path $Out "Gume-$Version-store.msix"
& "$tools\makeappx.exe" pack /d $layout /p $package /o
if ($LASTEXITCODE) { throw "makeappx failed" }
Remove-Item $work -Recurse -Force
Write-Host "Packed $package as version $storeVersion"
