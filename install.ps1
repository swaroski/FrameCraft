# Installs FrameCraft on Windows 10 and 11, in PowerShell:
#   irm https://raw.githubusercontent.com/swaroski/FrameCraft/main/install.ps1 | iex
# FRAMECRAFT_BIN changes the folder, FRAMECRAFT_NO_CONNECT=1 leaves your agents alone.
& {
  $ErrorActionPreference = 'Stop'
  $ProgressPreference = 'SilentlyContinue'
  [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
  if (-not [Environment]::Is64BitOperatingSystem) { throw 'FrameCraft needs 64-bit Windows.' }
  # Windows on Arm runs this build through its own emulation.
  $name = 'windows-x64'
  $from = if ($env:FRAMECRAFT_URL) { $env:FRAMECRAFT_URL } else { 'https://github.com/swaroski/FrameCraft/releases/latest/download' }
  $bin = if ($env:FRAMECRAFT_BIN) { $env:FRAMECRAFT_BIN } else { Join-Path $env:LOCALAPPDATA 'Programs\FrameCraft' }
  $tmp = Join-Path ([IO.Path]::GetTempPath()) ('framecraft-' + [guid]::NewGuid())
  New-Item -ItemType Directory $tmp | Out-Null
  try {
    $file = "framecraft-$name.tar.gz"
    Write-Host "Downloading FrameCraft for $name"
    foreach ($f in $file, "$file.sha256") { Invoke-WebRequest -UseBasicParsing "$from/$f" -OutFile (Join-Path $tmp $f) }
    $want = ((Get-Content -Raw (Join-Path $tmp "$file.sha256")).Trim() -split '\s+')[0]
    $got = (Get-FileHash -Algorithm SHA256 (Join-Path $tmp $file)).Hash
    if (-not $want -or $want -ne $got) { throw 'The download is damaged: its checksum does not match. Nothing was installed.' }
    & "$env:SystemRoot\System32\tar.exe" -xzf (Join-Path $tmp $file) -C $tmp
    if ($LASTEXITCODE) { throw 'The download could not be unpacked.' }
    New-Item -ItemType Directory -Force $bin | Out-Null
    $exe = Join-Path $bin 'video.exe'
    try { Copy-Item -Force (Join-Path $tmp "framecraft-$name\video.exe") $exe } catch { throw "Could not replace $exe. Close FrameCraft and any agent that uses it, then run this again." }
    # The stored value is read unexpanded, so entries such as %USERPROFILE%\bin stay as they are.
    if (-not $env:FRAMECRAFT_BIN) {
      $key = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey('Environment', $true)
      $old = [string]$key.GetValue('Path', '', 'DoNotExpandEnvironmentNames')
      if (($old -split ';') -notcontains $bin) {
        $key.SetValue('Path', ((@($old.TrimEnd(';'), $bin) | Where-Object { $_ }) -join ';'), 'ExpandString')
        # Tells open programs that the path changed.
        [Environment]::SetEnvironmentVariable('FRAMECRAFT_REFRESH', $null, 'User')
      }
      $key.Close()
    }
    if (($env:Path -split ';') -notcontains $bin) { $env:Path = "$env:Path;$bin" }
    & $exe install ffmpeg
    if ($LASTEXITCODE) { Write-Warning 'FFmpeg was not installed. Try again later with: video install ffmpeg' }
    if ($env:FRAMECRAFT_NO_CONNECT -ne '1') {
      foreach ($a in 'claude', 'codex', 'gemini', 'opencode') {
        if (Get-Command $a -CommandType Application -ErrorAction SilentlyContinue) {
          & $exe connect $a
          if ($LASTEXITCODE) { Write-Warning "Could not connect $a. Try again later with: video connect $a" }
        }
      }
    }
    Write-Host "Installed $exe"
    Write-Host 'Check your computer with: video doctor'
  } finally { Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue }
}
