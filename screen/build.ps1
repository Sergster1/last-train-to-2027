# Tests, builds for Windows and for the server, and puts the server binary in nye\dist once everything has passed.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$git = 'C:\Program Files\Git\bin'                      # the tests start "sh"
if (-not (Get-Command sh -ErrorAction SilentlyContinue) -and (Test-Path $git)) { $env:PATH += ";$git" }

$me = [Diagnostics.Process]::GetCurrentProcess()        # house rule: heavy work on CPUs 16-31, below normal
$me.ProcessorAffinity = [IntPtr]0xFFFF0000L
$me.PriorityClass = 'BelowNormal'
foreach ($step in @(
        @('test', '--release'),
        @('build', '--release'),
        @('build', '--release', '--target', 'x86_64-unknown-linux-musl'))) {
    & cargo @step
    if ($LASTEXITCODE) { throw "cargo $step failed" }
}
$bin = 'target\x86_64-unknown-linux-musl\release\radio-screen'
& python check_static.py $bin
if ($LASTEXITCODE) { throw 'the Linux binary is not static' }
# The tests as a static program: "radio-screen-tests live:: source::" checks on the server what only runs there.
$json = & cargo test --release --no-run --target x86_64-unknown-linux-musl --message-format json 2>$null
$tests = $json | ForEach-Object { ($_ | ConvertFrom-Json).executable } | Where-Object { $_ } | Select-Object -Last 1
if (-not $tests) { throw 'the Linux tests did not build' }
New-Item -ItemType Directory -Force ..\dist | Out-Null
Copy-Item $bin ..\dist\radio-screen.new
Move-Item -Force ..\dist\radio-screen.new ..\dist\radio-screen
Copy-Item $tests ..\dist\radio-screen-tests.new
Move-Item -Force ..\dist\radio-screen-tests.new ..\dist\radio-screen-tests
Get-Item ..\dist\radio-screen* | Format-List FullName, Length, LastWriteTime
