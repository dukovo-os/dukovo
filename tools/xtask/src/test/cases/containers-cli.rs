// SPDX-FileCopyrightText: 2026 The Dukovo contributors
// SPDX-License-Identifier: Apache-2.0 OR MIT

//! The `containers` command reaches every store (Phase 18 step 7a, ADRs
//! 1152 and 1156), with the fixture images alpine and nginx on the same
//! disks as containers-podman. Podman is installed for everyone and allowed
//! for alice and for root in her pane, then two scripts run as her, one line
//! for each check on the serial log.
//!
//! The first, on her own store, goes through the reads and changes of a
//! container and checks their JSON with jq: environment values are left out
//! of `inspect`, a stop of a stopped container says `changed: false`, errors
//! end with their CTR ID, a secret given on standard input with a newline at
//! its end reads back byte for byte, goes with its container after a rename,
//! and a failed `run` leaves neither container nor secret, a failing health
//! check is an answer, a container on no network has its loopback alone, a
//! follow of nginx's log sees a request's line within 5 seconds, a
//! checkpoint goes to a file in her checkpoints folder and is restored under
//! a new name, a checkpoints folder owned by root is refused (CTR-111), and
//! so are copies of the file whose dumps ask for a mount of /system, a hook
//! or another secret. A restore that a signal stops leaves nothing in the
//! work folder.
//!
//! The second, through elevate, does the reads and changes on root's store,
//! shows that a root container whose bound folder was swapped for a link to
//! /system/settings is refused at its next start, and adds, starts, reads and
//! removes a service made by `service add --container`, which does not start
//! once it is removed. A service with a folder in a home folder is refused as
//! it is asked for, and one with a folder of alice's in /shared starts, and is
//! refused at its next start once the folder is a link to /system/settings.
//!
//! Every command runs under `timeout`, so that a hang fails by its step's
//! name. Each check says what it measured on the serial log, `containers-cli:
//! ok STEP: ...` or `FAILED STEP: ...`. Run the case with `--timeout 3600`.

use super::super::*;
use super::containers_podman::{DISKS, PODMAN_FILE, first_run, install, power_off, ready, run_script};

/// How long each script may take, in seconds.
const RUN_SECONDS: u64 = 1800;
const ROOT_SECONDS: u64 = 1500;

/// The test.
pub const CASE: Case = Case {
    name: "containers-cli",
    about: "containers lists, inspects, measures, logs, follows, starts, stops, pauses, renames and removes a person's containers and, through elevate, root's, with JSON answers, changed false for a change that changes nothing, CTR IDs on errors, environment values left out of inspect, secrets from standard input byte for byte and none left by a failed run, checkpoints to and from the caller's checkpoints folder, a folder of another owner and crafted archives refused, a secret kept while a restored copy has it, a root bind swapped for a link refused at the next start, a person's and a root container, each with a volume, through a checkpoint file, and a service that service add --container writes, service starts and service remove takes away for good, one with a folder in a home folder refused as it is asked for, and one whose folder was swapped for a link refused at its next start (ADRs 1152 and 1156)",
    firmware: Firmware::Uefi,
    media: Media::Usb,
    cmdline: "",
    cpus: 4,
    memory: "4G",
    reboot: false,
    image: TestImage::Plain,
    cpu_model: None,
    // The card, as the Podman cases have it, for the published ports.
    qemu: &["-netdev", "user,id=n0", "-device", "virtio-net-pci,netdev=n0"],
    script: containers_cli,
    disks: DISKS,
    second: None,
};

