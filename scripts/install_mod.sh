#!/usr/bin/env bash
# Builds the STS2_MCP bridge mod (MIT, github.com/Gennadiyev/STS2MCP) from
# source at a pinned commit and installs it into the game's mods folder.
# The bot talks to the game through this mod.
#
#   scripts/install_mod.sh            # build + install
#   scripts/install_mod.sh --remove   # uninstall
#
# Needs: git, the .NET SDK (9 or newer), and Slay the Spire 2 installed. Linux and macOS (Apple silicon or Intel).
set -euo pipefail

REPO=https://github.com/Gennadiyev/STS2MCP
COMMIT=55e064850a68f3b4cde7e5fd525bf9b2dec4e885   # "Fix game API compatibility with STS2 v0.107"

# Where Steam puts the game, its program, the mods folder the game reads and the folder holding its code (sts2.dll) differ
# by system. On macOS everything is inside SlayTheSpire2.app: the game looks for mods beside its own executable.
case "$(uname -s)" in
Darwin)
    DEFAULT_GAME_DIR="$HOME/Library/Application Support/Steam/steamapps/common/Slay the Spire 2"
    GAME_BIN="SlayTheSpire2.app/Contents/MacOS/Slay the Spire 2"
    MODS_SUBDIR="SlayTheSpire2.app/Contents/MacOS/mods"
    case "$(uname -m)" in
    arm64) DATA_SUBDIR="SlayTheSpire2.app/Contents/Resources/data_sts2_macos_arm64" ;;
    *)     DATA_SUBDIR="SlayTheSpire2.app/Contents/Resources/data_sts2_macos_x86_64" ;;
    esac
    ;;
*)
    DEFAULT_GAME_DIR="$HOME/.local/share/Steam/steamapps/common/Slay the Spire 2"
    GAME_BIN="SlayTheSpire2"
    MODS_SUBDIR="mods"
    DATA_SUBDIR=""   # the mod's project finds it
    ;;
esac

GAME_DIR="${STS2_GAME_DIR:-$DEFAULT_GAME_DIR}"
MODS_DIR="$GAME_DIR/$MODS_SUBDIR"
BUILD_DIR="$(cd "$(dirname "$0")/.." && pwd)/.build/STS2MCP"

if [[ ! -x "$GAME_DIR/$GAME_BIN" ]]; then
    echo "Slay the Spire 2 not found at: $GAME_DIR" >&2
    echo "Set STS2_GAME_DIR to the game's install folder and retry." >&2
    exit 1
fi

if [[ "${1:-}" == "--remove" ]]; then
    rm -f "$MODS_DIR/STS2_MCP.dll" "$MODS_DIR/STS2_MCP.json" "$MODS_DIR/STS2_MCP.conf"
    echo "Removed STS2_MCP from $MODS_DIR"
    exit 0
fi

# Homebrew's dotnet@9 is keg-only (not on PATH), and a bot started from a service or a minimal environment may not have
# the user's PATH either: look where .NET usually is before giving up.
if ! command -v dotnet >/dev/null 2>&1; then
    for dir in /opt/homebrew/opt/dotnet@9/bin /opt/homebrew/opt/dotnet/bin /usr/local/opt/dotnet@9/bin \
               /usr/local/opt/dotnet/bin /usr/local/share/dotnet /usr/share/dotnet "$HOME/.dotnet"; do
        if [[ -x "$dir/dotnet" ]]; then
            PATH="$dir:$PATH"
            break
        fi
    done
fi
if ! command -v dotnet >/dev/null 2>&1; then
    echo "The .NET SDK (9 or newer) was not found. On macOS: brew install dotnet@9" >&2
    exit 1
fi

if [[ ! -d "$BUILD_DIR/.git" ]]; then
    mkdir -p "$(dirname "$BUILD_DIR")"
    git clone --quiet "$REPO" "$BUILD_DIR"
fi
git -C "$BUILD_DIR" fetch --quiet origin
# Files an earlier patch run added are not in the pinned commit: clear them, or
# the patch that creates them again does not apply.
git -C "$BUILD_DIR" reset --quiet
git -C "$BUILD_DIR" clean --quiet -f -- '*.cs'
git -C "$BUILD_DIR" checkout --quiet --force --detach "$COMMIT"

# What the bot adds on top of the pinned commit. Its own code is in scripts/mod/*.cs: more parts of the mod's
# partial class, copied in beside the mod's files. scripts/mod_patches/*.patch holds only what has to change
# inside the mod's own files (after editing those in .build/STS2MCP: git -C .build/STS2MCP diff > the patch).
for patch in "$(dirname "$0")"/mod_patches/*.patch; do
    [[ -e "$patch" ]] || continue
    git -C "$BUILD_DIR" apply "$(cd "$(dirname "$patch")" && pwd)/$(basename "$patch")"
done
cp "$(dirname "$0")"/mod/*.cs "$BUILD_DIR/"

DATA_ARGS=()
if [[ -n "$DATA_SUBDIR" ]]; then
    DATA_ARGS=("-p:STS2GameDataDir=$GAME_DIR/$DATA_SUBDIR")
fi
dotnet build "$BUILD_DIR/STS2_MCP.csproj" -c Release -o "$BUILD_DIR/out" \
    -p:STS2GameDir="$GAME_DIR" ${DATA_ARGS[@]+"${DATA_ARGS[@]}"} --nologo -v quiet

mkdir -p "$MODS_DIR"
cp "$BUILD_DIR/out/STS2_MCP.dll" "$MODS_DIR/STS2_MCP.dll"
cp "$BUILD_DIR/mod_manifest.json" "$MODS_DIR/STS2_MCP.json"

cat <<EOF

Installed STS2_MCP into: $MODS_DIR

One manual step: start the game once, accept the mod consent dialog
(or enable mods under Settings -> Mods), then restart the game.
Check it works with:  curl -s http://localhost:15526/
EOF
