#!/bin/bash
# rehearse.sh UTC_TIME SECONDS [extra radio-screen arguments]
# Runs the whole pipeline off-air under the stream name "radio-test", with the clock shifted so that UTC_TIME
# is reached right after the start-up. Prints load once per 5 s and leaves clip.mkv here. Never touches the real radio.
cd "$(dirname "$(readlink -f "$0")")" || exit 1
AT=$1; SECS=${2:-60}; shift 2
KEY=$(cat publish_key)
mkdir -p run-test; [ -e run-test/live.json ] || echo '{}' > run-test/live.json
OFFSET=$(python3 -c "
import sys,time,datetime as d
print(round(d.datetime.fromisoformat(sys.argv[1].replace('Z','+00:00')).timestamp()-time.time()-12,1))" "$AT") || exit 1
RADIO_RUN=run-test RADIO_STREAM=radio-test RADIO_SCREEN_ARGS="--clock-offset $OFFSET $*" \
  nice -n 10 python3 radio_stream.py > run-test/log 2>&1 < /dev/null &
SUP=$!
trap 'kill $SUP 2>/dev/null; wait $SUP 2>/dev/null' EXIT
sleep 10
timeout $((SECS + 20)) ffmpeg -nostdin -loglevel error -y -rw_timeout 15000000 -i "rtmp://127.0.0.1:1935/$KEY/radio-test" -t "$SECS" -c copy clip.mkv 2>&1 | sed "s/$KEY/<key>/g" &
REC=$!
python3 - "$SUP" "$SECS" <<'PY'
import os,sys,time
root,secs=int(sys.argv[1]),int(sys.argv[2]); hz=os.sysconf("SC_CLK_TCK")
def procs():
    out,kids={}, {}
    for p in filter(str.isdigit, os.listdir("/proc")):
        try:
            s=open(f"/proc/{p}/stat").read(); f=s[s.rindex(")")+2:].split()
            rss=int(open(f"/proc/{p}/statm").read().split()[1])*4//1024
        except OSError: continue
        kids.setdefault(int(f[1]),[]).append(int(p)); out[int(p)]=(s[s.index("(")+1:s.rindex(")")],(int(f[11])+int(f[12]))/hz,rss)
    tree,todo=[],[root]
    while todo:
        q=todo.pop(); tree.append(q); todo+=kids.get(q,[])
    return {q:out[q] for q in tree if q in out}
old,t0=procs(),time.time(); peak={}; total=[]
for _ in range(secs//5):
    time.sleep(5); new=procs(); dt=time.time()-t0; t0=time.time()
    row={f"{v[0]}:{q}":(v[1]-old.get(q,(0,0,0))[1])/dt for q,v in new.items()}
    total.append(sum(row.values()))
    for q,v in new.items(): peak[f"{v[0]}:{q}"]=max(peak.get(f"{v[0]}:{q}",(0,0)),(round(row[f"{v[0]}:{q}"],2),v[2]))
    old=new
print("cores in use, average %.2f, highest %.2f of 3" % (sum(total)/len(total),max(total)))
for k,v in peak.items(): print(f"  {k:28} peak {v[0]:.2f} core, {v[1]} MB")
PY
wait $REC
cat run-test/status.json 2>/dev/null; echo; sed "s/$KEY/<key>/g" run-test/log | tail -15
free -m | sed -n 2p
ffprobe -v error -count_packets -show_entries stream=codec_type,nb_read_packets,duration -show_entries format=duration,bit_rate -of compact clip.mkv