/// What both scripts read the answers of `containers` with, and the steps of
/// a container that both a person and root run.
const HELPERS: &str = r#"# ask STEP COMMAND...: as run, with the standard output alone in
# $out/STEP.json, which jq reads.
ask() {
	run_name=$1
	shift
	timeout -k 2 "$seconds" "$@" > "$out/$run_name.json" 2> "$out/$run_name.out" < /dev/null
	code=$?
	cat "$out/$run_name.json" >> "$out/$run_name.out"
	echo "exit-status: $code" >> "$out/$run_name.out"
}
# holds CHECK STEP FILTER: jq finds FILTER true in what STEP printed.
holds() {
	if jq -e "$3" "$out/$2.json" > /dev/null 2>&1; then pass "$1" "$3"; else fail "$1" "not true: $3, of $(head -c 160 "$out/$2.json" | tr '\n' ' ')"; shows "$out/$2.out"; fi
}
# refuses STEP ID: the last command failed with the error ID.
refuses() {
	if [ "$code" != 0 ] && grep -F -e "($2)" "$out/$run_name.out" > /dev/null; then pass "$1" "$2"; else fail "$1" "wanted ($2), exit $code: $(tail -n 3 "$out/$run_name.out" | tr '\n' ' ')"; shows "$out/$run_name.out"; fi
}
# did STEP: the step succeeded and says that it changed something.
did() {
	exits "$1" 0
	holds "$1-changed" "$1" '.changed == true'
}
# store PREFIX ELEVATE NAME: the reads and changes of a container NAME of the
# caller's store, or of root's with ELEVATE set to elevate.
store() {
	p=$1
	e=$2
	n=$3
	spec="{\"image\": \"$alpine\", \"name\": \"$n\", \"command\": [\"sh\", \"-c\", \"trap exit TERM; echo started-$n; while :; do sleep 1; done\"], \"environment\": [{\"name\": \"GREETING\", \"value\": \"hi-there\"}]}"
	seconds=180
	ask $p-run $e containers run --spec "$spec" --json
	did $p-run
	seconds=120
	ask $p-list $e containers list --json
	exits $p-list 0
	holds $p-listed $p-list "any(.name == \"$n\" and .state == \"running\" and .image == \"$alpine\" and .devbox == false)"
	run $p-table $e containers list
	exits $p-table 0
	check $p-table-row "$n" "$out/$p-table.out"
	ask $p-inspect $e containers inspect $n --json
	exits $p-inspect 0
	holds $p-inspected $p-inspect ".name == \"$n\" and .state == \"running\" and (.environment | any(.name == \"GREETING\" and .value == null))"
	lacks $p-inspect-no-value 'hi-there' "$out/$p-inspect.json"
	ask $p-env $e containers env $n --json
	exits $p-env 0
	check $p-env-value 'hi-there' "$out/$p-env.json"
	ask $p-stats $e containers stats --json
	exits $p-stats 0
	holds $p-stats-memory $p-stats 'any(.memory_bytes > 0 and .processes > 0)'
	ask $p-processes $e containers processes $n --json
	exits $p-processes 0
	holds $p-processes-sleep $p-processes 'any(.command | tostring | test("sleep"))'
	ask $p-logs $e containers logs $n --lines 20 --json
	exits $p-logs 0
	check $p-logs-line "started-$n" "$out/$p-logs.json"
	ask $p-images $e containers images --json
	exits $p-images 0
	holds $p-images-alpine $p-images "any(.names | index(\"$alpine\"))"
	ask $p-networks $e containers networks --json
	exits $p-networks 0
	holds $p-networks-array $p-networks 'type == "array"'
	ask $p-usage $e containers usage --json
	exits $p-usage 0
	holds $p-usage-object $p-usage 'type == "object"'
	seconds=60
	ask $p-pause $e containers pause $n --json
	did $p-pause
	ask $p-paused $e containers inspect $n --json
	holds $p-is-paused $p-paused '.state == "paused"'
	ask $p-resume $e containers resume $n --json
	did $p-resume
	ask $p-stop $e containers stop $n --json
	did $p-stop
	ask $p-stopped $e containers inspect $n --json
	holds $p-is-stopped $p-stopped '(.state == "exited" or .state == "stopped") and .stopped_by_person == true'
	ask $p-stop-again $e containers stop $n --json
	exits $p-stop-again 0
	holds $p-stop-unchanged $p-stop-again '.changed == false'
	run $p-pause-stopped $e containers pause $n --json
	refuses $p-pause-stopped-refused CTR-113
	ask $p-start $e containers start $n --json
	did $p-start
	ask $p-start-again $e containers start $n --json
	exits $p-start-again 0
	holds $p-start-unchanged $p-start-again '.changed == false'
	ask $p-restart $e containers restart $n --json
	did $p-restart
	ask $p-rename $e containers rename $n $n-new --json
	did $p-rename
	ask $p-rename-back $e containers rename $n-new $n --json
	did $p-rename-back
	ask $p-stop-end $e containers stop $n --json
	did $p-stop-end
	ask $p-remove $e containers remove $n --json
	did $p-remove
	ask $p-gone $e containers list --json
	holds $p-removed $p-gone "all(.name != \"$n\")"
	run $p-missing $e containers inspect $n --json
	refuses $p-missing-refused CTR-103
}
# round PREFIX ELEVATE FOLDER: a container with a port, a folder, a volume over
# a folder of the image, limits, a health check and a restart policy goes
# through a checkpoint file in FOLDER, which has the volume's files and owners,
# and no file of the image that was removed. The file is refused while the
# volume is there, and a restore that fails leaves no container and no volume.
round() {
	p=$1-round
	e=$2
	seconds=300
	rm -rf "$HOME/bound"
	mkdir "$HOME/bound"
	echo page > "$HOME/bound/page"
	spec="{\"image\": \"$alpine\", \"name\": \"full\", \"command\": [\"sh\", \"-c\", \"trap exit TERM; while :; do sleep 1; done\"], \"ports\": [{\"host\": 8084, \"container\": 80, \"protocol\": \"tcp\"}], \"folders\": [{\"source\": \"$HOME/bound\", \"target\": \"/data\", \"read_only\": true}, {\"volume\": \"fullvol\", \"target\": \"/etc/apk\"}], \"restart\": \"always\", \"cpus\": 1.5, \"memory\": 268435456, \"processes\": 100, \"health\": {\"command\": [\"true\"], \"every\": 30}}"
	ask $p-run $e containers run --spec "$spec" --json
	did $p-run
	run $p-write $e podman exec full sh -c 'cd /etc/apk && rm repositories && echo kept > file && chown 5:6 file && chown 7:8 .'
	exits $p-write 0
	ask $p-file $e containers checkpoint full --to-file --json
	exits $p-file 0
	file=$(jq -r .file "$out/$p-file.json")
	matches $p-name "^$3/full-[0-9]{8}-[0-9]{6}\.tar\.gz\$" "$file"
	ask $p-remove $e containers remove full --force --json
	did $p-remove
	run $p-taken $e containers restore --from-file "$file" --json
	refuses $p-taken-refused CTR-106
	ask $p-volume $e containers volume remove fullvol --json
	did $p-volume
	run $p-busy $e podman run -d --name busy -p 8084:80 "$alpine" sleep 600
	exits $p-busy 0
	run $p-failed $e containers restore --from-file "$file" --json
	refuses $p-failed-refused CTR-107
	run $p-failed-rest $e sh -c 'podman ps -a --format "{{.Names}}"; podman volume ls -q'
	exits $p-failed-rest 0
	lacks $p-failed-left-nothing '^full' "$out/$p-failed-rest.out"
	run $p-busy-gone $e podman rm -f -t 2 busy
	exits $p-busy-gone 0
	ask $p-restore $e containers restore --from-file "$file" --json
	did $p-restore
	run $p-read $e podman exec full sh -c 'cat /etc/apk/file /data/page; stat -c %u:%g /etc/apk/file; ls -a /etc/apk'
	check $p-volume-kept '^kept$' "$out/$p-read.out"
	check $p-owner-kept '^5:6$' "$out/$p-read.out"
	check $p-folder '^page$' "$out/$p-read.out"
	lacks $p-removed-stays-so '^repositories$' "$out/$p-read.out"
	ask $p-list $e containers list --json
	holds $p-port $p-list 'any(.name == "full" and .state == "running" and (.ports | any(.host == 8084 and .container == 80)))'
	run $p-restart $e podman restart -t 2 full
	exits $p-restart 0
	run $p-again $e podman exec full sh -c 'cat /etc/apk/file; stat -c "folder %u:%g" /etc/apk'
	check $p-volume-stays '^kept$' "$out/$p-again.out"
	check $p-volume-owner '^folder 7:8$' "$out/$p-again.out"
	run $p-clean $e podman rm -f -t 2 full
	exits $p-clean 0
	run $p-volume-gone $e podman volume rm fullvol
	exits $p-volume-gone 0
	run $p-file-gone $e rm "$file"
	exits $p-file-gone 0
	rm -rf "$HOME/bound"
}
"#;

