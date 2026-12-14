set -eu
dest="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/Synthetic.json"
if [ "$PLATFORM_NAME" = "iphonesimulator" ] && [ "$CONFIGURATION" = "Debug" ] && [ -n "${MELODY_SIMULATOR_FIXTURE:-}" ]; then
  install -m 600 "$MELODY_SIMULATOR_FIXTURE" "$dest"
elif [ "$PLATFORM_NAME" = "macosx" ] && [ "$TARGET_NAME" = "MelodyMacTests" ] && [ "$CONFIGURATION" = "Debug" ] && [ -n "${MELODY_MAC_FIXTURE:-}" ]; then
  mkdir -p "$(dirname "$dest")"
  install -m 600 "$MELODY_MAC_FIXTURE" "$dest"
elif [ -e "$dest" ]; then
  echo "Unexpected test fixture in application bundle" >&2
  exit 1
fi
