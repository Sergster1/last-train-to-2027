#!/bin/bash
# swap.sh        put the version in ~/radio-next on air (keeps the old one in ~/radio-old)
# swap.sh back   go back to the version before
# The owner's switches, sound level, schedule, photos and backup songs move along. Nothing is deleted: what is in the way gets a new name.
set -e; cd ~
NOW=$(date +%s)-$$          # with the process number: two swaps in one second must not meet
if [ "$1" = back ]; then FROM=radio-old TO=radio-next; else FROM=radio-next TO=radio-old; fi
[ -x $FROM/radio ] || { echo "nothing to swap to"; exit 1; }
~/radio/radio off
[ ! -e $TO ] || mv $TO "radio-older-$NOW"
mv radio $TO; mv $FROM radio; mkdir -p radio/run
set +e          # from here on the radio comes back on, whatever goes wrong with a single file
for f in comments_off a_off vrg_off sounds_off live_sound live_gain lead cameras_state.json photos.jsonl photos photos_waiting scenes.json backup_off backup.json; do
  [ ! -e "radio/run/$f" ] || { mkdir -p "radio/run/before-$NOW"; mv "radio/run/$f" "radio/run/before-$NOW/" || echo "could not put the old $f aside, please look at radio/run/$f"; }
  [ ! -e "$TO/run/$f" ] || cp -a "$TO/run/$f" radio/run/ || echo "could not take $f along"
done
# Songs for when the station is lost. Linked instead of copied where possible, so many songs take neither time nor space.
[ ! -e radio/backup ] || mv radio/backup "radio/backup-before-$NOW" || echo "could not put the old backup songs aside"
[ ! -d $TO/backup ] || cp -al $TO/backup radio/ 2>/dev/null || cp -a $TO/backup/. radio/backup/ || echo "could not take the backup songs along"
exec ~/radio/radio on