/// The steps on alice's own store, as her with elevate unlocked in her pane.
const SCRIPT: &str = r#"seconds=900
run load-alpine podman load -i "$disk/alpine.tar"
exits load-alpine 0
run load-nginx podman load -i "$disk/nginx.tar"
exits load-nginx 0

run usage-error containers frobnicate
exits usage-error 2
run short-name containers pull alpine
refuses short-name-refused CTR-104
seconds=120
ask trust containers trust --json
exits trust 0
holds trust-json trust 'type != "null"'

store own '' cbox

# Networks and volumes.
seconds=180
ask run-net containers run --spec "{\"image\": \"$alpine\", \"name\": \"cnetbox\", \"command\": [\"sh\", \"-c\", \"trap exit TERM; while :; do sleep 1; done\"]}" --json
did run-net
ask net-create containers network create --spec '{"name": "cnet"}' --json
did net-create
ask net-list containers networks --json
holds net-listed net-list 'any(.name == "cnet")'
ask net-connect containers connect cnet cnetbox --json
did net-connect
ask net-inspect containers inspect cnetbox --json
holds net-connected net-inspect '.networks | index("cnet")'
ask net-disconnect containers disconnect cnet cnetbox --json
did net-disconnect
ask net-rm containers network remove cnet --json
did net-rm
ask vol-create containers volume create cvol --json
did vol-create
ask vol-list containers volumes --json
holds vol-listed vol-list 'any(.name == "cvol")'
ask vol-rm containers volume remove cvol --json
did vol-rm
ask vol-prune containers volume prune --json
exits vol-prune 0
holds vol-prune-json vol-prune 'has("changed")'

