# Runs a command on CPUs 16-31 at below-normal priority (house rule for heavy work on this PC).
$me = [Diagnostics.Process]::GetCurrentProcess()
$me.ProcessorAffinity = [IntPtr]0xFFFF0000L
$me.PriorityClass = 'BelowNormal'
$exe = $args[0]; $rest = @($args | Select-Object -Skip 1)
& $exe @rest
exit $LASTEXITCODE
