#!/usr/bin/env bash
set -euo pipefail
# Generate the minisign keys used to sign VisionCraft releases (issue #32).
#
# Run it yourself in a terminal: bash scripts/gen-update-keys.sh
# It makes two keys in ~/vc-keys:
#   update.key  no password; stored as the CI secret UPDATE_SIGNING_KEY
#   backup.key  password protected; kept offline, used only to rotate keys
# Only the public keys (update.pub, backup.pub) are ever shared.

readonly REPO="mmzim05/visioncraft"
readonly KEY_DIR="$HOME/vc-keys"

check_tools() {
  command -v minisign >/dev/null \
    || sudo pacman -S --needed --noconfirm minisign
  if ! command -v gh >/dev/null; then
    echo "gh is not installed" >&2
    exit 1
  fi
  gh auth status >/dev/null
  if [[ -e "$KEY_DIR/update.key" || -e "$KEY_DIR/backup.key" ]]; then
    echo "Keys already exist in $KEY_DIR. Move or remove them first." >&2
    exit 1
  fi
}

make_keys() {
  umask 077
  mkdir -p "$KEY_DIR"
  cd "$KEY_DIR"

  echo "== Signing key (no password, for CI)"
  minisign -G -W -p update.pub -s update.key

  echo "== Backup key (type a strong password, twice)"
  minisign -G -p backup.pub -s backup.key

  echo "== Test: sign and verify"
  echo test > t.txt
  minisign -S -s update.key -m t.txt
  minisign -V -p update.pub -m t.txt
  rm -f t.txt t.txt.minisig
}

store_secret() {
  echo "== Store signing key as CI secret"
  gh secret set UPDATE_SIGNING_KEY --repo "$REPO" < update.key
  gh secret list --repo "$REPO" | grep UPDATE_SIGNING_KEY
}

print_next_steps() {
  echo
  echo "== Send these two lines to Claude (public keys, safe to share):"
  echo "update: $(tail -n1 update.pub)"
  echo "backup: $(tail -n1 backup.pub)"
  echo
  echo "== Now do this by hand:"
  echo "1. Copy $KEY_DIR/backup.key and $KEY_DIR/update.key to offline"
  echo "   storage (USB stick or password manager)."
  echo "2. Delete both .key files from $KEY_DIR."
  echo "3. Never put a .key file in the repo or paste one into a chat."
}

main() {
  check_tools
  make_keys
  store_secret
  print_next_steps
}

main "$@"
