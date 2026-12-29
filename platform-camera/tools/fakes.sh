# Source this in Git Bash. Every start uses fakes only: fake game, fake ports, fake sender, server on this PC, own settings folder.
# The program's window opens outside the screen; look at it with --test-shot. Its door for AI apps is `mcp --pipe test-18990`.
# T is the folder for everything written, FFMPEG the ffmpeg.exe to use (the mock server records with it).
C="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -W)"; X="${X:-$C/target/release}"
T="${T:-$C/target/fakes}"; mkdir -p "$T"; export FFMPEG="${FFMPEG:-$(cygpath -m "$(command -v ffmpeg)")}"
HP=${HP:-18990}; RP=${RP:-18654}
low() { MSYS_NO_PATHCONV=1 cmd.exe /c start "" /belownormal /b $AFF "$@"; }
[ "$(nproc)" -ge 32 ] && AFF="/affinity FFFF0000"
mock() { (cd "$T" && low python -I "$C/tools/mock_server.py" $HP $RP "$T/out" ${1:-digest} >/dev/null 2>&1 &) ; sleep 1; }
fake() { (low "$X/fake_vrchat.exe" --log "$T/osc.log" --image "$C/tools/scene.png" "$@" >"$T/fake.log" 2>&1 &) ; }
bare() { (low "$X/PlatformCamera.exe" --vrchat-exe fake_vrchat.exe --osc-out 19000 --osc-in 19001 --sender FAKE-PlatformCamera-Test --server http://127.0.0.1:$HP --ffmpeg "$FFMPEG" --appdata "$T/appdata" --pipe "test-$HP" --test-hide "$@" >/dev/null 2>&1 &) ; }
app() { bare --test-ticket 3-TESTKEYTESTKEYTESTKEY234 --test-instance "Rooftop 03" "$@"; }
ctl() { curl -s "http://127.0.0.1:$HP/ctl?$1" >/dev/null; }
port_owner() { netstat -ano | grep -E "127.0.0.1:($1) .*LISTENING" | awk '{print $5}' | sort -u; }
stopall() { pwsh -NoProfile -Command 'Get-Process fake_vrchat,PlatformCamera -ea 0 | ? { $_.Path -like "*camera\target*" -or $_.Path -like "*pc\unz*" } | Stop-Process -Force'; for p in $(port_owner $HP); do taskkill //F //T //PID $p >/dev/null 2>&1; done; }
fresh() { stopall; sleep 1; rm -rf "$T/out" "$T/appdata" "$T"/*.log; mkdir -p "$T"; }
ai() { (cd "$T" && low python -I "$C/tools/fake_ai.py" 18991 "$T/ai.log" >/dev/null 2>&1 &) ; sleep 1; }
aistop() { for p in $(port_owner 18991); do taskkill //F //PID $p >/dev/null 2>&1; done; }
