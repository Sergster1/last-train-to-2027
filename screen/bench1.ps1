# radio-screen --bench on ONE core (CPU 16), three scenes. The numbers come per stage.
$me = [Diagnostics.Process]::GetCurrentProcess(); $me.ProcessorAffinity = [IntPtr]0x10000L; $me.PriorityClass = 'BelowNormal'
& "$PSScriptRoot\target\release\radio-screen.exe" --assets "$PSScriptRoot\..\assets" --bench 20 --pcm "$PSScriptRoot\..\server\sample.pcm" @args
