#!/bin/sh
# StackPort: writes or removes /etc/resolver/<tld> so macOS sends names under <tld> to
# StackPort's DNS server on 127.0.0.1. Run as root, once, through run-admin.applescript.
# usage: resolver.sh <add|remove> <dns-port> <tld> [tld...]
#
# The first two lines below run before anything else on purpose. `LC_ALL=C` makes the `case`
# ranges below byte ranges: bash 3.2 compares `[a-z]` by the locale's collation, so under
# en_US.UTF-8 an upper-case TLD walks straight through `*[!a-z0-9-]*`. The fixed PATH means
# every bare tool name (`id`, `chmod`, `mv`, `cat`, `rm`, `mkdir`, `dscacheutil`, `killall`)
# resolves to a system binary and never to something a caller put on the PATH.
export LC_ALL=C
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
set -eu

# Where the files go. `/etc/resolver` is both the default and the fallback: the
# STACKPORT_RESOLVER_DIR override is taken only when `id -u` succeeds *and* prints a non-zero
# number, so a privileged run — or an `id` that fails or prints something unexpected — always
# writes to the real directory instead of wherever the environment points. The override exists
# only so unprivileged tests can use a scratch directory.
RESOLVER_DIR=/etc/resolver
if uid=$(id -u 2>/dev/null); then
	case "$uid" in
	'' | 0 | *[!0-9]*) ;;
	*) RESOLVER_DIR="${STACKPORT_RESOLVER_DIR:-/etc/resolver}" ;;
	esac
fi

# A failed chmod/mv must not leave <tld>.stackport.<pid> behind in /etc/resolver. `tmp` names
# the file only while it exists; the `if` keeps the trap's own status at 0 either way.
tmp=""
trap 'if [ -n "$tmp" ]; then rm -f "$tmp"; fi' EXIT

usage() {
	echo "usage: $0 <add|remove> <dns-port> <tld> [tld...]" >&2
	exit 64
}

refuse() {
	echo "refusing invalid TLD: '$1'" >&2
	exit 65
}

bad_port() {
	echo "invalid port: '$1'" >&2
	exit 65
}

# Whole-string check on "$1" as one unit. Not `printf '%s' "$tld" | grep -qE …`: grep is
# line-oriented, so a TLD with an embedded newline whose first line alone is a valid label
# would slip through (and go on to become a filename containing that newline).
valid_tld() {
	case "$1" in
	'' | -* | *-) return 1 ;;
	local | localhost) return 1 ;;
	*[!a-z0-9-]*) return 1 ;;
	esac
	[ "${#1}" -le 63 ]
}

[ "$#" -ge 3 ] || usage
action="$1"
port="$2"
shift 2
case "$action" in add | remove) ;; *) usage ;; esac
# Shape before value: `[ "$port" -lt 1 ]` on a 20-digit number overflows the shell's arithmetic
# (and `08` would be read as octal), so only a plain 1–5 digit decimal without a leading zero
# ever reaches the range test. That is also exactly the shape `expected_content` writes, so the
# `remove` comparison below can never miss its own file over a formatting difference.
case "$port" in '' | 0* | *[!0-9]* | ??????*) bad_port "$port" ;; esac
if [ "$port" -lt 1 ] || [ "$port" -gt 65535 ]; then
	bad_port "$port"
fi

for tld in "$@"; do
	valid_tld "$tld" || refuse "$tld"
done

# Pre-flight, before a single write or removal: the batch is all-or-nothing, so a directory
# where a resolver file belongs stops the whole run instead of stopping it half-applied.
for tld in "$@"; do
	if [ -d "$RESOLVER_DIR/$tld" ]; then
		echo "refusing: '$RESOLVER_DIR/$tld' is a directory" >&2
		exit 65
	fi
done

if [ "$action" = "add" ]; then
	mkdir -p "$RESOLVER_DIR"
fi

for tld in "$@"; do
	target="$RESOLVER_DIR/$tld"
	case "$action" in
	add)
		tmp="$target.stackport.$$"
		printf 'nameserver 127.0.0.1\nport %s\n' "$port" >"$tmp"
		chmod 644 "$tmp"
		mv -f "$tmp" "$target"
		tmp=""
		;;
	remove)
		# Never remove a file StackPort didn't write itself: compare the file's bytes, not
		# just the name, and leave anything that doesn't match exactly (a Herd/Valet
		# leftover, a different DNS port) for the user to deal with. A missing file is a
		# no-op.
		#
		# `cmp` reads the file itself on purpose. The old form compared the file through a
		# command substitution against another one, and those strip *every* trailing
		# newline on both sides — so a file with one newline too many looked byte-identical
		# and was deleted. `printf '%s\n'` puts back the single newline `$( )` took off
		# `expected`, which is why this is not a bare `printf '%s'`: with `%s` alone the
		# comparison could never match our own file at all.
		if [ -e "$target" ]; then
			expected=$(printf 'nameserver 127.0.0.1\nport %s\n' "$port")
			if printf '%s\n' "$expected" | cmp -s - "$target" 2>/dev/null; then
				rm -f "$target"
			else
				echo "skipped foreign $tld"
			fi
		fi
		;;
	esac
done

if [ "$RESOLVER_DIR" = "/etc/resolver" ]; then
	dscacheutil -flushcache || true
	killall -HUP mDNSResponder 2>/dev/null || true
fi
