$ErrorActionPreference = 'Stop'

$repo = 'vidde7/clamshell'
$installDir = Join-Path $env:LOCALAPPDATA 'Clamshell'

Write-Host "Fetching latest Clamshell release..."
$release = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" -Headers @{ 'User-Agent' = 'clamshell-installer' }
$asset = $release.assets | Where-Object { $_.name -like '*-windows-x64.zip' } | Select-Object -First 1

if (-not $asset) {
    throw "Could not find a Windows x64 zip asset in release $($release.tag_name)."
}

$tmpZip = Join-Path $env:TEMP $asset.name
Write-Host "Downloading $($asset.name)..."
Invoke-WebRequest -Uri $asset.browser_download_url -OutFile $tmpZip -UseBasicParsing

New-Item -ItemType Directory -Path $installDir -Force | Out-Null
Write-Host "Extracting to $installDir..."
Expand-Archive -Path $tmpZip -DestinationPath $installDir -Force
Remove-Item $tmpZip -Force -ErrorAction SilentlyContinue

$userPath = [Environment]::GetEnvironmentVariable('Path', 'User')
if ($userPath -notlike "*$installDir*") {
    $newPath = if ([string]::IsNullOrWhiteSpace($userPath)) { $installDir } else { "$userPath;$installDir" }
    [Environment]::SetEnvironmentVariable('Path', $newPath, 'User')
    Write-Host "Added $installDir to your user PATH."
}

$cli = Join-Path $installDir 'clamshell.exe'
if (Test-Path $cli) {
    & $cli install-shortcuts
}

Write-Host ""
Write-Host "Clamshell $($release.tag_name) installed!" -ForegroundColor Green
Write-Host "Launch the desktop app from Start Menu / Desktop, or run 'clamshell-app' in a new terminal."
