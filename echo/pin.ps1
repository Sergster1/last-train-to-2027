# Runs a command on CPUs 16-31 at below-normal priority (house rule for heavy work on this PC).
$me = [Diagnostics.Process]::GetCurrentProcess()
$me.ProcessorAffinity = [IntPtr]0xFFFF0000L
$me.PriorityClass = 'BelowNormal'
$exe, $rest = $args
& $exe @rest
exit $LASTEXITCODE
