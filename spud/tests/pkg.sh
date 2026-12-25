#!/bin/bash
# Tries what the installer's scripts do, without root and without installing:
#
#   pkg.sh PATH_TO_SPUD
#
# The places are in a temporary folder and the service has a name of its own.
# launchd is the real one, except where only root may use it. macOS clears
# the folder by itself.
set -euo pipefail

spud="$1"
here="$(cd "$(dirname "$0")" && pwd)"
macos="$here/../macos"
. "$macos/pkg/scripts/lib.sh"

work="$(mktemp -d "${TMPDIR:-/tmp}/spud-test.XXXXXX")"
label="local.spud.test$$"
agents="$work/agents" daemons="$work/daemons" links="$work/bin"
home="$work/Application Support/spud"
package="local.spud.test$$.pkg"
me="gui/$(id -u)"
trap 'launchctl bootout "$me/$label" 2>/dev/null || true' EXIT

failed=0
# is WHAT GOT WANTED
is() {
	if [ "$2" = "$3" ]; then
		echo "ok     $1"
	else
		echo "FAILED $1: got '$2', not '$3'"
		failed=1
	fi
}
yes_no() {
	if "$@"; then echo yes; else echo no; fi
}

# Puts the files where the installer would.
unpack() {
	mkdir -p "$agents" "$daemons" "$home"
	cp "$spud" "$home/spud.new"
	mv -f "$home/spud.new" "$home/spud"
	cp "$macos/pkg/scripts/lib.sh" "$macos/pkg/spud-uninstall" "$home"
	cp "$spud" "$home/spud-top"
}

# A program that answers like spud on another Mac.
answering() {
	printf '#!/bin/bash\necho "%s"\n' "$1" >"$work/fake"
	chmod 755 "$work/fake"
	echo "$work/fake"
}

echo "       asking launchd:"
is "a Mac where only root can is recognised" "$(check "$me" "$(answering 'needs root')")" "needs root"
is "a Mac without sensors is recognised" "$(check "$me" "$(answering 'no sensors')")" "no sensors"
is "the job that asks is gone" "$(yes_no loaded "$me" "$label.check")" no

here_works="$(check "$me" "$spud")"
echo "       this Mac: $here_works"

echo "       deciding:"
# decide USER_ANSWER ROOT_ANSWER
decide() {
	(
		check() { if [ "$1" = system ]; then echo "$root_answer"; else echo "$user_answer"; fi; }
		user_answer="$1" root_answer="$2"
		find_way any 2>/dev/null
	)
}
is "the user is enough" "$(decide works 'must not be asked')" agent
is "only root can" "$(decide 'needs root' works)" daemon
is "not even root can" "$(decide 'needs root' 'no sensors')" ""
is "no sensors" "$(decide 'no sensors' works)" ""
is "spud does not even start" "$(decide 'no answer' works)" ""
is "nobody is logged in" "$( (user_at_screen() { :; }; find_way any) 2>&1 || true)" \
	"spud: log in first: this has to be tried as a user"

echo "       names that are taken:"
unpack
link_programs
is "its own earlier installation is no obstacle" "$(refuse_others 2>&1 && echo fine)" fine
ln -sfn /somewhere/else "$links/spud-top"
is "another program is left alone" "$( (refuse_others) 2>&1 || true)" \
	"spud: $links/spud-top is there already, and not from this package"

if [ "$here_works" = works ]; then
	echo "       as a login service:"
	start_service agent "$macos/service.plist"
	is "it runs" "$(yes_no running "$me" "$label")" yes
	first="$(launchctl print "$me/$label" | sed -n 's/^[[:space:]]*pid = //p')"
	is "it is found by its program" "$(ps -axo pid=,comm= | grep -cF "$home/spud")" 1
	unpack
	start_service agent "$macos/service.plist"
	second="$(launchctl print "$me/$label" | sed -n 's/^[[:space:]]*pid = //p')"
	is "an update starts the new one" "$(yes_no [ "$first" != "$second" ])" yes
	is "only one runs" "$(ps -axo pid=,comm= | grep -cF "$home/spud")" 1
	is "its file is right" "$(plutil -lint -s "$agents/$label.plist" && echo fine)" fine
else
	echo "       as a login service: not tried, the sensors cannot be read here"
fi

echo "       as root, with a stand-in for launchd:"
(
	launchctl() {
		echo "$*" >>"$work/calls"
		[ "$1" != print ] || { [ -e "$work/up" ] && echo "	state = running"; }
		[ "$1" != bootstrap ] || : >"$work/up"
	}
	sleep() { :; }
	unload() { launchctl bootout "$1/$2"; }
	start_service daemon "$macos/service.plist"
)
is "it is started for the whole Mac" "$(grep -c "^bootstrap system $daemons/$label.plist$" "$work/calls")" 1
is "the login service is stopped" "$(grep -c "^bootout $me/$label$" "$work/calls")" 1
is "and only one of the two is there" "$(ls "$agents" "$daemons" | grep -c plist)" 1
unload "$me" "$label"

echo "       removing:"
echo mine >"$work/bin/other"
remove_all
is "the service is gone" "$(yes_no loaded "$me" "$label")" no
is "its files are gone" "$(ls -d "$home" "$agents"/* "$daemons"/* 2>/dev/null || true)" ""
is "the other programs are there" "$(ls "$links" | tr '\n' ' ')" "other spud-top "
is "removing again does no harm" "$(remove_all && echo fine)" fine

[ "$failed" -eq 0 ] || exit 1
