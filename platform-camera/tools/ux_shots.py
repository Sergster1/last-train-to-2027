"""Pictures of every state of the window, fakes only.   python -B ux_shots.py OUTFOLDER [names...]          see stage.py for what it needs"""
import os, sys, time
from concurrent.futures import ThreadPoolExecutor
from stage import Stage, TICKET
OUT = os.path.abspath(sys.argv[1]); os.makedirs(OUT, exist_ok=True)
N, T = ("--test-instance", "Rooftop 03"), (*TICKET, "--test-consent")
GO = (*T, "--test-do", "4:start")
Q = ["--query"]; NO = ["--query", "--no-plus"]
ALL = {
 "01_first": dict(shot=4, log=None),
 "02_more_address": dict(app=("--test-card", "address"), shot=4, log=None),
 "03_named": dict(app=("--test-do", "1:name"), fake=Q, shot=5),
 "04_trust": dict(app=("--test-do", "1:name", "--test-card", "trust"), fake=Q, shot=5),
 "05_code": dict(app=("--test-do", "1:name,2:join"), fake=Q, shot=7),
 "06_accepted": dict(app=("--test-do", "1:name,2:join"), fake=Q, plan=[(5, "join=accept")], shot=19),
 "06c_in_no_vrchat": dict(app=("--test-do", "1:name,2:join"), plan=[(5, "join=accept")], log=None, shot=19),
 "05b_server_away": dict(app=("--test-do", "1:name,2:join"), fake=Q, mock=False, shot=50),
 "06b_refused": dict(app=("--test-do", "1:name,2:join"), fake=Q, plan=[(5, "join=refuse")], shot=19),
 "07_camera_closed": dict(app=T, fake=[*Q, "--camera-closed"], shot=7),
 "07b_take_it_out": dict(app=GO, fake=[*Q, "--camera-closed"], shot=9),
 "07c_taken_out": dict(app=GO, fake=[*Q, "--camera-closed", "--take-out-after", "3"], shot=16),
 "08_ready": dict(app=T, fake=Q, shot=8),
 "09_consent": dict(app=(*TICKET, "--test-card", "consent"), fake=Q, shot=6),
 "09b_consent_sound_typed": dict(app=(*TICKET, *N, "--test-card", "consent", "--test-do", "1:sound,1:holds"), fake=Q, shot=6),
 "10_sending_ready": dict(app=GO, fake=Q, shot=18),
 "11_next": dict(app=GO, fake=Q, plan=[(8, "tally=next")], shot=18),
 "12_live": dict(app=GO, fake=Q, plan=[(8, "tally=live&message=Lovely%20crowd%2C%20stay%20like%20that")], shot=18),
 "13_middle": dict(app=(*T, "--test-do", "4:start,13:mark"), fake=Q, shot=16),
 "13b_filming": dict(app=(*T, "--test-auto", "party", "--test-do", "4:start"), fake=Q, shot=20),
 "13c_no_vrcplus": dict(app=GO, fake=NO, shot=24),
 "13d_cannot_fly": dict(app=GO, fake=[*NO, "--no-pose", "--no-zoom"], shot=20),
 "13d2_slow_zoom": dict(app=GO, fake=[*NO, "--no-pose"], shot=22),
 "13e_i_hold_it": dict(app=(*T, "--test-do", "2:holds,4:start"), fake=Q, shot=12),
 "13f_stopped_camera": dict(app=(*T, "--test-do", "4:start,14:stop"), fake=Q, shot=17),
 "13g_where_is_it": dict(app=GO, fake=[*NO, "--zeros", "--no-pose"], shot=17),
 "13h_host_chose": dict(app=GO, fake=Q, plan=[(12, "message=/cam%20faces")], shot=16),
 "14_osc_off": dict(app=GO, fake=["--no-osc"], shot=12),
 "14b_osc_off_camera_closed": dict(app=GO, fake=["--no-osc", "--camera-closed"], shot=6),
 "15_port_taken": dict(app=GO, fake=[], grab_port=True, shot=16),
 "16_private": dict(app=GO, fake=["--rooms", "0:~hidden(usr_1),10:~private(usr_1)", "--room-log", "ROOMLOG"], shot=15),
 "17_picture_lost": dict(app=GO, fake=[*Q, "--vanish-at", "13"], plan=[(9, "tally=live")], shot=19),
 "17b_taken_off": dict(app=GO, fake=[*Q, "--vanish-at", "11"], plan=[(8, "tally=live"), (29, "tally=ready")], shot=34),
 "17c_picture_back": dict(app=GO, fake=[*Q, "--vanish-at", "11", "--back-at", "36"], plan=[(8, "tally=live"), (29, "tally=ready")], shot=42),
 "17d_put_away": dict(app=GO, fake=[*Q, "--close-at", "13"], plan=[(9, "tally=live")], shot=19),
 "17e_line_broke": dict(app=GO, fake=Q, plan=[(9, "tally=live"), (12, "stall=1")], shot=24),
 "18e_more_sound": dict(app=(*T, "--test-card", "more", "--test-do", "1:sound"), fake=Q, shot=6),
 "18_ai": dict(app=(*T, "--test-card", "ai"), fake=Q, shot=6),
 "18b_more": dict(app=(*T, "--test-card", "more"), fake=Q, shot=6),
 "18c_ai_offer": dict(app=GO, fake=Q, plan=[(8, "ai=1")], shot=14),
 "18d_ai_yes": dict(app=(*T, "--test-do", "4:start,14:yes"), fake=Q, plan=[(8, "ai=1")], shot=24),
 "19_no_ffmpeg": dict(app=T, fake=Q, ffmpeg=os.path.join(OUT, "nothing.exe"), shot=3),
 "20_server_away": dict(app=T, fake=Q, mock=False, shot=10),
 "22_no_log": dict(app=T, fake=Q, log=None, shot=27),
 "23_stopped": dict(app=(*T, "--test-do", "4:start,9:end"), fake=Q, shot=12),
 "24_x_sending": dict(app=(*T, "--test-do", "4:start,14:close"), fake=Q, shot=17),
 "24c_x_unanswered": dict(app=(*T, "--test-do", "4:start,10:close"), fake=Q, shot=29),
 "24b_x_waiting": dict(app=("--test-do", "1:name,2:join,6:close"), fake=Q, shot=9),
}
free = list(range(1, 7))
def one(n):
    a = dict(ALL[n]); shot, plan, app = a.pop("shot"), a.pop("plan", []), a.pop("app", ()); slot = free.pop(); png = os.path.join(OUT, n + ".png")
    if os.path.exists(png): os.remove(png)
    # Without the pretend game's own moving marks: they are not part of the program.
    if a.get("fake") is not None: a["fake"] = [*a["fake"], "--still"]
    s = Stage("ux_" + n, slot, app=(*app, "--test-shot", png, "--test-shot-after", shot, "--test-exit-after", shot + 2.5), **a)
    try:
        for at, q in plan: s.at(at).ctl(q)
        s.at(shot); s.stop(12)
    finally: s.stop(); free.append(slot)
    print(n, "ok" if os.path.exists(png) else "NO PICTURE", flush=True)
with ThreadPoolExecutor(int(os.environ.get("PLATCAM_AT_ONCE") or 6)) as pool: list(pool.map(one, sys.argv[2:] or list(ALL)))
