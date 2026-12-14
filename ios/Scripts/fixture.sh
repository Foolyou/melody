set -eu
dest="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH/Synthetic.json"
if [ "$PLATFORM_NAME" = "iphonesimulator" ] && [ "$CONFIGURATION" = "Debug" ] && [ -n "${MELODY_SIMULATOR_FIXTURE:-}" ]; then
  install -m 600 "$MELODY_SIMULATOR_FIXTURE" "$dest"
elif [ -e "$dest" ]; then
  echo "Unexpected test fixture in application bundle" >&2
  exit 1
fi
