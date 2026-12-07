#!/usr/bin/env bash
# Generate the minisign keys used to sign VisionCraft releases (issue #32).
#
# Run it yourself in a terminal: bash scripts/gen-update-keys.sh
# It makes two keys in ~/vc-keys:
#   update.key  no password; stored as the CI secret UPDATE_SIGNING_KEY
#   backup.key  password protected; kept offline, used only to rotate keys
# Only the public keys (update.pub, backup.pub) are ever shared.
set -euo pipefail

repo=mmzim05/visioncraft
dir="$HOME/vc-keys"

command -v minisign >/dev/null || sudo pacman -S --needed --noconfirm minisign
command -v gh >/dev/null || { echo "gh is not installed" >&2; exit 1; }
gh auth status >/dev/null

if [ -e "$dir/update.key" ] || [ -e "$dir/backup.key" ]; then
  echo "Keys already exist in $dir. Move or remove them first." >&2
  exit 1
fi

umask 077
mkdir -p "$dir"
cd "$dir"

echo "== Signing key (no password, for CI)"
minisign -G -W -p update.pub -s update.key

echo "== Backup key (type a strong password, twice)"
minisign -G -p backup.pub -s backup.key

echo "== Test: sign and verify"
echo test > t.txt
minisign -S -s update.key -m t.txt
minisign -V -p update.pub -m t.txt
rm -f t.txt t.txt.minisig

echo "== Store signing key as CI secret"
gh secret set UPDATE_SIGNING_KEY --repo "$repo" < update.key
gh secret list --repo "$repo" | grep UPDATE_SIGNING_KEY

echo
echo "== Send these two lines to Claude (public keys, safe to share):"
echo "update: $(tail -n1 update.pub)"
echo "backup: $(tail -n1 backup.pub)"
echo
echo "== Now do this by hand:"
echo "1. Copy $dir/backup.key and $dir/update.key to offline storage (USB stick or password manager)."
echo "2. Delete both .key files from $dir."
echo "3. Never put a .key file in the repo or paste one into a chat."
