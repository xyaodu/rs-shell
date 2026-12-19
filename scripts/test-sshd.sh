#!/usr/bin/env bash
# Start a throw-away OpenSSH server on 127.0.0.1:2222 for the smoke test.
# Intended for MSYS2 on Windows (pacman -S openssh):
#   C:\msys64\usr\bin\bash.exe -lc "/c/Users/<you>/.../rs-shell/scripts/test-sshd.sh"
set -euo pipefail

DIR=/tmp/fs-sshd
PORT="${PORT:-2222}"
mkdir -p "$DIR"

if [ ! -f "$DIR/host_key" ]; then
  ssh-keygen -t ed25519 -f "$DIR/host_key" -N "" -q
fi
if [ ! -f "$DIR/client_key" ]; then
  ssh-keygen -t ed25519 -f "$DIR/client_key" -N "" -q
fi
cp "$DIR/client_key.pub" "$DIR/authorized_keys"

cat > "$DIR/sshd_config" <<EOF
Port $PORT
ListenAddress 127.0.0.1
HostKey $DIR/host_key
PidFile $DIR/sshd.pid
AuthorizedKeysFile $DIR/authorized_keys
PubkeyAuthentication yes
PasswordAuthentication no
KbdInteractiveAuthentication no
StrictModes no
Subsystem sftp /usr/lib/ssh/sftp-server
LogLevel VERBOSE
EOF

if [ -f "$DIR/sshd.pid" ] && kill -0 "$(cat "$DIR/sshd.pid")" 2>/dev/null; then
  echo "sshd already running (pid $(cat "$DIR/sshd.pid"))"
else
  /usr/bin/sshd -f "$DIR/sshd_config" -E "$DIR/sshd.log"
  sleep 1
fi

echo "sshd listening on 127.0.0.1:$PORT"
echo "client key: $(cygpath -w "$DIR/client_key" 2>/dev/null || echo "$DIR/client_key")"
echo "user: $(whoami)"
