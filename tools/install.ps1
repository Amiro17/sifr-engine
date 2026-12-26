# Installs the sifr command on Windows:
#
#   irm https://engine.sifrstudio.app/install.ps1 | iex
#
# It downloads the latest release from GitHub, checks it, puts it in
# %LOCALAPPDATA%\Programs\sifr and adds that folder to your PATH. It needs no
# administrator. To remove it, delete that folder and its entry in PATH.
#
#   $env:SIFR_INSTALL   another folder
#   $env:SIFR_NO_PATH   1 to leave PATH alone
#   $env:SIFR_DOWNLOAD  another address to download from

& {
  $ErrorActionPreference = 'Stop'
  # Windows PowerShell draws its progress bar slower than it downloads.
  $ProgressPreference = 'SilentlyContinue'
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12

  $from = if ($env:SIFR_DOWNLOAD) { $env:SIFR_DOWNLOAD } else { 'https://github.com/Amiro17/sifr-engine/releases/latest/download' }
  $to = if ($env:SIFR_INSTALL) { $env:SIFR_INSTALL } else { Join-Path $env:LOCALAPPDATA 'Programs\sifr' }
  $file = 'sifr-windows-x64.zip'

  if (-not [Environment]::Is64BitOperatingSystem) { throw 'sifr: there is no download for 32-bit Windows.' }

  $work = Join-Path ([IO.Path]::GetTempPath()) ('sifr-' + [Guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory $work | Out-Null
  try {
    Write-Host "Downloading $file"
    $zip = Join-Path $work $file
    $sums = Join-Path $work 'SHA256SUMS'
    try {
      Invoke-WebRequest "$from/$file" -OutFile $zip -UseBasicParsing
      Invoke-WebRequest "$from/SHA256SUMS" -OutFile $sums -UseBasicParsing
    } catch {
      throw "sifr: could not download from ${from}: $($_.Exception.Message)"
    }
    $want = Get-Content $sums | ForEach-Object { $sum, $name = $_ -split '\s+', 2; if ($name -eq $file) { $sum } }
    if (-not $want -or (Get-FileHash $zip -Algorithm SHA256).Hash -ne $want) { throw 'sifr: the download is damaged. Try again.' }
    Expand-Archive $zip $work

    & (Join-Path $work 'sifr\sifr.exe') --version | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'sifr: the program does not start on this computer. Please report it: https://github.com/Amiro17/sifr-engine/issues' }
    New-Item -ItemType Directory -Force $to | Out-Null
    $exe = Join-Path $to 'sifr.exe'
    # A program that is running cannot be replaced, but it can be renamed.
    Get-ChildItem $to -Filter 'sifr.old-*.exe' | ForEach-Object { try { Remove-Item -LiteralPath $_.FullName -Force } catch { } }
    if (Test-Path -LiteralPath $exe) { Rename-Item -LiteralPath $exe ('sifr.old-' + [Guid]::NewGuid().ToString('N') + '.exe') }
    Copy-Item (Join-Path $work 'sifr\*') $to -Force
    Get-ChildItem $to -Filter 'sifr.old-*.exe' | ForEach-Object { try { Remove-Item -LiteralPath $_.FullName -Force } catch { } }
    Write-Host "Installed $(& $exe --version) in $to"
  } finally {
    Remove-Item -LiteralPath $work -Recurse -Force -ErrorAction SilentlyContinue
  }

  $run = 'sifr'
  if ($env:SIFR_NO_PATH -eq '1') {
    Write-Host 'PATH was left alone.'
    $run = "& '$to\sifr.exe'"
  } else {
    # Read and written as it is stored: other entries keep their %variables%.
    $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
    $path = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
    if (($path -split ';') -notcontains $to) {
      $key.SetValue('Path', (@($path.TrimEnd(';'), $to) | Where-Object { $_ }) -join ';', 'ExpandString')
      # Setting any variable tells open programs, so new terminals see it.
      [Environment]::SetEnvironmentVariable('SIFR_INSTALLER', $null, 'User')
      Write-Host 'Added it to your PATH'
    }
    $key.Close()
    if (($env:Path -split ';') -notcontains $to) { $env:Path += ";$to" }
  }

  Write-Host ''
  Write-Host 'Make your first animation:'
  Write-Host "  $run demo"
  if (-not (Get-Command ffmpeg -ErrorAction SilentlyContinue)) {
    Write-Host ''
    Write-Host 'GIFs work now. For MP4 videos, install FFmpeg too, then open a new terminal:'
    Write-Host '  winget install Gyan.FFmpeg'
  }
}
