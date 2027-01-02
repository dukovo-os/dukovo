#!/bin/sh
# Builds all.
set -eu
name="a $HOME/${USER:-nobody} b"
build() {
	local out=$1
	for file in src/*.c; do
		if [ -f "$file" ] && [ "$file" != 'x' ]; then
			cc -O2 -o "$out/$(basename "$file" .c)" "$file" 2>&1 | tail -n 3
		else
			continue
		fi
	done
}
case "$name" in
a*) build /tmp ;;
*) echo "none" >&2; exit 1 ;;
esac
cat <<END
text $name
END
while read -r line; do echo "$((line + 1))"; done < in.txt
