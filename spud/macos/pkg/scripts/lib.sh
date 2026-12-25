# What the package's scripts and the uninstaller have in common. Sourced; the
# tests source it too, and put other places and another label in.
#
# spud runs as a login service (a LaunchAgent) where the user can read the
# sensors, and as root (a LaunchDaemon) where only root can. Which of the two
# is found out on the Mac itself, with `spud --check`.
#
# This runs as root: every removal names its place with ${name:?}, which
# stops the script if the name is empty.

# Only what macOS brings along: other tools of the same names differ.
PATH=/usr/bin:/bin:/usr/sbin:/sbin

label=local.spud
agents=/Library/LaunchAgents
daemons=/Library/LaunchDaemons
# Root's own, unlike /usr/local/bin on some Macs: root may have to run it.
home="/Library/Application Support/spud"
links=/usr/local/bin
programs="spud spud-top spud-uninstall"
package=local.spud.pkg
# The app macOS names the service after, by its identifier.
app=local.spud
# Login Items shows the name of its file.
bundle="spud (SPU Daemon).app"

# place NAME: where a program is in $home.
place() {
	case "$1" in
	spud) echo "$home/$bundle/Contents/MacOS/spud" ;;
	*) echo "$home/$1" ;;
	esac
}

fail() {
	echo "spud: $*" >&2
	exit 1
}

# The user at the screen, as a number; nothing at the login window.
user_at_screen() {
	local uid
	uid="$(stat -f %u /dev/console)"
	[ "$uid" -eq 0 ] || echo "$uid"
}

# loaded DOMAIN LABEL
loaded() {
	launchctl print "$1/$2" >/dev/null 2>&1
}

# unload DOMAIN LABEL: stops it, and waits until it is gone. launchd does not
# take it back before.
unload() {
	loaded "$1" "$2" || return 0
	launchctl bootout "$1/$2" 2>/dev/null || true
	for _ in {1..100}; do
		loaded "$1" "$2" || return 0
		sleep 0.1
	done
	fail "the service $1/$2 does not stop"
}

# running DOMAIN LABEL
running() {
	launchctl print "$1/$2" 2>/dev/null | grep -q '^[[:space:]]*state = running$'
}