# An image in use is kept.
ask images containers images --json
image=$(jq -r ".[] | select(.names | index(\"$alpine\")) | .id" "$out/images.json" | head -n 1)
matches image-id '^[0-9a-f]{12,64}$' "${image#sha256:}"
run image-used containers image remove "$image" --json
refuses image-used-refused CTR-109
ask image-prune containers image prune --json
exits image-prune 0
holds image-prune-json image-prune 'has("changed")'
ask net-box-stop containers stop cnetbox --json
did net-box-stop
ask net-box-rm containers remove cnetbox --json
did net-box-rm

# Secrets: the value, with the newline at its end, is the container's byte for
# byte, and remove takes the container's secrets with it.
seconds=180
spec="{\"image\": \"$alpine\", \"name\": \"csec\", \"command\": [\"sh\", \"-c\", \"trap exit TERM; while :; do sleep 1; done\"], \"secret_names\": [\"TOKEN\", \"OTHER\"], \"health\": {\"command\": [\"false\"], \"every\": 60}}"
run secret-run sh -c 'printf "TOKEN\000line-one\n\000OTHER\000x\000" | containers run --spec "$1" --json' sh "$spec"
exits secret-run 0
run secret-value podman exec csec sh -c 'printf %s "$TOKEN" | od -An -tx1'
exits secret-value 0
equals secret-bytes "6c 69 6e 65 2d 6f 6e 65 0a" "$(grep -v '^exit-status' "$out/secret-value.out" | tr -s ' \n' ' ' | sed 's/^ //; s/ $//')"
ask secret-list containers secrets --json
holds secret-listed secret-list 'any(.name == "csec-TOKEN") and any(.name == "csec-OTHER")'
lacks secret-no-value 'line-one' "$out/secret-list.json"
run loose sh -c 'printf x | podman secret create loose -'
exits loose 0
ask secret-rm containers secret remove loose --json
did secret-rm
ask health containers health csec --json
exits health 0
holds health-is-told health '.health != null and .health != "healthy"'
ask secret-stop containers stop csec --json
did secret-stop
ask secret-rename containers rename csec csec-renamed --json
did secret-rename
ask secret-remove containers remove csec-renamed --json
did secret-remove
ask secret-after containers secrets --json
holds secrets-gone secret-after 'length == 0'
spec="{\"image\": \"$alpine\", \"name\": \"cfail\", \"command\": [\"/no-such-program\"], \"secret_names\": [\"TOKEN\"]}"
run failed-run sh -c 'printf "TOKEN\000value\000" | containers run --spec "$1" --json' sh "$spec"
if [ "$code" != 0 ]; then pass failed-run-failed "exit $code"; else fail failed-run-failed "a run of no program succeeded"; fi
ask failed-secrets containers secrets --json
holds failed-run-left-no-secret failed-secrets 'length == 0'
run failed-gone podman container exists cfail
exits failed-gone 1

# A follow of nginx's log sees the line of a request within 5 seconds, and
# ends when the container stops.
seconds=300
spec="{\"image\": \"$nginx\", \"name\": \"cweb\", \"ports\": [{\"host\": 8083, \"container\": 80, \"protocol\": \"tcp\"}]}"
ask web-run containers run --spec "$spec" --json
did web-run
waits web-fetch 120 curl -s -f -m 5 http://127.0.0.1:8083/
seconds=120
ask web-list containers list --json
holds web-port web-list 'any(.name == "cweb" and (.ports | any(.host == 8083 and .container == 80)))'
rm -f "$out/follow.code"
( timeout -k 2 90 containers follow cweb --logs --lines 50 --output json > "$out/follow.out" 2> "$out/follow.err" < /dev/null; echo "$?" > "$out/follow.code" ) &
sleep 5
run web-probe curl -s -m 5 http://127.0.0.1:8083/follow-probe
exits web-probe 0
i=0
until jq -e 'select(.kind == "line" and (.text | test("follow-probe")))' "$out/follow.out" > /dev/null 2>&1 || [ $i -ge 5 ]; do
	sleep 1
	i=$((i + 1))
