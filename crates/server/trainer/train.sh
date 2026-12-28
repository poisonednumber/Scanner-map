#!/bin/sh
# Scanner Map trainer for Linux.
cd "$(dirname "$0")" || exit 1
UV=$(command -v uv || echo ./bin/uv)
if [ ! -x "$UV" ]; then
  echo "Getting uv, which looks after Python for this folder..."
  curl -LsSf https://astral.sh/uv/install.sh | UV_INSTALL_DIR="$PWD/bin" UV_NO_MODIFY_PATH=1 sh || exit 1
fi
echo "The first time, about 4 GB is downloaded. After that it starts right away."
exec "$UV" run --script train.py "$@"
