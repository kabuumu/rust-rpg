#!/usr/bin/env bash
set -euo pipefail

OUT_DIR="${1:-web-dist}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"

cd "$ROOT"

echo "==> Building rpg-wasm (wasm32-unknown-unknown release)..."
cargo build -p rpg-wasm --target wasm32-unknown-unknown --release

echo "==> Preparing $OUT_DIR..."
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR"

echo "==> Exporting static API JSONs and pre-baked asset-forge GLBs..."
cargo run -p rpg-server --bin rpg-server -- --export-web "$OUT_DIR"

echo "==> Copying WASM and client scripts..."
cp target/wasm32-unknown-unknown/release/rpg_wasm.wasm "$OUT_DIR/rpg_wasm.wasm"
cp rpg-server/src/wasm_bridge.js "$OUT_DIR/wasm_bridge.js"
cp rpg-server/src/vendor/cannon-es.umd.js "$OUT_DIR/cannon-es.js"
cp rpg-server/src/ragdoll_physics.js "$OUT_DIR/ragdoll_physics.js"
cp rpg-server/src/quaternius_loader.js "$OUT_DIR/quaternius_loader.js"
cp rpg-server/src/swordplay_solver.js "$OUT_DIR/swordplay_solver.js"
cp rpg-server/src/sprite_baker.js "$OUT_DIR/sprite_baker.js"

echo "==> Copying Overworld cartographic map assets..."
mkdir -p "$OUT_DIR/assets/overworld"
cp assets/overworld/*.png "$OUT_DIR/assets/overworld/"

echo "==> Generating relative-path index.html with WASM bridge..."
python3 - "$OUT_DIR/index.html" <<'EOF'
import sys
out_path = sys.argv[1]
with open("rpg-server/src/client.html", "r", encoding="utf-8") as f:
    html = f.read()

html = html.replace('<script src="/cannon-es.js"></script>', '<script src="./wasm_bridge.js"></script>\n  <script src="./cannon-es.js"></script>', 1)
for name in ["ragdoll_physics.js", "quaternius_loader.js", "swordplay_solver.js", "sprite_baker.js"]:
    html = html.replace(f'<script src="/{name}"></script>', f'<script src="./{name}"></script>', 1)

with open(out_path, "w", encoding="utf-8") as f:
    f.write(html)
EOF

# Required so GitHub Pages serves everything cleanly without Jekyll ignoring dotfiles/underscores
touch "$OUT_DIR/.nojekyll"

echo "==> Done! Bundle contents:"
du -sh "$OUT_DIR"
find "$OUT_DIR" -maxdepth 3 -type f | sort
