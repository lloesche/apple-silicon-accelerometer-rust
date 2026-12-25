#!/bin/bash
# spud as a service of the user who runs this: started at login, no root.
#
#   service.sh install PATH_TO_SPUD   installs it, or updates it, and starts it
#   service.sh uninstall              stops it and removes what install made
#
# It makes three files:
#
#   ~/.local/bin/spud
#   ~/Library/LaunchAgents/local.spud.plist
#   ~/Library/Logs/spud.log
#
# SPUD_LABEL names the service otherwise than local.spud, for tests.
set -euo pipefail

label="${SPUD_LABEL:-local.spud}"
program="$HOME/.local/bin/spud"
plist="$HOME/Library/LaunchAgents/$label.plist"
log="$HOME/Library/Logs/spud.log"
domain="gui/$(id -u)"

fail() {
	echo "$*" >&2
	exit 1
}

loaded() {
	launchctl print "$domain/$label" >/dev/null 2>&1
}

running() {
	launchctl print "$domain/$label" 2>/dev/null | grep -q '^[[:space:]]*state = running$'
}

# Stops the service, and waits until it is gone: launchd does not take it
# back before.
stop() {
	loaded || return 0
	launchctl bootout "$domain/$label" 2>/dev/null || true
	for _ in {1..100}; do
		loaded || return 0
		sleep 0.1
	done
	fail "the service $label does not stop"
}

install_service() {
	local built="$1"
	[ -x "$built" ] || fail "no program at $built"
	for folder in /Library/LaunchAgents /Library/LaunchDaemons; do
		[ ! -e "$folder/$label.plist" ] ||
			fail "the installer has put spud here: run sudo spud-uninstall first"
	done
	if [ -e "$program" ] && [ ! -e "$plist" ]; then
		fail "$program is there already, and not from here: move it away first"
	fi
	mkdir -p "$(dirname "$program")" "$(dirname "$plist")" "$(dirname "$log")"

	# Each under another name first, then in place at once. The program is a
	# new file, not the old one written over: macOS kills programs whose
	# file changes.
	cp "$(dirname "$0")/service.plist" "$plist.new"
	plutil -replace Label -string "$label" "$plist.new"
	plutil -insert ProgramArguments.0 -string "$program" "$plist.new"
	plutil -replace StandardErrorPath -string "$log" "$plist.new"
	cp "$built" "$program.new"

	stop
	mv -f "$plist.new" "$plist"
	mv -f "$program.new" "$program"
	launchctl bootstrap "$domain" "$plist"

	# Without a sensor it stops at once: a moment tells.
	sleep 2
	if ! running; then
		tail -n 5 "$log" >&2 || true
		fail "installed, but it does not run (see above, and $log)"
	fi
	echo "spud runs, and starts at login. Its log: $log"
}

uninstall_service() {
	if [ ! -e "$plist" ]; then
		stop
		echo "spud is not installed as a service"
		return
	fi
	stop
	rm -f "$program" "$plist" "$log"
	echo "spud is stopped and removed"
}

[ "$(id -u)" -ne 0 ] || fail "run this without sudo: the service is yours, not root's"
case "${1:-}" in
install) install_service "${2:?the path to spud}" ;;
uninstall) uninstall_service ;;
*) fail "service.sh install PATH_TO_SPUD, or service.sh uninstall" ;;
esac
