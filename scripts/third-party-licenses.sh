#!/bin/bash
#
# Writes the license files of the crates compiled into kiwi-calendar. Their licenses
# (MIT, Apache-2.0 and others) require these notices to ship with the binary.
#
# Usage: scripts/third-party-licenses.sh OUTPUT     (run from the project root)

set -euo pipefail

out=$1
registry=${CARGO_HOME:-$HOME/.cargo}/registry/src

{
    echo "Third-party Rust crates compiled into Kiwi Calendar, with their license files."
    echo "Generated from Cargo.lock by scripts/third-party-licenses.sh."
    echo

    # Normal dependencies for this platform; local crates (with a path) are this project
    "${CARGO:-cargo}" tree --locked -e normal --prefix none --format '{p}|{l}' |
        grep -v ' (/' | sed 's/ (\*)$//; s/ (proc-macro)//' | sort -u |
        while IFS='|' read -r pkg license; do
            name=${pkg% v*}
            version=${pkg##* v}
            dir=$(ls -d "$registry"/*/"$name-$version" 2>/dev/null | head -n 1)
            if [ -z "$dir" ]; then
                echo "error: $name-$version not found in $registry" >&2
                exit 1
            fi

            echo "================================================================"
            echo "$name $version"
            echo "License: $license"
            found=0
            for f in "$dir"/*; do
                [ -f "$f" ] || continue
                case $(basename "$f" | tr '[:upper:]' '[:lower:]') in
                    licen[cs]e*|copying*|copyright*|unlicense*|notice*)
                        echo
                        echo "--- $(basename "$f")"
                        cat "$f"
                        found=1
                        ;;
                esac
            done
            [ "$found" = 1 ] || echo "warning: no license file in $name-$version" >&2
            echo
        done
} > "$out.tmp"

mv "$out.tmp" "$out"
