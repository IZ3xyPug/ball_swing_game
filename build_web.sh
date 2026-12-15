#!/bin/zsh
# Build Ball Swing for the web: a folder to serve and an itch.io-ready zip (index.html at its top).
#
#   ./build_web.sh
#
# Ball Swing is a code game: its art and sound are compiled into the game (`include_bytes!`), so
# unlike a Quartz Forge project there is nothing to pack beside it. The page is the engine's own
# (../forge_player/web/index.html: progress bar, Play tap, fault and graphics-reset panels, audio
# unlock, saves in the browser's storage), so every fix to it reaches this game on the next build.
# resources/icon.png, when there is one, becomes the home-screen icon.
#
# Needs: rustup target wasm32-unknown-unknown, wasm-bindgen-cli at the version Cargo.lock has, and
# the synful_quartz engine crates beside this folder (../quartz, ../ramp, ../prism, ../forge_player).
# Optional: wasm-opt (brew install binaryen), brotli (brew install brotli). See WEB_BUILD.md.
set -euo pipefail
here="${0:A:h}"
engine="${here:h}"
web="$engine/forge_player/web"
[[ -f "$web/index.html" && -f "$web/pack_project.py" ]] || { echo "No engine page at $web: this folder must sit inside a synful_quartz checkout" >&2; exit 1; }
target="${CARGO_TARGET_DIR:-$here/target}"
name="ball_swing"
title="Ball Swing"
orientation="landscape"

cd "$here"
locked="$(grep -A1 '^name = "wasm-bindgen"$' Cargo.lock | sed -n 's/^version = "\(.*\)"/\1/p')"
tool="$(wasm-bindgen --version 2>/dev/null | awk '{print $2}')"
[[ -n "$locked" && "$locked" == "$tool" ]] || { echo "wasm-bindgen is ${tool:-missing} but Cargo.lock has $locked: cargo install wasm-bindgen-cli --version $locked --locked" >&2; exit 1; }

# The release profile already has fat LTO and one codegen unit (Cargo.toml). Its `strip = true`
# would drop the wasm's target_features section, which wasm-bindgen reads; web builds keep it and
# lose the names with --remove-name-section below instead.
export CARGO_PROFILE_RELEASE_STRIP="${CARGO_PROFILE_RELEASE_STRIP:-false}"
# No +simd128: on a Motorola edge 2025 it made the engine's physics ~9% slower (A/B 12-04).
cargo build --release --lib --target wasm32-unknown-unknown

page="$target/web/$name"
rm -rf "$page" "$page.zip"
mkdir -p "$page"
wasm-bindgen --target web --no-typescript --remove-name-section --out-dir "$page" "$target/wasm32-unknown-unknown/release/main.wasm"
if command -v wasm-opt > /dev/null; then
    wasm-opt -O3 --enable-bulk-memory --enable-nontrapping-float-to-int --enable-sign-ext \
        --enable-mutable-globals --enable-reference-types --enable-multivalue "$page/main_bg.wasm" -o "$page/main_bg.wasm"
else
    echo "Warning: wasm-opt not found (brew install binaryen); the page is built without Binaryen's pass" >&2
fi
# itch.io serves `.br` as Brotli; elsewhere the page sees it undecoded and fetches the plain file.
if command -v brotli > /dev/null; then
    brotli -q 11 -f -o "$page/main_bg.wasm.br" "$page/main_bg.wasm"
else
    echo "Warning: brotli not found (brew install brotli); the game downloads gzipped at best" >&2
fi

python3 -I -c 'import sys; source, out, title, orientation = sys.argv[1:]; open(out, "w").write(open(source).read().replace("@TITLE@", title).replace("@ORIENTATION@", orientation))' \
    "$web/index.html" "$page/index.html" "$title" "$orientation"
icon="$here/resources/icon.png"
if [[ -f "$icon" ]]; then
    for size in 180 192 512; do sips -s format png -z $size $size "$icon" --out "$page/icon-$size.png" > /dev/null; done
fi
python3 -I -c 'import json, sys; out, title, orientation, has_icon = sys.argv[1:]
icons = [{"src": f"icon-{size}.png", "sizes": f"{size}x{size}", "type": "image/png", "purpose": "any"} for size in (192, 512)] if has_icon == "1" else []
json.dump({"name": title, "short_name": title, "start_url": "./index.html", "scope": "./", "display": "fullscreen",
    "orientation": orientation, "background_color": "#000000", "theme_color": "#000000", "icons": icons}, open(out, "w"), indent=1)' \
    "$page/manifest.webmanifest" "$title" "$orientation" "$([[ -f "$icon" ]] && echo 1 || echo 0)"

# The page loads a start pack before Play; this game's is empty (everything is in the wasm).
staged="$target/embed/$name"
rm -rf "$staged"
mkdir -p "$staged"
python3 -I "$web/pack_project.py" "$staged" "$page"
(cd "$page" && zip -qr9 "$page.zip" .)

# itch.io's guidelines: 1,000 files, 500 MB in all, 200 MB in one file.
files="$(find "$page" -type f | wc -l | tr -d ' ')"
largest="$(find "$page" -type f -exec stat -f %z {} + | sort -n | tail -1)"
total="$(find "$page" -type f -exec stat -f %z {} + | awk '{sum += $1} END {print sum}')"
(( files <= 1000 && total <= 500000000 && largest <= 200000000 )) || echo "Warning: over itch.io's limits ($files files, $total bytes, largest $largest)" >&2
echo "Built $page ($files files, $(du -h "$page" | tail -1 | cut -f1)) and $page.zip ($(du -h "$page.zip" | cut -f1))"