done
if [ $i -lt 5 ]; then pass follow-line "the request's line came within $i s"; else fail follow-line "no line of the request in 5 s: $(tail -n 2 "$out/follow.out" "$out/follow.err" | tr '\n' ' ')"; fi
ask web-stop containers stop cweb --json
did web-stop
i=0
while [ ! -s "$out/follow.code" ] && [ $i -lt 30 ]; do
	sleep 1
	i=$((i + 1))
done
equals follow-exit 0 "$(cat "$out/follow.code" 2> /dev/null)"
check follow-ended '"kind": *"ended", *"why": *"stopped"' "$out/follow.out"
seconds=60
run stats-follow sh -c 'timeout -k 2 12 containers follow --stats --output json'
check stats-follow-line '"kind": *"stats"' "$out/stats-follow.out"
ask web-remove containers remove cweb --json
did web-remove

# A container on no network has its loopback alone.
spec="{\"image\": \"$alpine\", \"name\": \"calone\", \"network\": \"none\", \"command\": [\"sleep\", \"60\"]}"
ask alone containers run --spec "$spec" --json
did alone
run alone-links podman exec calone cat /proc/net/dev
check alone-lo ' lo:' "$out/alone-links.out"
lacks alone-no-network 'eth[0-9]*:' "$out/alone-links.out"
ask alone-remove containers remove calone --force --json
did alone-remove

# A checkpoints folder that is not the caller's is refused, then a checkpoint
# to a file and a restore from it under a new name.
seconds=300
spec="{\"image\": \"$alpine\", \"name\": \"cck\", \"command\": [\"sh\", \"-c\", \"trap exit TERM; echo marked > /tmp/mark; while :; do sleep 1; done\"], \"secret_names\": [\"KEEP\"]}"
ask ck-run sh -c 'printf "KEEP\000kept\000" | containers run --spec "$1" --json' sh "$spec"
did ck-run
sleep 2
run folder-made elevate mkdir -m 700 "$HOME/checkpoints"
exits folder-made 0
run folder-other containers checkpoint cck --to-file --json
refuses folder-other-refused CTR-111
run folder-still-up podman inspect --format '{{.State.Running}}' cck
check folder-container-runs '^true$' "$out/folder-still-up.out"
run folder-gone elevate rmdir "$HOME/checkpoints"
exits folder-gone 0
ask ck-file containers checkpoint cck --to-file --json
exits ck-file 0
file=$(ls "$HOME"/checkpoints/cck-*.tar.gz 2> /dev/null | head -n 1)
matches ck-name '/checkpoints/cck-[0-9]{8}-[0-9]{6}\.tar\.gz$' "$file"
equals ck-mode 600 "$(stat -c %a "$file" 2> /dev/null)"
equals ck-folder-mode 700 "$(stat -c %a "$HOME/checkpoints" 2> /dev/null)"
ask ck-restore containers restore --from-file "$file" --name cck2 --json
did ck-restore
run ck-mark podman exec cck2 cat /tmp/mark
check ck-state-kept '^marked$' "$out/ck-mark.out"
run ck-shm podman exec cck2 grep ' /dev/shm ' /proc/mounts
check ck-shm-kept ' /dev/shm tmpfs ' "$out/ck-shm.out"

# Crafted archives: the same checkpoint with a mount of /system/settings, with
# a hook, with a key that only Go takes for `mounts`, with a read-only path of
# its own, which a link in a volume could lead out of it, and in config.dump
# with another of her secrets.
crafted="$HOME/checkpoints/crafted.tar.gz"
run craft-secret sh -c 'printf other | podman secret create other -'
exits craft-secret 0
mkdir -p "$out/craft"
run craft-unpack tar -xf "$file" -C "$out/craft"
exits craft-unpack 0
# craft STEP DUMP WHY FILTER: the file with FILTER applied to DUMP is refused
# with a message that has WHY in it.
craft() {
	cp "$out/craft/$2" "$out/$2.kept"
	jq "$4" "$out/$2.kept" > "$out/craft/$2"
	run "craft-$1-pack" sh -c 'cd "$1" && tar -czf "$2" -- *' sh "$out/craft" "$crafted"
	exits "craft-$1-pack" 0
	chmod 600 "$crafted"
	run "craft-$1" containers restore --from-file "$crafted" --name cck3 --json
	refuses "craft-$1-refused" CTR-111
	check "craft-$1-why" "$3" "$out/craft-$1.out"
	mv "$out/$2.kept" "$out/craft/$2"
}
settings='{"destination": "/mnt/settings", "type": "bind", "source": "/system/settings", "options": ["rbind"]}'
craft mount spec.dump '/system/settings' ".mounts += [$settings]"
craft hook spec.dump 'hooks' '.hooks = {"prestart": [{"path": "/system/commands/true"}]}'
craft key spec.dump 'Mounts' ".Mounts = .mounts + [$settings]"
craft path spec.dump 'readonlyPaths name /data/s/shadow' '.linux.readonlyPaths += ["/data/s/shadow"]'
craft secret config.dump 'other' '.secret_env.KEEP.name = "other"'
run craft-none podman ps -a --format '{{.Names}}'
lacks craft-no-container '^cck3$' "$out/craft-none.out"