# check DOMAIN PROGRAM: what `spud --check` says when launchd starts it there,
# as it will start the service. What macOS allows depends on who starts a
# program, so running it from here could give another answer.
check() {
	local domain="$1" program="$2" job="$label.check" folder answer=""
	folder="$(mktemp -d /tmp/spud-check.XXXXXX)"
	# A copy: an installer's scripts are in a folder only root can enter.
	cp "$program" "$folder/spud"
	plutil -create xml1 "$folder/job.plist"
	plutil -insert Label -string "$job" "$folder/job.plist"
	plutil -insert ProgramArguments -json "[\"$folder/spud\", \"--check\"]" "$folder/job.plist"
	plutil -insert RunAtLoad -bool true "$folder/job.plist"
	plutil -insert StandardOutPath -string "$folder/answer" "$folder/job.plist"
	plutil -insert StandardErrorPath -string "$folder/details" "$folder/job.plist"
	touch "$folder/answer" "$folder/details"
	chmod 755 "$folder"
	chmod 644 "$folder/job.plist"
	case "$domain" in
	gui/*) [ "$(id -u)" -ne 0 ] || chown "${domain#gui/}" "$folder/answer" "$folder/details" ;;
	esac

	unload "$domain" "$job"
	launchctl bootstrap "$domain" "$folder/job.plist" >&2 || true
	# It takes a little over 5 seconds at most.
	for _ in {1..150}; do
		answer="$(cat "$folder/answer")"
		[ -z "$answer" ] || break
		sleep 0.1
	done
	unload "$domain" "$job"
	sed "s|^|spud: $domain: |" "$folder/details" >&2
	rm -f "${folder:?}/spud" "${folder:?}/job.plist" "${folder:?}/answer" "${folder:?}/details"
	rmdir "$folder"
	echo "${answer:-no answer}"
}

# find_way PROGRAM: "agent" or "daemon", whichever can read the sensors;
# nothing if neither can. Root is tried only if the user is not enough.
find_way() {
	local uid as_user as_root
	uid="$(user_at_screen)"
	[ -n "$uid" ] || fail "log in first: this has to be tried as a user"
	as_user="$(check "gui/$uid" "$1")"
	echo "spud: as the user: $as_user" >&2
	case "$as_user" in
	works) echo agent ;;
	"needs root")
		as_root="$(check system "$1")"
		echo "spud: as root: $as_root" >&2
		[ "$as_root" != works ] || echo daemon
		;;
	esac
}

# Whom spud runs for, and the user at the screen.
users() {
	{
		user_at_screen
		# In 0.1.0 it was not in an app yet.
		ps -axo uid=,comm= | awk -v program="$(place spud)" -v old="$home/spud" \
			'{ uid = $1; sub(/^ *[0-9]+ +/, ""); if (($0 == program || $0 == old) && uid != 0) print uid }'
	} | sort -u
}

# Stops the service, whichever it is, for every user.
stop_services() {
	local uid
	unload system "$label"
	for uid in $(users); do
		unload "gui/$uid" "$label"
	done
}

remove_services() {
	stop_services
	rm -f "${agents:?}/${label:?}.plist" "${daemons:?}/${label:?}.plist"
}

# start_service agent|daemon TEMPLATE
start_service() {
	local plist domain
	case "$1" in
	agent) plist="$agents/$label.plist" domain="gui/$(user_at_screen)" ;;
	daemon) plist="$daemons/$label.plist" domain=system ;;
	*) fail "no such way to run: $1" ;;
	esac
	remove_services
	cp "$2" "$plist.new"
	plutil -replace Label -string "$label" "$plist.new"
	plutil -insert ProgramArguments.0 -string "$(place spud)" "$plist.new"
	plutil -insert AssociatedBundleIdentifiers -string "$app" "$plist.new"
	# There is no one file that every user may write to; `spud --check` tells
	# what is wrong.
	plutil -remove StandardErrorPath "$plist.new"
	chmod 644 "$plist.new"
	mv -f "$plist.new" "$plist"
	launchctl bootstrap "$domain" "$plist"
	# Without a sensor it stops at once: a moment tells.
	sleep 2
	running "$domain" "$label" || fail "installed, but it does not run"
}

# Makes the programs known in Terminal. The package itself holds only $home:
# a folder in it would get its owner, and /usr/local/bin is not ours.
link_programs() {
	local name
	mkdir -p "$links"
	for name in $programs; do
		ln -sfn "$(place "$name")" "$links/$name"
	done
}

# Whether a name in $links is a link of the package's.
ours() {
	case "$(readlink "$links/$1" || true)" in
	"$home"/*) return 0 ;;
	*) return 1 ;;
	esac
}

# The installer leaves the program of 0.1.0, which was not in an app.
remove_old() {
	rm -f "${home:?}/spud"
}

# Stops spud and removes all that the package put here, and nothing else.
remove_all() {
	local name
	remove_services
	for name in $programs; do
		if ours "$name"; then rm -f "${links:?}/${name:?}"; fi
	done
	remove_old
	rm -rf "${home:?}/${bundle:?}"
	rm -f "${home:?}/spud-top" "${home:?}/spud-uninstall" "${home:?}/lib.sh" \
		"${home:?}/THIRD-PARTY-LICENSES.txt"
	# Stays if somebody put something else in it.
	rmdir "$home" 2>/dev/null || true
	pkgutil --forget "$package" >/dev/null 2>&1 || true
}

# Refuses to go over what the package did not put here.
refuse_others() {
	local uid user_home name
	uid="$(user_at_screen)"
	[ -n "$uid" ] || fail "log in first: this has to be tried as a user"
	user_home="$(dscl . -read "/Users/$(id -un "$uid")" NFSHomeDirectory | sed 's/^NFSHomeDirectory: *//')"
	[ ! -e "$user_home/Library/LaunchAgents/$label.plist" ] ||
		fail "make install has put spud here: run make uninstall first"
	for name in $programs; do
		if [ -e "$links/$name" ] || [ -L "$links/$name" ]; then
			ours "$name" || fail "$links/$name is there already, and not from this package"
		fi
	done
}
