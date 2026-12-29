# Builds ..\dist\PlatformCamera.zip. Works with Windows PowerShell 5.1 and PowerShell 7. See README.md.
#   powershell -ExecutionPolicy Bypass -File build.ps1 -Ffmpeg FOLDER [-Server https://...] [-Out FOLDER] [-SkipTests]
# FOLDER holds bin\ffmpeg.exe, LICENSE and README.txt of an FFmpeg build. -Server presets the address, in server.txt and in the program itself.
param([string]$Ffmpeg = 'C:\ffmpeg', [string]$Server = '', [string]$Out = '', [switch]$SkipTests)
$ErrorActionPreference = 'Stop'
foreach ($f in 'bin\ffmpeg.exe', 'LICENSE', 'README.txt') { if (-not (Test-Path "$Ffmpeg\$f")) { throw "$Ffmpeg\$f is missing. Give the folder of an FFmpeg build with -Ffmpeg." } }
$me = Get-Process -Id $PID; $me.PriorityClass = 'BelowNormal'
if ([Environment]::ProcessorCount -eq 32) { $me.ProcessorAffinity = [IntPtr]0xFFFF0000L } # leaves half of a big processor to whoever is playing
Set-Location $PSScriptRoot
if (-not $SkipTests) { cargo test; if ($LASTEXITCODE) { throw 'tests failed' } }

# No Visual C++ runtime needed on the other PC. Own target folder: here the paths of this PC are taken out of the program before others get it.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$HOME\.cargo" }
$rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { "$HOME\.rustup" }
$env:CARGO_TARGET_DIR = Join-Path $(if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "$PSScriptRoot\target" }) 'package'
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$env:CARGO_TARGET_DIR=target", "--remap-path-prefix=$cargoHome=cargo", "--remap-path-prefix=$rustup=rust", "--remap-path-prefix=$PSScriptRoot=camera", "-Ctarget-feature=+crt-static") -join [char]0x1f
$env:PLATFORM_CAMERA_SERVER = $Server # for a program that was moved away from its server.txt
cargo build --release --bin PlatformCamera; if ($LASTEXITCODE) { throw 'build failed' }

$stage = "$env:CARGO_TARGET_DIR\stage"
if (Test-Path $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
$null = New-Item -ItemType Directory $stage
Copy-Item "$env:CARGO_TARGET_DIR\release\PlatformCamera.exe", "$Ffmpeg\bin\ffmpeg.exe", package\README.txt, package\LICENSES.txt $stage
$note = '# The address of the radio server, for example https://radio.example.org. Without it the program asks for it.'
[IO.File]::WriteAllText("$stage\server.txt", "$note`r`n$Server`r`n")
Copy-Item "LICENSE" "$stage\LICENSE.txt"
Copy-Item "$Ffmpeg\LICENSE" "$stage\GPL-3.0.txt"
Copy-Item "$Ffmpeg\README.txt" "$stage\ffmpeg-build.txt"

# Names, licences and licence texts of all Rust libraries inside; equal texts only once.
$meta = cargo metadata --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
$used = cargo tree --prefix none -e normal --target x86_64-pc-windows-msvc --format '{p}' | ForEach-Object { ($_ -split ' ')[0, 1] -join ' ' } | Sort-Object -Unique
$list = [System.Text.StringBuilder]::new(); $texts = [ordered]@{}
foreach ($p in $meta.packages | Sort-Object name, version) {
  if ($used -notcontains "$($p.name) v$($p.version)" -or $p.name -eq 'platform-camera') { continue }
  $null = $list.AppendLine("$($p.name) $($p.version)  [$($p.license)]  $($p.repository)")
  $dir = Split-Path $p.manifest_path
  foreach ($f in Get-ChildItem $dir -Recurse -Depth 2 -File | Where-Object { $_.Name -match '^(LICEN[CS]E|COPYING|NOTICE|UFL|OFL)|LICEN[CS]E.*\.txt$' }) {
    $t = [IO.File]::ReadAllText($f.FullName) -replace "`r", ''
    if ($t) { if (-not $texts.Contains($t)) { $texts[$t] = @() }; $texts[$t] += $p.name }
  }
}
$null = $list.Insert(0, "Rust libraries inside PlatformCamera.exe`n`n")
foreach ($t in $texts.Keys) { $null = $list.AppendLine("`n" + '=' * 80 + "`n" + (($texts[$t] | Sort-Object -Unique) -join ', ') + "`n" + '-' * 80 + "`n$t") }
[IO.File]::WriteAllText("$stage\THIRD-PARTY.txt", ($list.ToString() -replace "`r", '' -replace "`n", "`r`n"))
foreach ($n in 'README.txt', 'LICENSES.txt') { [IO.File]::WriteAllText("$stage\$n", ([IO.File]::ReadAllText("$stage\$n") -replace "`r", '' -replace "`n", "`r`n")) }

$dist = if ($Out) { $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out) } else { Join-Path (Split-Path $PSScriptRoot) 'dist' }; $null = New-Item -ItemType Directory -Force $dist
$zip = "$dist\PlatformCamera.zip"
$known = (Select-String -Path package\LICENSES.txt -Pattern 'Build: (\S+)').Matches[0].Groups[1].Value
$version = (& "$stage\ffmpeg.exe" -hide_banner -version | Select-Object -First 1)
if ($version -notlike "*$known*") { Write-Warning "This is not the FFmpeg build named in package\LICENSES.txt ($known). Correct that file before you give the zip to anybody: $version" }
$exe = [Text.Encoding]::GetEncoding(28591).GetString([IO.File]::ReadAllBytes("$stage\PlatformCamera.exe"))
foreach ($s in $PSScriptRoot, $env:CARGO_TARGET_DIR, $HOME, $env:USERNAME) { if ($exe.Contains($s) -or $exe.Contains($s.Replace('\', '/'))) { throw "The program contains '$s' of this PC." } }

Compress-Archive -Path "$stage\*" -DestinationPath $zip -CompressionLevel Optimal -Force
$sums = foreach ($f in @(Get-Item $zip) + @(Get-ChildItem $stage -Filter *.exe)) { '{0}  {1}' -f (Get-FileHash $f.FullName -Algorithm SHA256).Hash.ToLower(), $f.Name }
[IO.File]::WriteAllText("$dist\SHA256SUMS.txt", ($sums -join "`r`n") + "`r`n")
Get-ChildItem $stage | Select-Object Name, Length | Format-Table | Out-String | Write-Output
'{0}  {1:N1} MB' -f $zip, ((Get-Item $zip).Length / 1MB)
$sums