# The restored copy has the secret of the first, so it stays until both are
# gone.
ask ck-remove containers remove cck --force --json
did ck-remove
ask ck-restart containers restart cck2 --json
did ck-restart
run ck-secret podman exec cck2 printenv KEEP
check ck-secret-kept '^kept$' "$out/ck-secret.out"
# The first digits of an ID name no container, where Podman takes them.
run id-short sh -c 'containers stop "$(podman inspect --format "{{.Id}}" cck2 | cut -c1-3)" --json'
refuses id-short-refused CTR-103
run id-start sh -c 'containers inspect "$(podman inspect --format "{{.Id}}" cck2 | cut -c1-12)" --json'
exits id-start 0
ask ck-remove2 containers remove cck2 --force --json
did ck-remove2
run ck-secrets podman secret ls --format '{{.Name}}'
lacks ck-secret-gone '^cck-KEEP$' "$out/ck-secrets.out"
run craft-clean podman secret rm other
exits craft-clean 0

# A restore that a signal stops while it copies the file, as the stop of a
# task in the web console does, takes its copy away.
seconds=300
spec="{\"image\": \"$alpine\", \"name\": \"cbig\", \"command\": [\"sh\", \"-c\", \"trap exit TERM; head -c 200000000 /dev/urandom > /big; touch /written; while :; do sleep 1; done\"]}"
ask stop-run containers run --spec "$spec" --json
did stop-run
waits stop-written 300 podman exec cbig test -e /written
ask stop-file containers checkpoint cbig --to-file --json
exits stop-file 0
file=$(jq -r .file "$out/stop-file.json")
work="$HOME/checkpoints/.work"
run stop-restore sh -c 'containers restore --from-file "$1" --name cbig2 & for n in $(seq 1 200); do [ -n "$(ls -A "$2")" ] && break; sleep 0.05; done; kill -TERM $!; wait $!' sh "$file" "$work"
exits stop-restore 1
check stop-words 'stopped by a signal' "$out/stop-restore.out"
equals stop-work-empty '' "$(ls -A "$work" 2>&1)"
run stop-clean podman rm -f -t 2 cbig
exits stop-clean 0
rm -f "$file"

round own '' "$HOME/checkpoints"
"#;

/// The steps on root's store and on a service's, as alice through elevate,
/// which her pane has unlocked.
const ROOT_SCRIPT: &str = r#"seconds=900
run load-alpine elevate podman load -i "$disk/alpine.tar"
exits load-alpine 0

store root elevate rbox

# A root container whose folder is swapped for a link to /system/settings is
# refused at its next start, naming the folder.
seconds=180
rm -rf "$HOME/bound" "$HOME/bound.real"
mkdir "$HOME/bound"
echo page > "$HOME/bound/page"
spec="{\"image\": \"$alpine\", \"name\": \"rootbind\", \"command\": [\"sh\", \"-c\", \"trap exit TERM; while :; do sleep 1; done\"], \"folders\": [{\"source\": \"$HOME/bound\", \"target\": \"/data\", \"read_only\": false}]}"
ask bind-run elevate containers run --spec "$spec" --json
did bind-run
run bind-read elevate podman exec rootbind sh -c 'cat /data/page; touch /data/mine'
check bind-page '^page$' "$out/bind-read.out"
check bind-not-its-own 'Permission denied' "$out/bind-read.out"
ask bind-stop elevate containers stop rootbind --json
did bind-stop
mv "$HOME/bound" "$HOME/bound.real"
ln -s /system/settings "$HOME/bound"
run bind-start elevate containers start rootbind --json
if [ "$code" != 0 ]; then pass bind-refused "exit $code"; else fail bind-refused "the container started over the link"; fi
check bind-names-folder "$HOME/bound|/system/settings" "$out/bind-start.out"
ask bind-state elevate containers inspect rootbind --json
holds bind-not-running bind-state '.state != "running"'
run bind-clean elevate podman rm -f -t 2 rootbind
exits bind-clean 0
rm -rf "$HOME/bound" "$HOME/bound.real"

