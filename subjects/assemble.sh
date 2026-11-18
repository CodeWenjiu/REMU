#!/usr/bin/env bash
# Assemble one subject into a self-contained directory: the subject's own files
# and the shared boundary RTL flattened beside them, and a `filelist.f` of bare
# names in compile order. Invoked by the `subject` recipe.
set -euo pipefail
name="$1"
shared="$2"
out="$3"
dir="subjects/$name"

[[ -f "$dir/filelist.f" ]] || { echo "assemble: no $dir/filelist.f" >&2; exit 1; }

rm -rf "$out"
mkdir -p "$out"
list="$out/filelist.f"
: >"$list"

copy() {
    local src="$1" base
    base="$(basename "$src")"
    if [[ -e "$out/$base" ]]; then
        echo "assemble: two files named $base" >&2
        exit 1
    fi
    cp "$src" "$out/$base"
}

while IFS= read -r line; do
    case "$line" in '' | '#'*) continue ;; esac
    [[ -f "$dir/$line" ]] || { echo "assemble: missing $dir/$line" >&2; exit 1; }
    copy "$dir/$line"
    case "$line" in *.sv) echo "$(basename "$line")" >>"$list" ;; esac
done <"$dir/filelist.f"

for module in IbusDpiDevice BusDpiDevice BenchTimer Clint; do
    copy "$shared/$module.sv"
    echo "$module.sv" >>"$list"
done
for box in "$shared"/stat_*.sv; do copy "$box"; done

cp "$dir"/*.stats.toml "$out/"