round root elevate /shared/checkpoints

# A service of service add, whose image is in its own storage.
file=/system/settings/spark/services/web.toml
options="--root /system/state/services/web/storage --runroot /system/live/containers/services/web/storage --tmpdir /system/live/containers/services/web/libpod"
spec="{\"image\": \"$nginx\", \"ports\": [{\"host\": 8082, \"container\": 80, \"protocol\": \"tcp\"}]}"
ask add-dry elevate service add web --container --spec "$spec" --dry-run --json
exits add-dry 0
holds add-dry-json add-dry 'type == "object"'
check add-dry-listen 'network\.listen' "$out/add-dry.json"
run add-dry-wrote-nothing elevate test ! -e "$file"
exits add-dry-wrote-nothing 0
seconds=900
run add-load elevate podman $options load -i "$disk/nginx.tar"
exits add-load 0
seconds=180
ask add elevate service add web --container --spec "$spec" --json
did add
run add-file elevate cat "$file"
check add-marked '^# made by service add$' "$out/add-file.out"
check add-listens 'network\.listen = \[8082\]' "$out/add-file.out"
run add-again elevate service add web --container --spec "$spec" --json
refuses add-again-refused CTR-106
seconds=300
run web-start elevate service web start
exits web-start 0
waits web-fetch 600 curl -s -m 5 http://127.0.0.1:8082/
check web-welcome '<title>Welcome to nginx!</title>' "$out/web-fetch.out"
seconds=120
ask web-list elevate containers --service web list --json
exits web-list 0
holds web-listed web-list 'any(.name == "service-web" and .state == "running")'
seconds=300
ask web-remove elevate service remove web --json
did web-remove
run web-file-gone elevate test ! -e "$file"
exits web-file-gone 0
run web-state-kept elevate test -d /system/state/services/web
exits web-state-kept 0
run web-port-closed curl -s -m 5 http://127.0.0.1:8082/
if [ "$code" != 0 ]; then pass web-stopped "exit $code"; else fail web-stopped "the port still answers"; fi
# Nothing starts a service whose file is gone, which Spark knew.
run web-start-gone elevate service web start
if [ "$code" != 0 ]; then pass web-not-started "exit $code"; else fail web-not-started "a removed service started"; fi
check web-gone-words 'no service is called web' "$out/web-start-gone.out"

# A service reaches nothing in a home folder, so one is refused as it is
# asked for.
mkdir -p "$HOME/site"
spec="{\"image\": \"$nginx\", \"ports\": [{\"host\": 8082, \"container\": 80, \"protocol\": \"tcp\"}], \"folders\": [{\"source\": \"$HOME/site\", \"target\": \"/usr/share/nginx/html\", \"read_only\": true}]}"
run home-dry elevate service add web --container --spec "$spec" --dry-run --json
refuses home-refused CTR-110
check home-named "$HOME lets only" "$out/home-dry.out"
rmdir "$HOME/site"

# A service with a folder of alice's, in the image it left, starts, and is
# refused at its next start once the folder is a link to /system/settings.
me=$(id -un)
run folder-top elevate mkdir -p /shared/csite
exits folder-top 0
run folder-owner elevate chown "$me" /shared/csite
exits folder-owner 0
mkdir -p /shared/csite/html
echo from-alice > /shared/csite/html/index.html
spec="{\"image\": \"$nginx\", \"ports\": [{\"host\": 8082, \"container\": 80, \"protocol\": \"tcp\"}], \"folders\": [{\"source\": \"/shared/csite/html\", \"target\": \"/usr/share/nginx/html\", \"read_only\": true}]}"
ask folder-add elevate service add web --container --spec "$spec" --json
did folder-add
run folder-file elevate cat "$file"
check folder-asker "^asker = \"$me\"\$" "$out/folder-file.out"
seconds=300
run folder-start elevate service web start
exits folder-start 0
waits folder-fetch 600 curl -s -m 5 http://127.0.0.1:8082/
check folder-page '^from-alice$' "$out/folder-fetch.out"
run folder-stop elevate service web stop
exits folder-stop 0
mv /shared/csite/html /shared/csite/html.real
ln -s /system/settings /shared/csite/html
run folder-swapped elevate service web start
if [ "$code" != 0 ]; then pass folder-refused "exit $code"; else fail folder-refused "the service started over the link"; fi
check folder-named '/shared/csite/html is a symbolic link' "$out/folder-swapped.out"
rm /shared/csite/html
mv /shared/csite/html.real /shared/csite/html
run folder-back elevate service web start
exits folder-back 0
ask folder-remove elevate service remove web --forget --json
did folder-remove
run folder-clean elevate rm -rf /shared/csite
exits folder-clean 0

# A network is named by its whole name: Podman would take the first digits
# of its ID for it.
seconds=60
ask net-ids elevate containers networks --json
exits net-ids 0
short=$(jq -r '.[] | select(.name == "podman") | .id[0:2]' "$out/net-ids.json")
run net-short elevate containers network remove "$short" --json
refuses net-short-refused CTR-103
"#;

/// Writes the case's two scripts into `staged`, the folder of the disk of
/// archives.
pub(super) fn stage(staged: &Path) -> Result<(), String> {
    for (file, test, body) in [
        ("run-cli.sh", "containers-cli", SCRIPT),
        ("run-cli-root.sh", "containers-cli-root", ROOT_SCRIPT),
    ] {
        let text = super::containers_podman::script(test, &format!("{HELPERS}{body}"))?;
        let path = staged.join(file);
        std::fs::write(&path, text).map_err(|err| format!("writing {}: {err}", path.display()))?;
    }
    Ok(())
}

fn containers_cli(vm: &mut Vm, case: &Case) -> Result<(), String> {
    ready(vm, case)?;
    install(vm, PODMAN_FILE, true)?;
    // Each first run asks in the pane, alice's and root's apart (ADR 0493).
    first_run(vm, "podman --version", "podman version 6.2.1")?;
    unlock(vm)?;
    first_run(vm, "elevate podman --version", "podman version 6.2.1")?;
    // Each script's elevated steps need the pane's unlock, which lasts 15
    // minutes.
    unlock(vm)?;
    run_script(vm, "run-cli.sh", "containers-cli", RUN_SECONDS)?;
    unlock(vm)?;
    run_script(vm, "run-cli-root.sh", "containers-cli-root", ROOT_SECONDS)?;
    power_off(vm)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_of_the_scripts_runs_under_a_helper_with_a_deadline() {
        for script in [SCRIPT, ROOT_SCRIPT, HELPERS] {
            for line in script.lines().map(str::trim) {
                let command = line.starts_with("containers ")
                    || line.starts_with("podman ")
                    || line.starts_with("service ")
                    || line.starts_with("elevate ")
                    || line.starts_with("curl ");
                assert!(!command, "{line}");
            }
        }
    }

    #[test]
    fn every_step_s_outcome_is_checked() {
        // These two are read by a later line, which checks what they printed.
        const READ_LATER: &[&str] = &["images", "stats-follow"];
        for script in [SCRIPT, ROOT_SCRIPT] {
            let lines: Vec<&str> = script.lines().collect();
            for (at, line) in lines.iter().enumerate() {
                if !line.starts_with("run ") && !line.starts_with("ask ") {
                    continue;
                }
                let step = line.split(' ').nth(1).unwrap();
                let next = lines.get(at + 1).copied().unwrap_or("");
                let checked = ["exits ", "did ", "refuses ", "holds ", "check ", "lacks "]
                    .iter()
                    .any(|helper| next.starts_with(helper))
                    || next.starts_with("if [ \"$code\"");
                assert!(checked || READ_LATER.contains(&step), "{step}");
            }
        }
    }

    #[test]
    fn a_spec_holds_only_the_fields_the_command_takes() {
        const FIELDS: &[&str] = &[
            "image", "name", "command", "environment", "value", "secret_names", "ports", "host",
            "container", "protocol", "folders", "source", "target", "read_only", "health", "every",
            "network", "volume", "restart", "cpus", "memory", "processes",
        ];
        let text = format!("{HELPERS}{SCRIPT}{ROOT_SCRIPT}").replace("\\\"", "\"");
        for spec in text.lines().filter(|line| line.contains("{\"image\"")) {
            let mut rest = spec;
            while let Some(at) = rest.find("\": ") {
                let key = rest[..at].rsplit('"').next().unwrap();
                assert!(FIELDS.contains(&key), "{key} in {spec}");
                rest = &rest[at + 3..];
            }
        }
    }

    #[test]
    fn the_scripts_end_with_the_names_the_case_looks_for() {
        for (test, body) in [("containers-cli", SCRIPT), ("containers-cli-root", ROOT_SCRIPT)] {
            let text = super::super::containers_podman::script(test, body).unwrap();
            assert!(text.starts_with(&format!("#!/bin/sh\ncase={test}\n")));
            assert!(text.ends_with("finish\n"));
        }
        let podman = include_str!("containers-podman.rs");
        assert!(podman.contains("super::containers_cli::stage(root)?;"));
    }
}
